use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock, Weak};
use std::time::{Duration, Instant};

use futures_util::stream::{self, StreamExt};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager};
use vesper_core::{Result as VResult, VesperError};
use vesper_jellyfin::{
    BaseItemDto, PlaybackProgressInfo, PlaybackStartInfo,
};
use vesper_playback::{
    AudioLevelingMode, LoadOptions, MpvEngine, NextMedia, PlayerEngine, PlayerEvent, PlayerStatus,
    Queue, QueueItem, RepeatMode, VideoScalingMode,
};

use crate::handoff::HandoffState;
use crate::settings::ActiveSession;
use crate::video::VideoController;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlayerSnapshot {
    pub status: PlayerStatus,
    pub queue: Vec<QueueItem>,
    pub index: Option<usize>,
    pub repeat: RepeatMode,
    pub mpv_available: bool,
    pub video_scaling: VideoScalingMode,
    pub audio_leveling: AudioLevelingMode,
    /// Audio tracks of the current Jellyfin media source, in mpv `aid` order.
    pub audio_tracks: Vec<AudioTrackInfo>,
    /// Subtitle tracks of the current Jellyfin media source.
    pub subtitle_tracks: Vec<SubtitleTrackInfo>,
    /// Intro/outro/recap/preview markers from Jellyfin Media Segments or chapters.
    pub timeline_markers: Vec<TimelineMarker>,
    /// Startup timing and play-method metrics for the current/last load.
    pub metrics: PlayerMetrics,
}

/// One selectable subtitle stream of the current media source.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubtitleTrackInfo {
    /// mpv subtitle id (`sid`, 1-based), passed back to `player_set_subtitle_track`.
    pub sid: i64,
    /// Jellyfin `MediaStream.Index` reported in playback progress.
    pub stream_index: i32,
    pub title: Option<String>,
    pub display_title: Option<String>,
    pub language: Option<String>,
    pub codec: Option<String>,
    pub is_default: bool,
    pub is_forced: bool,
    pub is_external: bool,
    pub is_text: bool,
}

/// Measured startup metrics (real timestamps from user Play action, not just
/// HTTP response time). `play_to_first_frame_ms` / `play_to_audio_ms` are set
/// when the player reports loaded/advancing; `last_*` keep the previous run
/// visible after the current playback is stopped.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct PlayerMetrics {
    pub active: bool,
    pub item_id: Option<String>,
    pub title: Option<String>,
    pub play_method: Option<String>,
    pub media_source_id: Option<String>,
    pub play_to_info_ms: Option<u64>,
    pub info_to_load_ms: Option<u64>,
    pub load_call_ms: Option<u64>,
    pub play_to_first_frame_ms: Option<u64>,
    pub play_to_audio_ms: Option<u64>,
    pub total_startup_ms: Option<u64>,
    pub resolution: Option<String>,
    pub video_codec: Option<String>,
    pub audio_codec: Option<String>,
    pub error: Option<String>,
    pub failed: bool,
    pub last_play_method: Option<String>,
    pub last_startup_ms: Option<u64>,
}

#[derive(Debug, Clone)]
struct LoadTiming {
    started: Instant,
    frames_before: u64,
    is_video: bool,
    first_frame_recorded: bool,
    audio_recorded: bool,
    completed: bool,
}

/// Semantic kind of a timeline marker (matches Jellyfin's MediaSegmentType).
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum TimelineMarkerKind {
    Intro,
    Outro,
    Recap,
    Preview,
    Commercial,
}

/// Segment on the playback timeline with a skip button.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TimelineMarker {
    pub kind: TimelineMarkerKind,
    pub start_ticks: i64,
    pub end_ticks: i64,
    /// Original chapter name (tooltip), when inferred from chapters.
    pub label: Option<String>,
}

/// One selectable audio stream ("озвучка") of the current media source.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioTrackInfo {
    /// mpv stream id (`aid`, 1-based) passed back to `player_set_audio_track`.
    pub aid: i64,
    /// Jellyfin `MediaStream.Index` reported in playback progress.
    pub stream_index: i32,
    pub title: Option<String>,
    pub display_title: Option<String>,
    pub language: Option<String>,
    pub codec: Option<String>,
    pub profile: Option<String>,
    pub channels: Option<i32>,
    pub channel_layout: Option<String>,
    pub bit_rate: Option<i64>,
    pub is_default: bool,
}

/// Last explicitly selected audio track, remembered in-process so the next
/// episode of a series keeps the same voiceover when it is present.
#[derive(Debug, Clone)]
struct AudioPreference {
    title: Option<String>,
    language: Option<String>,
    stream_index: i32,
}

#[derive(Clone)]
pub struct PlayerService {
    inner: Arc<PlayerInner>,
}

/// Maps mpv stream ids (1-based per media type) to Jellyfin's stream `Index`
/// values from the PlaybackInfo media source, and back. Jellyfin remote
/// commands and playback reports use Jellyfin stream indexes, while the engine
/// works with mpv's audio/subtitle ids.
#[derive(Debug, Clone, Default)]
struct TrackMaps {
    audio_indices: Vec<i32>,
    subtitle_indices: Vec<i32>,
}

impl TrackMaps {
    fn from_media_source(source: &vesper_jellyfin::MediaSourceInfo) -> Self {
        let mut audio: Vec<i32> = source
            .media_streams
            .iter()
            .filter(|stream| stream.kind() == "Audio")
            .map(|stream| stream.index)
            .collect();
        audio.sort_unstable();
        let mut subtitle: Vec<i32> = source
            .media_streams
            .iter()
            .filter(|stream| stream.kind() == "Subtitle")
            .map(|stream| stream.index)
            .collect();
        subtitle.sort_unstable();
        Self {
            audio_indices: audio,
            subtitle_indices: subtitle,
        }
    }

    fn audio_stream_index(&self, mpv_aid: Option<i64>) -> Option<i32> {
        let aid = mpv_aid?;
        if aid <= 0 {
            return None;
        }
        self.audio_indices
            .get((aid - 1) as usize)
            .copied()
            .or(Some(aid as i32))
    }

    fn subtitle_stream_index(&self, mpv_sid: Option<i64>) -> Option<i32> {
        let sid = mpv_sid?;
        if sid <= 0 {
            return None;
        }
        self.subtitle_indices
            .get((sid - 1) as usize)
            .copied()
            .or(Some(sid as i32))
    }

    fn mpv_audio_track(&self, stream_index: i32) -> Option<i64> {
        if stream_index < 0 {
            return None;
        }
        if self.audio_indices.is_empty() {
            return Some(stream_index as i64);
        }
        self.audio_indices
            .iter()
            .position(|index| *index == stream_index)
            .map(|position| position as i64 + 1)
    }

    fn mpv_subtitle_track(&self, stream_index: i32) -> Option<i64> {
        if stream_index < 0 {
            return None;
        }
        if self.subtitle_indices.is_empty() {
            return Some(stream_index as i64);
        }
        self.subtitle_indices
            .iter()
            .position(|index| *index == stream_index)
            .map(|position| position as i64 + 1)
    }
}

/// Audio tracks in the same order as `TrackMaps` assigns mpv `aid`s
/// (1-based positions after sorting Jellyfin audio streams by `Index`).
fn audio_tracks_from_source(source: &vesper_jellyfin::MediaSourceInfo) -> Vec<AudioTrackInfo> {
    let mut streams: Vec<&vesper_jellyfin::MediaStream> = source
        .media_streams
        .iter()
        .filter(|stream| stream.kind() == "Audio")
        .collect();
    streams.sort_by_key(|stream| stream.index);
    streams
        .into_iter()
        .enumerate()
        .map(|(position, stream)| AudioTrackInfo {
            aid: position as i64 + 1,
            stream_index: stream.index,
            title: stream.title.clone(),
            display_title: stream.display_title.clone(),
            language: stream.language.clone(),
            codec: stream.codec.clone(),
            profile: stream.profile.clone(),
            channels: stream.channels,
            channel_layout: stream.channel_layout.clone(),
            bit_rate: stream.bit_rate,
            is_default: stream.is_default.unwrap_or(false),
        })
        .collect()
}

fn subtitle_tracks_from_source(
    source: &vesper_jellyfin::MediaSourceInfo,
) -> Vec<SubtitleTrackInfo> {
    let mut streams: Vec<&vesper_jellyfin::MediaStream> = source
        .media_streams
        .iter()
        .filter(|stream| stream.kind() == "Subtitle")
        .collect();
    streams.sort_by_key(|stream| stream.index);
    streams
        .into_iter()
        .enumerate()
        .map(|(position, stream)| SubtitleTrackInfo {
            sid: position as i64 + 1,
            stream_index: stream.index,
            title: stream.title.clone(),
            display_title: stream.display_title.clone(),
            language: stream.language.clone(),
            codec: stream.codec.clone(),
            is_default: stream.is_default.unwrap_or(false),
            is_forced: stream.is_forced.unwrap_or(false),
            is_external: stream.is_external.unwrap_or(false),
            is_text: stream
                .is_text_subtitle_stream
                .unwrap_or_else(|| {
                    stream
                        .codec
                        .as_deref()
                        .map(|c| !matches!(c.to_ascii_lowercase().as_str(), "pgssub" | "dvdsub" | "dvd_subtitle" | "hdmv_pgs_subtitle"))
                        .unwrap_or(true)
                }),
        })
        .collect()
}

fn pick_preferred_audio_track(
    tracks: &[AudioTrackInfo],
    preference: &AudioPreference,
) -> Option<i64> {
    if let Some(title) = preference.title.as_deref() {
        let wanted = title.trim().to_lowercase();
        return tracks
            .iter()
            .find(|track| {
                track
                    .title
                    .as_deref()
                    .map(str::trim)
                    .map(|candidate| candidate.to_lowercase() == wanted)
                    .unwrap_or(false)
            })
            .map(|track| track.aid);
    }
    tracks
        .iter()
        .find(|track| {
            track.stream_index == preference.stream_index
                && (preference.language.is_none() || track.language == preference.language)
        })
        .map(|track| track.aid)
}

async fn fetch_timeline_markers(
    client: &vesper_jellyfin::JellyfinClient,
    user_id: &str,
    item_id: &str,
    duration_ticks: i64,
) -> Vec<TimelineMarker> {
    if let Ok(segments) = client.get_media_segments(item_id).await {
        let markers = markers_from_segments(&segments, duration_ticks);
        if !markers.is_empty() {
            return markers;
        }
    }
    match client.get_item_chapters(user_id, item_id).await {
        Ok(chapters) => markers_from_chapters(&chapters, duration_ticks),
        Err(error) => {
            tracing::debug!("timeline markers: chapters fetch failed for {item_id}: {error}");
            Vec::new()
        }
    }
}

fn timeline_kind_from_api(value: &str) -> Option<TimelineMarkerKind> {
    match value.trim().to_ascii_lowercase().as_str() {
        "intro" => Some(TimelineMarkerKind::Intro),
        "outro" => Some(TimelineMarkerKind::Outro),
        "recap" => Some(TimelineMarkerKind::Recap),
        "preview" => Some(TimelineMarkerKind::Preview),
        "commercial" => Some(TimelineMarkerKind::Commercial),
        _ => None,
    }
}

fn markers_from_segments(
    segments: &[vesper_jellyfin::MediaSegmentDto],
    duration_ticks: i64,
) -> Vec<TimelineMarker> {
    let mut markers = Vec::new();
    for segment in segments {
        let Some(kind) = segment
            .segment_type
            .as_deref()
            .and_then(timeline_kind_from_api)
        else {
            continue;
        };
        let start = segment.start_ticks.max(0);
        let mut end = segment.end_ticks;
        if duration_ticks > 0 {
            end = end.min(duration_ticks);
        }
        if end <= start {
            continue;
        }
        markers.push(TimelineMarker {
            kind,
            start_ticks: start,
            end_ticks: end,
            label: None,
        });
    }
    markers.sort_by_key(|marker| marker.start_ticks);
    markers
}

/// Recognises Jellyfin/FFmpeg chapter names that mark intros, credits,
/// recaps, next-episode previews and commercials in media files.
fn marker_kind_from_chapter_name(raw: &str) -> Option<TimelineMarkerKind> {
    let name = raw.trim().to_lowercase();
    if name.is_empty() {
        return None;
    }
    let has = |needles: &[&str]| needles.iter().any(|needle| name.contains(needle));
    if has(&["previously on", "recap", "ранее", "повтор"]) {
        return Some(TimelineMarkerKind::Recap);
    }
    if has(&[
        "next on",
        "next episode",
        "next time",
        "preview",
        "promo",
        "анонс",
        "следующ",
    ]) {
        return Some(TimelineMarkerKind::Preview);
    }
    if has(&[
        "opening",
        "title sequence",
        "title card",
        "title song",
        "intro",
        "заставк",
        "интро",
        "начальн",
        "studio logo",
        "логотип",
        "студия",
    ]) {
        return Some(TimelineMarkerKind::Intro);
    }
    if has(&[
        "end credit",
        "closing credit",
        "end title",
        "outro",
        "credits",
        "титр",
        "финальн",
    ]) {
        return Some(TimelineMarkerKind::Outro);
    }
    if has(&["commercial", "advert", "реклам"]) {
        return Some(TimelineMarkerKind::Commercial);
    }
    None
}

fn markers_from_chapters(
    chapters: &[vesper_jellyfin::ChapterInfo],
    duration_ticks: i64,
) -> Vec<TimelineMarker> {
    let mut ordered: Vec<&vesper_jellyfin::ChapterInfo> = chapters.iter().collect();
    ordered.sort_by_key(|chapter| chapter.start_position_ticks);
    let mut markers = Vec::new();
    for (index, chapter) in ordered.iter().enumerate() {
        let Some(name) = chapter.name.as_deref() else {
            continue;
        };
        let Some(kind) = marker_kind_from_chapter_name(name) else {
            continue;
        };
        let start = chapter.start_position_ticks.max(0);
        let next_start = ordered
            .get(index + 1)
            .map(|next| next.start_position_ticks)
            .filter(|next| *next > start);
        let mut end = next_start.unwrap_or(duration_ticks);
        if duration_ticks > 0 {
            end = end.min(duration_ticks);
        }
        if end <= start {
            continue;
        }
        markers.push(TimelineMarker {
            kind,
            start_ticks: start,
            end_ticks: end,
            label: Some(name.trim().to_string()),
        });
    }
    markers.sort_by_key(|marker| marker.start_ticks);
    markers
}

/// Following queue item prepared for gapless native playlist preloading.
#[derive(Debug, Clone)]
struct PreparedItem {
    token: String,
    uid: String,
    previous_uid: String,
    repeat_same: bool,
    stream_url: String,
    play_method: String,
    audio_tracks: Vec<AudioTrackInfo>,
    subtitle_tracks: Vec<SubtitleTrackInfo>,
    track_maps: Option<TrackMaps>,
    audio_codec: Option<String>,
    duration_ticks: i64,
}

struct PreloadPlan {
    current_index: usize,
    current_uid: String,
    next_index: usize,
    next_uid: String,
    next_item: QueueItem,
    repeat_same: bool,
}

/// Next queue index after the current item ends naturally.
fn next_after_end(queue: &Queue) -> Option<(usize, bool)> {
    let current = queue.index()?;
    let len = queue.len();
    if len == 0 {
        return None;
    }
    match queue.repeat() {
        RepeatMode::One => Some((current, true)),
        RepeatMode::All => Some(((current + 1) % len, false)),
        RepeatMode::Off => {
            if current + 1 < len {
                Some((current + 1, false))
            } else {
                None
            }
        }
    }
}

struct PlayerInner {
    app: AppHandle,
    active: Arc<RwLock<Option<ActiveSession>>>,
    video: Option<Arc<VideoController>>,
    engine: Mutex<Option<Box<dyn PlayerEngine>>>,
    queue: Mutex<Queue>,
    last_status: Mutex<PlayerStatus>,
    last_report: Mutex<Instant>,
    advancing: AtomicBool,
    track_maps: Mutex<Option<TrackMaps>>,
    /// How the current video is fitted into the player surface.
    video_scaling: Mutex<VideoScalingMode>,
    /// Night-mode audio leveling for video playback.
    audio_leveling: Mutex<AudioLevelingMode>,
    /// Audio tracks available for the current media source (mpv `aid` order).
    audio_tracks: Mutex<Vec<AudioTrackInfo>>,
    /// Subtitle tracks available for the current media source.
    subtitle_tracks: Mutex<Vec<SubtitleTrackInfo>>,
    /// Last chosen voiceover, applied to matching tracks on subsequent loads.
    audio_preference: Mutex<Option<AudioPreference>>,
    /// Startup metrics for the current/last playback load.
    metrics: Mutex<PlayerMetrics>,
    load_timing: Mutex<Option<LoadTiming>>,
    /// Last selected play method reported to Jellyfin (DirectPlay/DirectStream/Transcoding).
    play_method: Mutex<Option<String>>,
    /// Monotonic load sequence: a newer load cancels older pending loads.
    load_seq: AtomicU64,
    /// Incremented by stop() so pending async loads can cancel themselves.
    stop_epoch: AtomicU64,
    /// Intro/outro/etc. segments for the current item (fetched asynchronously).
    timeline_markers: Mutex<Vec<TimelineMarker>>,
    timeline_generation: AtomicU64,
    /// Display aspect ratio (width / height) of the loaded video stream;
    /// `None` while idle or playing audio.
    video_aspect: Mutex<Option<f64>>,
    /// Position observed when the current file became loaded, and whether the
    /// first "playback actually advanced past it" progress report was already
    /// sent (gives Jellyfin a prompt position update when playback starts).
    loaded_baseline_ticks: Mutex<Option<i64>>,
    first_progress_reported: AtomicBool,
    /// Seamless Jellyfin-native hand-off state (see `handoff.rs`).
    handoff: Arc<HandoffState>,
    /// Last playback engine error (cleared on every new load/stop); lets the
    /// hand-off receiver fail fast when the stream cannot be opened.
    last_error: Mutex<Option<String>>,
    /// Following queue item prepared for native playlist preloading.
    preloaded: Mutex<Option<PreparedItem>>,
    preload_generation: AtomicU64,
    /// Token of the item currently loaded in the engine (`uid:seq`).
    loaded_media_token: Mutex<Option<String>>,
}

impl PlayerService {
    pub fn new(
        app: AppHandle,
        active: Arc<RwLock<Option<ActiveSession>>>,
        video: Option<Arc<VideoController>>,
        video_scaling: VideoScalingMode,
        audio_leveling: AudioLevelingMode,
    ) -> Self {
        let inner = Arc::new(PlayerInner {
            app,
            active,
            video,
            engine: Mutex::new(None),
            queue: Mutex::new(Queue::new()),
            last_status: Mutex::new(PlayerStatus::default()),
            last_report: Mutex::new(Instant::now() - Duration::from_secs(30)),
            advancing: AtomicBool::new(false),
            track_maps: Mutex::new(None),
            video_scaling: Mutex::new(video_scaling),
            audio_leveling: Mutex::new(audio_leveling),
            audio_tracks: Mutex::new(Vec::new()),
            subtitle_tracks: Mutex::new(Vec::new()),
            audio_preference: Mutex::new(None),
            metrics: Mutex::new(PlayerMetrics::default()),
            load_timing: Mutex::new(None),
            play_method: Mutex::new(None),
            load_seq: AtomicU64::new(0),
            stop_epoch: AtomicU64::new(0),
            timeline_markers: Mutex::new(Vec::new()),
            timeline_generation: AtomicU64::new(0),
            video_aspect: Mutex::new(None),
            loaded_baseline_ticks: Mutex::new(None),
            first_progress_reported: AtomicBool::new(false),
            handoff: Arc::new(HandoffState::default()),
            last_error: Mutex::new(None),
            preloaded: Mutex::new(None),
            preload_generation: AtomicU64::new(0),
            loaded_media_token: Mutex::new(None),
        });
        Self { inner }
    }

    pub fn snapshot(&self) -> PlayerSnapshot {
        self.inner.snapshot()
    }

    pub fn emit_snapshot(&self) {
        let snapshot = self.snapshot();
        let _ = self.inner.app.emit("player://status", snapshot);
    }

    /// Tell the UI that playback was started remotely (Jellyfin Play message)
    /// so it can open the in-window player for video items.
    pub fn announce_remote_play(&self, snapshot: &PlayerSnapshot) {
        let _ = self.inner.app.emit("player://show-player", snapshot.clone());
    }

    /// Whether a native playback backend is available on this machine.
    pub fn backend_available(&self) -> bool {
        backend_available_with(&self.inner.video)
    }

    /// Human-readable playback backend description for diagnostics/settings.
    pub fn backend_source(&self) -> Option<String> {
        backend_source_with(&self.inner.video)
    }

    fn with_engine<R>(
        &self,
        f: impl FnOnce(&dyn PlayerEngine) -> VResult<R>,
    ) -> std::result::Result<R, String> {
        let mut guard = self.inner.engine.lock().unwrap_or_else(|p| p.into_inner());
        if guard.is_none() {
            let weak: Weak<PlayerInner> = Arc::downgrade(&self.inner);
            let callback = Arc::new(move |event: PlayerEvent| {
                if let Some(inner) = weak.upgrade() {
                    PlayerInner::handle_event(&inner, event);
                }
            });
            *guard = Some(create_engine(callback, self.inner.video.clone()));
            let mode = *self
                .inner
                .audio_leveling
                .lock()
                .unwrap_or_else(|p| p.into_inner());
            if let Some(engine) = guard.as_ref() {
                if let Err(e) = engine.set_audio_leveling(mode) {
                    tracing::warn!("audio leveling: engine init failed: {e}");
                }
            }
        }
        let engine = guard.as_ref().expect("engine just created");
        let result = f(engine.as_ref()).map_err(|e| e.to_string());
        let status = engine.status();
        *self
            .inner
            .last_status
            .lock()
            .unwrap_or_else(|p| p.into_inner()) = status;
        result
    }

    pub async fn play_items(
        &self,
        item_ids: Vec<String>,
        mut start_index: usize,
        shuffle: bool,
        start_position_ticks: Option<i64>,
    ) -> std::result::Result<PlayerSnapshot, String> {
        let session = self
            .inner
            .active
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
            .ok_or_else(|| "Нет активного подключения к Jellyfin".to_string())?;
        if item_ids.is_empty() {
            return Err("Список для воспроизведения пуст".into());
        }
        let mut ids = item_ids;
        if shuffle {
            shuffle_ids(&mut ids);
            start_index = 0;
        }
        let stop_epoch = self.inner.stop_epoch.load(Ordering::SeqCst);
        let items = fetch_items(&session, &ids).await;
        if self.inner.stop_epoch.load(Ordering::SeqCst) != stop_epoch {
            return Ok(self.snapshot());
        }
        if items.is_empty() {
            return Err("Не удалось загрузить элементы для воспроизведения".into());
        }
        let start = start_index.min(items.len() - 1);
        let queue_items: Vec<QueueItem> = items.iter().map(queue_item_from_dto).collect();

        // Report stop for whatever was playing before, then replace the queue.
        let had_current = {
            let q = self.inner.queue.lock().unwrap_or_else(|p| p.into_inner());
            q.current().is_some()
        };
        if had_current {
            self.inner.report_stopped();
        }
        {
            let mut q = self.inner.queue.lock().unwrap_or_else(|p| p.into_inner());
            q.set_items(queue_items, start);
        }
        self.load_current(start_position_ticks, false).await
    }

    /// Load a queue and pause at the given position (seamless hand-off
    /// preparation on the receiving side): the stream is opened, the first
    /// frame is decoded and audio is prebuffered while the local player stays
    /// paused until the sender says Go.
    pub async fn prepare_paused(
        &self,
        item_ids: Vec<String>,
        start_index: usize,
        position_ticks: i64,
    ) -> std::result::Result<PlayerSnapshot, String> {
        let session = self
            .inner
            .active
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
            .ok_or_else(|| "Нет активного подключения к Jellyfin".to_string())?;
        if item_ids.is_empty() {
            return Err("Список для воспроизведения пуст".into());
        }
        let stop_epoch = self.inner.stop_epoch.load(Ordering::SeqCst);
        let items = fetch_items(&session, &item_ids).await;
        if self.inner.stop_epoch.load(Ordering::SeqCst) != stop_epoch {
            return Ok(self.snapshot());
        }
        if items.is_empty() {
            return Err("Не удалось загрузить элементы для воспроизведения".into());
        }
        let start = start_index.min(items.len() - 1);
        let queue_items: Vec<QueueItem> = items.iter().map(queue_item_from_dto).collect();
        let had_current = {
            let q = self.inner.queue.lock().unwrap_or_else(|p| p.into_inner());
            q.current().is_some()
        };
        if had_current {
            self.inner.report_stopped();
        }
        {
            let mut q = self.inner.queue.lock().unwrap_or_else(|p| p.into_inner());
            q.set_items(queue_items, start);
        }
        self.load_current(Some(position_ticks.max(0)), true).await
    }

    pub(crate) fn active_session(&self) -> Option<ActiveSession> {
        self.inner
            .active
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }

    pub(crate) fn app_handle(&self) -> tauri::AppHandle {
        self.inner.app.clone()
    }

    pub(crate) fn handoff_state(&self) -> &Arc<HandoffState> {
        &self.inner.handoff
    }

    pub(crate) fn last_error(&self) -> Option<String> {
        self.inner
            .last_error
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }

    /// Cancels any pending load, stops the engine and resets the player state
    /// when the stream cannot be opened, so the UI never stays on a spinner or
    /// keeps an old stream playing after a failed load.
    fn fail_load(&self, message: &str) -> String {
        self.inner.reset_preload_state();
        *self
            .inner
            .last_error
            .lock()
            .unwrap_or_else(|p| p.into_inner()) = Some(message.to_string());
        let has_engine = self
            .inner
            .engine
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .is_some();
        if has_engine {
            let _ = self.with_engine(|e| e.stop());
        }
        self.inner.load_seq.fetch_add(1, Ordering::SeqCst);
        {
            let mut q = self.inner.queue.lock().unwrap_or_else(|p| p.into_inner());
            q.clear();
        }
        *self
            .inner
            .track_maps
            .lock()
            .unwrap_or_else(|p| p.into_inner()) = None;
        self.inner
            .audio_tracks
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clear();
        self.inner
            .subtitle_tracks
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clear();
        self.inner
            .timeline_generation
            .fetch_add(1, Ordering::SeqCst);
        self.inner
            .timeline_markers
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clear();
        *self
            .inner
            .video_aspect
            .lock()
            .unwrap_or_else(|p| p.into_inner()) = None;
        *self
            .inner
            .load_timing
            .lock()
            .unwrap_or_else(|p| p.into_inner()) = None;
        {
            let mut status = self
                .inner
                .last_status
                .lock()
                .unwrap_or_else(|p| p.into_inner());
            *status = PlayerStatus::default();
        }
        {
            let mut metrics = self
                .inner
                .metrics
                .lock()
                .unwrap_or_else(|p| p.into_inner());
            metrics.active = false;
            metrics.failed = true;
            metrics.error = Some(message.to_string());
        }
        self.inner.emit_metrics();
        self.emit_snapshot();
        message.to_string()
    }

    /// Current audio/subtitle stream indices (Jellyfin `Index`) selected in the
    /// player, used by the hand-off protocol to preserve track choices.
    pub(crate) fn selected_stream_indices(&self) -> (Option<i32>, Option<i32>) {
        let status = self.current_status();
        self.inner.stream_track_indices(&status)
    }

    pub async fn append_items(
        &self,
        item_ids: Vec<String>,
        next: bool,
    ) -> std::result::Result<PlayerSnapshot, String> {
        let session = self
            .inner
            .active
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
            .ok_or_else(|| "Нет активного подключения к Jellyfin".to_string())?;
        let items = fetch_items(&session, &item_ids).await;
        let queue_items: Vec<QueueItem> = items.iter().map(queue_item_from_dto).collect();
        {
            let mut q = self.inner.queue.lock().unwrap_or_else(|p| p.into_inner());
            if next {
                q.insert_next(queue_items);
            } else {
                q.append(queue_items);
            }
        }
        let snapshot = self.snapshot();
        let _ = self.inner.app.emit("player://status", snapshot.clone());
        // If nothing was loaded yet, start the first queued item.
        let idle_with_queue = {
            let loaded = self
                .inner
                .last_status
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .loaded;
            let queue_state = self
                .inner
                .queue
                .lock()
                .unwrap_or_else(|p| p.into_inner());
            let result = (!loaded && !queue_state.is_empty(), queue_state.index());
            result
        };
        if idle_with_queue.0 && idle_with_queue.1.is_none() {
            {
                let mut q = self.inner.queue.lock().unwrap_or_else(|p| p.into_inner());
                q.set_index(0);
            }
            return self.load_current(None, false).await;
        }
        self.inner.schedule_preload_next();
        Ok(snapshot)
    }

    pub async fn play_index(&self, index: usize) -> std::result::Result<PlayerSnapshot, String> {
        {
            let mut q = self.inner.queue.lock().unwrap_or_else(|p| p.into_inner());
            if q.set_index(index).is_none() {
                return Err("Нет такого элемента очереди".into());
            }
        }
        self.inner.report_stopped();
        self.load_current(None, false).await
    }

    pub async fn load_current(
        &self,
        start_position_ticks: Option<i64>,
        paused: bool,
    ) -> std::result::Result<PlayerSnapshot, String> {
        let item = {
            let q = self.inner.queue.lock().unwrap_or_else(|p| p.into_inner());
            q.current().cloned()
        };
        let Some(item) = item else {
            return Err("Очередь пуста".into());
        };
        let session = self
            .inner
            .active
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
            .ok_or_else(|| "Нет активного подключения к Jellyfin".to_string())?;
        let load_seq = self.inner.load_seq.fetch_add(1, Ordering::SeqCst) + 1;
        let stop_epoch = self.inner.stop_epoch.load(Ordering::SeqCst);
        let play_started = Instant::now();
        let cancelled = || {
            self.inner.stop_epoch.load(Ordering::SeqCst) != stop_epoch
                || self.inner.load_seq.load(Ordering::SeqCst) != load_seq
        };
        let timeline_generation = self
            .inner
            .timeline_generation
            .fetch_add(1, Ordering::SeqCst)
            + 1;
        self.inner
            .timeline_markers
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clear();
        {
            let mut metrics = self
                .inner
                .metrics
                .lock()
                .unwrap_or_else(|p| p.into_inner());
            let last_play_method = metrics.last_play_method.clone();
            let last_startup_ms = metrics.last_startup_ms;
            *metrics = PlayerMetrics {
                active: true,
                item_id: Some(item.item_id.clone()),
                title: Some(item.title.clone()),
                last_play_method,
                last_startup_ms,
                ..Default::default()
            };
        }
        let playback_started = play_started;
        let info = match session
            .client
            .get_playback_info(&session.user_id, &item.item_id)
            .await
        {
            Ok(info) => info,
            Err(e) => {
                let msg = e.to_string();
                return Err(self.fail_load(&msg));
            }
        };
        if cancelled() {
            return Ok(self.snapshot());
        }
        let info_done = Instant::now();
        let play_to_info_ms = info_done.duration_since(playback_started).as_millis() as u64;
        let media_source = info.media_sources.first().cloned();
        let play_method = if media_source
            .as_ref()
            .map(|source| source.supports_direct_play.unwrap_or(true))
            .unwrap_or(true)
        {
            "DirectPlay"
        } else if media_source
            .as_ref()
            .and_then(|source| source.supports_direct_stream)
            .unwrap_or(false)
        {
            "DirectStream"
        } else {
            "Transcoding"
        };
        let probe = BaseItemDto {
            id: item.item_id.clone(),
            item_type: Some(if item.is_audio { "Audio" } else { "Movie" }.to_string()),
            ..Default::default()
        };
        let url = match session.client.stream_url(&probe, media_source.as_ref()) {
            Ok(url) => url,
            Err(e) => {
                let msg = e.to_string();
                return Err(self.fail_load(&msg));
            }
        };
        let media_source_id = media_source.as_ref().and_then(|m| m.id.clone());
        let play_session_id = info.play_session_id.clone();
        let audio_tracks = media_source
            .as_ref()
            .map(audio_tracks_from_source)
            .unwrap_or_default();
        let subtitle_tracks = media_source
            .as_ref()
            .map(subtitle_tracks_from_source)
            .unwrap_or_default();
        let preferred_audio = {
            let preference = self
                .inner
                .audio_preference
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .clone();
            preference.and_then(|pref| pick_preferred_audio_track(&audio_tracks, &pref))
        };
        let resolution = media_source.as_ref().and_then(|source| {
            source.video_streams().into_iter().find_map(|stream| {
                match (stream.width, stream.height) {
                    (Some(w), Some(h)) if w > 0 && h > 0 => Some(format!("{w}x{h}")),
                    _ => None,
                }
            })
        });
        let video_codec = media_source.as_ref().and_then(|source| {
            source
                .video_streams()
                .into_iter()
                .find_map(|stream| stream.codec.clone())
        });
        let audio_codec = media_source.as_ref().and_then(|source| {
            source
                .audio_streams()
                .into_iter()
                .find_map(|stream| stream.codec.clone())
        });
        {
            let mut maps = self
                .inner
                .track_maps
                .lock()
                .unwrap_or_else(|p| p.into_inner());
            *maps = media_source.as_ref().map(TrackMaps::from_media_source);
        }
        *self
            .inner
            .audio_tracks
            .lock()
            .unwrap_or_else(|p| p.into_inner()) = audio_tracks;
        *self
            .inner
            .subtitle_tracks
            .lock()
            .unwrap_or_else(|p| p.into_inner()) = subtitle_tracks;
        *self
            .inner
            .play_method
            .lock()
            .unwrap_or_else(|p| p.into_inner()) = Some(play_method.to_string());
        {
            let mut q = self.inner.queue.lock().unwrap_or_else(|p| p.into_inner());
            if let Some(current) = q.current_mut() {
                if current.uid == item.uid {
                    current.stream_url = Some(url.clone());
                    current.media_source_id = media_source_id.clone();
                    current.play_session_id = play_session_id;
                }
            }
        }
        let audio_only = item.is_audio;
        let video_aspect = if audio_only {
            None
        } else {
            media_source.as_ref().and_then(|source| {
                source
                    .video_streams()
                    .into_iter()
                    .find_map(|stream| match (stream.width, stream.height) {
                        (Some(width), Some(height)) if width > 0 && height > 0 => {
                            Some(width as f64 / height as f64)
                        }
                        _ => None,
                    })
            })
        };
        *self
            .inner
            .video_aspect
            .lock()
            .unwrap_or_else(|p| p.into_inner()) = video_aspect;
        let start = start_position_ticks.unwrap_or(0);
        *self
            .inner
            .loaded_baseline_ticks
            .lock()
            .unwrap_or_else(|p| p.into_inner()) = None;
        self.inner
            .first_progress_reported
            .store(false, Ordering::Relaxed);
        *self
            .inner
            .last_error
            .lock()
            .unwrap_or_else(|p| p.into_inner()) = None;
        {
            let mut metrics = self
                .inner
                .metrics
                .lock()
                .unwrap_or_else(|p| p.into_inner());
            metrics.active = true;
            metrics.item_id = Some(item.item_id.clone());
            metrics.title = Some(item.title.clone());
            metrics.play_method = Some(play_method.to_string());
            metrics.media_source_id = media_source_id.clone();
            metrics.play_to_info_ms = Some(play_to_info_ms);
            metrics.resolution = resolution;
            metrics.video_codec = video_codec;
            metrics.audio_codec = audio_codec;
            metrics.error = None;
            metrics.failed = false;
        }
        {
            let mut timing = self
                .inner
                .load_timing
                .lock()
                .unwrap_or_else(|p| p.into_inner());
            *timing = Some(LoadTiming {
                started: playback_started,
                frames_before: crate::video::frames_presented(),
                is_video: !audio_only,
                first_frame_recorded: false,
                audio_recorded: false,
                completed: false,
            });
        }
        let load_started = Instant::now();
        let media_token = format!("{}:{}", item.uid, load_seq);
        *self
            .inner
            .loaded_media_token
            .lock()
            .unwrap_or_else(|p| p.into_inner()) = Some(media_token.clone());
        *self.inner.preloaded.lock().unwrap_or_else(|p| p.into_inner()) = None;
        self.inner
            .preload_generation
            .fetch_add(1, Ordering::SeqCst);
        let load_result = self.with_engine(|engine| {
            engine.load(
                &url,
                LoadOptions {
                    start_position_ticks: start,
                    paused,
                    audio_only,
                    audio_lang: None,
                    subtitle_lang: None,
                    audio_track: preferred_audio,
                    media_id: Some(media_token.clone()),
                    title: Some(item.title.clone()),
                    subtitle: item.subtitle.clone(),
                },
            )
        });
        let load_call_ms = load_started.elapsed().as_millis() as u64;
        if let Err(message) = load_result {
            return Err(self.fail_load(&message));
        }
        if cancelled() {
            return Ok(self.snapshot());
        }
        {
            let mut metrics = self
                .inner
                .metrics
                .lock()
                .unwrap_or_else(|p| p.into_inner());
            metrics.info_to_load_ms =
                Some(load_started.duration_since(info_done).as_millis() as u64);
            metrics.load_call_ms = Some(load_call_ms);
        }
        self.apply_video_scaling();
        if !audio_only {
            let service = self.clone();
            let client = session.client.clone();
            let user_id = session.user_id.clone();
            let item_id = item.item_id.clone();
            let duration_ticks = media_source
                .as_ref()
                .and_then(|source| source.run_time_ticks)
                .unwrap_or(item.duration_ticks);
            tauri::async_runtime::spawn(async move {
                let markers =
                    fetch_timeline_markers(&client, &user_id, &item_id, duration_ticks).await;
                if service
                    .inner
                    .timeline_generation
                    .load(Ordering::SeqCst)
                    != timeline_generation
                {
                    return;
                }
                let has_markers = !markers.is_empty();
                *service
                    .inner
                    .timeline_markers
                    .lock()
                    .unwrap_or_else(|p| p.into_inner()) = markers;
                if has_markers {
                    let snapshot = service.snapshot();
                    let _ = service.inner.app.emit("player://status", snapshot);
                }
            });
        }
        self.inner.report_start();
        *self
            .inner
            .last_report
            .lock()
            .unwrap_or_else(|p| p.into_inner()) = Instant::now();
        let snapshot = self.snapshot();
        let _ = self.inner.app.emit("player://status", snapshot.clone());
        self.inner.schedule_preload_next();
        Ok(snapshot)
    }

    pub async fn next(&self) -> std::result::Result<PlayerSnapshot, String> {
        let index = {
            let mut q = self.inner.queue.lock().unwrap_or_else(|p| p.into_inner());
            if q.is_empty() {
                None
            } else if q.index().is_none() {
                q.set_index(0);
                q.index()
            } else {
                let moved = q.next_manual().is_some();
                if moved {
                    q.index()
                } else {
                    None
                }
            }
        };
        match index {
            Some(_) => {
                self.inner.report_stopped();
                self.load_current(None, false).await
            }
            None => Ok(self.snapshot()),
        }
    }

    pub async fn previous(&self) -> std::result::Result<PlayerSnapshot, String> {
        let index = {
            let mut q = self.inner.queue.lock().unwrap_or_else(|p| p.into_inner());
            match q.index() {
                None => None,
                Some(current) if current > 0 => {
                    q.previous_manual();
                    q.index()
                }
                // Standard player behaviour: restart the first/current track.
                Some(current) => Some(current),
            }
        };
        if index.is_none() {
            return Ok(self.snapshot());
        }
        self.inner.report_stopped();
        self.load_current(None, false).await
    }

    pub fn toggle(&self) -> std::result::Result<PlayerSnapshot, String> {
        let paused = self
            .inner
            .last_status
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .paused;
        if paused {
            self.play()
        } else {
            self.pause()
        }
    }

    pub fn play(&self) -> std::result::Result<PlayerSnapshot, String> {
        self.with_engine(|e| e.play())?;
        // Reflect the transport state immediately: the native status poll is
        // asynchronous and a stale snapshot could otherwise overwrite the UI
        // state (e.g. a sleep-timer pause followed by a late "playing" event).
        self.inner
            .last_status
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .paused = false;
        self.emit_snapshot();
        self.inner.report_progress();
        Ok(self.snapshot())
    }

    pub fn pause(&self) -> std::result::Result<PlayerSnapshot, String> {
        self.with_engine(|e| e.pause())?;
        self.inner
            .last_status
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .paused = true;
        self.emit_snapshot();
        self.inner.report_progress();
        Ok(self.snapshot())
    }

    pub fn seek(&self, position_ticks: i64) -> std::result::Result<PlayerSnapshot, String> {
        self.with_engine(|e| e.seek(position_ticks.max(0)))?;
        self.emit_snapshot();
        self.inner.report_progress();
        Ok(self.snapshot())
    }

    pub fn stop(&self) -> std::result::Result<PlayerSnapshot, String> {
        // Invalidate pending async loads before anything else can await.
        self.inner.stop_epoch.fetch_add(1, Ordering::SeqCst);
        self.inner.load_seq.fetch_add(1, Ordering::SeqCst);
        let had_current = {
            let q = self.inner.queue.lock().unwrap_or_else(|p| p.into_inner());
            q.current().is_some()
        };
        if had_current {
            self.inner.report_stopped();
        }
        // Stop only if mpv is running; never spawn mpv just to stop.
        let has_engine = self
            .inner
            .engine
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .is_some();
        if has_engine {
            let _ = self.with_engine(|e| e.stop());
        }
        {
            let mut q = self.inner.queue.lock().unwrap_or_else(|p| p.into_inner());
            q.clear();
        }
        self.inner.reset_preload_state();
        *self
            .inner
            .track_maps
            .lock()
            .unwrap_or_else(|p| p.into_inner()) = None;
        self.inner
            .audio_tracks
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clear();
        self.inner
            .subtitle_tracks
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clear();
        self.inner
            .timeline_generation
            .fetch_add(1, Ordering::SeqCst);
        self.inner
            .timeline_markers
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clear();
        *self
            .inner
            .video_aspect
            .lock()
            .unwrap_or_else(|p| p.into_inner()) = None;
        *self
            .inner
            .load_timing
            .lock()
            .unwrap_or_else(|p| p.into_inner()) = None;
        {
            let mut metrics = self
                .inner
                .metrics
                .lock()
                .unwrap_or_else(|p| p.into_inner());
            metrics.active = false;
        }
        {
            let mut status = self
                .inner
                .last_status
                .lock()
                .unwrap_or_else(|p| p.into_inner());
            *status = PlayerStatus::default();
        }
        *self
            .inner
            .last_error
            .lock()
            .unwrap_or_else(|p| p.into_inner()) = None;
        self.inner.emit_metrics();
        self.emit_snapshot();
        Ok(self.snapshot())
    }

    pub fn set_volume(&self, volume: f64) -> std::result::Result<PlayerSnapshot, String> {
        self.with_engine(|e| e.set_volume(volume))?;
        self.inner
            .last_status
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .volume = volume.clamp(0.0, 100.0);
        self.emit_snapshot();
        self.inner.report_progress();
        Ok(self.snapshot())
    }

    pub fn set_muted(&self, muted: bool) -> std::result::Result<PlayerSnapshot, String> {
        self.with_engine(|e| e.set_muted(muted))?;
        self.inner
            .last_status
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .muted = muted;
        self.emit_snapshot();
        self.inner.report_progress();
        Ok(self.snapshot())
    }

    pub fn set_fullscreen(&self, fullscreen: bool) -> std::result::Result<PlayerSnapshot, String> {
        let has_engine = self
            .inner
            .engine
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .is_some();
        if has_engine {
            self.with_engine(|e| e.set_fullscreen(fullscreen))?;
            self.emit_snapshot();
        }
        #[cfg(desktop)]
        if let Some(window) = self.inner.app.get_webview_window("main") {
            if let Err(e) = window.set_fullscreen(fullscreen) {
                tracing::warn!("set_fullscreen failed: {e}");
            }
        }
        self.inner.report_progress();
        Ok(self.snapshot())
    }

    pub fn set_speed(&self, speed: f64) -> std::result::Result<PlayerSnapshot, String> {
        self.with_engine(|e| e.set_speed(speed))?;
        self.emit_snapshot();
        self.inner.report_progress();
        Ok(self.snapshot())
    }

    pub fn set_video_scaling(
        &self,
        mode: VideoScalingMode,
    ) -> std::result::Result<PlayerSnapshot, String> {
        *self
            .inner
            .video_scaling
            .lock()
            .unwrap_or_else(|p| p.into_inner()) = mode;
        self.apply_video_scaling();
        self.emit_snapshot();
        Ok(self.snapshot())
    }

    /// Re-evaluates automatic scaling after the window/screen aspect changed.
    pub fn refresh_video_scaling(&self) -> std::result::Result<(), String> {
        self.apply_video_scaling();
        Ok(())
    }

    pub fn set_audio_leveling(
        &self,
        mode: AudioLevelingMode,
    ) -> std::result::Result<PlayerSnapshot, String> {
        let previous = std::mem::replace(
            &mut *self
                .inner
                .audio_leveling
                .lock()
                .unwrap_or_else(|p| p.into_inner()),
            mode,
        );
        let result = {
            let guard = self
                .inner
                .engine
                .lock()
                .unwrap_or_else(|p| p.into_inner());
            match guard.as_ref() {
                Some(engine) => engine.set_audio_leveling(mode).map_err(|e| e.to_string()),
                None => Ok(()),
            }
        };
        if let Err(e) = result {
            *self
                .inner
                .audio_leveling
                .lock()
                .unwrap_or_else(|p| p.into_inner()) = previous;
            return Err(e);
        }
        self.emit_snapshot();
        Ok(self.snapshot())
    }

    fn apply_video_scaling(&self) {
        let mode = *self
            .inner
            .video_scaling
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        let content_aspect = *self
            .inner
            .video_aspect
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        let Some(content_aspect) = content_aspect else {
            return;
        };
        let fill = match mode {
            VideoScalingMode::Fit => false,
            VideoScalingMode::Fill => true,
            VideoScalingMode::Auto => self
                .inner
                .viewport_aspect()
                .map(|viewport| auto_should_fill(content_aspect, viewport))
                .unwrap_or(false),
        };
        let guard = self
            .inner
            .engine
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        if let Some(engine) = guard.as_ref() {
            if let Err(e) = engine.set_video_fill(fill) {
                tracing::debug!("video scaling: set_video_fill({fill}) failed: {e}");
            }
        }
    }

    pub fn set_audio_track(&self, index: Option<i64>) -> std::result::Result<PlayerSnapshot, String> {
        self.with_engine(|e| e.set_audio_track(index))?;
        if let Some(aid) = index {
            self.remember_audio_track(aid);
        }
        self.emit_snapshot();
        self.inner.report_progress();
        Ok(self.snapshot())
    }

    /// Remember the chosen track so auto-advance to the next episode keeps the
    /// same voiceover when a matching track exists.
    fn remember_audio_track(&self, aid: i64) {
        let tracks = self
            .inner
            .audio_tracks
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        let Some(track) = tracks.iter().find(|track| track.aid == aid) else {
            return;
        };
        *self
            .inner
            .audio_preference
            .lock()
            .unwrap_or_else(|p| p.into_inner()) = Some(AudioPreference {
            title: track
                .title
                .as_deref()
                .map(str::trim)
                .filter(|title| !title.is_empty())
                .map(str::to_string),
            language: track.language.clone(),
            stream_index: track.stream_index,
        });
    }

    pub fn set_subtitle_track(&self, index: Option<i64>) -> std::result::Result<PlayerSnapshot, String> {
        self.with_engine(|e| e.set_subtitle_track(index))?;
        self.emit_snapshot();
        self.inner.report_progress();
        Ok(self.snapshot())
    }

    /// Select an audio stream using Jellyfin's stream `Index` (as sent by
    /// Jellyfin remote commands and shown in session state).
    pub fn set_audio_stream_index(&self, stream_index: i32) -> std::result::Result<PlayerSnapshot, String> {
        if stream_index < 0 {
            return Ok(self.snapshot());
        }
        let maps = self
            .inner
            .track_maps
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone();
        let aid = match maps {
            Some(maps) => match maps.mpv_audio_track(stream_index) {
                Some(aid) => aid,
                // The stream does not exist in this media source: keep the
                // current/default track instead of disabling audio.
                None => return Ok(self.snapshot()),
            },
            None => stream_index as i64,
        };
        self.set_audio_track(Some(aid))
    }

    /// Select a subtitle stream using Jellyfin's stream `Index`; negative
    /// values disable subtitles.
    pub fn set_subtitle_stream_index(&self, stream_index: i32) -> std::result::Result<PlayerSnapshot, String> {
        if stream_index < 0 {
            return self.set_subtitle_track(None);
        }
        let maps = self
            .inner
            .track_maps
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone();
        let sid = match maps {
            Some(maps) => match maps.mpv_subtitle_track(stream_index) {
                Some(sid) => sid,
                // Unsupported stream on this device: keep the current/default.
                None => return Ok(self.snapshot()),
            },
            None => stream_index as i64,
        };
        self.set_subtitle_track(Some(sid))
    }

    pub fn set_repeat(&self, repeat: RepeatMode) -> std::result::Result<PlayerSnapshot, String> {
        {
            let mut q = self.inner.queue.lock().unwrap_or_else(|p| p.into_inner());
            q.set_repeat(repeat);
        }
        self.inner.schedule_preload_next();
        self.emit_snapshot();
        self.inner.report_progress();
        Ok(self.snapshot())
    }

    pub fn remove_queue_item(&self, uid: &str) -> std::result::Result<PlayerSnapshot, String> {
        let was_current = {
            let mut q = self.inner.queue.lock().unwrap_or_else(|p| p.into_inner());
            let current_uid = q.current().map(|c| c.uid.clone());
            let removed = q.remove(uid);
            if !removed {
                return Ok(self.snapshot());
            }
            current_uid.as_deref() == Some(uid)
        };
        if was_current {
            if self
                .inner
                .engine
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .is_some()
            {
                let _ = self.with_engine(|e| e.stop());
            }
            self.inner.reset_preload_state();
            self.inner.report_stopped();
        } else {
            self.inner.schedule_preload_next();
        }
        self.emit_snapshot();
        Ok(self.snapshot())
    }

    pub fn current_status(&self) -> PlayerStatus {
        self.inner
            .last_status
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }

    /// Most precise playback position available (engine status is updated on
    /// every observed `time-pos`, unlike UI snapshots throttled to 500 ms).
    pub fn live_position_ticks(&self) -> i64 {
        let engine_pos = {
            let guard = self
                .inner
                .engine
                .lock()
                .unwrap_or_else(|p| p.into_inner());
            guard.as_ref().map(|engine| engine.status().position_ticks)
        };
        engine_pos.unwrap_or_else(|| self.current_status().position_ticks)
    }

    pub fn current_item(&self) -> Option<QueueItem> {
        self.inner
            .queue
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .current()
            .cloned()
    }

    /// Shows or hides the native video surface. The cinema overlay shows it
    /// while open; outside cinema mode it stays hidden behind the opaque UI.
    pub fn set_video_surface_visible(&self, visible: bool) {
        if let Some(video) = &self.inner.video {
            video.set_visible(visible);
        }
    }

    /// Blur strength (0 = sharp, 1 = fully blurred) for the native video
    /// surface. Used before playback starts and animated to 0 on reveal.
    pub fn set_video_blur(&self, strength: f32, duration_ms: u64) {
        let strength = strength.clamp(0.0, 1.0);
        #[cfg(target_os = "android")]
        {
            let _ = crate::media3::set_video_blur(strength, duration_ms);
        }
        #[cfg(not(target_os = "android"))]
        {
            if let Some(video) = &self.inner.video {
                video.set_blur(strength, duration_ms);
            }
            let _ = duration_ms;
        }
    }

    /// Human-readable playback diagnostics: engine state, mpv logs, render counters.
    pub fn diagnostics(&self) -> String {
        let engine_diag = {
            let guard = self.inner.engine.lock().unwrap_or_else(|p| p.into_inner());
            guard.as_ref().and_then(|engine| engine.diagnostics())
        };
        let video_diag = crate::video::diagnostics();
        let mut status = self.current_status();
        status.path = None;
        format!(
            "engine={}\nstatus={}\nvideo={}\n{}",
            if engine_diag.is_some() { "running" } else { "not-started" },
            serde_json::to_string(&status).unwrap_or_default(),
            video_diag.unwrap_or_else(|| "n/a".into()),
            engine_diag.unwrap_or_default(),
        )
    }
}

impl PlayerInner {
    fn snapshot(&self) -> PlayerSnapshot {
        let queue = self.queue.lock().unwrap_or_else(|p| p.into_inner());
        PlayerSnapshot {
            status: self.last_status.lock().unwrap_or_else(|p| p.into_inner()).clone(),
            queue: queue.items().to_vec(),
            index: queue.index(),
            repeat: queue.repeat(),
            mpv_available: backend_available_with(&self.video),
            video_scaling: *self
                .video_scaling
                .lock()
                .unwrap_or_else(|p| p.into_inner()),
            audio_leveling: *self
                .audio_leveling
                .lock()
                .unwrap_or_else(|p| p.into_inner()),
            audio_tracks: self
                .audio_tracks
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .clone(),
            subtitle_tracks: self
                .subtitle_tracks
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .clone(),
            timeline_markers: self
                .timeline_markers
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .clone(),
            metrics: self
                .metrics
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .clone(),
        }
    }

    fn emit_metrics(&self) {
        let metrics = self
            .metrics
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone();
        let _ = self.app.emit("player://metrics", metrics);
    }

    fn current_play_method(&self) -> String {
        self.play_method
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
            .unwrap_or_else(|| "DirectPlay".into())
    }

    fn viewport_aspect(&self) -> Option<f64> {
        let window = self.app.get_webview_window("main")?;
        let size = window.inner_size().ok()?;
        if size.width == 0 || size.height == 0 {
            None
        } else {
            Some(size.width as f64 / size.height as f64)
        }
    }

    fn set_engine_next(&self, next: Option<NextMedia>) {
        let guard = self.engine.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(engine) = guard.as_ref() {
            if let Err(e) = engine.set_next(next) {
                tracing::debug!("engine set_next failed: {e}");
            }
        }
    }

    fn reset_preload_state(&self) {
        self.preload_generation.fetch_add(1, Ordering::SeqCst);
        *self.preloaded.lock().unwrap_or_else(|p| p.into_inner()) = None;
        *self
            .loaded_media_token
            .lock()
            .unwrap_or_else(|p| p.into_inner()) = None;
    }

    /// Resolve the item that will follow the current one and hand its stream
    /// URL to the native playlist engine, so Media3 buffers it while the
    /// current track is still playing.
    fn schedule_preload_next(self: &Arc<Self>) {
        let has_token = self
            .loaded_media_token
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .is_some();
        if !has_token {
            return;
        }
        let plan = {
            let q = self.queue.lock().unwrap_or_else(|p| p.into_inner());
            let Some(current_index) = q.index() else {
                return;
            };
            let Some(current) = q.current() else {
                return;
            };
            if !current.is_audio {
                None
            } else {
                next_after_end(&q).and_then(|(next_index, repeat_same)| {
                    let next_item = q.items().get(next_index)?.clone();
                    if !next_item.is_audio {
                        return None;
                    }
                    Some(PreloadPlan {
                        current_index,
                        current_uid: current.uid.clone(),
                        next_index,
                        next_uid: next_item.uid.clone(),
                        next_item,
                        repeat_same,
                    })
                })
            }
        };
        let mut pre = self.preloaded.lock().unwrap_or_else(|p| p.into_inner());
        if let (Some(existing), Some(plan)) = (pre.as_ref(), plan.as_ref()) {
            if existing.uid == plan.next_uid
                && existing.previous_uid == plan.current_uid
                && existing.repeat_same == plan.repeat_same
            {
                return;
            }
        }
        if pre.is_none() && plan.is_none() {
            return;
        }
        *pre = None;
        drop(pre);
        // Any previously appended playlist item is no longer the right next
        // track (queue changed, repeat mode changed, or no next exists).
        self.set_engine_next(None);
        let Some(plan) = plan else {
            self.preload_generation.fetch_add(1, Ordering::SeqCst);
            return;
        };
        let generation = self.preload_generation.fetch_add(1, Ordering::SeqCst) + 1;
        let Some(session) = self
            .active
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
        else {
            return;
        };
        let inner = Arc::clone(self);
        tauri::async_runtime::spawn(async move {
            inner.prepare_next(plan, session, generation).await;
        });
    }

    async fn prepare_next(self: &Arc<Self>, plan: PreloadPlan, session: ActiveSession, generation: u64) {
        let token = format!("{}#{}", plan.next_uid, generation);
        let prepared = if plan.repeat_same {
            let item = {
                let q = self.queue.lock().unwrap_or_else(|p| p.into_inner());
                q.current().cloned()
            };
            let Some(item) = item else {
                return;
            };
            if item.uid != plan.current_uid {
                return;
            }
            let Some(stream_url) = item.stream_url.clone() else {
                return;
            };
            PreparedItem {
                token: token.clone(),
                uid: plan.next_uid.clone(),
                previous_uid: plan.current_uid.clone(),
                repeat_same: true,
                stream_url,
                play_method: self.current_play_method(),
                audio_tracks: self
                    .audio_tracks
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .clone(),
                subtitle_tracks: self
                    .subtitle_tracks
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .clone(),
                track_maps: self
                    .track_maps
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .clone(),
                audio_codec: self
                    .metrics
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .audio_codec
                    .clone(),
                duration_ticks: item.duration_ticks,
            }
        } else {
            let info = match session
                .client
                .get_playback_info(&session.user_id, &plan.next_item.item_id)
                .await
            {
                Ok(info) => info,
                Err(e) => {
                    tracing::debug!("preload next PlaybackInfo failed: {e}");
                    return;
                }
            };
            if self.preload_generation.load(Ordering::SeqCst) != generation {
                return;
            }
            let media_source = info.media_sources.first().cloned();
            let play_method = if media_source
                .as_ref()
                .map(|source| source.supports_direct_play.unwrap_or(true))
                .unwrap_or(true)
            {
                "DirectPlay"
            } else if media_source
                .as_ref()
                .and_then(|source| source.supports_direct_stream)
                .unwrap_or(false)
            {
                "DirectStream"
            } else {
                "Transcoding"
            };
            let probe = BaseItemDto {
                id: plan.next_item.item_id.clone(),
                item_type: Some("Audio".to_string()),
                ..Default::default()
            };
            let url = match session.client.stream_url(&probe, media_source.as_ref()) {
                Ok(url) => url,
                Err(e) => {
                    tracing::debug!("preload next stream url failed: {e}");
                    return;
                }
            };
            let media_source_id = media_source.as_ref().and_then(|m| m.id.clone());
            let play_session_id = info.play_session_id.clone();
            let audio_tracks = media_source
                .as_ref()
                .map(audio_tracks_from_source)
                .unwrap_or_default();
            let subtitle_tracks = media_source
                .as_ref()
                .map(subtitle_tracks_from_source)
                .unwrap_or_default();
            let track_maps = media_source.as_ref().map(TrackMaps::from_media_source);
            let audio_codec = media_source.as_ref().and_then(|source| {
                source
                    .audio_streams()
                    .into_iter()
                    .find_map(|stream| stream.codec.clone())
            });
            let duration_ticks = media_source
                .as_ref()
                .and_then(|source| source.run_time_ticks)
                .unwrap_or(plan.next_item.duration_ticks);
            // Re-check that the queue still expects this exact next item, then
            // store the resolved stream fields on it for reporting.
            {
                let mut q = self.queue.lock().unwrap_or_else(|p| p.into_inner());
                if self.preload_generation.load(Ordering::SeqCst) != generation
                    || q.index() != Some(plan.current_index)
                    || q.current().map(|c| c.uid.as_str()) != Some(plan.current_uid.as_str())
                    || next_after_end(&q).map(|(idx, _)| idx) != Some(plan.next_index)
                {
                    return;
                }
                let Some(slot) = q.item_mut(plan.next_index) else {
                    return;
                };
                if slot.uid != plan.next_uid {
                    return;
                }
                slot.stream_url = Some(url.clone());
                slot.media_source_id = media_source_id;
                slot.play_session_id = play_session_id;
            }
            PreparedItem {
                token: token.clone(),
                uid: plan.next_uid.clone(),
                previous_uid: plan.current_uid.clone(),
                repeat_same: false,
                stream_url: url,
                play_method: play_method.to_string(),
                audio_tracks,
                subtitle_tracks,
                track_maps,
                audio_codec,
                duration_ticks,
            }
        };
        if self.preload_generation.load(Ordering::SeqCst) != generation {
            return;
        }
        if plan.repeat_same {
            let ok = {
                let q = self.queue.lock().unwrap_or_else(|p| p.into_inner());
                q.index() == Some(plan.current_index)
                    && q.current().map(|c| c.uid.as_str()) == Some(plan.current_uid.as_str())
            };
            if !ok {
                return;
            }
        }
        tracing::debug!(
            "preloaded next {} ({} #{})",
            plan.next_item.title,
            plan.next_uid,
            generation
        );
        *self.preloaded.lock().unwrap_or_else(|p| p.into_inner()) = Some(prepared.clone());
        let next = NextMedia {
            url: prepared.stream_url,
            media_id: prepared.token,
            title: Some(plan.next_item.title.clone()),
            subtitle: plan.next_item.subtitle.clone(),
        };
        self.set_engine_next(Some(next));
    }

    async fn advance_to_preloaded(self: &Arc<Self>, token: String) {
        let prepared = {
            let mut pre = self.preloaded.lock().unwrap_or_else(|p| p.into_inner());
            match pre.as_ref() {
                Some(item) if item.token == token => pre.take().expect("checked above"),
                _ => return,
            }
        };
        self.preload_generation.fetch_add(1, Ordering::SeqCst);
        let previous_item = {
            let mut q = self.queue.lock().unwrap_or_else(|p| p.into_inner());
            let Some(current_item) = q.current().cloned() else {
                return;
            };
            if current_item.uid != prepared.previous_uid {
                return;
            }
            if prepared.repeat_same {
                if current_item.uid != prepared.uid {
                    return;
                }
            } else {
                let Some((next_index, _)) = next_after_end(&q) else {
                    return;
                };
                if q.items().get(next_index).map(|i| i.uid.as_str()) != Some(prepared.uid.as_str()) {
                    return;
                }
                let advanced = q.advance().map(|i| i.uid.clone());
                if advanced.as_deref() != Some(prepared.uid.as_str()) {
                    return;
                }
            }
            Some(current_item)
        };
        *self
            .loaded_media_token
            .lock()
            .unwrap_or_else(|p| p.into_inner()) = Some(token);
        if let Some(prev) = previous_item {
            // Report stop before replacing the track maps / play method.
            self.report_stopped_for(Some(prev));
        }
        *self.track_maps.lock().unwrap_or_else(|p| p.into_inner()) = prepared.track_maps;
        *self.audio_tracks.lock().unwrap_or_else(|p| p.into_inner()) = prepared.audio_tracks;
        *self.subtitle_tracks.lock().unwrap_or_else(|p| p.into_inner()) =
            prepared.subtitle_tracks;
        *self.play_method.lock().unwrap_or_else(|p| p.into_inner()) =
            Some(prepared.play_method.clone());
        *self.video_aspect.lock().unwrap_or_else(|p| p.into_inner()) = None;
        *self
            .loaded_baseline_ticks
            .lock()
            .unwrap_or_else(|p| p.into_inner()) = None;
        self.first_progress_reported.store(false, Ordering::Relaxed);
        *self.last_error.lock().unwrap_or_else(|p| p.into_inner()) = None;
        self.timeline_generation.fetch_add(1, Ordering::SeqCst);
        self.timeline_markers
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clear();
        {
            let mut status = self.last_status.lock().unwrap_or_else(|p| p.into_inner());
            status.position_ticks = 0;
            status.duration_ticks = prepared.duration_ticks.max(0);
            status.buffered_ticks = 0;
            status.ended = false;
            status.seeking = false;
            status.stalled = false;
        }
        let (item_id, title) = {
            let q = self.queue.lock().unwrap_or_else(|p| p.into_inner());
            let current = q.current();
            (
                current.map(|c| c.item_id.clone()),
                current.map(|c| c.title.clone()),
            )
        };
        {
            let mut metrics = self.metrics.lock().unwrap_or_else(|p| p.into_inner());
            let last_play_method = metrics.last_play_method.clone();
            let last_startup_ms = metrics.last_startup_ms;
            *metrics = PlayerMetrics {
                active: true,
                item_id,
                title,
                play_method: Some(prepared.play_method.clone()),
                audio_codec: prepared.audio_codec.clone(),
                last_play_method,
                last_startup_ms,
                ..Default::default()
            };
        }
        *self.load_timing.lock().unwrap_or_else(|p| p.into_inner()) = Some(LoadTiming {
            started: Instant::now(),
            frames_before: crate::video::frames_presented(),
            is_video: false,
            first_frame_recorded: false,
            audio_recorded: false,
            completed: false,
        });
        self.report_start();
        self.emit_metrics();
        let snapshot = self.snapshot();
        let _ = self.app.emit("player://status", snapshot);
        self.schedule_preload_next();
    }

    fn handle_event(self: &Arc<Self>, event: PlayerEvent) {
        match event {
            PlayerEvent::Status(status) => {
                let loaded = status.loaded && !status.idle;
                let playback_advanced = if loaded {
                    let mut baseline = self
                        .loaded_baseline_ticks
                        .lock()
                        .unwrap_or_else(|p| p.into_inner());
                    match *baseline {
                        None => {
                            // First loaded report: remember where mpv actually
                            // landed (seek start can differ from the request).
                            *baseline = Some(status.position_ticks);
                            false
                        }
                        Some(start) => {
                            !status.paused && status.position_ticks > start + 50_000
                        }
                    }
                } else {
                    false
                };
                // Update startup metrics on the first real frame/advance.
                let mut metrics_changed = false;
                if loaded {
                    let frames_now = crate::video::frames_presented();
                    let mut timing = self
                        .load_timing
                        .lock()
                        .unwrap_or_else(|p| p.into_inner());
                    if let Some(t) = timing.as_mut() {
                        let elapsed_ms = t.started.elapsed().as_millis() as u64;
                        let mut metrics = self
                            .metrics
                            .lock()
                            .unwrap_or_else(|p| p.into_inner());
                        if !status.paused
                            && !t.first_frame_recorded
                            && (frames_now > t.frames_before
                                || (!t.is_video && playback_advanced))
                        {
                            if t.is_video {
                                t.first_frame_recorded = true;
                                metrics.play_to_first_frame_ms = Some(elapsed_ms);
                                metrics_changed = true;
                            }
                        }
                        if playback_advanced {
                            if !t.audio_recorded {
                                t.audio_recorded = true;
                                metrics.play_to_audio_ms = Some(elapsed_ms);
                                metrics_changed = true;
                            }
                            if t.is_video && !t.first_frame_recorded {
                                // Fallback for platforms without a frame counter.
                                t.first_frame_recorded = true;
                                metrics.play_to_first_frame_ms = Some(elapsed_ms);
                                metrics_changed = true;
                            }
                            if !t.completed {
                                t.completed = true;
                                metrics.total_startup_ms = Some(elapsed_ms);
                                metrics.last_play_method = metrics.play_method.clone();
                                metrics.last_startup_ms = Some(elapsed_ms);
                                metrics.active = true;
                                metrics_changed = true;
                                tracing::info!(
                                    "player metrics: {} {} info={}ms load={}ms first_frame={}ms audio={}ms total={}ms ({} {} {})",
                                    metrics.title.as_deref().unwrap_or("?"),
                                    metrics.play_method.as_deref().unwrap_or("?"),
                                    metrics.play_to_info_ms.unwrap_or(0),
                                    metrics
                                        .info_to_load_ms
                                        .map(|v| v + metrics.load_call_ms.unwrap_or(0))
                                        .unwrap_or(0),
                                    metrics.play_to_first_frame_ms.unwrap_or(0),
                                    metrics.play_to_audio_ms.unwrap_or(0),
                                    elapsed_ms,
                                    metrics.resolution.as_deref().unwrap_or("-"),
                                    metrics.video_codec.as_deref().unwrap_or("-"),
                                    metrics.audio_codec.as_deref().unwrap_or("-"),
                                );
                            }
                        }
                    }
                }
                if metrics_changed {
                    self.emit_metrics();
                }
                *self.last_status.lock().unwrap_or_else(|p| p.into_inner()) = status;
                let snapshot = self.snapshot();
                let _ = self.app.emit("player://status", snapshot);
                if loaded {
                    // The moment playback really starts, report progress right
                    // away so a sending client can confirm the hand-off via
                    // Jellyfin /Sessions without waiting for the next periodic
                    // report.
                    if playback_advanced
                        && !self
                            .first_progress_reported
                            .swap(true, Ordering::Relaxed)
                    {
                        self.report_progress();
                    } else {
                        self.report_progress_if_due();
                    }
                }
            }
            PlayerEvent::TrackChanged(token) => {
                let is_loaded = self
                    .loaded_media_token
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .as_deref()
                    == Some(token.as_str());
                if is_loaded {
                    return;
                }
                let matches_preloaded = self
                    .preloaded
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .as_ref()
                    .map(|item| item.token == token)
                    .unwrap_or(false);
                if !matches_preloaded {
                    return;
                }
                if self.advancing.swap(true, Ordering::SeqCst) {
                    return;
                }
                let inner = Arc::clone(self);
                tauri::async_runtime::spawn(async move {
                    inner.advance_to_preloaded(token).await;
                    inner.advancing.store(false, Ordering::SeqCst);
                });
            }
            PlayerEvent::Ended => {
                if self.advancing.swap(true, Ordering::SeqCst) {
                    return;
                }
                let inner = Arc::clone(self);
                tauri::async_runtime::spawn(async move {
                    inner.advance_after_end().await;
                    inner.advancing.store(false, Ordering::SeqCst);
                });
            }
            PlayerEvent::Error(message) => {
                *self
                    .last_error
                    .lock()
                    .unwrap_or_else(|p| p.into_inner()) = Some(message.clone());
                {
                    let mut metrics = self
                        .metrics
                        .lock()
                        .unwrap_or_else(|p| p.into_inner());
                    metrics.active = false;
                    metrics.failed = true;
                    metrics.error = Some(message.clone());
                }
                *self
                    .load_timing
                    .lock()
                    .unwrap_or_else(|p| p.into_inner()) = None;
                self.emit_metrics();
                let _ = self.app.emit("player://error", message);
            }
        }
    }

    async fn advance_after_end(self: &Arc<Self>) {
        let (previous_item, has_next) = {
            let mut q = self.queue.lock().unwrap_or_else(|p| p.into_inner());
            let previous = q.current().cloned();
            let advanced = q.advance().is_some();
            (previous, advanced)
        };
        if has_next {
            if let Some(prev) = previous_item {
                self.report_stopped_for(Some(prev));
            }
            let service = PlayerService {
                inner: Arc::clone(self),
            };
            if let Err(e) = service.load_current(None, false).await {
                tracing::warn!("auto-advance failed: {e}");
                let _ = self.app.emit("player://error", e);
            }
        } else {
            self.report_stopped_for(previous_item);
            let snapshot = self.snapshot();
            let _ = self.app.emit("player://status", snapshot);
        }
    }

    fn stream_track_indices(&self, status: &PlayerStatus) -> (Option<i32>, Option<i32>) {
        let maps = self
            .track_maps
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone();
        match maps {
            Some(maps) => (
                maps.audio_stream_index(status.audio_track),
                maps.subtitle_stream_index(status.subtitle_track),
            ),
            None => (
                status.audio_track.map(|v| v as i32),
                status.subtitle_track.map(|v| v as i32),
            ),
        }
    }

    fn repeat_mode_wire(queue: &Queue) -> Option<String> {
        Some(
            match queue.repeat() {
                RepeatMode::Off => "RepeatNone",
                RepeatMode::All => "RepeatAll",
                RepeatMode::One => "RepeatOne",
            }
            .to_string(),
        )
    }

    fn report_start(&self) {
        let (Some(item), Some(repeat_mode)) = ({
            let q = self.queue.lock().unwrap_or_else(|p| p.into_inner());
            (q.current().cloned(), Self::repeat_mode_wire(&q))
        }) else {
            return;
        };
        let Some(session) = self
            .active
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
        else {
            return;
        };
        let status = self
            .last_status
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone();
        let (audio_stream_index, subtitle_stream_index) = self.stream_track_indices(&status);
        let info = PlaybackStartInfo {
            can_seek: true,
            item_id: Some(item.item_id.clone()),
            media_source_id: item.media_source_id.clone(),
            audio_stream_index,
            subtitle_stream_index,
            is_paused: status.paused,
            is_muted: status.muted,
            position_ticks: Some(status.position_ticks),
            volume_level: Some(status.volume.clamp(0.0, 100.0).round() as i32),
            play_method: Some(self.current_play_method()),
            play_session_id: item.play_session_id.clone(),
            repeat_mode: Some(repeat_mode),
            item: None,
        };
        let client = session.client.clone();
        *self.last_report.lock().unwrap_or_else(|p| p.into_inner()) = Instant::now();
        tauri::async_runtime::spawn(async move {
            if let Err(e) = client.report_playback_start(&info).await {
                tracing::debug!("playback start report failed: {e}");
            }
        });
    }

    fn build_progress_info(&self, paused_override: Option<bool>) -> Option<(ActiveSession, PlaybackProgressInfo, Option<String>)> {
        let (item, repeat_mode) = {
            let q = self.queue.lock().unwrap_or_else(|p| p.into_inner());
            (q.current().cloned()?, Self::repeat_mode_wire(&q))
        };
        if item.play_session_id.as_deref().unwrap_or("").is_empty() {
            return None;
        }
        let session = self.active.read().unwrap_or_else(|p| p.into_inner()).clone()?;
        let status = self.last_status.lock().unwrap_or_else(|p| p.into_inner()).clone();
        let (audio_stream_index, subtitle_stream_index) = self.stream_track_indices(&status);
        let info = PlaybackProgressInfo {
            can_seek: true,
            item_id: Some(item.item_id.clone()),
            media_source_id: item.media_source_id.clone(),
            audio_stream_index,
            subtitle_stream_index,
            is_paused: paused_override.unwrap_or(status.paused),
            is_muted: status.muted,
            position_ticks: Some(status.position_ticks),
            volume_level: Some(status.volume.clamp(0.0, 100.0).round() as i32),
            play_method: Some(self.current_play_method()),
            play_session_id: item.play_session_id.clone(),
            repeat_mode,
            failed: None,
        };
        Some((session, info, None))
    }

    fn report_progress_if_due(&self) {
        let due = self
            .last_report
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .elapsed()
            >= Duration::from_secs(3);
        if !due {
            return;
        }
        self.report_progress();
    }

    fn report_progress(&self) {
        let Some((session, info, _)) = self.build_progress_info(None) else {
            return;
        };
        *self.last_report.lock().unwrap_or_else(|p| p.into_inner()) = Instant::now();
        tauri::async_runtime::spawn(async move {
            if let Err(e) = session.client.report_playback_progress(&info).await {
                tracing::debug!("playback progress report failed: {e}");
            }
        });
    }

    /// Report Stopped. Uses the last known item from the queue plus an optional
    /// explicit queue item (callers that cleared the queue should pass it in).
    fn report_stopped(&self) {
        self.report_stopped_for(None);
    }

    fn report_stopped_for(&self, item: Option<QueueItem>) {
        let item = match item {
            Some(item) => Some(item),
            None => self.queue.lock().unwrap_or_else(|p| p.into_inner()).current().cloned(),
        };
        let Some(item) = item else {
            return;
        };
        let Some(session) = self.active.read().unwrap_or_else(|p| p.into_inner()).clone() else {
            return;
        };
        let status = self.last_status.lock().unwrap_or_else(|p| p.into_inner()).clone();
        let (audio_stream_index, subtitle_stream_index) = self.stream_track_indices(&status);
        let repeat_mode = {
            let q = self.queue.lock().unwrap_or_else(|p| p.into_inner());
            Self::repeat_mode_wire(&q)
        };
        let info = PlaybackProgressInfo {
            can_seek: true,
            item_id: Some(item.item_id.clone()),
            media_source_id: item.media_source_id.clone(),
            audio_stream_index,
            subtitle_stream_index,
            is_paused: status.paused,
            is_muted: status.muted,
            position_ticks: Some(status.position_ticks),
            volume_level: Some(status.volume.clamp(0.0, 100.0).round() as i32),
            play_method: Some(self.current_play_method()),
            play_session_id: item.play_session_id.clone(),
            repeat_mode,
            failed: None,
        };
        tauri::async_runtime::spawn(async move {
            if let Err(e) = session.client.report_playback_stopped(&info).await {
                tracing::debug!("playback stop report failed: {e}");
            }
        });
    }
}

/// Automatic scaling fills the surface only when the video is wider than the
/// surface (i.e. it would be letterboxed) and cropping the overflowing side
/// edges loses at most this fraction of the picture width. Narrower content
/// (e.g. 4:3) stays in `Fit` so faces aren't cropped at the top/bottom.
const AUTO_FILL_MAX_CROP: f64 = 0.18;

fn auto_should_fill(content_aspect: f64, viewport_aspect: f64) -> bool {
    if content_aspect <= 0.0
        || viewport_aspect <= 0.0
        || content_aspect <= viewport_aspect
    {
        return false;
    }
    let crop = 1.0 - viewport_aspect / content_aspect;
    crop <= AUTO_FILL_MAX_CROP
}

/// Selects the native engine: embedded libmpv with a render context on macOS
/// when the native video layer is attached and libmpv is bundled/present;
/// otherwise the external mpv process engine.
fn create_engine(
    callback: Arc<dyn Fn(PlayerEvent) + Send + Sync>,
    video: Option<Arc<VideoController>>,
) -> Box<dyn PlayerEngine> {
    #[cfg(target_os = "android")]
    {
        let _ = video;
        if crate::media3::is_available() {
            return Box::new(crate::media3::Media3Engine::new(callback));
        }
        return Box::new(MpvEngine::new(callback));
    }
    #[cfg(not(target_os = "android"))]
    {
        #[cfg(any(target_os = "macos", target_os = "windows"))]
        {
            if let Some(video) = video {
                if vesper_playback::libmpv::find_libmpv().is_some() {
                    let factory: vesper_playback::CoreFactory = Arc::new(move || video.create_core());
                    let engine = vesper_playback::LibMpvEngine::new(callback, factory)
                        .with_frame_counter(crate::video::frames_presented);
                    return Box::new(engine);
                }
            }
        }
        let _ = video;
        Box::new(MpvEngine::new(callback))
    }
}

fn backend_available_with(video: &Option<Arc<VideoController>>) -> bool {
    #[cfg(target_os = "android")]
    {
        let _ = video;
        return crate::media3::is_available();
    }
    #[cfg(not(target_os = "android"))]
    {
        #[cfg(any(target_os = "macos", target_os = "windows"))]
        {
            if video.is_some() && vesper_playback::libmpv::find_libmpv().is_some() {
                return true;
            }
        }
        let _ = video;
        vesper_playback::mpv::find_mpv().is_some()
    }
}

fn backend_source_with(video: &Option<Arc<VideoController>>) -> Option<String> {
    #[cfg(target_os = "android")]
    {
        let _ = video;
        return crate::media3::is_available()
            .then(|| "Media3/ExoPlayer (Android)".to_string());
    }
    #[cfg(not(target_os = "android"))]
    {
        #[cfg(any(target_os = "macos", target_os = "windows"))]
        {
            if video.is_some() {
                if let Some(source) = vesper_playback::libmpv::libmpv_source() {
                    return Some(source);
                }
            }
        }
        let _ = video;
        vesper_playback::mpv::mpv_source()
    }
}

pub fn queue_item_from_dto(item: &BaseItemDto) -> QueueItem {
    let mut q = QueueItem::new(item.id.clone(), item.title().to_string());
    q.item_type = item.item_type().to_string();
    q.is_audio = item.is_audio();
    q.duration_ticks = item.run_time_ticks.unwrap_or(0);
    let subtitle = if item.is_audio() {
        let artist = item.artist_line();
        if artist.is_empty() {
            item.album.clone()
        } else {
            Some(artist)
        }
    } else if let (Some(series), Some(idx), Some(total)) = (
        item.series_name.clone(),
        item.parent_index_number,
        item.index_number,
    ) {
        Some(format!("{series} · S{idx:02}E{total:02}"))
    } else {
        item.series_name.clone().or_else(|| item.production_year.map(|y| y.to_string()))
    };
    q.subtitle = subtitle;
    q.image_item_id = Some(item.id.clone());
    q.image_tag = item.primary_tag().map(str::to_string);
    q.album = item.album.clone();
    let artist_line = item.artist_line();
    q.artists = if artist_line.is_empty() { None } else { Some(artist_line) };
    q
}

async fn fetch_items(session: &ActiveSession, ids: &[String]) -> Vec<BaseItemDto> {
    let results: Vec<(String, Result<BaseItemDto, VesperError>)> = stream::iter(ids.iter().cloned())
        .map(|id| {
            let client = session.client.clone();
            let user_id = session.user_id.clone();
            async move {
                let res = client.get_item(&user_id, &id).await;
                (id, res)
            }
        })
        .buffer_unordered(6)
        .collect()
        .await;
    let mut map: std::collections::HashMap<String, BaseItemDto> = std::collections::HashMap::new();
    for (id, res) in results {
        match res {
            Ok(item) => {
                map.insert(id, item);
            }
            Err(e) => tracing::debug!("failed to load queue item {id}: {e}"),
        }
    }
    ids.iter().filter_map(|id| map.remove(id)).collect()
}

fn shuffle_ids(ids: &mut [String]) {
    // Deterministic-enough Fisher-Yates using UUID bytes as entropy.
    let mut seed_bytes = [0u8; 16];
    for chunk in seed_bytes.chunks_mut(16) {
        let u = uuid::Uuid::new_v4();
        chunk.copy_from_slice(&u.as_bytes()[..chunk.len()]);
    }
    let mut state = u64::from_le_bytes(seed_bytes[..8].try_into().unwrap()) | 1;
    for i in (1..ids.len()).rev() {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        let j = (state as usize) % (i + 1);
        ids.swap(i, j);
    }
}

#[cfg(test)]
mod scaling_tests {
    use super::auto_should_fill;

    #[test]
    fn auto_fills_16_9_on_16_10_with_small_crop() {
        assert!(auto_should_fill(16.0 / 9.0, 16.0 / 10.0));
        assert!(auto_should_fill(1.85, 1.538));
    }

    #[test]
    fn auto_fits_when_crop_is_large() {
        assert!(!auto_should_fill(2.0, 1.538));
        assert!(!auto_should_fill(2.39, 1.538));
        assert!(!auto_should_fill(2.39, 16.0 / 9.0));
    }

    #[test]
    fn auto_fills_modest_crop_on_wide_screens() {
        assert!(auto_should_fill(2.0, 16.0 / 9.0));
    }

    #[test]
    fn auto_keeps_narrower_content_fit() {
        assert!(!auto_should_fill(4.0 / 3.0, 16.0 / 10.0));
        assert!(!auto_should_fill(1.538, 1.538));
    }

    #[test]
    fn auto_ignores_invalid_aspects() {
        assert!(!auto_should_fill(0.0, 1.5));
        assert!(!auto_should_fill(1.7, 0.0));
        assert!(!auto_should_fill(-1.0, 1.5));
    }

    fn source_with_audio() -> vesper_jellyfin::MediaSourceInfo {
        use vesper_jellyfin::{MediaSourceInfo, MediaStream};
        let audio = |index, title: Option<&str>, lang: &str, default: bool| MediaStream {
            index,
            stream_type: Some("Audio".into()),
            title: title.map(str::to_string),
            language: Some(lang.into()),
            codec: Some("eac3".into()),
            is_default: Some(default),
            ..Default::default()
        };
        MediaSourceInfo {
            media_streams: vec![
                MediaStream {
                    index: 0,
                    stream_type: Some("Video".into()),
                    ..Default::default()
                },
                audio(4, Some("TVShows"), "rus", false),
                audio(1, Some("HDRezka Studio"), "rus", true),
                audio(3, Some("LostFilm"), "rus", false),
                audio(6, None, "eng", false),
            ],
            ..Default::default()
        }
    }

    #[test]
    fn audio_tracks_follow_jellyfin_index_order() {
        let tracks = super::audio_tracks_from_source(&source_with_audio());
        let summary: Vec<(i64, i32, Option<&str>)> = tracks
            .iter()
            .map(|t| (t.aid, t.stream_index, t.title.as_deref()))
            .collect();
        assert_eq!(
            summary,
            vec![
                (1, 1, Some("HDRezka Studio")),
                (2, 3, Some("LostFilm")),
                (3, 4, Some("TVShows")),
                (4, 6, None),
            ]
        );
        assert!(tracks[0].is_default);
        assert_eq!(tracks[0].language.as_deref(), Some("rus"));
    }

    #[test]
    fn preferred_voiceover_is_remepped_by_title_or_track_shape() {
        let tracks = super::audio_tracks_from_source(&source_with_audio());
        let by_title = super::AudioPreference {
            title: Some("lostfilm".into()),
            language: Some("rus".into()),
            stream_index: 99,
        };
        assert_eq!(super::pick_preferred_audio_track(&tracks, &by_title), Some(2));

        let untitled = super::AudioPreference {
            title: None,
            language: Some("eng".into()),
            stream_index: 6,
        };
        assert_eq!(super::pick_preferred_audio_track(&tracks, &untitled), Some(4));

        let missing = super::AudioPreference {
            title: Some("Кубик в Кубе".into()),
            language: Some("rus".into()),
            stream_index: 2,
        };
        assert_eq!(super::pick_preferred_audio_track(&tracks, &missing), None);
    }

    #[test]
    fn classifies_chapter_names_for_intro_outro_recap_preview() {
        use super::marker_kind_from_chapter_name as kind;
        assert_eq!(kind("Studio Logo"), Some(super::TimelineMarkerKind::Intro));
        assert_eq!(kind("Title Sequence"), Some(super::TimelineMarkerKind::Intro));
        assert_eq!(kind("Opening Credits"), Some(super::TimelineMarkerKind::Intro));
        assert_eq!(kind("Opening Titles"), Some(super::TimelineMarkerKind::Intro));
        assert_eq!(kind("End Credits"), Some(super::TimelineMarkerKind::Outro));
        assert_eq!(kind("closing credits"), Some(super::TimelineMarkerKind::Outro));
        assert_eq!(kind("Финальные титры"), Some(super::TimelineMarkerKind::Outro));
        assert_eq!(kind("Previously On"), Some(super::TimelineMarkerKind::Recap));
        assert_eq!(kind("Next on"), Some(super::TimelineMarkerKind::Preview));
        assert_eq!(kind("Next Episode Preview"), Some(super::TimelineMarkerKind::Preview));
        assert_eq!(kind("Commercial Break"), Some(super::TimelineMarkerKind::Commercial));
        assert_eq!(kind("Scene 12"), None);
        assert_eq!(kind("Chapter 03"), None);
    }

    #[test]
    fn builds_chapter_markers_with_next_chapter_end_and_duration_clamp() {
        use vesper_jellyfin::ChapterInfo;
        let ch = |ticks: i64, name: &str| ChapterInfo {
            start_position_ticks: ticks,
            name: Some(name.into()),
            ..Default::default()
        };
        let chapters = vec![
            ch(0, "Studio Logo"),
            ch(90_000_000, "Previously On"),
            ch(700_000_000, "Studio Logo"),
            ch(810_000_000, "Scene 4"),
            ch(4_260_000_000, "Title Sequence"),
            ch(4_340_000_000, "Scene 7"),
            ch(30_570_000_000, "End Credits"),
            ch(30_570_000_000, "Scene 35"),
        ];
        // Duplicate start chapter should not create a zero-length marker.
        let markers = super::markers_from_chapters(&chapters, 34_200_000_000);
        let summary: Vec<(super::TimelineMarkerKind, i64, i64, Option<&str>)> = markers
            .iter()
            .map(|m| {
                (
                    m.kind,
                    m.start_ticks / 10_000_000,
                    m.end_ticks / 10_000_000,
                    m.label.as_deref(),
                )
            })
            .collect();
        assert_eq!(
            summary,
            vec![
                (super::TimelineMarkerKind::Intro, 0, 9, Some("Studio Logo")),
                (super::TimelineMarkerKind::Recap, 9, 70, Some("Previously On")),
                (super::TimelineMarkerKind::Intro, 70, 81, Some("Studio Logo")),
                (super::TimelineMarkerKind::Intro, 426, 434, Some("Title Sequence")),
                (super::TimelineMarkerKind::Outro, 3057, 3420, Some("End Credits")),
            ]
        );
    }

    #[test]
    fn maps_media_segments_and_ignores_unknown_or_invalid() {
        use vesper_jellyfin::MediaSegmentDto;
        let seg = |kind: &str, start: i64, end: i64| MediaSegmentDto {
            segment_type: Some(kind.into()),
            start_ticks: start,
            end_ticks: end,
            ..Default::default()
        };
        let segments = vec![
            seg("Intro", 100, 200),
            seg("Unknown", 300, 400),
            seg("Outro", 900, 1200),
            seg("Recap", 500, 500),
            seg("Preview", -50, 50),
        ];
        let markers = super::markers_from_segments(&segments, 1000);
        let summary: Vec<(super::TimelineMarkerKind, i64, i64)> = markers
            .iter()
            .map(|m| (m.kind, m.start_ticks, m.end_ticks))
            .collect();
        assert_eq!(
            summary,
            vec![
                (super::TimelineMarkerKind::Preview, 0, 50),
                (super::TimelineMarkerKind::Intro, 100, 200),
                (super::TimelineMarkerKind::Outro, 900, 1000),
            ]
        );
    }
}
