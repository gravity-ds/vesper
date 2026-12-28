//! In-process mpv engine backed by libmpv's client API (no child process, no
//! JSON IPC). Video frames are rendered by the desktop layer through libmpv's
//! render API; this engine only drives playback state and emits the same
//! `PlayerEvent` stream as the process-based `MpvEngine`.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use vesper_core::{seconds_to_ticks, ticks_to_seconds, Result, VesperError};

use crate::audio_leveling::{self, NORMALIZE_DOWNMIX_PROPERTY};
use crate::engine::{AudioLevelingMode, LoadOptions, PlayerEngine, PlayerEvent, PlayerStatus};
use crate::libmpv::{MpvCore, MpvEvent, MpvFormat, MpvValue, END_FILE_EOF, END_FILE_ERROR};
use crate::mpv::{EventCallback, PROPERTY_NAMES};

/// Creates the mpv core. On desktop the app passes a factory that also creates
/// the libmpv render context bound to the native video surface.
pub type CoreFactory = Arc<dyn Fn() -> Result<Arc<MpvCore>> + Send + Sync>;

struct EngineState {
    core: Arc<MpvCore>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

/// Last load request, shared with the event loop's stall watchdog so it can
/// reload the stream at the right position if playback never starts.
#[derive(Clone, Default)]
struct PlaybackInfo {
    generation: u64,
    url: Option<String>,
    start_position_ticks: i64,
    audio_only: bool,
    audio_lang: Option<String>,
    subtitle_lang: Option<String>,
    audio_track: Option<i64>,
}

/// How close a reported `time-pos` must be to the seek target to consider the
/// seek landed.
const SEEK_LAND_TOLERANCE_TICKS: i64 = 15_000_000; // 1.5 s
/// After landing, playback must advance this far past the target (and, for
/// video, a fresh frame must be presented) before the seek is reported done.
const SEEK_ADVANCE_TICKS: i64 = 1_000_000; // 0.1 s

#[derive(Clone)]
struct SeekPending {
    target_ticks: i64,
    started: Instant,
    audio_only: bool,
    landed: bool,
    landed_at: Option<Instant>,
    landed_pos_ticks: i64,
    latest_ticks: i64,
    advanced: bool,
    restart_seen: bool,
    restart_at: Option<Instant>,
    frames_at_seek: u64,
}

/// mpv player embedded into the Vesper process via libmpv.
pub struct LibMpvEngine {
    core_factory: CoreFactory,
    state: Mutex<Option<EngineState>>,
    status: Arc<Mutex<PlayerStatus>>,
    callback: EventCallback,
    logs: Arc<Mutex<VecDeque<String>>>,
    playback: Arc<Mutex<PlaybackInfo>>,
    seek_pending: Arc<Mutex<Option<SeekPending>>>,
    /// Monotonic count of video frames actually presented by the renderer
    /// (0 on platforms where the app does not provide a counter).
    frame_counter: Arc<dyn Fn() -> u64 + Send + Sync>,
    /// Preferred `hwdec` value from the core options, restored on every
    /// user-initiated load after a watchdog software fallback.
    preferred_hwdec: Mutex<Option<String>>,
    /// Night-mode audio leveling, applied through mpv's `af` property.
    audio_leveling: Mutex<AudioLevelingMode>,
}

impl LibMpvEngine {
    pub fn new(callback: EventCallback, core_factory: CoreFactory) -> Self {
        Self {
            core_factory,
            state: Mutex::new(None),
            status: Arc::new(Mutex::new(PlayerStatus::default())),
            callback,
            logs: Arc::new(Mutex::new(VecDeque::new())),
            playback: Arc::new(Mutex::new(PlaybackInfo::default())),
            seek_pending: Arc::new(Mutex::new(None)),
            frame_counter: Arc::new(|| 0),
            preferred_hwdec: Mutex::new(None),
            audio_leveling: Mutex::new(AudioLevelingMode::Off),
        }
    }

    fn audio_leveling_mode(&self) -> AudioLevelingMode {
        *self
            .audio_leveling
            .lock()
            .unwrap_or_else(|p| p.into_inner())
    }

    /// Applies (or clears) the leveling filter chain on the running core.
    /// `audio_only` keeps music untouched.
    fn apply_audio_leveling(&self, audio_only: bool) -> Result<()> {
        let mode = self.audio_leveling_mode();
        let filter = audio_leveling::mpv_filter(mode, audio_only);
        let result = self.command(|core| {
            core.set_property_string("af", filter.unwrap_or(""))?;
            let _ = core.set_property_string(
                NORMALIZE_DOWNMIX_PROPERTY,
                if filter.is_some() { "yes" } else { "no" },
            );
            Ok(())
        });
        if let Err(e) = &result {
            tracing::warn!("audio leveling: mpv rejected audio filter (mode={mode:?}): {e}");
            // Never leave a broken filter chain that could fail the next load.
            let _ = self.command(|core| core.set_property_string("af", ""));
        }
        result
    }

    /// Supply a counter of frames presented by the video renderer so a seek
    /// is only reported finished after the new picture was actually drawn.
    pub fn with_frame_counter(
        mut self,
        counter: impl Fn() -> u64 + Send + Sync + 'static,
    ) -> Self {
        self.frame_counter = Arc::new(counter);
        self
    }

    fn snapshot(&self) -> PlayerStatus {
        self.status
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }

    fn emit_status(&self) {
        let status = self.snapshot();
        (self.callback)(PlayerEvent::Status(status));
    }

    fn update_status(&self, f: impl FnOnce(&mut PlayerStatus)) {
        let mut status = self.status.lock().unwrap_or_else(|p| p.into_inner());
        f(&mut status);
    }

    fn ensure_started(&self) -> Result<()> {
        let mut guard = self.state.lock().unwrap_or_else(|p| p.into_inner());
        if guard.is_some() {
            return Ok(());
        }
        let core = (self.core_factory)()?;
        if let Some(hwdec) = core.get_property_string("hwdec") {
            let normalized = match hwdec.as_str() {
                "no" => "no".to_string(),
                other => other.to_string(),
            };
            *self.preferred_hwdec.lock().unwrap_or_else(|p| p.into_inner()) =
                if normalized == "no" { None } else { Some(normalized) };
        }
        {
            let mut status = self.status.lock().unwrap_or_else(|p| p.into_inner());
            status.loaded = false;
            status.idle = true;
            status.ended = false;
            status.path = None;
            status.title = None;
            status.position_ticks = 0;
            status.duration_ticks = 0;
            status.buffering = false;
            status.seeking = false;
            status.stalled = false;
            status.audio_track = None;
            status.subtitle_track = None;
        }
        for (index, name) in PROPERTY_NAMES.iter().enumerate() {
            let id = index as u64 + 1;
            if let Err(e) = core.observe_property(id, name, property_format(name)) {
                // `fullscreen` is a window-manager option that may be unavailable
                // with vo=libmpv; the window fullscreen state is tracked by the app.
                if *name == "fullscreen" {
                    tracing::debug!("optional property observe failed: {e}");
                } else {
                    return Err(e);
                }
            }
        }
        let volume = self.snapshot().volume;
        let _ = core.set_property_string("volume", &format!("{volume}"));

        let stop = Arc::new(AtomicBool::new(false));
        let thread_core = Arc::clone(&core);
        let thread_stop = Arc::clone(&stop);
        let status = Arc::clone(&self.status);
        let callback = Arc::clone(&self.callback);
        let logs = Arc::clone(&self.logs);
        let playback = Arc::clone(&self.playback);
        let seek_pending = Arc::clone(&self.seek_pending);
        let frame_counter = Arc::clone(&self.frame_counter);
        let handle = thread::Builder::new()
            .name("vesper-libmpv-events".into())
            .spawn(move || {
                event_loop(
                    thread_core,
                    thread_stop,
                    status,
                    callback,
                    logs,
                    playback,
                    seek_pending,
                    frame_counter,
                )
            })
            .map_err(|e| VesperError::Player(format!("cannot spawn libmpv reader: {e}")))?;

        *guard = Some(EngineState {
            core,
            stop,
            thread: Some(handle),
        });
        Ok(())
    }

    fn with_core<R>(&self, f: impl FnOnce(&MpvCore) -> Result<R>) -> Result<R> {
        self.ensure_started()?;
        let guard = self.state.lock().unwrap_or_else(|p| p.into_inner());
        let state = guard
            .as_ref()
            .ok_or_else(|| VesperError::Player("libmpv не запущен".into()))?;
        f(&state.core)
    }

    fn command(&self, cmd: impl FnOnce(&MpvCore) -> Result<()>) -> Result<()> {
        self.with_core(cmd)
    }
}

fn property_format(name: &str) -> MpvFormat {
    match name {
        "pause" | "mute" | "fullscreen" | "idle-active" | "paused-for-cache" => MpvFormat::Flag,
        "time-pos" | "duration" | "volume" | "speed" => MpvFormat::Double,
        "aid" | "sid" => MpvFormat::Int64,
        "media-title" | "path" => MpvFormat::String,
        _ => MpvFormat::None,
    }
}

fn push_log_line(logs: &Mutex<VecDeque<String>>, line: String) {
    let mut guard = logs.lock().unwrap_or_else(|p| p.into_inner());
    guard.push_back(line);
    while guard.len() > 400 {
        guard.pop_front();
    }
}

fn event_loop(
    core: Arc<MpvCore>,
    stop: Arc<AtomicBool>,
    status: Arc<Mutex<PlayerStatus>>,
    callback: EventCallback,
    logs: Arc<Mutex<VecDeque<String>>>,
    playback: Arc<Mutex<PlaybackInfo>>,
    seek_pending: Arc<Mutex<Option<SeekPending>>>,
    frame_counter: Arc<dyn Fn() -> u64 + Send + Sync>,
) {
    let mut last_position_emit = Instant::now() - Duration::from_secs(5);
    // After a file loads, emit the very first observed movement right away
    // (instead of waiting for the 500 ms time-pos throttle). The player then
    // knows within milliseconds that real playback started: the loading
    // curtain drops on time and the hand-off progress report reaches Jellyfin
    // early enough for the sending client to confirm the transfer.
    let mut loaded_at: Option<Instant> = None;
    let mut loaded_pos_ticks: i64 = 0;
    let mut first_move_emitted = false;
    let mut seen_generation: u64 = 0;
    let mut last_progress_at = Instant::now();
    let mut last_pos_ticks: i64 = -1;
    let mut last_positive_ticks: i64 = 0;
    let mut stalled_announced = false;
    let mut stall_error_sent = false;
    let mut recovery_attempts: u32 = 0;
    let mut last_recovery_at: Option<Instant> = None;
    let reload_after_secs = std::env::var("VESPER_WATCHDOG_RELOAD_SECS")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(12);
    let reload_after = Duration::from_secs(reload_after_secs);
    let error_after = Duration::from_secs(reload_after_secs.max(24));
    while !stop.load(Ordering::Relaxed) {
        match core.next_event(0.1) {
            MpvEvent::None | MpvEvent::Other => {}
            MpvEvent::Shutdown => break,
            MpvEvent::LogMessage { prefix, level, text } => {
                let lvl = level.to_ascii_lowercase();
                let line = format!("[{level}] {prefix}{text}");
                push_log_line(&logs, line.clone());
                if lvl.contains("warn") || lvl.contains("error") || lvl.contains("fatal") {
                    core.push_log(line);
                    tracing::warn!("mpv: [{level}] {prefix}{text}");
                } else {
                    tracing::debug!("mpv: [{level}] {prefix}{text}");
                }
            }
            MpvEvent::PropertyChange { id, value } => {
                let Some(name) = (id as usize)
                    .checked_sub(1)
                    .and_then(|i| PROPERTY_NAMES.get(i))
                    .copied()
                else {
                    continue;
                };
                let mut accepted_time_pos = true;
                if name == "time-pos" {
                    if let MpvValue::Double(v) = value {
                        let ticks = seconds_to_ticks(v);
                        let mut pending = seek_pending.lock().unwrap_or_else(|p| p.into_inner());
                        if let Some(p) = pending.as_mut() {
                            if !p.landed {
                                // Ignore stale time-pos from before the seek; wait
                                // until mpv reports the target region, preferring
                                // the authoritative PlaybackRestart event.
                                let near =
                                    (ticks - p.target_ticks).abs() <= SEEK_LAND_TOLERANCE_TICKS;
                                let restart_ready = p.restart_seen
                                    || p.started.elapsed() >= Duration::from_millis(400);
                                if near && restart_ready {
                                    p.landed = true;
                                    p.landed_at = Some(Instant::now());
                                    p.landed_pos_ticks = ticks;
                                    p.latest_ticks = ticks;
                                }
                            } else {
                                p.latest_ticks = ticks;
                                if ticks >= p.target_ticks + SEEK_ADVANCE_TICKS {
                                    p.advanced = true;
                                }
                            }
                            // Keep the reported position pinned to the target
                            // until the seek is actually finished (see watchdog).
                            accepted_time_pos = false;
                        }
                        drop(pending);
                        if accepted_time_pos {
                            let mut s = status.lock().unwrap_or_else(|p| p.into_inner());
                            s.position_ticks = ticks;
                        }
                    }
                } else {
                    let mut s = status.lock().unwrap_or_else(|p| p.into_inner());
                    match (name, value) {
                        ("pause", MpvValue::Flag(v)) => s.paused = v,
                        ("duration", MpvValue::Double(v)) => s.duration_ticks = seconds_to_ticks(v),
                        ("volume", MpvValue::Double(v)) => s.volume = v,
                        ("mute", MpvValue::Flag(v)) => s.muted = v,
                        ("media-title", MpvValue::Str(v)) => s.title = Some(v),
                        ("media-title", MpvValue::None) => s.title = None,
                        ("fullscreen", MpvValue::Flag(v)) => s.fullscreen = v,
                        ("aid", MpvValue::Int(v)) => s.audio_track = if v > 0 { Some(v) } else { None },
                        ("aid", MpvValue::None) => s.audio_track = None,
                        ("sid", MpvValue::Int(v)) => s.subtitle_track = if v > 0 { Some(v) } else { None },
                        ("sid", MpvValue::None) => s.subtitle_track = None,
                        ("speed", MpvValue::Double(v)) => s.speed = v,
                        ("idle-active", MpvValue::Flag(idle)) => {
                            s.idle = idle;
                            if idle {
                                s.loaded = false;
                            }
                        }
                        ("paused-for-cache", MpvValue::Flag(v)) => s.buffering = v,
                        ("path", MpvValue::Str(v)) => s.path = Some(v),
                        ("path", MpvValue::None) => s.path = None,
                        _ => {}
                    }
                }
                if name == "time-pos" {
                    let initial_move = if accepted_time_pos
                        && !first_move_emitted
                        && loaded_at
                            .map(|t| t.elapsed() < Duration::from_secs(5))
                            .unwrap_or(false)
                    {
                        let s = status.lock().unwrap_or_else(|p| p.into_inner());
                        s.loaded
                            && !s.idle
                            && !s.paused
                            && s.position_ticks > loaded_pos_ticks + 50_000
                    } else {
                        false
                    };
                    if accepted_time_pos
                        && (initial_move || last_position_emit.elapsed() >= Duration::from_millis(500))
                    {
                        if initial_move {
                            first_move_emitted = true;
                        }
                        last_position_emit = Instant::now();
                        let snapshot = status.lock().unwrap_or_else(|p| p.into_inner()).clone();
                        callback(PlayerEvent::Status(snapshot));
                    }
                } else {
                    let snapshot = status.lock().unwrap_or_else(|p| p.into_inner()).clone();
                    callback(PlayerEvent::Status(snapshot));
                }
            }
            MpvEvent::PlaybackRestart => {
                let mut pending = seek_pending.lock().unwrap_or_else(|p| p.into_inner());
                if let Some(p) = pending.as_mut() {
                    p.restart_seen = true;
                    p.restart_at = Some(Instant::now());
                }
            }
            MpvEvent::FileLoaded => {
                {
                    let mut s = status.lock().unwrap_or_else(|p| p.into_inner());
                    s.loaded = true;
                    s.idle = false;
                    s.ended = false;
                    s.buffering = false;
                    loaded_pos_ticks = s.position_ticks;
                }
                loaded_at = Some(Instant::now());
                first_move_emitted = false;
                let snapshot = status.lock().unwrap_or_else(|p| p.into_inner()).clone();
                callback(PlayerEvent::Status(snapshot));
            }
            MpvEvent::EndFile { reason, error_text, .. } => {
                loaded_at = None;
                first_move_emitted = false;
                *seek_pending.lock().unwrap_or_else(|p| p.into_inner()) = None;
                {
                    let mut s = status.lock().unwrap_or_else(|p| p.into_inner());
                    s.loaded = false;
                    s.idle = true;
                    s.seeking = false;
                    s.ended = reason == END_FILE_EOF;
                }
                if reason == END_FILE_ERROR {
                    let mut detail = error_text.unwrap_or_default();
                    if detail.is_empty() {
                        let tail = core.log_tail();
                        if let Some(last) = tail.last() {
                            detail = last.clone();
                        }
                    }
                    let message = if detail.is_empty() {
                        "mpv не смог воспроизвести файл".to_string()
                    } else {
                        format!("mpv не смог воспроизвести файл: {detail}")
                    };
                    callback(PlayerEvent::Error(message));
                } else if reason == END_FILE_EOF {
                    callback(PlayerEvent::Ended);
                }
                let snapshot = status.lock().unwrap_or_else(|p| p.into_inner()).clone();
                callback(PlayerEvent::Status(snapshot));
            }
        }

        // ---- stall watchdog -------------------------------------------------
        let info = playback.lock().unwrap_or_else(|p| p.into_inner()).clone();
        if info.generation != seen_generation {
            seen_generation = info.generation;
            last_progress_at = Instant::now();
            last_pos_ticks = -1;
            last_positive_ticks = 0;
            stalled_announced = false;
            stall_error_sent = false;
            recovery_attempts = 0;
            last_recovery_at = None;
        }
        // Finish pending seeks only when the new picture is actually presented
        // and playback has resumed (or a fallback delay elapses). This keeps the
        // spinner visible while a fast seek is still decoding/drawing instead of
        // flashing for a split second.
        let mut seeking_active = false;
        let mut seek_finished: Option<i64> = None;
        {
            let paused_now = status.lock().unwrap_or_else(|p| p.into_inner()).paused;
            let mut pending = seek_pending.lock().unwrap_or_else(|p| p.into_inner());
            if let Some(p) = pending.as_mut() {
                let now = Instant::now();
                let restart_grace_over = p.restart_seen
                    && p.restart_at
                        .map(|t| now.duration_since(t) >= Duration::from_millis(400))
                        .unwrap_or(false);
                if !p.landed
                    && (restart_grace_over
                        || (paused_now && p.started.elapsed() >= Duration::from_millis(600)))
                {
                    // Paused seeks may not emit another time-pos; treat the
                    // restart (or a short grace) as landed.
                    p.landed = true;
                    p.landed_at = Some(now);
                    p.landed_pos_ticks = p.target_ticks;
                    p.latest_ticks = p.target_ticks;
                }
                let frames = (frame_counter)();
                let frames_available = p.frames_at_seek > 0 || frames > 0;
                let frame_ok = p.audio_only || !frames_available || frames > p.frames_at_seek;
                let landed_for = p
                    .landed_at
                    .map(|t| now.duration_since(t))
                    .unwrap_or_default();
                let complete = if !p.landed {
                    false
                } else if paused_now {
                    p.audio_only
                        || !frames_available
                        || frame_ok
                        || landed_for >= Duration::from_millis(1500)
                } else if p.audio_only || !frames_available {
                    p.advanced || landed_for >= Duration::from_millis(2500)
                } else {
                    (frame_ok && p.advanced)
                        || (frame_ok && landed_for >= Duration::from_millis(800))
                        || landed_for >= Duration::from_millis(2500)
                };
                let timed_out = p.started.elapsed() >= Duration::from_secs(10);
                if complete || timed_out {
                    let final_ticks = if !paused_now && p.latest_ticks > 0 {
                        p.latest_ticks
                    } else {
                        p.target_ticks
                    };
                    push_log_line(
                        &logs,
                        format!(
                            "[seek] landed at {:.2}s (target {:.2}s) in {:.0} ms (complete={})",
                            ticks_to_seconds(final_ticks),
                            ticks_to_seconds(p.target_ticks),
                            p.started.elapsed().as_secs_f32() * 1000.0,
                            complete
                        ),
                    );
                    seek_finished = Some(final_ticks);
                    *pending = None;
                } else {
                    seeking_active = true;
                }
            }
        }
        if let Some(final_ticks) = seek_finished {
            let snapshot = {
                let mut s = status.lock().unwrap_or_else(|p| p.into_inner());
                s.position_ticks = final_ticks;
                s.seeking = false;
                s.stalled = false;
                s.clone()
            };
            callback(PlayerEvent::Status(snapshot));
        }
        let snapshot = status.lock().unwrap_or_else(|p| p.into_inner()).clone();
        if snapshot.position_ticks > 0 {
            last_positive_ticks = snapshot.position_ticks;
        }
        let playing = snapshot.loaded
            && !snapshot.paused
            && !snapshot.idle
            && !snapshot.ended
            && !seeking_active;
        if !playing {
            // Keep recovery_attempts/stall_error_sent across the brief idle gap
            // caused by our own reload, so the watchdog cannot loop forever.
            last_progress_at = Instant::now();
            last_pos_ticks = snapshot.position_ticks;
            stalled_announced = false;
            if snapshot.stalled {
                status.lock().unwrap_or_else(|p| p.into_inner()).stalled = false;
                let s = status.lock().unwrap_or_else(|p| p.into_inner()).clone();
                callback(PlayerEvent::Status(s));
            }
        } else if snapshot.position_ticks != last_pos_ticks {
            last_pos_ticks = snapshot.position_ticks;
            last_progress_at = Instant::now();
            stalled_announced = false;
            stall_error_sent = false;
            recovery_attempts = 0;
            last_recovery_at = None;
            if snapshot.stalled {
                status.lock().unwrap_or_else(|p| p.into_inner()).stalled = false;
                let s = status.lock().unwrap_or_else(|p| p.into_inner()).clone();
                callback(PlayerEvent::Status(s));
            }
        } else {
            let stalled_for = last_progress_at.elapsed();
            if stalled_for >= Duration::from_secs(6) && !stalled_announced {
                stalled_announced = true;
                push_log_line(
                    &logs,
                    format!(
                        "[watchdog] playback is not advancing for {:.1}s at pos={:.2}s",
                        stalled_for.as_secs_f32(),
                        ticks_to_seconds(snapshot.position_ticks)
                    ),
                );
                tracing::warn!("libmpv watchdog: playback stalled at {:.2}s", ticks_to_seconds(snapshot.position_ticks));
                status.lock().unwrap_or_else(|p| p.into_inner()).stalled = true;
                let s = status.lock().unwrap_or_else(|p| p.into_inner()).clone();
                callback(PlayerEvent::Status(s));
            }
            // Do not reload while mpv itself reports buffering: a fresh
            // connection would throw away the cache it is filling. Reload only
            // a "silent" stall (playing state without progress).
            let can_recover = stalled_for >= reload_after
                && !snapshot.buffering
                && recovery_attempts < 2
                && last_recovery_at
                    .map(|t| t.elapsed() >= reload_after)
                    .unwrap_or(true);
            if can_recover {
                if let Some(url) = info.url.clone() {
                    recovery_attempts += 1;
                    last_recovery_at = Some(Instant::now());
                    let start_ticks = if snapshot.position_ticks > 0 {
                        snapshot.position_ticks
                    } else if last_positive_ticks > 0 {
                        last_positive_ticks
                    } else {
                        info.start_position_ticks
                    };
                    push_log_line(
                        &logs,
                        format!(
                            "[watchdog] reloading stream at {:.2}s (attempt {})",
                            ticks_to_seconds(start_ticks),
                            recovery_attempts
                        ),
                    );
                    tracing::warn!(
                        "libmpv watchdog: reloading stalled stream at {:.2}s (attempt {})",
                        ticks_to_seconds(start_ticks),
                        recovery_attempts
                    );
                    let core_reload = Arc::clone(&core);
                    let logs_reload = Arc::clone(&logs);
                    let reload_info = info.clone();
                    let attempt = recovery_attempts;
                    let _ = thread::Builder::new()
                        .name("vesper-libmpv-recover".into())
                        .spawn(move || {
                            if attempt >= 2 {
                                // Second silent stall: bypass hardware decoding
                                // entirely in case the hwdec interop wedged.
                                push_log_line(
                                    &logs_reload,
                                    "[watchdog] falling back to software decoding (hwdec=no)".into(),
                                );
                                let _ = core_reload.set_property_string("hwdec", "no");
                            }
                            let mut opts: Vec<String> = Vec::new();
                            if start_ticks > 0 {
                                opts.push(format!("start={:.3}", ticks_to_seconds(start_ticks)));
                            }
                            if reload_info.audio_only {
                                opts.push("vid=no".into());
                            }
                            if let Some(lang) = &reload_info.audio_lang {
                                opts.push(format!("alang={lang}"));
                            }
                            if let Some(lang) = &reload_info.subtitle_lang {
                                opts.push(format!("slang={lang}"));
                            }
                            match reload_info.audio_track {
                                Some(aid) => opts.push(format!("aid={aid}")),
                                None => opts.push("aid=auto".into()),
                            }
                            let mut args: Vec<String> = vec!["loadfile".into(), url, "replace".into()];
                            if !opts.is_empty() {
                                args.push("-1".into());
                                args.push(opts.join(","));
                            }
                            match core_reload.command(&args) {
                                Ok(()) => push_log_line(&logs_reload, "[watchdog] reload command sent".into()),
                                Err(e) => push_log_line(&logs_reload, format!("[watchdog] reload failed: {e}")),
                            }
                        });
                }
            }
            if stalled_for >= error_after && !stall_error_sent {
                stall_error_sent = true;
                callback(PlayerEvent::Error(
                    "Воспроизведение зависло: поток не загружается. Нажмите «Смотреть» ещё раз или проверьте соединение с сервером.".into(),
                ));
            }
        }
    }
}

impl PlayerEngine for LibMpvEngine {
    fn load(&self, url: &str, options: LoadOptions) -> Result<()> {
        self.ensure_started()?;
        {
            let mut info = self.playback.lock().unwrap_or_else(|p| p.into_inner());
            info.generation = info.generation.wrapping_add(1);
            info.url = Some(url.to_string());
            info.start_position_ticks = options.start_position_ticks;
            info.audio_only = options.audio_only;
            info.audio_lang = options.audio_lang.clone();
            info.subtitle_lang = options.subtitle_lang.clone();
            info.audio_track = options.audio_track;
        }
        *self.seek_pending.lock().unwrap_or_else(|p| p.into_inner()) = None;
        {
            let mut status = self.status.lock().unwrap_or_else(|p| p.into_inner());
            status.loaded = false;
            status.ended = false;
            status.position_ticks = options.start_position_ticks;
            status.duration_ticks = 0;
            status.title = None;
            status.paused = options.paused;
            status.path = None;
            status.seeking = false;
            status.stalled = false;
        }
        // Restore the preferred hardware decoding mode after a watchdog
        // software fallback (runtime property, applies to the next load).
        let preferred = self
            .preferred_hwdec
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone();
        if let Some(hwdec) = preferred {
            let _ = self.command(|core| core.set_property_string("hwdec", &hwdec));
        }
        // `pause` is a runtime property that persists across `loadfile`; a new
        // item would silently inherit it (loaded and decoded, but frozen).
        // Always set it explicitly before loading.
        self.command(|core| {
            core.set_property_string("pause", if options.paused { "yes" } else { "no" })
        })?;
        // Leveling is applied before loadfile so the filter chain is ready for
        // the very first audio frame (and toggles during playback update `af`).
        let _ = self.apply_audio_leveling(options.audio_only);
        let mut opts: Vec<String> = Vec::new();
        if options.start_position_ticks > 0 {
            opts.push(format!(
                "start={:.3}",
                ticks_to_seconds(options.start_position_ticks)
            ));
        }
        if options.audio_only {
            opts.push("vid=no".into());
        }
        if let Some(lang) = &options.audio_lang {
            opts.push(format!("alang={lang}"));
        }
        if let Some(lang) = &options.subtitle_lang {
            opts.push(format!("slang={lang}"));
        }
        match options.audio_track {
            Some(aid) => opts.push(format!("aid={aid}")),
            None => opts.push("aid=auto".into()),
        }
        let mut args: Vec<String> = vec!["loadfile".into(), url.into(), "replace".into()];
        if !opts.is_empty() {
            args.push("-1".into());
            args.push(opts.join(","));
        }
        self.command(|core| core.command(&args))?;
        self.emit_status();
        Ok(())
    }

    fn play(&self) -> Result<()> {
        self.command(|core| core.set_property_string("pause", "no"))?;
        self.update_status(|s| s.paused = false);
        self.emit_status();
        Ok(())
    }

    fn pause(&self) -> Result<()> {
        self.command(|core| core.set_property_string("pause", "yes"))?;
        self.update_status(|s| s.paused = true);
        self.emit_status();
        Ok(())
    }

    fn toggle_pause(&self) -> Result<()> {
        if self.snapshot().paused {
            self.play()
        } else {
            self.pause()
        }
    }

    fn seek(&self, position_ticks: i64) -> Result<()> {
        self.ensure_started()?;
        let target = position_ticks.max(0);
        let seconds = ticks_to_seconds(target);
        let audio_only = self
            .playback
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .audio_only;
        let frames_at_seek = (self.frame_counter)();
        *self.seek_pending.lock().unwrap_or_else(|p| p.into_inner()) = Some(SeekPending {
            target_ticks: target,
            started: Instant::now(),
            audio_only,
            landed: false,
            landed_at: None,
            landed_pos_ticks: target,
            latest_ticks: target,
            advanced: false,
            restart_seen: false,
            restart_at: None,
            frames_at_seek,
        });
        let args = vec!["seek".to_string(), format!("{seconds:.3}"), "absolute".to_string()];
        if let Err(e) = self.command(|core| core.command(&args)) {
            *self.seek_pending.lock().unwrap_or_else(|p| p.into_inner()) = None;
            return Err(e);
        }
        self.update_status(|s| {
            s.position_ticks = target;
            s.seeking = true;
            s.stalled = false;
        });
        self.emit_status();
        Ok(())
    }

    fn stop(&self) -> Result<()> {
        let result = self.command(|core| core.command(&["stop".to_string()]));
        *self.seek_pending.lock().unwrap_or_else(|p| p.into_inner()) = None;
        self.update_status(|s| {
            s.seeking = false;
            s.stalled = false;
        });
        result
    }

    fn set_volume(&self, volume: f64) -> Result<()> {
        let volume = volume.clamp(0.0, 130.0);
        let value = format!("{volume}");
        self.command(|core| core.set_property_string("volume", &value))?;
        self.update_status(|s| s.volume = volume);
        self.emit_status();
        Ok(())
    }

    fn set_muted(&self, muted: bool) -> Result<()> {
        let value = if muted { "yes" } else { "no" };
        self.command(|core| core.set_property_string("mute", value))?;
        self.update_status(|s| s.muted = muted);
        self.emit_status();
        Ok(())
    }

    fn set_audio_track(&self, index: Option<i64>) -> Result<()> {
        let value = match index {
            Some(i) => i.to_string(),
            None => "no".to_string(),
        };
        self.command(|core| core.set_property_string("aid", &value))?;
        self.update_status(|s| s.audio_track = index);
        self.emit_status();
        Ok(())
    }

    fn set_subtitle_track(&self, index: Option<i64>) -> Result<()> {
        let value = match index {
            Some(i) => i.to_string(),
            None => "no".to_string(),
        };
        self.command(|core| core.set_property_string("sid", &value))?;
        self.update_status(|s| s.subtitle_track = index);
        self.emit_status();
        Ok(())
    }

    fn set_fullscreen(&self, fullscreen: bool) -> Result<()> {
        let value = if fullscreen { "yes" } else { "no" };
        // Without a video window mpv may not implement the property; the window
        // fullscreen toggle itself is handled by PlayerService.
        let _ = self.command(|core| core.set_property_string("fullscreen", value));
        self.update_status(|s| s.fullscreen = fullscreen);
        self.emit_status();
        Ok(())
    }

    fn set_speed(&self, speed: f64) -> Result<()> {
        let speed = speed.clamp(0.25, 4.0);
        let value = format!("{speed}");
        self.command(|core| core.set_property_string("speed", &value))?;
        self.update_status(|s| s.speed = speed);
        self.emit_status();
        Ok(())
    }

    fn set_video_fill(&self, fill: bool) -> Result<()> {
        let value = if fill { "1.0" } else { "0.0" };
        self.command(|core| core.set_property_string("panscan", value))?;
        Ok(())
    }

    fn set_audio_leveling(&self, mode: AudioLevelingMode) -> Result<()> {
        *self
            .audio_leveling
            .lock()
            .unwrap_or_else(|p| p.into_inner()) = mode;
        // If playback is already running, apply immediately. Before the core
        // exists, load() will pick up the stored mode.
        if self
            .state
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .is_some()
        {
            let audio_only = self
                .playback
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .audio_only;
            self.apply_audio_leveling(audio_only)?;
        }
        Ok(())
    }

    fn status(&self) -> PlayerStatus {
        self.snapshot()
    }

    fn is_available(&self) -> bool {
        crate::libmpv::find_libmpv().is_some()
    }

    fn diagnostics(&self) -> Option<String> {
        let status = self.snapshot();
        let version = self
            .state
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .as_ref()
            .and_then(|state| {
                let mpv_version = state.core.get_property_string("mpv-version");
                let ffmpeg = state.core.get_property_string("ffmpeg-version");
                Some(format!("mpv={mpv_version:?} ffmpeg={ffmpeg:?}"))
            });
        let logs = self
            .logs
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .iter()
            .cloned()
            .collect::<Vec<_>>()
            .join("\n");
        Some(format!(
            "status={} loaded={} paused={} idle={} pos={:.2} dur={:.0} buffering={} aid={:?} sid={:?}\nversion={:?}\nlogs:\n{}",
            if status.loaded { "loaded" } else { "not-loaded" },
            status.loaded,
            status.paused,
            status.idle,
            ticks_to_seconds(status.position_ticks),
            ticks_to_seconds(status.duration_ticks),
            status.buffering,
            status.audio_track,
            status.subtitle_track,
            version,
            logs
        ))
    }
}

impl Drop for LibMpvEngine {
    fn drop(&mut self) {
        let state = self.state.lock().unwrap_or_else(|p| p.into_inner()).take();
        if let Some(mut state) = state {
            state.stop.store(true, Ordering::SeqCst);
            if let Some(thread) = state.thread.take() {
                let _ = thread.join();
            }
            drop(state.core);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_match_observed_properties() {
        for name in PROPERTY_NAMES {
            assert_ne!(property_format(name), MpvFormat::None, "no format for {name}");
        }
    }
}
