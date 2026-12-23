use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, RwLock};
use std::time::Duration;

use serde::Serialize;
use tauri::{AppHandle, Emitter};
use vesper_core::{platform_label, CLIENT_NAME};
use vesper_playback::RepeatMode;
use vesper_remote::{
    connect_relay, HelloTicket, PeerState, PeerSummary, RelayHandle, RelaySession, RemoteCommand,
    ServerMessage,
};

use crate::player::PlayerService;
use crate::settings::{unix_now_ms, ActiveSession};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemotePeerView {
    pub peer_id: String,
    pub device_name: String,
    pub platform: String,
    pub state: Option<PeerState>,
}

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct RelayStatus {
    pub configured: bool,
    pub connected: bool,
    pub relay_url: Option<String>,
    pub room: Option<String>,
    pub self_peer_id: Option<String>,
    pub peers: Vec<RemotePeerView>,
    pub error: Option<String>,
}

#[derive(Default)]
struct RemoteInner {
    handle: Option<RelayHandle>,
    relay_url: Option<String>,
    room: Option<String>,
    peers: HashMap<String, PeerSummary>,
    states: HashMap<String, PeerState>,
    connected: bool,
    error: Option<String>,
    generation: u64,
    last_broadcast: Option<PeerState>,
}

pub struct RemoteService {
    inner: Arc<Mutex<RemoteInner>>,
    app: AppHandle,
    active: Arc<RwLock<Option<ActiveSession>>>,
    player: Arc<PlayerService>,
    peer_id: String,
}

impl RemoteService {
    pub fn new(
        app: AppHandle,
        active: Arc<RwLock<Option<ActiveSession>>>,
        player: Arc<PlayerService>,
    ) -> Arc<Self> {
        let peer_id = format!("vesper-{}", &uuid::Uuid::new_v4().simple().to_string()[..10]);
        Arc::new(Self {
            inner: Arc::new(Mutex::new(RemoteInner::default())),
            app,
            active,
            player,
            peer_id,
        })
    }

    fn lock(&self) -> MutexGuard<'_, RemoteInner> {
        self.inner.lock().unwrap_or_else(|p| p.into_inner())
    }

    fn device_name(&self) -> String {
        self.active
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .as_ref()
            .map(|s| s.client.device().name.clone())
            .unwrap_or_else(|| format!("{CLIENT_NAME} · {}", platform_label()))
    }

    pub fn status(&self) -> RelayStatus {
        let inner = self.lock();
        let mut peers: Vec<RemotePeerView> = inner
            .peers
            .values()
            .map(|summary| RemotePeerView {
                peer_id: summary.peer_id.clone(),
                device_name: summary.device_name.clone(),
                platform: summary.platform.clone(),
                state: inner.states.get(&summary.peer_id).cloned(),
            })
            .collect();
        peers.sort_by(|a, b| a.device_name.cmp(&b.device_name));
        RelayStatus {
            configured: inner.relay_url.is_some(),
            connected: inner.connected,
            relay_url: inner.relay_url.clone(),
            room: inner.room.clone(),
            self_peer_id: Some(self.peer_id.clone()),
            peers,
            error: inner.error.clone(),
        }
    }

    fn emit_status(&self) {
        let _ = self.app.emit("remote://status", self.status());
    }

    /// Remember the relay URL from settings (does not connect).
    pub fn set_configured_url(&self, relay_url: Option<String>) {
        let mut inner = self.lock();
        inner.relay_url = relay_url
            .map(|u| u.trim().to_string())
            .filter(|u| !u.is_empty());
        drop(inner);
        self.emit_status();
    }

    pub fn disconnect(&self) -> RelayStatus {
        {
            let mut inner = self.lock();
            inner.generation += 1;
            inner.handle = None;
            inner.connected = false;
            inner.peers.clear();
            inner.states.clear();
            inner.error = None;
            inner.last_broadcast = None;
            inner.room = None;
        }
        self.emit_status();
        self.status()
    }

    pub async fn connect(&self, relay_url: String) -> Result<RelayStatus, String> {
        let url = relay_url.trim().to_string();
        if !(url.starts_with("ws://") || url.starts_with("wss://")) {
            return Err("URL relay должен начинаться с ws:// или wss://".into());
        }
        let session = self
            .active
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
            .ok_or_else(|| "Сначала подключитесь к Jellyfin".to_string())?;
        {
            let mut inner = self.lock();
            inner.generation += 1;
            inner.handle = None;
            inner.connected = false;
            inner.peers.clear();
            inner.states.clear();
            inner.error = None;
            inner.last_broadcast = None;
            inner.relay_url = Some(url.clone());
            inner.room = Some(session.room_key());
        }
        self.emit_status();

        let summary = PeerSummary {
            peer_id: self.peer_id.clone(),
            device_name: session.client.device().name.clone(),
            platform: platform_label().to_string(),
        };
        let ticket = HelloTicket {
            server_url: session.profile.url.clone(),
            access_token: session.token.clone(),
        };
        let room = session.room_key();

        let RelaySession { handle, mut incoming } =
            match connect_relay(&url, room.clone(), summary, ticket).await {
                Ok(session) => session,
                Err(e) => {
                    let mut inner = self.lock();
                    inner.error = Some(e.to_string());
                    drop(inner);
                    self.emit_status();
                    return Err(e.to_string());
                }
            };

        let generation = {
            let mut inner = self.lock();
            inner.handle = Some(handle);
            inner.connected = true;
            inner.error = None;
            inner.generation
        };
        self.emit_status();

        let inner = Arc::clone(&self.inner);
        let app = self.app.clone();
        let player = Arc::clone(&self.player);
        tauri::async_runtime::spawn(async move {
            while let Some(message) = incoming.recv().await {
                let current =
                    inner.lock().unwrap_or_else(|p| p.into_inner()).generation == generation;
                if !current {
                    break;
                }
                match message {
                    ServerMessage::Welcome { peers, .. } => {
                        {
                            let mut guard = inner.lock().unwrap_or_else(|p| p.into_inner());
                            guard.connected = true;
                            guard.peers = peers
                                .into_iter()
                                .map(|p| (p.peer_id.clone(), p))
                                .collect();
                            let peer_ids: Vec<String> = guard.peers.keys().cloned().collect();
                            guard.states.retain(|id, _| peer_ids.contains(id));
                        }
                        emit_status_from(&inner, &app);
                    }
                    ServerMessage::PeerJoined { peer } => {
                        {
                            let mut guard = inner.lock().unwrap_or_else(|p| p.into_inner());
                            guard.peers.insert(peer.peer_id.clone(), peer);
                        }
                        emit_status_from(&inner, &app);
                    }
                    ServerMessage::PeerLeft { peer_id } => {
                        {
                            let mut guard = inner.lock().unwrap_or_else(|p| p.into_inner());
                            guard.peers.remove(&peer_id);
                            guard.states.remove(&peer_id);
                        }
                        emit_status_from(&inner, &app);
                    }
                    ServerMessage::State { state } => {
                        {
                            let mut guard = inner.lock().unwrap_or_else(|p| p.into_inner());
                            guard.states.insert(state.peer_id.clone(), state);
                        }
                        emit_status_from(&inner, &app);
                    }
                    ServerMessage::Command { id, from, command } => {
                        let label = command.label().to_string();
                        let result = apply_remote_command(&player, command).await;
                        let handle = inner
                            .lock()
                            .unwrap_or_else(|p| p.into_inner())
                            .handle
                            .clone();
                        if let Some(handle) = handle {
                            let _ = handle.send_ack(&id, result.is_ok(), result.clone().err());
                        }
                        let _ = app.emit(
                            "remote://command",
                            serde_json::json!({
                                "from": from,
                                "label": label,
                                "ok": result.is_ok(),
                                "error": result.err(),
                            }),
                        );
                    }
                    ServerMessage::Ack { id, to, ok, error } => {
                        let _ = app.emit(
                            "remote://ack",
                            serde_json::json!({
                                "id": id,
                                "to": to,
                                "ok": ok,
                                "error": error,
                            }),
                        );
                    }
                    ServerMessage::Pong { .. } => {}
                    ServerMessage::Error { message } => {
                        {
                            let mut guard = inner.lock().unwrap_or_else(|p| p.into_inner());
                            guard.error = Some(message);
                        }
                        emit_status_from(&inner, &app);
                    }
                }
            }
            // The relay connection ended.
            let mut guard = inner.lock().unwrap_or_else(|p| p.into_inner());
            if guard.generation == generation {
                guard.handle = None;
                guard.connected = false;
                guard.peers.clear();
                guard.states.clear();
                guard.last_broadcast = None;
                if guard.error.is_none() {
                    guard.error = Some("Соединение с relay закрыто".into());
                }
                drop(guard);
                emit_status_from(&inner, &app);
            }
        });

        Ok(self.status())
    }

    pub fn send_command(&self, peer_id: &str, command: RemoteCommand) -> Result<String, String> {
        let inner = self.lock();
        let handle = inner
            .handle
            .as_ref()
            .ok_or_else(|| "Расширенный канал не подключён".to_string())?;
        if !inner.peers.contains_key(peer_id) {
            return Err("Устройство не в сети".into());
        }
        handle
            .send_command(peer_id, command)
            .map_err(|e| e.to_string())
    }

    /// Broadcast our player state to other peers while connected.
    pub fn start_ticker(self: &Arc<Self>) {
        let service = Arc::clone(self);
        tauri::async_runtime::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_millis(1500)).await;
                let handle = {
                    let guard = service.lock();
                    if !guard.connected {
                        continue;
                    }
                    guard.handle.clone()
                };
                let Some(handle) = handle else { continue };
                let snapshot = service.player.snapshot();
                let item = service.player.current_item();
                let state = build_peer_state(&service.peer_id, &service.device_name(), &snapshot, item.as_ref());
                let changed = {
                    let mut guard = service.lock();
                    let changed = guard
                        .last_broadcast
                        .as_ref()
                        .map(|prev| !peer_state_eq(prev, &state))
                        .unwrap_or(true);
                    if changed {
                        guard.last_broadcast = Some(state.clone());
                    }
                    changed
                };
                if changed {
                    let _ = handle.send_state(state);
                }
            }
        });
    }
}

fn emit_status_from(inner: &Arc<Mutex<RemoteInner>>, app: &AppHandle) {
    let guard = inner.lock().unwrap_or_else(|p| p.into_inner());
    let mut peers: Vec<RemotePeerView> = guard
        .peers
        .values()
        .map(|summary| RemotePeerView {
            peer_id: summary.peer_id.clone(),
            device_name: summary.device_name.clone(),
            platform: summary.platform.clone(),
            state: guard.states.get(&summary.peer_id).cloned(),
        })
        .collect();
    peers.sort_by(|a, b| a.device_name.cmp(&b.device_name));
    let status = RelayStatus {
        configured: guard.relay_url.is_some(),
        connected: guard.connected,
        relay_url: guard.relay_url.clone(),
        room: guard.room.clone(),
        self_peer_id: None,
        peers,
        error: guard.error.clone(),
    };
    let _ = app.emit("remote://status", status);
}

fn build_peer_state(
    peer_id: &str,
    device_name: &str,
    snapshot: &crate::player::PlayerSnapshot,
    item: Option<&vesper_playback::QueueItem>,
) -> PeerState {
    let status = &snapshot.status;
    let playing_item = item.filter(|_| status.loaded && !status.idle);
    PeerState {
        peer_id: peer_id.to_string(),
        device_name: device_name.to_string(),
        platform: platform_label().to_string(),
        now_playing: playing_item.map(|it| vesper_remote::NowPlaying {
            item_id: it.item_id.clone(),
            title: it.title.clone(),
            subtitle: it.subtitle.clone(),
            item_type: Some(it.item_type.clone()),
            position_ticks: status.position_ticks,
            duration_ticks: if status.duration_ticks > 0 {
                status.duration_ticks
            } else {
                it.duration_ticks
            },
            paused: status.paused,
        }),
        paused: status.paused,
        position_ticks: status.position_ticks,
        volume: status.volume.clamp(0.0, 100.0).round() as u8,
        muted: status.muted,
        fullscreen: status.fullscreen,
        queue_len: snapshot.queue.len(),
        updated_at_ms: unix_now_ms(),
    }
}

fn peer_state_eq(a: &PeerState, b: &PeerState) -> bool {
    a.peer_id == b.peer_id
        && a.device_name == b.device_name
        && a.platform == b.platform
        && a.now_playing == b.now_playing
        && a.paused == b.paused
        && a.volume == b.volume
        && a.muted == b.muted
        && a.fullscreen == b.fullscreen
        && a.queue_len == b.queue_len
        && (a.position_ticks - b.position_ticks).abs() < 15_000_000
}

pub async fn apply_remote_command(
    player: &Arc<PlayerService>,
    command: RemoteCommand,
) -> Result<(), String> {
    match command {
        RemoteCommand::Play => player.play().map(|_| ()),
        RemoteCommand::Pause => player.pause().map(|_| ()),
        RemoteCommand::TogglePause => player.toggle().map(|_| ()),
        RemoteCommand::Stop => player.stop().map(|_| ()),
        RemoteCommand::Seek { position_ticks } => player.seek(position_ticks).map(|_| ()),
        RemoteCommand::SeekRelative { delta_ticks } => {
            let target = (player.current_status().position_ticks + delta_ticks).max(0);
            player.seek(target).map(|_| ())
        }
        RemoteCommand::Next => player.next().await.map(|_| ()),
        RemoteCommand::Previous => player.previous().await.map(|_| ()),
        RemoteCommand::SetVolume { volume } => player.set_volume(volume as f64).map(|_| ()),
        RemoteCommand::VolumeUp => {
            let v = player.current_status().volume + 5.0;
            player.set_volume(v).map(|_| ())
        }
        RemoteCommand::VolumeDown => {
            let v = player.current_status().volume - 5.0;
            player.set_volume(v).map(|_| ())
        }
        RemoteCommand::SetMute { muted } => player.set_muted(muted).map(|_| ()),
        RemoteCommand::ToggleMute => {
            let muted = player.current_status().muted;
            player.set_muted(!muted).map(|_| ())
        }
        RemoteCommand::SetAudioTrack { index } => {
            player.set_audio_track(index.map(|i| i as i64)).map(|_| ())
        }
        RemoteCommand::SetSubtitleTrack { index } => {
            player.set_subtitle_track(index.map(|i| i as i64)).map(|_| ())
        }
        RemoteCommand::SetFullscreen { enabled } => player.set_fullscreen(enabled).map(|_| ()),
        RemoteCommand::ToggleFullscreen => {
            let current = player.current_status().fullscreen;
            player.set_fullscreen(!current).map(|_| ())
        }
        RemoteCommand::SetPlaybackRate { rate } => player.set_speed(rate).map(|_| ()),
        RemoteCommand::SetRepeatMode { mode } => {
            let repeat = match mode.as_str() {
                "all" => RepeatMode::All,
                "one" => RepeatMode::One,
                _ => RepeatMode::Off,
            };
            player.set_repeat(repeat).map(|_| ())
        }
        RemoteCommand::OpenItem { item_id, play } => {
            player.play_items(vec![item_id], 0, false, None).await?;
            if !play {
                player.pause().map(|_| ())?;
            }
            Ok(())
        }
        RemoteCommand::RequestState => Ok(()),
    }
}
