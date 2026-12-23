//! Seamless hand-off of playback between two Vesper clients through the
//! Jellyfin server only.
//!
//! The old flow paused the source first and then loaded the stream on the
//! target, leaving 1–2 s of silence. Here the source keeps playing while the
//! target prepares:
//!
//! 1. Sender picks its own Jellyfin session id (`reply_to`), the target
//!    session id, the queue/index/position and sends a `prepare` message via
//!    Jellyfin's `POST /Sessions/{id}/Command` (`DisplayMessage` with a
//!    `VesperHandoff` argument; Jellyfin forwards it to the target's socket).
//! 2. Target opens the stream **paused** slightly ahead of the source, waits
//!    until the first video frame is presented / audio is prebuffered and
//!    answers `ready` with its exact paused position.
//! 3. Sender reads its live position. If the target is not ahead of it by a
//!    comfortable margin, it sends `sync` with a new paused position (target
//!    performs a paused seek and answers `ready` again). The source never
//!    stops during this, so the user sees no gap.
//! 4. Once the target is paused just ahead, the sender sends `go` so that it
//!    reaches the target's position, stops the source exactly at the target's
//!    paused position, waits for the target's `started` confirmation and,
//!    if the target fails, restores local playback from the same position.
//!
//! All messages are JSON payloads in the `VesperHandoff` argument of the
//! standard `DisplayMessage` GeneralCommand. Jellyfin validates the command
//! name against its enum, so a custom command name cannot be used, while
//! DisplayMessage forwards free-form arguments and Vesper targets intercept
//! them without showing any UI.

use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tauri::Emitter;
use tokio::sync::{mpsc, oneshot};
use uuid::Uuid;

use crate::player::PlayerService;

const PROTOCOL_VERSION: u8 = 1;
const HANDOFF_ARG: &str = "VesperHandoff";
const COMMAND_NAME: &str = "DisplayMessage";
const TICKS_PER_MS: i64 = 10_000;
const TICKS_PER_SECOND: i64 = 10_000_000;

/// Initial paused preload position relative to the source position at the
/// moment `prepare` is sent. The source keeps playing while the target loads,
/// so aiming a little ahead avoids an extra sync round on a warm connection.
const INITIAL_LEAD_VIDEO_MS: i64 = 3500;
const INITIAL_LEAD_AUDIO_MS: i64 = 1500;
/// Acceptable lead of the paused target over the live source position.
const MIN_AHEAD_MS: i64 = 50;
const MAX_AHEAD_MS: i64 = 6000;
/// When a sync round is needed, aim for the target to be this far ahead of the
/// source by the time `ready` comes back. For video this doubles as paused
/// preroll time after the paused seek: mpv needs the stream buffered for a
/// few hundred ms before unpausing, otherwise playback starts with a lag at
/// the hand-off moment. Audio prebuffers much faster.
const SYNC_TARGET_AHEAD_VIDEO_MS: i64 = 1050;
const SYNC_TARGET_AHEAD_AUDIO_MS: i64 = 260;
/// Estimated time of the first paused-seek round: paused seek + network
/// round-trips + our target lead. Video paused seeks take ~700 ms (decode to
/// the new frame), audio ~130 ms. Later sync rounds use the measured duration
/// of the previous round instead.
const FIRST_SYNC_LEAD_VIDEO_MS: i64 = 1750;
const FIRST_SYNC_LEAD_AUDIO_MS: i64 = 380;
/// Time between sending `go` and the target actually starting, excluding the
/// one-way delivery time (measured as RTT/2). The target warms its audio/video
/// outputs while paused, so unpausing still takes a short moment on video
/// (WASAPI resume + mpv wake) and less for audio-only streams.
const GO_UNPAUSE_BASE_VIDEO_MS: i64 = 30;
const GO_UNPAUSE_BASE_AUDIO_MS: i64 = 30;
/// Fallback lead used before the first pong arrives.
const DEFAULT_GO_LEAD_MS: i64 = 100;
const GO_LEAD_MIN_MS: i64 = 55;
const GO_LEAD_MAX_MS: i64 = 650;
/// Short muted preview played after a sync seek so the decoder is hot again
/// (a paused seek resets mpv's video pipeline, making the final unpause slow
/// on long-GOP streams such as 4K HEVC/Dolby Vision).
const SYNC_WARM_VIDEO_MS: i64 = 480;
const SYNC_WARM_AUDIO_MS: i64 = 260;
/// First-round compensation for the target's start-up stall during a sync seek.
/// Later rounds use the measured sync stall stored in `HandoffState`.
const SYNC_SEEK_SAFETY_MS: i64 = 750;
/// How far before the source cut the UI is told to collapse the picture into
/// the liquid droplet (reverse of the receiver's reveal animation).
const SOURCE_COLLAPSE_LEAD_MS: i64 = 640;
/// For a paused source there is no moving timeline, so the engine stop waits
/// for the collapse animation instead. The source is paused, hence this never
/// overlaps playback already started on the target.
const SOURCE_COLLAPSE_PAUSED_MS: u64 = 620;

const PREPARE_TIMEOUT: Duration = Duration::from_secs(20);
const SYNC_TIMEOUT: Duration = Duration::from_secs(8);
const OVERALL_TIMEOUT: Duration = Duration::from_secs(30);
const START_CONFIRM_TIMEOUT: Duration = Duration::from_secs(4);

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HandoffMessage {
    pub v: u8,
    pub id: String,
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply_to: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item_ids: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_index: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_position_ticks: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paused_position_ticks: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio_only: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub art_item_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub art_tag: Option<String>,
    /// Sender's Jellyfin device id. Used to resolve crossing hand-offs
    /// deterministically (the lexicographically smaller device id wins).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sender_device_id: Option<String>,
    /// Whether the sender's playback is paused (the target must stay at the
    /// requested anchor instead of estimating the live source position).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_paused: Option<bool>,
    /// Selected audio stream (`MediaStream.Index`) to keep if available on the target.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio_stream_index: Option<i32>,
    /// Selected subtitle stream (`MediaStream.Index`); `-1` means subtitles off.
    /// `None` is used by older clients and leaves the target's default untouched.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subtitle_stream_index: Option<i32>,
    /// Total duration of the handed-off item; used for the HUD timecodes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ticks: Option<i64>,
}

impl HandoffMessage {
    fn new(id: &str, kind: &str) -> Self {
        Self {
            v: PROTOCOL_VERSION,
            id: id.to_string(),
            kind: kind.to_string(),
            ..Default::default()
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HandoffStatusEvent {
    pub id: String,
    pub phase: String,
    pub target_session_id: String,
    pub target_device: String,
    pub title: String,
    pub stage: String,
    /// Stage-based progress 0–100 driven by the real sender state machine.
    pub progress: u8,
    /// Current playback position and total duration (ticks) for the HUD timecodes.
    pub position_ticks: i64,
    pub duration_ticks: i64,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Default)]
struct IncomingInfo {
    title: Option<String>,
    audio_only: bool,
    art_item_id: Option<String>,
    art_tag: Option<String>,
    audio_stream_index: Option<i32>,
    subtitle_stream_index: Option<i32>,
    position_ticks: i64,
    duration_ticks: i64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IncomingHandoffEvent {
    pub id: String,
    pub phase: String,
    pub title: Option<String>,
    pub audio_only: bool,
    pub art_item_id: Option<String>,
    pub art_tag: Option<String>,
    pub stage: String,
    pub progress: u8,
    pub position_ticks: i64,
    pub duration_ticks: i64,
    pub error: Option<String>,
}

fn emit_incoming_event(
    player: &PlayerService,
    id: &str,
    phase: &str,
    stage: &str,
    progress: u8,
    info: Option<&IncomingInfo>,
    error: Option<&str>,
) {
    let _ = player.app_handle().emit(
        "handoff://incoming",
        IncomingHandoffEvent {
            id: id.to_string(),
            phase: phase.to_string(),
            title: info.and_then(|i| i.title.clone()),
            audio_only: info.map(|i| i.audio_only).unwrap_or(false),
            art_item_id: info.and_then(|i| i.art_item_id.clone()),
            art_tag: info.and_then(|i| i.art_tag.clone()),
            stage: stage.to_string(),
            progress,
            position_ticks: info.map(|i| i.position_ticks).unwrap_or(0),
            duration_ticks: info.map(|i| i.duration_ticks).unwrap_or(0),
            error: error.map(str::to_string),
        },
    );
}

fn emit_incoming(
    player: &PlayerService,
    id: &str,
    phase: &str,
    info: Option<&IncomingInfo>,
    error: Option<&str>,
) {
    let (stage, progress) = match phase {
        "preparing" => ("Готовим приёмник…", 16),
        "syncing" => ("Синхронизируем позицию…", 58),
        "ready" => ("Приёмник готов", 82),
        "playing" => ("Запускаем воспроизведение…", 94),
        "done" => ("Готово", 100),
        "cancelled" => ("Передача отменена", 0),
        "failed" => ("Ошибка передачи", 0),
        _ => ("", 0),
    };
    emit_incoming_event(player, id, phase, stage, progress, info, error);
}

struct OutgoingSlot {
    id: String,
    tx: mpsc::UnboundedSender<HandoffMessage>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum IncomingStage {
    Preparing,
    Ready,
    Going,
    Playing,
}

#[derive(Clone)]
struct IncomingState {
    id: String,
    reply_to: String,
    seq: u64,
    stage: IncomingStage,
    item_id: Option<String>,
    info: IncomingInfo,
}

#[derive(Default)]
pub struct HandoffState {
    outgoing: Mutex<Option<OutgoingSlot>>,
    incoming: Mutex<Option<IncomingState>>,
    incoming_seq: AtomicU64,
    /// Measured mpv start-up stall (ms) from the hidden preview: the time
    /// between `play()` and the position actually starting to advance. Used
    /// to pre-compensate sync seeks on slow 4K decoders.
    warm_stall_ms: AtomicU64,
}

struct SenderParams {
    id: String,
    target_session_id: String,
    target_device: String,
    title: String,
    art_item_id: Option<String>,
    art_tag: Option<String>,
    item_ids: Vec<String>,
    start_index: usize,
    current_uid: String,
    audio_only: bool,
    self_session_id: String,
    self_device_id: String,
    source_paused: bool,
    source_pos: i64,
    duration_ticks: i64,
    /// Last known playback position (ticks) for status events after the source stops.
    last_position_ticks: AtomicI64,
    audio_stream_index: Option<i32>,
    subtitle_stream_index: Option<i32>,
}

fn emit_status(player: &PlayerService, event: HandoffStatusEvent) {
    let _ = player.app_handle().emit("handoff://status", event);
}

async fn send_handoff(
    player: &PlayerService,
    session_id: &str,
    msg: &HandoffMessage,
) -> Result<(), String> {
    let session = player
        .active_session()
        .ok_or_else(|| "Нет активного подключения к Jellyfin".to_string())?;
    let payload = serde_json::to_string(msg).map_err(|e| e.to_string())?;
    // DisplayMessage is the GeneralCommand Jellyfin accepts with free-form
    // Arguments; Vesper peers read VesperHandoff and do not display it.
    session
        .client
        .send_general_command_with_args(
            session_id,
            COMMAND_NAME,
            &[
                (HANDOFF_ARG, payload.as_str()),
                ("Header", "Vesper"),
                ("Text", "Передача воспроизведения Vesper"),
                ("TimeoutMs", "1000"),
            ],
        )
        .await
        .map_err(|e| e.to_string())
}

fn make_reply_msg(id: &str, reply_to: &str, kind: &str) -> HandoffMessage {
    let mut msg = HandoffMessage::new(id, kind);
    msg.reply_to = Some(reply_to.to_string());
    msg
}

async fn send_error_reply(player: &PlayerService, session_id: &str, id: &str, message: &str) {
    let mut msg = make_reply_msg(id, session_id, "error");
    msg.message = Some(message.to_string());
    let _ = send_handoff(player, session_id, &msg).await;
}

fn source_still_same(player: &PlayerService, current_uid: &str) -> bool {
    let snapshot = player.snapshot();
    snapshot
        .index
        .and_then(|idx| snapshot.queue.get(idx))
        .map(|item| item.uid == current_uid)
        .unwrap_or(false)
}

fn clear_outgoing(player: &PlayerService, id: &str) {
    let state = player.handoff_state();
    let mut slot = state.outgoing.lock().unwrap_or_else(|p| p.into_inner());
    if slot.as_ref().map(|s| s.id == id).unwrap_or(false) {
        *slot = None;
    }
}

// ------------------------------------------------------------------ sender

/// Start a seamless hand-off of the local playback to `target_session_id`.
pub async fn start(player: &Arc<PlayerService>, target_session_id: &str) -> Result<(), String> {
    let snapshot = player.snapshot();
    let Some(index) = snapshot.index else {
        return Err("Сейчас ничего не воспроизводится".into());
    };
    let Some(current) = snapshot.queue.get(index).cloned() else {
        return Err("Сейчас ничего не воспроизводится".into());
    };
    let item_ids: Vec<String> = snapshot.queue.iter().map(|q| q.item_id.clone()).collect();
    if item_ids.is_empty() {
        return Err("Очередь пуста".into());
    }
    let session = player
        .active_session()
        .ok_or_else(|| "Нет активного подключения к Jellyfin".to_string())?;
    let sessions = session
        .client
        .get_sessions()
        .await
        .map_err(|e| format!("Не удалось получить список сессий Jellyfin: {e}"))?;
    let target = sessions
        .iter()
        .find(|s| s.id.as_deref() == Some(target_session_id))
        .ok_or_else(|| "Целевое устройство не найдено в Jellyfin".to_string())?;
    if !target.client_name().eq_ignore_ascii_case("vesper") {
        return Err("Плавная передача поддерживается только между клиентами Vesper".into());
    }
    let target_device = target
        .device_name
        .clone()
        .unwrap_or_else(|| "Vesper".to_string());
    let my_device_id = session.client.device().id.clone();
    let self_session_id = sessions
        .iter()
        .find(|s| {
            s.device_id.as_deref() == Some(my_device_id.as_str())
                && s.id.as_deref() != Some(target_session_id)
                && s.is_vesper()
        })
        .and_then(|s| s.id.clone())
        .ok_or_else(|| "Не удалось определить сессию этого устройства в Jellyfin".to_string())?;

    let id = Uuid::new_v4().to_string();
    let (tx, rx) = mpsc::unbounded_channel();
    {
        let state = player.handoff_state();
        // A device that is currently receiving a transfer must not start its
        // own outgoing one: the two directions would cancel each other.
        if state
            .incoming
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .is_some()
        {
            return Err("Сейчас выполняется входящая передача — дождитесь её завершения".into());
        }
        let mut slot = state.outgoing.lock().unwrap_or_else(|p| p.into_inner());
        if slot.is_some() {
            return Err("Передача уже выполняется".into());
        }
        *slot = Some(OutgoingSlot {
            id: id.clone(),
            tx,
        });
    }

    let (audio_stream_index, subtitle_stream_index) = player.selected_stream_indices();
    let source_pos = player.live_position_ticks().max(0);
    let duration_ticks = if snapshot.status.duration_ticks > 0 {
        snapshot.status.duration_ticks
    } else {
        current.duration_ticks
    };
    let params = SenderParams {
        id: id.clone(),
        target_session_id: target_session_id.to_string(),
        target_device: target_device.clone(),
        title: current.title.clone(),
        art_item_id: current.image_item_id.clone(),
        art_tag: current.image_tag.clone(),
        item_ids,
        start_index: index,
        current_uid: current.uid.clone(),
        audio_only: current.is_audio,
        self_session_id,
        self_device_id: my_device_id,
        source_paused: snapshot.status.paused,
        source_pos,
        duration_ticks,
        last_position_ticks: AtomicI64::new(source_pos),
        audio_stream_index,
        // Preserve "subtitles off" as an explicit -1 so legacy behaviour
        // (receiver default) is only used when the field is absent.
        subtitle_stream_index: Some(subtitle_stream_index.unwrap_or(-1)),
    };
    tracing::info!(
        "handoff sender: start id={} target={} item={:?} audio_only={} paused={}",
        id,
        target_device,
        current.title,
        params.audio_only,
        params.source_paused
    );
    emit_status(
        player,
        HandoffStatusEvent {
            id: id.clone(),
            phase: "preparing".into(),
            target_session_id: target_session_id.to_string(),
            target_device,
            title: current.title,
            stage: "Готовим приёмник…".into(),
            progress: 14,
            position_ticks: source_pos,
            duration_ticks,
            error: None,
        },
    );

    let player_task = Arc::clone(player);
    tauri::async_runtime::spawn(async move {
        let result = run_sender(&player_task, &params, rx).await;
        match result {
            Ok(()) => {
                emit_status(
                    &player_task,
                    HandoffStatusEvent {
                        id: params.id.clone(),
                        phase: "done".into(),
                        target_session_id: params.target_session_id.clone(),
                        target_device: params.target_device.clone(),
                        title: params.title.clone(),
                        stage: format!("Передано на «{}»", params.target_device),
                        progress: 100,
                        position_ticks: params.last_position_ticks.load(Ordering::Relaxed),
                        duration_ticks: params.duration_ticks,
                        error: None,
                    },
                );
            }
            Err(message) => {
                tracing::warn!("handoff sender: failed id={}: {}", params.id, message);
                emit_status(
                    &player_task,
                    HandoffStatusEvent {
                        id: params.id.clone(),
                        phase: "failed".into(),
                        target_session_id: params.target_session_id.clone(),
                        target_device: params.target_device.clone(),
                        title: params.title.clone(),
                        stage: "Не удалось передать воспроизведение".into(),
                        progress: 0,
                        position_ticks: params.last_position_ticks.load(Ordering::Relaxed),
                        duration_ticks: params.duration_ticks,
                        error: Some(message),
                    },
                );
            }
        }
        clear_outgoing(&player_task, &params.id);
    });
    Ok(())
}

fn status_event(
    player: &PlayerService,
    p: &SenderParams,
    phase: &str,
    stage: &str,
    progress: u8,
) -> HandoffStatusEvent {
    let live = player.live_position_ticks().max(0);
    let position_ticks = if live > 0 {
        p.last_position_ticks.store(live, Ordering::Relaxed);
        live
    } else {
        p.last_position_ticks.load(Ordering::Relaxed)
    };
    HandoffStatusEvent {
        id: p.id.clone(),
        phase: phase.to_string(),
        target_session_id: p.target_session_id.clone(),
        target_device: p.target_device.clone(),
        title: p.title.clone(),
        stage: stage.to_string(),
        progress,
        position_ticks,
        duration_ticks: p.duration_ticks,
        error: None,
    }
}

async fn send_cancel(player: &PlayerService, p: &SenderParams) {
    let cancel = make_reply_msg(&p.id, &p.self_session_id, "cancel");
    let _ = send_handoff(player, &p.target_session_id, &cancel).await;
}

async fn rollback_local(player: &Arc<PlayerService>, p: &SenderParams, ticks: i64) {
    match player
        .play_items(p.item_ids.clone(), p.start_index, false, Some(ticks.max(0)))
        .await
    {
        Ok(snapshot) => player.announce_remote_play(&snapshot),
        Err(e) => tracing::error!("handoff sender: local rollback failed: {e}"),
    }
}

async fn wait_started(
    p: &SenderParams,
    rx: &mut mpsc::UnboundedReceiver<HandoffMessage>,
) -> Result<(), String> {
    let deadline = Instant::now() + START_CONFIRM_TIMEOUT;
    loop {
        let now = Instant::now();
        if now >= deadline {
            return Err("Приёмник не подтвердил запуск воспроизведения".into());
        }
        let wait = (deadline - now).min(Duration::from_millis(40));
        match tokio::time::timeout(wait, rx.recv()).await {
            Ok(Some(msg)) => match msg.kind.as_str() {
                "started" => {
                    tracing::info!(
                        "handoff sender: target confirmed start id={} at {:.3}s",
                        p.id,
                        msg.paused_position_ticks.unwrap_or(0) as f64 / TICKS_PER_SECOND as f64
                    );
                    return Ok(());
                }
                "error" => {
                    return Err(msg
                        .message
                        .unwrap_or_else(|| "Приёмник не смог начать воспроизведение".into()));
                }
                "pong" | "ready" => {}
                _ => {}
            },
            Ok(None) => return Err("Канал подтверждения закрыт".into()),
            Err(_) => {}
        }
    }
}

async fn run_sender(
    player: &Arc<PlayerService>,
    p: &SenderParams,
    mut rx: mpsc::UnboundedReceiver<HandoffMessage>,
) -> Result<(), String> {
    let started_at = Instant::now();
    let deadline = started_at + OVERALL_TIMEOUT;

    let initial_lead_ms = if p.source_paused {
        0
    } else if p.audio_only {
        INITIAL_LEAD_AUDIO_MS
    } else {
        INITIAL_LEAD_VIDEO_MS
    };
    let mut last_requested_pos = (p.source_pos + initial_lead_ms * TICKS_PER_MS).max(0);
    let mut prepare = HandoffMessage::new(&p.id, "prepare");
    prepare.reply_to = Some(p.self_session_id.clone());
    prepare.item_ids = Some(p.item_ids.clone());
    prepare.start_index = Some(p.start_index);
    prepare.start_position_ticks = Some(last_requested_pos);
    prepare.title = Some(p.title.clone());
    prepare.audio_only = Some(p.audio_only);
    prepare.art_item_id = p.art_item_id.clone();
    prepare.art_tag = p.art_tag.clone();
    prepare.sender_device_id = Some(p.self_device_id.clone());
    prepare.source_paused = Some(p.source_paused);
    prepare.audio_stream_index = p.audio_stream_index;
    prepare.subtitle_stream_index = p.subtitle_stream_index;
    prepare.duration_ticks = Some(p.duration_ticks);
    let prepare_sent_at = Instant::now();
    send_handoff(player, &p.target_session_id, &prepare)
        .await
        .map_err(|e| format!("Не удалось отправить команду приёмнику: {e}"))?;

    let mut go_lead_ms = DEFAULT_GO_LEAD_MS;
    let mut last_request_source_pos = p.source_pos;
    let mut sync_rounds: u32 = 0;

    loop {
        if Instant::now() >= deadline {
            send_cancel(player, p).await;
            return Err("Превышено время ожидания приёмника".into());
        }
        let msg = match tokio::time::timeout(Duration::from_millis(40), rx.recv()).await {
            Ok(Some(msg)) => msg,
            Ok(None) => return Err("Канал передачи закрыт".into()),
            Err(_) => {
                if !source_still_same(player, &p.current_uid) {
                    send_cancel(player, p).await;
                    return Err("Воспроизведение на этом устройстве изменилось — передача отменена".into());
                }
                if !p.source_paused && player.current_status().paused {
                    send_cancel(player, p).await;
                    return Err("Воспроизведение поставлено на паузу — передача отменена".into());
                }
                continue;
            }
        };
        match msg.kind.as_str() {
            "pong" => {
                let rtt_ms = prepare_sent_at.elapsed().as_millis() as i64;
                let unpause_base = if p.audio_only {
                    GO_UNPAUSE_BASE_AUDIO_MS
                } else {
                    GO_UNPAUSE_BASE_VIDEO_MS
                };
                go_lead_ms = (rtt_ms / 2 + unpause_base).clamp(GO_LEAD_MIN_MS, GO_LEAD_MAX_MS);
                tracing::info!("handoff sender: pong rtt={}ms go_lead={}ms", rtt_ms, go_lead_ms);
                emit_status(
                    player,
                    status_event(player, p, "preparing", "Приёмник готовит поток…", 22),
                );
            }
            "abort" => {
                send_cancel(player, p).await;
                return Err(msg
                    .message
                    .unwrap_or_else(|| "Передача отменена на этом устройстве".into()));
            }
            "error" => {
                return Err(msg
                    .message
                    .unwrap_or_else(|| "Приёмник не смог подготовить воспроизведение".into()));
            }
            "ready" => {
                let p_t = msg
                    .paused_position_ticks
                    .unwrap_or(last_requested_pos)
                    .max(0);
                if !source_still_same(player, &p.current_uid) {
                    send_cancel(player, p).await;
                    return Err("Воспроизведение на этом устройстве изменилось — передача отменена".into());
                }
                if !p.source_paused && player.current_status().paused {
                    send_cancel(player, p).await;
                    return Err("Воспроизведение поставлено на паузу — передача отменена".into());
                }
                let p_s = player.live_position_ticks().max(0);
                let ahead_ms = (p_t - p_s) / TICKS_PER_MS;
                tracing::info!(
                    "handoff sender: ready id={} round={} target={:.3}s source={:.3}s ahead={}ms go_lead={}ms",
                    p.id,
                    sync_rounds,
                    p_t as f64 / TICKS_PER_SECOND as f64,
                    p_s as f64 / TICKS_PER_SECOND as f64,
                    ahead_ms,
                    go_lead_ms
                );

                let acceptable =
                    p.source_paused || (ahead_ms >= MIN_AHEAD_MS && ahead_ms <= MAX_AHEAD_MS);
                if !acceptable {
                    sync_rounds += 1;
                    if sync_rounds > 5 {
                        send_cancel(player, p).await;
                        return Err("Не удалось синхронизировать позицию с приёмником".into());
                    }
                    let elapsed_source = (p_s - last_request_source_pos).max(0);
                    let desired = if p.audio_only {
                        SYNC_TARGET_AHEAD_AUDIO_MS
                    } else {
                        SYNC_TARGET_AHEAD_VIDEO_MS
                    } * TICKS_PER_MS;
                    let lead_ticks = if sync_rounds == 1 {
                        let lead_ms = if p.audio_only {
                            FIRST_SYNC_LEAD_AUDIO_MS
                        } else {
                            FIRST_SYNC_LEAD_VIDEO_MS
                        };
                        lead_ms * TICKS_PER_MS
                    } else {
                        (elapsed_source + desired)
                            .clamp(200 * TICKS_PER_MS, 3000 * TICKS_PER_MS)
                    };
                    let new_pos = (p_s + lead_ticks).max(0);
                    let sync_stage = if sync_rounds == 1 {
                        "Синхронизируем позицию…"
                    } else {
                        "Уточняем позицию…"
                    };
                    let sync_progress =
                        46u8.saturating_add(((sync_rounds.saturating_sub(1)) as u8).min(4) * 3);
                    emit_status(player, status_event(player, p, "syncing", sync_stage, sync_progress));
                    let mut sync = HandoffMessage::new(&p.id, "sync");
                    sync.reply_to = Some(p.self_session_id.clone());
                    sync.paused_position_ticks = Some(new_pos);
                    sync.audio_only = Some(p.audio_only);
                    last_requested_pos = new_pos;
                    last_request_source_pos = p_s;
                    tracing::info!(
                        "handoff sender: sync round {} -> {:.3}s (lead {}ms)",
                        sync_rounds,
                        new_pos as f64 / TICKS_PER_SECOND as f64,
                        lead_ticks / TICKS_PER_MS
                    );
                    send_handoff(player, &p.target_session_id, &sync)
                        .await
                        .map_err(|e| format!("Не удалось отправить команду синхронизации: {e}"))?;
                    continue;
                }

                emit_status(player, status_event(player, p, "switching", "Переключаем…", 76));

                if p.source_paused {
                    emit_status(player, status_event(player, p, "cutting", "Передаём…", 92));
                    let mut go = HandoffMessage::new(&p.id, "go");
                    go.reply_to = Some(p.self_session_id.clone());
                    go.paused_position_ticks = Some(p_t);
                    go.audio_only = Some(p.audio_only);
                    send_handoff(player, &p.target_session_id, &go)
                        .await
                        .map_err(|e| format!("Не удалось отправить команду запуска: {e}"))?;
                    // Let the source-side reverse transition play out; the
                    // local engine stays paused during it, so nothing overlaps
                    // the target which has already started.
                    tokio::time::sleep(Duration::from_millis(SOURCE_COLLAPSE_PAUSED_MS)).await;
                    let _ = player.stop();
                    tracing::info!(
                        "handoff sender: source stopped at {:.3}s (handoff took {}ms before stop)",
                        p_t as f64 / TICKS_PER_SECOND as f64,
                        started_at.elapsed().as_millis()
                    );
                    if let Err(e) = wait_started(p, &mut rx).await {
                        send_cancel(player, p).await;
                        rollback_local(player, p, p_t).await;
                        return Err(format!("{e} — воспроизведение осталось здесь"));
                    }
                    return Ok(());
                }

                let lead_ticks = go_lead_ms * TICKS_PER_MS;
                let trigger = p_t - lead_ticks;
                let cut_signal_at = p_t - SOURCE_COLLAPSE_LEAD_MS * TICKS_PER_MS;
                let mut cut_announced = false;
                if player.live_position_ticks() >= cut_signal_at {
                    emit_status(player, status_event(player, p, "cutting", "Передаём…", 92));
                    cut_announced = true;
                }
                loop {
                    if !source_still_same(player, &p.current_uid) {
                        send_cancel(player, p).await;
                        return Err("Воспроизведение на этом устройстве изменилось — передача отменена".into());
                    }
                    if player.current_status().paused {
                        send_cancel(player, p).await;
                        return Err("Воспроизведение поставлено на паузу — передача отменена".into());
                    }
                    if !cut_announced && player.live_position_ticks() >= cut_signal_at {
                        emit_status(player, status_event(player, p, "cutting", "Передаём…", 92));
                        cut_announced = true;
                    }
                    if let Ok(m) = rx.try_recv() {
                        match m.kind.as_str() {
                            "abort" => {
                                send_cancel(player, p).await;
                                return Err(m
                                    .message
                                    .unwrap_or_else(|| "Передача отменена на этом устройстве".into()));
                            }
                            "error" => {
                                return Err(m.message.unwrap_or_else(|| "Ошибка приёмника".into()));
                            }
                            "pong" => {
                                // Late duplicate pong: the lead was already chosen.
                                continue;
                            }
                            _ => {}
                        }
                    }
                    if Instant::now() >= deadline {
                        send_cancel(player, p).await;
                        return Err("Превышено время ожидания переключения".into());
                    }
                    if player.live_position_ticks() >= trigger {
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(2)).await;
                }

                let mut go = HandoffMessage::new(&p.id, "go");
                go.reply_to = Some(p.self_session_id.clone());
                go.paused_position_ticks = Some(p_t);
                go.audio_only = Some(p.audio_only);
                let (go_tx, mut go_rx) = oneshot::channel();
                let player_go = Arc::clone(player);
                let target_id = p.target_session_id.clone();
                tauri::async_runtime::spawn(async move {
                    let res = send_handoff(&player_go, &target_id, &go).await;
                    let _ = go_tx.send(res);
                });
                let mut go_result: Option<Result<(), String>> = None;
                loop {
                    if go_result.is_none() {
                        match go_rx.try_recv() {
                            Ok(res) => go_result = Some(res),
                            Err(oneshot::error::TryRecvError::Empty) => {}
                            Err(oneshot::error::TryRecvError::Closed) => {
                                go_result = Some(Err("канал команды запуска закрыт".into()));
                            }
                        }
                    }
                    if let Some(Err(e)) = &go_result {
                        send_cancel(player, p).await;
                        return Err(format!("Не удалось отправить команду запуска: {e}"));
                    }
                    if !source_still_same(player, &p.current_uid) {
                        send_cancel(player, p).await;
                        return Err("Воспроизведение на этом устройстве изменилось — передача отменена".into());
                    }
                    if player.live_position_ticks() >= p_t {
                        break;
                    }
                    if Instant::now() >= deadline {
                        send_cancel(player, p).await;
                        return Err("Превышено время ожидания переключения".into());
                    }
                    tokio::time::sleep(Duration::from_millis(2)).await;
                }
                let _ = player.stop();
                tracing::info!(
                    "handoff sender: source stopped at {:.3}s (handoff took {}ms before stop)",
                    p_t as f64 / TICKS_PER_SECOND as f64,
                    started_at.elapsed().as_millis()
                );
                let go_res = match go_result {
                    Some(res) => res,
                    None => match go_rx.await {
                        Ok(res) => res,
                        Err(_) => Err("канал команды запуска закрыт".into()),
                    },
                };
                if let Err(e) = go_res {
                    send_cancel(player, p).await;
                    rollback_local(player, p, p_t).await;
                    return Err(format!("Не удалось отправить команду запуска: {e} — воспроизведение осталось здесь"));
                }
                if let Err(e) = wait_started(p, &mut rx).await {
                    send_cancel(player, p).await;
                    rollback_local(player, p, p_t).await;
                    return Err(format!("{e} — воспроизведение осталось здесь"));
                }
                tracing::info!("handoff sender: done id={} total={}ms", p.id, started_at.elapsed().as_millis());
                return Ok(());
            }
            _ => {}
        }
    }
}

// ------------------------------------------------------------------ target

/// Entry point for incoming hand-off messages (already parsed from the
/// `VesperHandoff` argument of a GeneralCommand).
pub fn handle_message(player: &Arc<PlayerService>, msg: &HandoffMessage) {
    if msg.v != PROTOCOL_VERSION || msg.id.is_empty() {
        tracing::debug!("handoff: ignoring message v={} id={:?} kind={}", msg.v, msg.id, msg.kind);
        return;
    }
    match msg.kind.as_str() {
        "prepare" => target_prepare(player, msg),
        "sync" => target_sync(player, msg),
        "go" => target_go(player, msg),
        "cancel" => target_cancel(player, msg),
        "pong" | "ready" | "started" | "error" => {
            let state = player.handoff_state();
            let slot = state.outgoing.lock().unwrap_or_else(|p| p.into_inner());
            if let Some(slot) = slot.as_ref() {
                if slot.id == msg.id {
                    let _ = slot.tx.send(msg.clone());
                }
            }
        }
        other => tracing::debug!("handoff: unhandled message kind {other}"),
    }
}

fn incoming_matches(
    player: &PlayerService,
    id: &str,
    seq: u64,
    stage: IncomingStage,
) -> bool {
    let state = player.handoff_state();
    let guard = state.incoming.lock().unwrap_or_else(|p| p.into_inner());
    guard
        .as_ref()
        .map(|inc| inc.id == id && inc.seq == seq && inc.stage == stage)
        .unwrap_or(false)
}

fn clear_incoming_if(player: &PlayerService, id: &str, seq: u64) {
    let state = player.handoff_state();
    let mut guard = state.incoming.lock().unwrap_or_else(|p| p.into_inner());
    let cleared = guard
        .as_ref()
        .map(|inc| inc.id == id && inc.seq == seq)
        .unwrap_or(false);
    if cleared {
        *guard = None;
        drop(guard);
        // The preparing target runs a muted hidden preview; make sure a
        // cancelled/failed/replaced transfer never leaves the player muted.
        let _ = player.set_muted(false);
    }
}

fn mark_incoming_ready(
    player: &PlayerService,
    id: &str,
    seq: u64,
) -> Option<(String, bool, Option<String>)> {
    let state = player.handoff_state();
    let mut guard = state.incoming.lock().unwrap_or_else(|p| p.into_inner());
    let inc = guard.as_mut()?;
    if inc.id != id || inc.seq != seq || inc.stage != IncomingStage::Preparing {
        return None;
    }
    inc.stage = IncomingStage::Ready;
    Some((inc.reply_to.clone(), inc.info.audio_only, inc.item_id.clone()))
}

fn mark_incoming_stage(player: &PlayerService, id: &str, seq: u64, stage: IncomingStage) {
    let state = player.handoff_state();
    let mut guard = state.incoming.lock().unwrap_or_else(|p| p.into_inner());
    if let Some(inc) = guard.as_mut() {
        if inc.id == id && inc.seq == seq {
            inc.stage = stage;
        }
    }
}

fn target_prepare(player: &Arc<PlayerService>, msg: &HandoffMessage) {
    let Some(reply_to) = msg.reply_to.clone() else {
        return;
    };
    let item_ids = msg.item_ids.clone().unwrap_or_default();
    if item_ids.is_empty() {
        return;
    }
    let id = msg.id.clone();
    let audio_only = msg.audio_only.unwrap_or(false);
    let start_index = msg.start_index.unwrap_or(0);
    let start_pos = msg.start_position_ticks.unwrap_or(0).max(0);
    let item_id = item_ids.get(start_index.min(item_ids.len() - 1)).cloned();
    let info = IncomingInfo {
        title: msg.title.clone().filter(|t| !t.trim().is_empty()),
        audio_only,
        art_item_id: msg.art_item_id.clone().filter(|v| !v.trim().is_empty()),
        art_tag: msg.art_tag.clone().filter(|v| !v.trim().is_empty()),
        audio_stream_index: msg.audio_stream_index,
        subtitle_stream_index: msg.subtitle_stream_index,
        position_ticks: start_pos,
        duration_ticks: msg.duration_ticks.unwrap_or(0).max(0),
    };

    let state = player.handoff_state();
    let own_device_id = player
        .active_session()
        .map(|s| s.client.device().id.clone())
        .unwrap_or_default();
    let incoming_sender_id = msg.sender_device_id.clone().unwrap_or_default();

    // Crossing hand-offs (both devices press "send" at the same time): the
    // device with the lexicographically smaller id keeps its outgoing
    // transfer and rejects the incoming one; the larger device drops its own
    // outgoing transfer and accepts the incoming one. This resolves the race
    // deterministically so exactly one transfer survives.
    {
        let mut out = state.outgoing.lock().unwrap_or_else(|p| p.into_inner());
        if out.is_some() {
            let incoming_wins = !incoming_sender_id.is_empty()
                && !own_device_id.is_empty()
                && incoming_sender_id < own_device_id;
            if incoming_wins {
                if let Some(slot) = out.take() {
                    let mut abort = HandoffMessage::new(&slot.id, "abort");
                    abort.message =
                        Some("Передача отменена: устройство принимает входящую передачу".into());
                    let _ = slot.tx.send(abort);
                }
                tracing::info!(
                    "handoff target: incoming id={} wins over local outgoing (sender {} < this {})",
                    id,
                    incoming_sender_id,
                    own_device_id
                );
            } else {
                let p = Arc::clone(player);
                let sid = reply_to.clone();
                let reject_id = id.clone();
                tauri::async_runtime::spawn(async move {
                    send_error_reply(
                        &p,
                        &sid,
                        &reject_id,
                        "Это устройство уже передаёт воспроизведение — передача отклонена",
                    )
                    .await;
                });
                tracing::info!(
                    "handoff target: rejected prepare id={} (outgoing in progress)",
                    id
                );
                return;
            }
        }
    }

    // Answer ping immediately so the sender can measure Jellyfin command RTT
    // while this target is still loading.
    let pong = make_reply_msg(&id, &reply_to, "pong");
    {
        let p = Arc::clone(player);
        let sid = reply_to.clone();
        tauri::async_runtime::spawn(async move {
            let _ = send_handoff(&p, &sid, &pong).await;
        });
    }

    let seq = state.incoming_seq.fetch_add(1, Ordering::SeqCst) + 1;
    let previous = {
        let mut inc = state.incoming.lock().unwrap_or_else(|p| p.into_inner());
        inc.replace(IncomingState {
            id: id.clone(),
            reply_to: reply_to.clone(),
            seq,
            stage: IncomingStage::Preparing,
            item_id,
            info: info.clone(),
        })
    };
    if let Some(prev) = previous {
        if prev.id != id {
            let p = Arc::clone(player);
            let sid = prev.reply_to.clone();
            let old_id = prev.id.clone();
            tauri::async_runtime::spawn(async move {
                send_error_reply(&p, &sid, &old_id, "Передача заменена другим устройством").await;
            });
            tracing::info!(
                "handoff target: prepare id={} replaces previous incoming id={}",
                id,
                prev.id
            );
        }
    }
    emit_incoming_event(
        player,
        &id,
        "preparing",
        "Загружаем поток…",
        18,
        Some(&info),
        None,
    );
    tracing::info!(
        "handoff target: prepare id={} items={} index={} pos={:.3}s audio_only={audio_only}",
        id,
        item_ids.len(),
        start_index,
        start_pos as f64 / TICKS_PER_SECOND as f64
    );
    let p = Arc::clone(player);
    let source_paused = msg.source_paused.unwrap_or(false);
    tauri::async_runtime::spawn(async move {
        run_target_prepare(
            p,
            id,
            reply_to,
            seq,
            item_ids,
            start_index,
            start_pos,
            source_paused,
            info,
        )
        .await;
    });
}

/// mpv initialises its audio/video outputs lazily when a stream loaded with
/// `pause=yes` first unpauses (the WASAPI open + decoder/VO setup can take a
/// second). Warm the pipeline while the target is still "preparing": unpause
/// briefly, pause again and seek back to the anchor so the later `go` unpause
/// is immediate.
/// Warm the playback pipeline while the target holds a muted, hidden preview:
/// actually play (muted) until the estimated live source position, then pause
/// right there without seeking back. Pausing at the natural playback point
/// keeps the decoder and audio output warm, so `go` unpauses almost instantly
/// (seeking after the warm-up would reset the decoder and bring the delay back).
async fn warm_pipeline_to(player: &Arc<PlayerService>, anchor: i64, dest: i64) -> u64 {
    let t0 = Instant::now();
    let play_started = Instant::now();
    let _ = player.set_muted(true);
    if player.play().is_err() {
        return 0;
    }
    let warm_start_pos = anchor;
    let advance = (dest - anchor).max(0) / TICKS_PER_MS;
    let deadline = Instant::now() + Duration::from_millis((advance as u64).saturating_add(6000));
    let mut advanced = false;
    let mut stall_ms: u64 = 0;
    let mut moved = false;
    while Instant::now() < deadline {
        let st = player.current_status();
        let pos = player.live_position_ticks().max(0);
        if !moved && pos > warm_start_pos + 25 * TICKS_PER_MS {
            moved = true;
            stall_ms = play_started.elapsed().as_millis() as u64;
        }
        if st.loaded && !st.idle && pos >= dest {
            advanced = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let _ = player.pause();
    let settle = Instant::now() + Duration::from_millis(140);
    while Instant::now() < settle {
        if player.current_status().paused {
            break;
        }
        tokio::time::sleep(Duration::from_millis(4)).await;
    }
    // Initial warm-up stall is only logged; sync rounds measure their own
    // paused-seek stall, which is smaller and more representative of resume cost.
    tracing::info!(
        "handoff target: pipeline warm advanced={} anchor={:.3}s dest={:.3}s pos={:.3}s stall={}ms in {}ms",
        advanced,
        anchor as f64 / TICKS_PER_SECOND as f64,
        dest as f64 / TICKS_PER_SECOND as f64,
        player.live_position_ticks().max(0) as f64 / TICKS_PER_SECOND as f64,
        stall_ms,
        t0.elapsed().as_millis()
    );
    stall_ms
}

async fn run_target_prepare(
    player: Arc<PlayerService>,
    id: String,
    reply_to: String,
    seq: u64,
    item_ids: Vec<String>,
    start_index: usize,
    start_pos: i64,
    source_paused: bool,
    mut info: IncomingInfo,
) {
    let audio_only = info.audio_only;
    let t0 = Instant::now();
    let frames_before = crate::video::frames_presented();
    let prepared_item_id = item_ids
        .get(start_index.min(item_ids.len().saturating_sub(1)))
        .cloned();
    let snapshot = match player.prepare_paused(item_ids, start_index, start_pos).await {
        Ok(snapshot) => snapshot,
        Err(e) => {
            let msg = format!("Приёмник не смог подготовить поток: {e}");
            clear_incoming_if(&player, &id, seq);
            emit_incoming(&player, &id, "failed", Some(&info), Some(&msg));
            send_error_reply(&player, &reply_to, &id, &msg).await;
            return;
        }
    };
    // If cancelled while we were fetching the item, do not leave a ghost.
    if !incoming_matches(&player, &id, seq, IncomingStage::Preparing) {
        let has_other = {
            let state = player.handoff_state();
            let guard = state.incoming.lock().unwrap_or_else(|p| p.into_inner());
            guard.is_some()
        };
        if !has_other {
            let snap = player.snapshot();
            let same_item = snap
                .index
                .and_then(|ix| snap.queue.get(ix))
                .map(|q| Some(&q.item_id) == prepared_item_id.as_ref())
                .unwrap_or(false);
            if same_item {
                let _ = player.stop();
            }
        }
        return;
    }
    player.announce_remote_play(&snapshot);
    // Keep the sender's selected audio/subtitle tracks when the target
    // media source contains matching stream indices.
    if let Some(index) = info.audio_stream_index {
        if let Err(err) = player.set_audio_stream_index(index) {
            tracing::debug!("handoff target: cannot apply audio stream {index}: {err}");
        }
    }
    if let Some(index) = info.subtitle_stream_index {
        if let Err(err) = player.set_subtitle_stream_index(index) {
            tracing::debug!("handoff target: cannot apply subtitle stream {index}: {err}");
        }
    }

    emit_incoming_event(
        &player,
        &id,
        "preparing",
        "Подготавливаем первый кадр…",
        34,
        Some(&info),
        None,
    );
    let mut stable_since: Option<Instant> = None;
    let mut warmed = false;
    let deadline = Instant::now() + PREPARE_TIMEOUT;
    loop {
        if !incoming_matches(&player, &id, seq, IncomingStage::Preparing) {
            return;
        }
        if let Some(err) = player.last_error() {
            let msg = format!("Приёмник не смог подготовить поток: {err}");
            clear_incoming_if(&player, &id, seq);
            let _ = player.stop();
            emit_incoming(&player, &id, "failed", Some(&info), Some(&msg));
            send_error_reply(&player, &reply_to, &id, &msg).await;
            return;
        }
        let st = player.current_status();
        if st.loaded && !st.idle && st.paused && !st.buffering && !st.stalled && !st.seeking {
            let frames_now = crate::video::frames_presented();
            let have_counter = frames_before > 0 || frames_now > 0;
            let frame_ready = audio_only || !have_counter || frames_now > frames_before;
            if frame_ready {
                let since = *stable_since.get_or_insert_with(Instant::now);
                let settle = if audio_only {
                    Duration::from_millis(140)
                } else {
                    Duration::from_millis(60)
                };
                if since.elapsed() >= settle {
                    if !warmed {
                        warmed = true;
                        let anchor = player.live_position_ticks().max(0);
                        // Playing source: keep the muted preview running until the
                        // estimated live source position (+ the sender's 2 s lead).
                        // Paused source: advance a tiny silent preview to heat up the
                        // pipeline, since the source itself will not move.
                        let dest = if source_paused {
                            anchor + 220 * TICKS_PER_MS
                        } else {
                            start_pos
                                + t0.elapsed().as_millis() as i64 * TICKS_PER_MS
                                + 30 * TICKS_PER_MS
                        };
                        emit_incoming_event(
                            &player,
                            &id,
                            "preparing",
                            "Прогреваем воспроизведение…",
                            50,
                            Some(&info),
                            None,
                        );
                        warm_pipeline_to(&player, anchor, dest).await;
                        if !incoming_matches(&player, &id, seq, IncomingStage::Preparing) {
                            let _ = player.set_muted(false);
                            return;
                        }
                        if let Some(err) = player.last_error() {
                            let msg = format!("Приёмник не смог подготовить поток: {err}");
                            let _ = player.set_muted(false);
                            clear_incoming_if(&player, &id, seq);
                            let _ = player.stop();
                            emit_incoming(&player, &id, "failed", Some(&info), Some(&msg));
                            send_error_reply(&player, &reply_to, &id, &msg).await;
                            return;
                        }
                    }
                    let pos = player.live_position_ticks().max(0);
                    if let Some((reply, audio_only2, _)) = mark_incoming_ready(&player, &id, seq) {
                        info.position_ticks = pos;
                        emit_incoming(&player, &id, "ready", Some(&info), None);
                        let mut ready = make_reply_msg(&id, &reply, "ready");
                        ready.paused_position_ticks = Some(pos);
                        ready.audio_only = Some(audio_only2);
                        if let Err(e) = send_handoff(&player, &reply, &ready).await {
                            tracing::warn!("handoff target: failed to send ready: {e}");
                        } else {
                            tracing::info!(
                                "handoff target: ready id={} pos={:.3}s in {}ms (audio_only={audio_only2})",
                                id,
                                pos as f64 / TICKS_PER_SECOND as f64,
                                t0.elapsed().as_millis()
                            );
                        }
                    }
                    return;
                }
            } else {
                stable_since = None;
            }
        } else {
            stable_since = None;
        }
        if Instant::now() >= deadline {
            clear_incoming_if(&player, &id, seq);
            let _ = player.stop();
            let msg = "Приёмник не смог подготовить воспроизведение (таймаут)";
            emit_incoming(&player, &id, "failed", Some(&info), Some(msg));
            send_error_reply(&player, &reply_to, &id, msg).await;
            return;
        }
        tokio::time::sleep(Duration::from_millis(12)).await;
    }
}

fn target_sync(player: &Arc<PlayerService>, msg: &HandoffMessage) {
    let Some(new_pos) = msg.paused_position_ticks else {
        return;
    };
    let new_pos = new_pos.max(0);
    let state = player.handoff_state();
    let (seq, reply_to, info) = {
        let mut inc = state.incoming.lock().unwrap_or_else(|p| p.into_inner());
        let Some(inc) = inc.as_mut() else {
            return;
        };
        if inc.id != msg.id || inc.stage != IncomingStage::Ready {
            tracing::debug!("handoff target: sync ignored (id/stage mismatch)");
            return;
        }
        let seq = state.incoming_seq.fetch_add(1, Ordering::SeqCst) + 1;
        inc.seq = seq;
        inc.stage = IncomingStage::Preparing;
        inc.info.position_ticks = new_pos;
        (seq, inc.reply_to.clone(), inc.info.clone())
    };
    emit_incoming(player, &msg.id, "syncing", Some(&info), None);
    tracing::info!(
        "handoff target: sync id={} -> {:.3}s",
        msg.id,
        new_pos as f64 / TICKS_PER_SECOND as f64
    );
    let p = Arc::clone(player);
    let id = msg.id.clone();
    tauri::async_runtime::spawn(async move {
        run_target_sync(p, id, reply_to, seq, new_pos, info).await;
    });
}

async fn run_target_sync(
    player: Arc<PlayerService>,
    id: String,
    reply_to: String,
    seq: u64,
    new_pos: i64,
    mut info: IncomingInfo,
) {
    info.position_ticks = new_pos;
    let t0 = Instant::now();
    // Seek a little further ahead than the sender's sync target by the measured
    // mpv start-up stall, so the time spent re-heating the pipeline does not
    // leave the target behind the still-playing source again.
    let stored_comp = player.handoff_state().warm_stall_ms.load(Ordering::Relaxed);
    let stall_ms = if stored_comp > 0 {
        stored_comp.min(3500) as i64
    } else {
        SYNC_SEEK_SAFETY_MS
    };
    let seek_target = new_pos + stall_ms * TICKS_PER_MS + 250 * TICKS_PER_MS;
    tracing::info!(
        "handoff target: sync seek requested={:.3}s stall={}ms -> {:.3}s",
        new_pos as f64 / TICKS_PER_SECOND as f64,
        stall_ms,
        seek_target as f64 / TICKS_PER_SECOND as f64
    );
    if let Err(e) = player.seek(seek_target) {
        let msg = format!("Приёмник не смог перейти к позиции: {e}");
        clear_incoming_if(&player, &id, seq);
        let _ = player.stop();
        emit_incoming(&player, &id, "failed", Some(&info), Some(&msg));
        send_error_reply(&player, &reply_to, &id, &msg).await;
        return;
    }
    let mut stable_since: Option<Instant> = None;
    let deadline = t0 + SYNC_TIMEOUT;
    loop {
        if !incoming_matches(&player, &id, seq, IncomingStage::Preparing) {
            return;
        }
        if let Some(err) = player.last_error() {
            let msg = format!("Приёмник не смог перейти к позиции: {err}");
            clear_incoming_if(&player, &id, seq);
            let _ = player.stop();
            emit_incoming(&player, &id, "failed", Some(&info), Some(&msg));
            send_error_reply(&player, &reply_to, &id, &msg).await;
            return;
        }
        let st = player.current_status();
        if !st.seeking && st.loaded && !st.stalled {
            let since = *stable_since.get_or_insert_with(Instant::now);
            if since.elapsed() >= Duration::from_millis(45) {
                // Re-heat the pipeline with a short muted preview from the new
                // anchor: a paused seek leaves mpv's decoder cold, which makes
                // the later unpause after `go` slow on 4K HEVC/DV streams.
                emit_incoming_event(
                    &player,
                    &id,
                    "syncing",
                    "Прогреваем позицию…",
                    68,
                    Some(&info),
                    None,
                );
                let _ = player.set_muted(true);
                if player.play().is_ok() {
                    let warm_ms = if info.audio_only {
                        SYNC_WARM_AUDIO_MS
                    } else {
                        SYNC_WARM_VIDEO_MS
                    };
                    let warm_play_started = Instant::now();
                    let warm_start_pos = player.live_position_ticks().max(0);
                    let warm_target = warm_start_pos + warm_ms * TICKS_PER_MS;
                    let warm_deadline = Instant::now() + Duration::from_millis(warm_ms as u64 + 3500);
                    let mut sync_stall_ms: u64 = 0;
                    let mut sync_moved = false;
                    while Instant::now() < warm_deadline {
                        if !incoming_matches(&player, &id, seq, IncomingStage::Preparing) {
                            let _ = player.set_muted(false);
                            return;
                        }
                        let pos = player.live_position_ticks().max(0);
                        if !sync_moved && pos > warm_start_pos + 25 * TICKS_PER_MS {
                            sync_moved = true;
                            sync_stall_ms = warm_play_started.elapsed().as_millis() as u64;
                        }
                        if pos >= warm_target {
                            break;
                        }
                        tokio::time::sleep(Duration::from_millis(5)).await;
                    }
                    let _ = player.pause();
                    let settle = Instant::now() + Duration::from_millis(140);
                    while Instant::now() < settle {
                        if player.current_status().paused {
                            break;
                        }
                        tokio::time::sleep(Duration::from_millis(4)).await;
                    }
                    if sync_stall_ms > 0 {
                        let prev = player
                            .handoff_state()
                            .warm_stall_ms
                            .load(Ordering::Relaxed);
                        player.handoff_state().warm_stall_ms.store(
                            prev.max(sync_stall_ms.min(3500)),
                            Ordering::Relaxed,
                        );
                    }
                    tracing::info!(
                        "handoff target: sync warmed from {:.3}s to {:.3}s stall={}ms in {}ms",
                        warm_start_pos as f64 / TICKS_PER_SECOND as f64,
                        player.live_position_ticks().max(0) as f64 / TICKS_PER_SECOND as f64,
                        sync_stall_ms,
                        t0.elapsed().as_millis()
                    );
                }
                if !incoming_matches(&player, &id, seq, IncomingStage::Preparing) {
                    let _ = player.set_muted(false);
                    return;
                }
                let pos = player.live_position_ticks().max(0);
                if let Some((reply, audio_only2, _)) = mark_incoming_ready(&player, &id, seq) {
                    info.position_ticks = pos;
                    emit_incoming_event(
                        &player,
                        &id,
                        "ready",
                        "Позиция синхронизирована",
                        86,
                        Some(&info),
                        None,
                    );
                    let mut ready = make_reply_msg(&id, &reply, "ready");
                    ready.paused_position_ticks = Some(pos);
                    ready.audio_only = Some(audio_only2);
                    if let Err(e) = send_handoff(&player, &reply, &ready).await {
                        tracing::warn!("handoff target: failed to send sync ready: {e}");
                    } else {
                        tracing::info!(
                            "handoff target: sync ready id={} pos={:.3}s in {}ms (audio_only={audio_only2})",
                            id,
                            pos as f64 / TICKS_PER_SECOND as f64,
                            t0.elapsed().as_millis()
                        );
                    }
                }
                return;
            }
        } else {
            stable_since = None;
        }
        if Instant::now() >= deadline {
            clear_incoming_if(&player, &id, seq);
            let _ = player.stop();
            let msg = "Приёмник не смог перейти к позиции (таймаут)";
            emit_incoming(&player, &id, "failed", Some(&info), Some(msg));
            send_error_reply(&player, &reply_to, &id, msg).await;
            return;
        }
        tokio::time::sleep(Duration::from_millis(8)).await;
    }
}

fn target_go(player: &Arc<PlayerService>, msg: &HandoffMessage) {
    let target_pos = msg.paused_position_ticks.unwrap_or(0).max(0);
    let state = player.handoff_state();
    let (seq, reply_to, info) = {
        let mut inc = state.incoming.lock().unwrap_or_else(|p| p.into_inner());
        let Some(inc) = inc.as_mut() else {
            return;
        };
        if inc.id != msg.id || inc.stage != IncomingStage::Ready {
            tracing::debug!("handoff target: go ignored (id/stage mismatch)");
            return;
        }
        inc.stage = IncomingStage::Going;
        inc.info.position_ticks = target_pos;
        (inc.seq, inc.reply_to.clone(), inc.info.clone())
    };
    tracing::info!(
        "handoff target: go id={} at {:.3}s",
        msg.id,
        target_pos as f64 / TICKS_PER_SECOND as f64
    );
    // Baseline for "playback really moved" confirmation. Read while still
    // paused: mpv may have landed a few ms away from the requested start.
    let start_base = player.live_position_ticks().max(0);
    // The hidden preview was muted during preparation: reveal the sound at go.
    let _ = player.set_muted(false);
    if let Err(e) = player.play() {
        let err = format!("Приёмник не смог запустить воспроизведение: {e}");
        clear_incoming_if(player, &msg.id, seq);
        emit_incoming(player, &msg.id, "failed", Some(&info), Some(&err));
        let p = Arc::clone(player);
        let id = msg.id.clone();
        tauri::async_runtime::spawn(async move {
            send_error_reply(&p, &reply_to, &id, &err).await;
        });
        return;
    }
    emit_incoming(player, &msg.id, "playing", Some(&info), None);
    let p = Arc::clone(player);
    let id = msg.id.clone();
    tauri::async_runtime::spawn(async move {
        run_started_watch(p, id, reply_to, seq, start_base, info).await;
    });
}

async fn run_started_watch(
    player: Arc<PlayerService>,
    id: String,
    reply_to: String,
    seq: u64,
    base_pos: i64,
    mut info: IncomingInfo,
) {
    let t0 = Instant::now();
    let deadline = t0 + Duration::from_secs(3);
    loop {
        if !incoming_matches(&player, &id, seq, IncomingStage::Going) {
            return;
        }
        if let Some(err) = player.last_error() {
            let msg = format!("Приёмник не смог начать воспроизведение: {err}");
            clear_incoming_if(&player, &id, seq);
            let _ = player.stop();
            emit_incoming(&player, &id, "failed", Some(&info), Some(&msg));
            send_error_reply(&player, &reply_to, &id, &msg).await;
            return;
        }
        let st = player.current_status();
        let live = player.live_position_ticks().max(0);
        if st.loaded && !st.paused && live > base_pos + 150_000 {
            mark_incoming_stage(&player, &id, seq, IncomingStage::Playing);
            // The transfer is complete: free the incoming slot so this device
            // can immediately hand playback back or start its own transfer.
            clear_incoming_if(&player, &id, seq);
            info.position_ticks = live;
            emit_incoming(&player, &id, "done", Some(&info), None);
            tracing::info!(
                "handoff target: started id={} pos={:.3}s in {}ms after go",
                id,
                live as f64 / TICKS_PER_SECOND as f64,
                t0.elapsed().as_millis()
            );
            let mut started = make_reply_msg(&id, &reply_to, "started");
            started.paused_position_ticks = Some(live);
            if let Err(e) = send_handoff(&player, &reply_to, &started).await {
                tracing::warn!("handoff target: failed to send started: {e}");
            }
            return;
        }
        if Instant::now() >= deadline {
            clear_incoming_if(&player, &id, seq);
            let _ = player.stop();
            let msg = "Приёмник не начал воспроизведение";
            emit_incoming(&player, &id, "failed", Some(&info), Some(msg));
            send_error_reply(&player, &reply_to, &id, msg).await;
            return;
        }
        tokio::time::sleep(Duration::from_millis(8)).await;
    }
}

fn target_cancel(player: &Arc<PlayerService>, msg: &HandoffMessage) {
    let state = player.handoff_state();
    let removed = {
        let mut inc = state.incoming.lock().unwrap_or_else(|p| p.into_inner());
        let matches = inc.as_ref().map(|i| i.id == msg.id).unwrap_or(false);
        if matches {
            inc.take()
        } else {
            None
        }
    };
    if let Some(incoming) = removed {
        state.incoming_seq.fetch_add(1, Ordering::SeqCst);
        let _ = player.set_muted(false);
        emit_incoming(player, &incoming.id, "cancelled", Some(&incoming.info), None);
        let snap = player.snapshot();
        let same_item = snap
            .index
            .and_then(|ix| snap.queue.get(ix))
            .map(|q| Some(&q.item_id) == incoming.item_id.as_ref())
            .unwrap_or(false);
        if same_item {
            let _ = player.stop();
        }
        tracing::info!("handoff target: cancelled id={}", incoming.id);
    }
}
