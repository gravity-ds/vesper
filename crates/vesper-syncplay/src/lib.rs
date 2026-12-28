//! Pure SyncPlay logic: ping tracking, command timeline, drift policy and guards.
//!
//! The rules encode the hard-won lessons from Blink's three-client testing
//! (see `docs/` in the previous project): a command timeline anchored to the
//! server's `When` + `PositionTicks`, readiness based on loaded metadata, a
//! 400 ms tolerance inside the server's 500 ms window, and suppression of local
//! pause/seek/buffer reports while parked or switching media.

use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use vesper_core::TICKS_PER_SECOND;
use vesper_jellyfin::{SendCommand, SendCommandType};

/// Exponential moving average of SyncPlay ping round-trips (milliseconds).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PingTracker {
    ema_ms: f64,
    samples: u32,
}

impl Default for PingTracker {
    fn default() -> Self {
        Self {
            ema_ms: 50.0,
            samples: 0,
        }
    }
}

impl PingTracker {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn observe(&mut self, rtt_ms: f64) -> f64 {
        let rtt = rtt_ms.clamp(0.0, 5_000.0);
        self.ema_ms = if self.samples == 0 {
            rtt
        } else {
            0.2 * rtt + 0.8 * self.ema_ms
        };
        self.samples = self.samples.saturating_add(1);
        self.ema_ms
    }

    pub fn value_ms(&self) -> f64 {
        self.ema_ms
    }

    pub fn samples(&self) -> u32 {
        self.samples
    }
}

/// Parsed `SendCommand` pushed by Jellyfin over the WebSocket.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncCommand {
    pub command: SendCommandType,
    pub when: DateTime<Utc>,
    pub position_ticks: Option<i64>,
    pub playlist_item_id: Option<String>,
    pub group_id: Option<String>,
    pub emitted_at: Option<DateTime<Utc>>,
}

impl SyncCommand {
    pub fn from_send_command(raw: &SendCommand) -> Option<Self> {
        let command = raw.command.clone()?;
        let when = raw
            .when
            .as_deref()
            .and_then(|s| DateTime::parse_from_rfc3339(s).ok())?
            .with_timezone(&Utc);
        let emitted_at = raw
            .emitted_at
            .as_deref()
            .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
            .map(|d| d.with_timezone(&Utc));
        Some(Self {
            command,
            when,
            position_ticks: raw.position_ticks,
            playlist_item_id: raw.playlist_item_id.clone(),
            group_id: raw.group_id.clone(),
            emitted_at,
        })
    }

    /// Commands emitted before this client enabled SyncPlay must be ignored.
    pub fn is_stale(&self, enabled_at: DateTime<Utc>) -> bool {
        self.emitted_at.map(|t| t < enabled_at).unwrap_or(false)
    }
}

/// What the player should do with an incoming command at a given moment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CommandTiming {
    /// Execute right now (or immediately after the scheduled pause/seek).
    Now,
    /// Schedule execution at `when`.
    At(DateTime<Utc>),
    /// Duplicate command: already scheduled/applied.
    Duplicate,
}

/// Tracks the group's playback timeline derived from server commands.
#[derive(Debug, Clone, Default)]
pub struct CommandTimeline {
    last_command: Option<SendCommandType>,
    last_when: Option<DateTime<Utc>>,
    last_position_ticks: Option<i64>,
    frozen: bool,
}

impl CommandTimeline {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn last_command(&self) -> Option<&SendCommandType> {
        self.last_command.as_ref()
    }

    pub fn is_frozen(&self) -> bool {
        self.frozen
    }

    /// Register a freshly received command and classify its timing.
    pub fn accept(&mut self, command: &SyncCommand, now: DateTime<Utc>) -> CommandTiming {
        if self.last_when == Some(command.when) && self.last_command.as_ref() == Some(&command.command) {
            return CommandTiming::Duplicate;
        }
        let previous_at_when = self.position_at(command.when);
        self.last_command = Some(command.command.clone());
        self.last_when = Some(command.when);
        self.last_position_ticks = Some(match command.command {
            SendCommandType::Seek => {
                self.frozen = true;
                command.position_ticks.unwrap_or(0)
            }
            SendCommandType::Pause => {
                self.frozen = true;
                command
                    .position_ticks
                    .or(previous_at_when)
                    .unwrap_or(0)
            }
            SendCommandType::Stop => {
                self.frozen = true;
                command.position_ticks.or(previous_at_when).unwrap_or(0)
            }
            SendCommandType::Unpause => {
                self.frozen = false;
                command
                    .position_ticks
                    .or(previous_at_when)
                    .unwrap_or(0)
            }
        });
        if command.when > now + Duration::milliseconds(80) {
            CommandTiming::At(command.when)
        } else {
            CommandTiming::Now
        }
    }

    /// The group's expected playback position at `moment`.
    ///
    /// * Paused / stopped / seeked groups stay frozen at the anchor position
    ///   (the server keeps `Waiting`/`Paused` at the seek target).
    /// * After `Unpause`, position extrapolates from `When` + `PositionTicks`.
    /// * Before `When` the position never goes negative or rewinds.
    pub fn position_at(&self, moment: DateTime<Utc>) -> Option<i64> {
        let when = self.last_when?;
        let base = self.last_position_ticks?;
        if self.frozen {
            return Some(base);
        }
        let elapsed = (moment - when).num_milliseconds().max(0);
        let elapsed_ticks = elapsed * TICKS_PER_SECOND / 1000;
        Some(base + elapsed_ticks)
    }

    /// Group position to report as "ready at" for the given moment.
    pub fn anchor(&self) -> Option<(DateTime<Utc>, i64)> {
        Some((self.last_when?, self.last_position_ticks?))
    }
}

/// Drift correction decision for a playing group.
#[derive(Debug, Clone, PartialEq)]
pub enum DriftAction {
    InSync,
    /// Small drift: temporarily play faster/slower (`speed` 0.95..1.05).
    SpeedToSync { speed: f64 },
    /// Large drift: hard seek to the server position.
    SkipToSync { target_ticks: i64 },
}

#[derive(Debug, Clone, Copy)]
pub struct DriftPolicy {
    /// Below this drift we do nothing (default 50 ms).
    pub in_sync_ticks: i64,
    /// Above this drift we seek instead of nudging (default 400 ms — just inside
    /// Jellyfin's ~500 ms acceptance window).
    pub seek_threshold_ticks: i64,
    pub max_speed_delta: f64,
}

impl Default for DriftPolicy {
    fn default() -> Self {
        Self {
            in_sync_ticks: TICKS_PER_SECOND / 20,            // 50 ms
            seek_threshold_ticks: TICKS_PER_SECOND * 4 / 10, // 400 ms
            max_speed_delta: 0.05,
        }
    }
}

impl DriftPolicy {
    pub fn evaluate(&self, local_ticks: i64, server_ticks: i64) -> DriftAction {
        let diff = server_ticks.saturating_sub(local_ticks);
        let abs = diff.abs();
        if abs <= self.in_sync_ticks {
            return DriftAction::InSync;
        }
        if abs > self.seek_threshold_ticks {
            return DriftAction::SkipToSync {
                target_ticks: server_ticks,
            };
        }
        // Proportional nudge: 1% per 100 ms of drift, clamped to [1%, max].
        let diff_secs = abs as f64 / TICKS_PER_SECOND as f64;
        let delta = (diff_secs * 0.10).clamp(0.01, self.max_speed_delta);
        let speed = if diff > 0 { 1.0 + delta } else { 1.0 - delta };
        DriftAction::SpeedToSync { speed }
    }
}

/// Report suppression while the player is parked or switching between media.
#[derive(Debug, Clone, Default)]
pub struct ReportGate {
    parked: bool,
    media_switch_until: Option<DateTime<Utc>>,
}

impl ReportGate {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_parked(&mut self, parked: bool) {
        self.parked = parked;
    }

    pub fn is_parked(&self) -> bool {
        self.parked
    }

    pub fn begin_media_switch(&mut self, now: DateTime<Utc>, window_ms: i64) {
        self.media_switch_until = Some(now + Duration::milliseconds(window_ms));
    }

    pub fn is_media_switching(&self, now: DateTime<Utc>) -> bool {
        self.media_switch_until
            .map(|until| now < until)
            .unwrap_or(false)
    }

    /// Local Pause / Seek / Buffer reports must be suppressed in these cases,
    /// otherwise the server sees them as user requests and flips the group state.
    pub fn should_suppress_reports(&self, now: DateTime<Utc>) -> bool {
        self.parked || self.is_media_switching(now)
    }
}

/// The group's current item guard: commands for another playlist item are ignored.
pub fn command_matches_group_item(
    command: &SyncCommand,
    active_playlist_item_id: Option<&str>,
) -> bool {
    match (&command.playlist_item_id, active_playlist_item_id) {
        (Some(cmd_item), Some(active)) => cmd_item == active,
        (None, _) => true,
        (Some(_), None) => false,
    }
}

/// Whether a client is ready to be reported as Ready to the server.
///
/// A parked client that only has metadata loaded (`readyState >= 1`) is good
/// enough to start in sync; waiting for the first frame can leave the group
/// stuck in Waiting until the 30 s server timeout.
pub fn can_report_ready(has_metadata: bool, buffering: bool) -> bool {
    has_metadata && !buffering
}

/// What to send to the server when buffering state changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BufferingReport {
    Buffering,
    Ready,
    None,
}

/// Buffer end must send `Ready`, not another `Buffer` request: Jellyfin treats
/// any buffer request as "still buffering" and would flip a finished client
/// back to buffering.
pub fn buffering_report(is_buffering: bool, has_metadata: bool, parked: bool) -> BufferingReport {
    if parked {
        return BufferingReport::None;
    }
    if is_buffering {
        return BufferingReport::Buffering;
    }
    if has_metadata {
        BufferingReport::Ready
    } else {
        BufferingReport::None
    }
}

/// Solo "force resume" shortcut: when other Blink/Vesper clients are online the
/// client must NOT resume on its own just because participants <= 1.
pub fn should_force_solo_resume(online_vesper_peers: usize, group_state_participants: usize) -> bool {
    online_vesper_peers == 0 && group_state_participants <= 1
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn at(secs: i64) -> DateTime<Utc> {
        Utc.timestamp_opt(1_800_000_000 + secs, 0).unwrap()
    }

    fn ticks(secs: f64) -> i64 {
        (secs * TICKS_PER_SECOND as f64) as i64
    }

    #[test]
    fn ping_ema_starts_from_first_sample() {
        let mut ping = PingTracker::new();
        assert_eq!(ping.value_ms(), 50.0);
        assert_eq!(ping.observe(120.0), 120.0);
        // 0.2*20 + 0.8*120 = 100
        assert_eq!(ping.observe(20.0), 100.0);
        assert_eq!(ping.samples(), 2);
    }

    #[test]
    fn unpause_extrapolates_after_when_and_never_rewinds() {
        let mut timeline = CommandTimeline::new();
        let cmd = SyncCommand {
            command: SendCommandType::Unpause,
            when: at(2),
            position_ticks: Some(ticks(10.0)),
            playlist_item_id: Some("p1".into()),
            group_id: Some("g".into()),
            emitted_at: Some(at(0)),
        };
        assert_eq!(timeline.accept(&cmd, at(0)), CommandTiming::At(at(2)));
        // Before `when` position stays at the anchor, not 8s.
        assert_eq!(timeline.position_at(at(0)), Some(ticks(10.0)));
        assert_eq!(timeline.position_at(at(2)), Some(ticks(10.0)));
        assert_eq!(timeline.position_at(at(5)), Some(ticks(13.0)));
    }

    #[test]
    fn pause_freezes_at_position_and_seek_freezes_at_target() {
        let mut timeline = CommandTimeline::new();
        let unpause = SyncCommand {
            command: SendCommandType::Unpause,
            when: at(0),
            position_ticks: Some(0),
            playlist_item_id: None,
            group_id: None,
            emitted_at: None,
        };
        timeline.accept(&unpause, at(0));
        assert_eq!(timeline.position_at(at(10)), Some(ticks(10.0)));

        let pause = SyncCommand {
            command: SendCommandType::Pause,
            when: at(11),
            position_ticks: Some(ticks(11.0)),
            playlist_item_id: None,
            group_id: None,
            emitted_at: None,
        };
        timeline.accept(&pause, at(11));
        assert!(timeline.is_frozen());
        assert_eq!(timeline.position_at(at(30)), Some(ticks(11.0)));

        let seek = SyncCommand {
            command: SendCommandType::Seek,
            when: at(12),
            position_ticks: Some(ticks(300.0)),
            playlist_item_id: None,
            group_id: None,
            emitted_at: None,
        };
        timeline.accept(&seek, at(12));
        // Server stays in Waiting after seek: timeline must not extrapolate.
        assert_eq!(timeline.position_at(at(20)), Some(ticks(300.0)));
    }

    #[test]
    fn duplicate_commands_are_ignored_and_old_commands_are_stale() {
        let cmd = SyncCommand {
            command: SendCommandType::Pause,
            when: at(5),
            position_ticks: Some(1),
            playlist_item_id: None,
            group_id: None,
            emitted_at: Some(at(1)),
        };
        let mut timeline = CommandTimeline::new();
        assert_eq!(timeline.accept(&cmd, at(4)), CommandTiming::At(at(5)));
        assert_eq!(timeline.accept(&cmd, at(4)), CommandTiming::Duplicate);
        assert!(cmd.is_stale(at(2)));
        assert!(!cmd.is_stale(at(0)));
    }

    #[test]
    fn drift_policy_matches_blink_thresholds() {
        let policy = DriftPolicy::default();
        assert_eq!(policy.evaluate(ticks(10.0), ticks(10.02)), DriftAction::InSync);
        // 100 ms behind -> speed up by 1%
        match policy.evaluate(ticks(10.0), ticks(10.1)) {
            DriftAction::SpeedToSync { speed } => assert!((speed - 1.01).abs() < 1e-9),
            other => panic!("unexpected {other:?}"),
        }
        // 300 ms ahead -> slow down, clamped to 3%
        match policy.evaluate(ticks(10.3), ticks(10.0)) {
            DriftAction::SpeedToSync { speed } => assert!(speed < 1.0 && speed >= 0.95),
            other => panic!("unexpected {other:?}"),
        }
        // 450 ms -> hard seek
        assert_eq!(
            policy.evaluate(ticks(10.0), ticks(10.45)),
            DriftAction::SkipToSync {
                target_ticks: ticks(10.45)
            }
        );
        // Boundary 400 ms is not a seek (only above).
        assert!(matches!(
            policy.evaluate(ticks(10.0), ticks(10.4)),
            DriftAction::SpeedToSync { .. }
        ));
    }

    #[test]
    fn readiness_accepts_metadata_only_and_buffer_end_reports_ready() {
        assert!(can_report_ready(true, false));
        assert!(!can_report_ready(false, false));
        assert!(!can_report_ready(true, true));
        assert_eq!(buffering_report(true, true, false), BufferingReport::Buffering);
        assert_eq!(buffering_report(false, true, false), BufferingReport::Ready);
        assert_eq!(buffering_report(false, false, false), BufferingReport::None);
        assert_eq!(buffering_report(false, true, true), BufferingReport::None);
    }

    #[test]
    fn report_gate_suppresses_while_parked_or_switching() {
        let mut gate = ReportGate::new();
        assert!(!gate.should_suppress_reports(at(0)));
        gate.set_parked(true);
        assert!(gate.should_suppress_reports(at(0)));
        gate.set_parked(false);
        assert!(!gate.should_suppress_reports(at(0)));
        gate.begin_media_switch(at(0), 1500);
        assert!(gate.should_suppress_reports(at(1)));
        assert!(!gate.should_suppress_reports(at(2)));
    }

    #[test]
    fn group_item_guard_and_solo_resume() {
        let cmd = SyncCommand {
            command: SendCommandType::Seek,
            when: at(0),
            position_ticks: Some(0),
            playlist_item_id: Some("item-a".into()),
            group_id: None,
            emitted_at: None,
        };
        assert!(command_matches_group_item(&cmd, Some("item-a")));
        assert!(!command_matches_group_item(&cmd, Some("item-b")));
        assert!(!command_matches_group_item(&cmd, None));
        assert!(!should_force_solo_resume(1, 1));
        assert!(should_force_solo_resume(0, 1));
        assert!(!should_force_solo_resume(0, 2));
    }
}
