use std::sync::{Arc, Mutex, MutexGuard, RwLock};
use std::time::{Duration, Instant};

use chrono::{DateTime, SecondsFormat, Utc};
use serde::Serialize;
use tauri::{AppHandle, Emitter};
use vesper_core::TICKS_PER_SECOND;
use vesper_jellyfin::{
    GroupInfoDto, GroupStateType, PlayQueueUpdate, SendCommand, SendCommandType, SocketMessage,
};
use vesper_syncplay::{CommandTimeline, CommandTiming, DriftAction, DriftPolicy, PingTracker, SyncCommand};

use crate::player::PlayerService;
use crate::settings::ActiveSession;

/// How long a freshly loaded SyncPlay queue must stay stable before we report Ready.
const READY_SETTLE_MS: u64 = 90;
/// Minimum drift before a paused Unpause is pre-aligned with a seek.
const UNPAUSE_ALIGN_THRESHOLD: i64 = TICKS_PER_SECOND / 12; // ~83 ms
/// Minimum drift before a paused Pause command is corrected to the exact group position.
const PAUSE_ALIGN_THRESHOLD: i64 = TICKS_PER_SECOND / 25; // 40 ms

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct SyncGroupView {
    pub group_id: String,
    pub group_name: String,
    pub state: Option<String>,
    pub participants: Vec<String>,
}

impl From<&GroupInfoDto> for SyncGroupView {
    fn from(group: &GroupInfoDto) -> Self {
        let state = group
            .state
            .as_ref()
            .map(|s| serde_json::to_value(s).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default());
        Self {
            group_id: group.group_id.clone().unwrap_or_default(),
            group_name: group.group_name.clone().unwrap_or_default(),
            state,
            participants: group.participants.clone(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct SyncPlaySnapshot {
    pub group: Option<SyncGroupView>,
    pub groups: Vec<SyncGroupView>,
    pub ping_ms: f64,
    pub error: Option<String>,
    pub last_command: Option<String>,
}

struct SyncInner {
    group: Option<GroupInfoDto>,
    groups: Vec<GroupInfoDto>,
    ping: PingTracker,
    timeline: CommandTimeline,
    enabled_at: DateTime<Utc>,
    enabled: bool,
    error: Option<String>,
    /// Playlist item id (`PlaylistItemId`) of the item the group is currently playing.
    active_playlist_item_id: Option<String>,
    /// Media item id of the current group item (for logs/diagnostics).
    active_item_id: Option<String>,
    /// Bumped whenever a new PlayQueue arrives or the group is left; stale load tasks stop.
    queue_serial: u64,
    /// When the last transport command was applied locally (or a drift seek
    /// was issued). Drift correction stays quiet for a short grace period so
    /// mpv can finish starting/seeking before we judge its position.
    last_transport_at: Option<Instant>,
}

impl SyncInner {
    fn reset_queue(&mut self) {
        self.timeline = CommandTimeline::new();
        self.active_playlist_item_id = None;
        self.active_item_id = None;
        let next = self.queue_serial.wrapping_add(1);
        self.queue_serial = next;
    }
}

pub struct SyncPlayService {
    inner: Arc<Mutex<SyncInner>>,
    app: AppHandle,
    active: Arc<RwLock<Option<ActiveSession>>>,
    player: Arc<PlayerService>,
}

/// Short muted preview that heats mpv's output pipeline and returns to the
/// exact paused anchor, so a later Unpause starts quickly on every client.
async fn warm_sync_pipeline(player: &Arc<PlayerService>, anchor: i64) {
    let _ = player.set_muted(true);
    if player.play().is_ok() {
        let target = anchor + 260 * TICKS_PER_SECOND / 1000;
        let deadline = Instant::now() + Duration::from_millis(4000);
        while Instant::now() < deadline {
            if player.live_position_ticks() >= target {
                break;
            }
            tokio::time::sleep(Duration::from_millis(6)).await;
        }
        let _ = player.pause();
        let _ = player.seek(anchor);
        let settle = Instant::now() + Duration::from_millis(1200);
        while Instant::now() < settle {
            let st = player.current_status();
            let pos = player.live_position_ticks().max(0);
            if st.loaded && st.paused && !st.seeking && (pos - anchor).abs() <= 25 * TICKS_PER_SECOND / 1000 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(6)).await;
        }
    }
    let _ = player.set_muted(false);
}

impl SyncPlayService {
    pub fn new(
        app: AppHandle,
        active: Arc<RwLock<Option<ActiveSession>>>,
        player: Arc<PlayerService>,
    ) -> Arc<Self> {
        Arc::new(Self {
            inner: Arc::new(Mutex::new(SyncInner {
                group: None,
                groups: Vec::new(),
                ping: PingTracker::new(),
                timeline: CommandTimeline::new(),
                enabled_at: Utc::now(),
                enabled: false,
                error: None,
                active_playlist_item_id: None,
                active_item_id: None,
                queue_serial: 0,
                last_transport_at: None,
            })),
            app,
            active,
            player,
        })
    }

    fn lock(&self) -> MutexGuard<'_, SyncInner> {
        self.inner.lock().unwrap_or_else(|p| p.into_inner())
    }

    fn session(&self) -> Result<ActiveSession, String> {
        self.active
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
            .ok_or_else(|| "Нет активного подключения к Jellyfin".to_string())
    }

    pub fn snapshot(&self) -> SyncPlaySnapshot {
        let inner = self.lock();
        SyncPlaySnapshot {
            group: inner.group.as_ref().map(SyncGroupView::from),
            groups: inner.groups.iter().map(SyncGroupView::from).collect(),
            ping_ms: inner.ping.value_ms(),
            error: inner.error.clone(),
            last_command: inner
                .timeline
                .last_command()
                .map(|c| format!("{c:?}")),
        }
    }

    fn emit(&self) {
        let _ = self.app.emit("syncplay://status", self.snapshot());
    }

    fn set_error(&self, message: String) {
        self.lock().error = Some(message);
        self.emit();
    }

    pub async fn create_group(&self, name: String) -> Result<SyncPlaySnapshot, String> {
        let session = self.session()?;
        let name = name.trim();
        if name.is_empty() {
            return Err("Введите название группы".into());
        }
        let group = session
            .client
            .syncplay_create_group(name)
            .await
            .map_err(|e| e.to_string())?;
        {
            let mut inner = self.lock();
            inner.enabled_at = Utc::now();
            inner.enabled = true;
            inner.reset_queue();
            inner.error = None;
            inner.group = Some(group);
        }
        self.emit();
        Ok(self.snapshot())
    }

    pub async fn join_group(&self, group_id: String) -> Result<SyncPlaySnapshot, String> {
        let session = self.session()?;
        session
            .client
            .syncplay_join_group(&group_id)
            .await
            .map_err(|e| e.to_string())?;
        let group = session
            .client
            .syncplay_get_group(&group_id)
            .await
            .ok();
        {
            let mut inner = self.lock();
            inner.enabled_at = Utc::now();
            inner.enabled = true;
            inner.reset_queue();
            inner.error = None;
            if let Some(group) = group {
                inner.group = Some(group);
            }
        }
        self.emit();
        Ok(self.snapshot())
    }

    pub async fn leave_group(&self) -> Result<SyncPlaySnapshot, String> {
        let session = self.session()?;
        let _ = session.client.syncplay_leave_group().await;
        {
            let mut inner = self.lock();
            inner.enabled = false;
            inner.group = None;
            inner.reset_queue();
            inner.error = None;
        }
        self.emit();
        Ok(self.snapshot())
    }

    pub async fn refresh_groups(&self) -> Result<SyncPlaySnapshot, String> {
        let session = self.session()?;
        let groups = session
            .client
            .syncplay_list_groups()
            .await
            .map_err(|e| e.to_string())?;
        self.lock().groups = groups;
        self.emit();
        Ok(self.snapshot())
    }

    pub async fn pause(&self) -> Result<(), String> {
        self.session()?
            .client
            .syncplay_pause()
            .await
            .map_err(|e| e.to_string())
    }

    pub async fn unpause(&self) -> Result<(), String> {
        self.session()?
            .client
            .syncplay_unpause()
            .await
            .map_err(|e| e.to_string())
    }

    pub async fn stop(&self) -> Result<(), String> {
        self.session()?
            .client
            .syncplay_stop()
            .await
            .map_err(|e| e.to_string())
    }

    pub async fn seek(&self, position_ticks: i64) -> Result<(), String> {
        self.session()?
            .client
            .syncplay_seek(position_ticks.max(0))
            .await
            .map_err(|e| e.to_string())
    }

    pub async fn set_playlist_item(&self, playlist_item_id: String) -> Result<(), String> {
        self.session()?
            .client
            .syncplay_set_playlist_item(&playlist_item_id)
            .await
            .map_err(|e| e.to_string())
    }

    pub async fn set_new_queue(
        &self,
        item_ids: Vec<String>,
        playing_item_position: i32,
        start_position_ticks: i64,
    ) -> Result<(), String> {
        if item_ids.is_empty() {
            return Err("Очередь пуста".into());
        }
        self.session()?
            .client
            .syncplay_set_new_queue(&item_ids, playing_item_position, start_position_ticks)
            .await
            .map_err(|e| e.to_string())
    }

    /// Feed a Jellyfin WebSocket message into SyncPlay handling.
    pub fn handle_socket_message(self: &Arc<Self>, message: &SocketMessage) {
        match message.message_type.as_str() {
            "SyncPlayCommand" => {
                let Ok(raw) = serde_json::from_value::<SendCommand>(message.data.clone()) else {
                    tracing::warn!("syncplay: unparsable SyncPlayCommand: {}", message.data);
                    return;
                };
                let Some(command) = SyncCommand::from_send_command(&raw) else {
                    tracing::warn!("syncplay: unsupported SyncPlayCommand: {:?}", raw.command);
                    return;
                };
                tracing::info!(
                    "syncplay: ws command {:?} when={} pos={:?} item={:?} active={:?}",
                    command.command,
                    command.when.to_rfc3339(),
                    command.position_ticks,
                    command.playlist_item_id,
                    self.lock().active_playlist_item_id
                );
                self.handle_command(command);
            }
            "SyncPlayGroupUpdate" => {
                let value = &message.data;
                let update_type = value
                    .get("Type")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let data = value.get("Data").cloned().unwrap_or(serde_json::Value::Null);
                let _ = self.app.emit("syncplay://event", message);
                match update_type.as_str() {
                    "GroupJoined" | "GroupUpdated" | "GroupUpdate" => {
                        if let Ok(group) = serde_json::from_value::<GroupInfoDto>(data.clone()) {
                            if group.group_id.is_some() {
                                let joined = update_type == "GroupJoined";
                                let mut inner = self.lock();
                                if joined {
                                    inner.enabled_at = Utc::now();
                                    inner.enabled = true;
                                    inner.reset_queue();
                                }
                                inner.group = Some(group);
                                inner.error = None;
                                drop(inner);
                                tracing::info!("syncplay: group update {} {:?}", update_type, self.snapshot().group);
                                self.emit();
                            }
                        }
                    }
                    "PlayQueue" => {
                        self.handle_play_queue(&data);
                    }
                    "StateUpdate" => {
                        if let Some(state) = data.get("State").and_then(|v| v.as_str()) {
                            if let Ok(parsed) = serde_json::from_value::<GroupStateType>(
                                serde_json::Value::String(state.to_string()),
                            ) {
                                let reason = data
                                    .get("Reason")
                                    .and_then(|v| v.as_str())
                                    .unwrap_or("")
                                    .to_string();
                                {
                                    let mut inner = self.lock();
                                    if let Some(group) = inner.group.as_mut() {
                                        group.state = Some(parsed);
                                    }
                                }
                                tracing::info!("syncplay: state update state={} reason={}", state, reason);
                                self.emit();
                            }
                        }
                    }
                    "GroupLeft" | "NotInGroup" | "GroupDoesNotExist" => {
                        {
                            let mut inner = self.lock();
                            inner.group = None;
                            inner.enabled = false;
                            inner.reset_queue();
                        }
                        if update_type != "GroupLeft" {
                            self.lock().error = Some(format!("SyncPlay: {update_type}"));
                        }
                        self.emit();
                    }
                    "CreateGroupDenied" | "JoinGroupDenied" | "SyncPlayIsDisabled" | "LibraryAccessDenied" => {
                        self.lock().error = Some(format!("SyncPlay: {update_type}"));
                        self.emit();
                    }
                    other => {
                        tracing::debug!("syncplay: group update {other}");
                    }
                }
            }
            _ => {}
        }
    }

    fn handle_play_queue(self: &Arc<Self>, data: &serde_json::Value) {
        let Ok(update) = serde_json::from_value::<PlayQueueUpdate>(data.clone()) else {
            tracing::warn!("syncplay: invalid PlayQueue update: {}", data);
            return;
        };
        let index = update.playing_item_index.unwrap_or(0);
        let Some(current) = update.playlist.get(index) else {
            tracing::warn!(
                "syncplay: PlayQueue index {} out of range (len {})",
                index,
                update.playlist.len()
            );
            return;
        };
        let Some(active_item) = current.item_id.clone().filter(|s| !s.trim().is_empty()) else {
            return;
        };
        let playlist_item_id = current.playlist_item_id.clone().unwrap_or_default();
        let item_ids: Vec<String> = update.playlist.iter().filter_map(|q| q.item_id.clone()).collect();
        if item_ids.is_empty() {
            return;
        }
        let start_ticks = update.start_position_ticks.unwrap_or(0).max(0);
        let serial = {
            let mut inner = self.lock();
            inner.enabled = true;
            inner.error = None;
            inner.timeline = CommandTimeline::new();
            inner.active_playlist_item_id = Some(playlist_item_id.clone());
            inner.active_item_id = Some(active_item.clone());
            inner.queue_serial = inner.queue_serial.wrapping_add(1);
            inner.queue_serial
        };
        self.emit();
        tracing::info!(
            "syncplay: play queue reason={:?} items={} index={} start={:.3}s playlist_item={} is_playing={:?}",
            update.reason,
            item_ids.len(),
            index,
            start_ticks as f64 / TICKS_PER_SECOND as f64,
            playlist_item_id,
            update.is_playing
        );
        let service = Arc::clone(self);
        tauri::async_runtime::spawn(async move {
            service
                .load_queue_and_report_ready(serial, item_ids, index, start_ticks, playlist_item_id)
                .await;
        });
    }

    async fn load_queue_and_report_ready(
        self: &Arc<Self>,
        serial: u64,
        item_ids: Vec<String>,
        index: usize,
        start_ticks: i64,
        playlist_item_id: String,
    ) {
        let t0 = Instant::now();
        let snapshot = match self.player.prepare_paused(item_ids, index, start_ticks).await {
            Ok(snapshot) => snapshot,
            Err(e) => {
                if self.lock().queue_serial == serial {
                    self.set_error(format!("SyncPlay: не удалось загрузить элемент: {e}"));
                }
                return;
            }
        };
        if self.lock().queue_serial != serial {
            return;
        }
        self.player.announce_remote_play(&snapshot);
        let deadline = Instant::now() + Duration::from_secs(20);
        let mut stable_since: Option<Instant> = None;
        loop {
            if self.lock().queue_serial != serial {
                return;
            }
            if let Some(err) = self.player.last_error() {
                if self.lock().queue_serial == serial {
                    self.set_error(format!("SyncPlay: ошибка загрузки: {err}"));
                }
                return;
            }
            let st = self.player.current_status();
            if st.loaded && !st.idle && st.paused && !st.seeking && !st.stalled && !st.buffering {
                let since = *stable_since.get_or_insert_with(Instant::now);
                if since.elapsed() >= Duration::from_millis(READY_SETTLE_MS) {
                    if self.lock().queue_serial != serial {
                        return;
                    }
                    let anchor = self.player.live_position_ticks().max(0);
                    // Heat up mpv's audio/video pipeline with a short muted preview
                    // so the group's Unpause command resumes quickly and evenly on
                    // every client (a cold pause can add ~1 s of wake-up lag).
                    warm_sync_pipeline(&self.player, anchor).await;
                    if self.lock().queue_serial != serial {
                        return;
                    }
                    if let Some(err) = self.player.last_error() {
                        self.set_error(format!("SyncPlay: ошибка загрузки: {err}"));
                        return;
                    }
                    let pos = self.player.live_position_ticks().max(0);
                    tracing::info!(
                        "syncplay: queue loaded playlist_item={} pos={:.3}s in {}ms",
                        playlist_item_id,
                        pos as f64 / TICKS_PER_SECOND as f64,
                        t0.elapsed().as_millis()
                    );
                    self.report_ready(&playlist_item_id, pos, false).await;
                    return;
                }
            } else {
                stable_since = None;
            }
            if Instant::now() >= deadline {
                if self.lock().queue_serial == serial {
                    self.set_error("SyncPlay: превышено время загрузки элемента".into());
                }
                return;
            }
            tokio::time::sleep(Duration::from_millis(15)).await;
        }
    }

    async fn report_ready(
        self: &Arc<Self>,
        playlist_item_id: &str,
        position_ticks: i64,
        is_playing: bool,
    ) {
        let pid = if playlist_item_id.trim().is_empty() {
            self.lock().active_playlist_item_id.clone().unwrap_or_default()
        } else {
            playlist_item_id.to_string()
        };
        if pid.is_empty() {
            return;
        }
        let Ok(session) = self.session() else {
            return;
        };
        let when = Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true);
        match session
            .client
            .syncplay_ready(&pid, Some(position_ticks.max(0)), Some(&when), is_playing)
            .await
        {
            Ok(()) => tracing::info!(
                "syncplay: reported ready item={} pos={:.3}s playing={}",
                pid,
                position_ticks as f64 / TICKS_PER_SECOND as f64,
                is_playing
            ),
            Err(e) => tracing::warn!("syncplay: ready report failed: {e}"),
        }
    }

    pub fn handle_command(self: &Arc<Self>, command: SyncCommand) {
        let now = Utc::now();
        let (timing, target_position, target_time, playlist_item_id) = {
            let mut inner = self.lock();
            if !inner.enabled {
                return;
            }
            if command.is_stale(inner.enabled_at) {
                tracing::debug!("syncplay: ignoring stale command {:?}", command.command);
                return;
            }
            if let (Some(cmd_item), Some(active_item)) = (
                command.playlist_item_id.as_deref().filter(|s| !s.is_empty()),
                inner.active_playlist_item_id.as_deref().filter(|s| !s.is_empty()),
            ) {
                if cmd_item != active_item {
                    tracing::info!(
                        "syncplay: ignoring {:?} for item {} (active {})",
                        command.command,
                        cmd_item,
                        active_item
                    );
                    return;
                }
            }
            let timing = inner.timeline.accept(&command, now);
            if timing == CommandTiming::Duplicate {
                tracing::debug!("syncplay: duplicate command {:?}", command.command);
                return;
            }
            let target_time = match timing {
                CommandTiming::At(when) => when,
                _ => now,
            };
            let target_position = inner
                .timeline
                .position_at(target_time)
                .unwrap_or(command.position_ticks.unwrap_or(0))
                .max(0);
            let pid = command
                .playlist_item_id
                .clone()
                .filter(|s| !s.is_empty())
                .or_else(|| inner.active_playlist_item_id.clone())
                .unwrap_or_default();
            let delay_ms = (target_time - now).num_milliseconds();
            tracing::info!(
                "syncplay: accept {:?} item={} target={:.3}s in {}ms",
                command.command,
                pid,
                target_position as f64 / TICKS_PER_SECOND as f64,
                delay_ms
            );
            (timing, target_position, target_time, pid)
        };
        let _ = timing;
        self.emit();
        let service = self.clone();
        let command_kind = command.command.clone();
        tauri::async_runtime::spawn(async move {
            let wait = (target_time - Utc::now()).to_std().unwrap_or_default();
            if !wait.is_zero() {
                tokio::time::sleep(wait).await;
            }
            let result: Result<(), String> = match command_kind {
                SendCommandType::Unpause => service.apply_unpause().await,
                SendCommandType::Pause => service.apply_pause(target_position),
                SendCommandType::Seek => service.apply_seek(target_position, &playlist_item_id).await,
                SendCommandType::Stop => {
                    let _ = service.player.pause();
                    let _ = service.player.seek(0);
                    service.player.set_speed(1.0).map(|_| ())
                }
            };
            service.lock().last_transport_at = Some(Instant::now());
            let _ = service.app.emit(
                "syncplay://applied",
                serde_json::json!({
                    "command": format!("{command_kind:?}"),
                    "positionTicks": target_position,
                    "ok": result.is_ok(),
                    "error": result.err(),
                }),
            );
        });
    }

    /// Start playback at the exact group position: while still paused, align the
    /// engine if needed, then unpause right at `When` (the audio device is kept
    /// open by mpv's `audio-stream-silence`, so unpausing is immediate).
    async fn apply_unpause(self: &Arc<Self>) -> Result<(), String> {
        let target = {
            let inner = self.lock();
            inner.timeline.position_at(Utc::now())
        };
        let status = self.player.current_status();
        if !status.loaded || status.idle {
            return Err("SyncPlay: элемент ещё не загружен".into());
        }
        let local = self.player.live_position_ticks().max(0);
        let drift = target
            .map(|ticks| (ticks - local).abs())
            .unwrap_or(0);
        if status.paused {
            if drift > UNPAUSE_ALIGN_THRESHOLD {
                if let Some(target) = target {
                    let _ = self.player.seek(target);
                    // Wait briefly for the paused seek to land so unpausing starts aligned.
                    let wait_until = Instant::now() + Duration::from_millis(140);
                    while Instant::now() < wait_until {
                        let st = self.player.current_status();
                        let pos = self.player.live_position_ticks().max(0);
                        if !st.seeking && (target - pos).abs() <= TICKS_PER_SECOND / 12 {
                            break;
                        }
                        tokio::time::sleep(Duration::from_millis(8)).await;
                    }
                }
            }
        } else if drift > UNPAUSE_ALIGN_THRESHOLD {
            if let Some(target) = target {
                let _ = self.player.seek(target);
            }
        }
        self.player.play().map(|_| ())
    }

    fn apply_pause(&self, target_position: i64) -> Result<(), String> {
        let result = self.player.pause().map(|_| ());
        // Freeze the engine at the group position: correction while paused is invisible.
        let local = self.player.live_position_ticks().max(0);
        if (target_position - local).abs() > PAUSE_ALIGN_THRESHOLD {
            let _ = self.player.seek(target_position);
        }
        result
    }

    async fn apply_seek(self: &Arc<Self>, target_position: i64, playlist_item_id: &str) -> Result<(), String> {
        let _ = self.player.pause();
        self.player.seek(target_position)?;
        // The server moved the group to Waiting: report Ready once the seek landed.
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let st = self.player.current_status();
            let pos = self.player.live_position_ticks().max(0);
            if st.loaded && st.paused && !st.seeking && (pos - target_position).abs() <= TICKS_PER_SECOND / 4 {
                break;
            }
            if Instant::now() >= deadline {
                break;
            }
            tokio::time::sleep(Duration::from_millis(12)).await;
        }
        let anchor = self.player.live_position_ticks().max(0);
        // Warm the pipeline and return to the exact seek target so the group's
        // next Unpause starts without extra wake-up lag.
        warm_sync_pipeline(&self.player, anchor).await;
        let pos = self.player.live_position_ticks().max(0);
        tracing::info!(
            "syncplay: seek applied target={:.3}s landed={:.3}s",
            target_position as f64 / TICKS_PER_SECOND as f64,
            pos as f64 / TICKS_PER_SECOND as f64
        );
        self.report_ready(playlist_item_id, pos, false).await;
        Ok(())
    }

    /// Drift correction + SyncPlay ping loop. Runs every second while in a group.
    pub fn start_ticker(self: &Arc<Self>) {
        let service = Arc::clone(self);
        tauri::async_runtime::spawn(async move {
            let mut last_ping = Instant::now() - Duration::from_secs(10);
            loop {
                tokio::time::sleep(Duration::from_millis(1000)).await;
                let in_group = {
                    let inner = service.lock();
                    inner.group.is_some() && inner.enabled
                };
                if !in_group {
                    continue;
                }
                let now = Utc::now();

                // --- drift correction -------------------------------------
                let server_position = {
                    let inner = service.lock();
                    let grace = inner
                        .last_transport_at
                        .map(|t| t.elapsed() < Duration::from_millis(2200))
                        .unwrap_or(false);
                    if grace || inner.timeline.is_frozen() {
                        None
                    } else if matches!(
                        inner.timeline.last_command(),
                        Some(SendCommandType::Unpause)
                    ) {
                        inner.timeline.position_at(now)
                    } else {
                        None
                    }
                };
                if let Some(server_position) = server_position {
                    let status = service.player.current_status();
                    if status.loaded
                        && !status.paused
                        && !status.idle
                        && !status.seeking
                        && status.duration_ticks > 0
                    {
                        let local_position = service.player.live_position_ticks().max(0);
                        match DriftPolicy::default().evaluate(local_position, server_position) {
                            DriftAction::InSync => {
                                if (status.speed - 1.0).abs() > 0.001 {
                                    let _ = service.player.set_speed(1.0);
                                }
                            }
                            DriftAction::SpeedToSync { speed } => {
                                if (status.speed - speed).abs() > 0.004 {
                                    tracing::debug!(
                                        "syncplay: drift {:+.0}ms, speed {:.3}",
                                        (server_position - local_position) as f64 / 10_000.0,
                                        speed
                                    );
                                    let _ = service.player.set_speed(speed);
                                }
                            }
                            DriftAction::SkipToSync { .. } => {
                                // Recompute the live group position for the seek target so
                                // the time spent evaluating does not leave us behind again.
                                let fresh = {
                                    let inner = service.lock();
                                    inner.timeline.position_at(Utc::now())
                                };
                                if let Some(target) = fresh {
                                    tracing::info!(
                                        "syncplay: hard sync seek {:+.0}ms -> {:.3}s",
                                        (target - local_position) as f64 / 10_000.0,
                                        target as f64 / TICKS_PER_SECOND as f64
                                    );
                                    let _ = service.player.seek(target);
                                    // Give the seek time to land before judging drift again.
                                    service.lock().last_transport_at = Some(Instant::now());
                                }
                                let _ = service.player.set_speed(1.0);
                            }
                        }
                    } else if (status.speed - 1.0).abs() > 0.001 {
                        let _ = service.player.set_speed(1.0);
                    }
                } else {
                    let status = service.player.current_status();
                    if (status.speed - 1.0).abs() > 0.001 {
                        let _ = service.player.set_speed(1.0);
                    }
                }

                // --- ping --------------------------------------------------
                if last_ping.elapsed() >= Duration::from_secs(3) {
                    last_ping = Instant::now();
                    let Ok(session) = service.session() else { continue };
                    let ping_value = service.lock().ping.value_ms().round() as i64;
                    let started = Instant::now();
                    if session.client.syncplay_ping(ping_value).await.is_ok() {
                        let rtt = started.elapsed().as_secs_f64() * 1000.0;
                        let mut inner = service.lock();
                        inner.ping.observe(rtt);
                        drop(inner);
                        service.emit();
                    }
                }
            }
        });
    }
}
