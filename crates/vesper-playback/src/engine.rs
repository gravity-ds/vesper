use serde::{Deserialize, Serialize};
use vesper_core::Result;

/// Complete playback state reported to the UI and to remote peers.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct PlayerStatus {
    pub loaded: bool,
    pub idle: bool,
    /// Local engine path/URL; never serialize it because the stream URL carries the token.
    #[serde(skip_serializing)]
    pub path: Option<String>,
    pub title: Option<String>,
    pub position_ticks: i64,
    pub duration_ticks: i64,
    /// Position up to which the current item is buffered locally (ticks).
    pub buffered_ticks: i64,
    pub paused: bool,
    pub buffering: bool,
    /// True while a seek is in flight; the position is pinned to the target
    /// and stale time-pos updates from before the seek are ignored.
    pub seeking: bool,
    /// Set by the playback watchdog when position is not advancing although
    /// the player believes it is playing (stalled load/stream/renderer).
    pub stalled: bool,
    pub volume: f64,
    pub muted: bool,
    pub fullscreen: bool,
    pub speed: f64,
    pub audio_track: Option<i64>,
    pub subtitle_track: Option<i64>,
    pub ended: bool,
}

impl Default for PlayerStatus {
    fn default() -> Self {
        Self {
            loaded: false,
            idle: true,
            path: None,
            title: None,
            position_ticks: 0,
            duration_ticks: 0,
            buffered_ticks: 0,
            paused: false,
            buffering: false,
            seeking: false,
            stalled: false,
            volume: 100.0,
            muted: false,
            fullscreen: false,
            speed: 1.0,
            audio_track: None,
            subtitle_track: None,
            ended: false,
        }
    }
}

/// How a video frame is fitted into the video surface.
///
/// * `Fit` — contain: the whole picture is visible (letterbox / pillarbox).
/// * `Fill` — cover: the picture fills the surface, cropping overflowing edges.
/// * `Auto` — fill only when the content is wider than the surface and the
///   required crop is small; otherwise behave like `Fit`.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub enum VideoScalingMode {
    Fit,
    Fill,
    #[default]
    Auto,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub enum AudioLevelingMode {
    #[default]
    Off,
    Comfort,
    Night,
}

impl AudioLevelingMode {
    pub fn is_enabled(self) -> bool {
        !matches!(self, Self::Off)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Comfort => "comfort",
            Self::Night => "night",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct LoadOptions {
    /// Start position in Jellyfin ticks.
    #[serde(default)]
    pub start_position_ticks: i64,
    #[serde(default)]
    pub paused: bool,
    #[serde(default)]
    pub audio_only: bool,
    /// e.g. `"Russian"` for `--alang`.
    #[serde(default)]
    pub audio_lang: Option<String>,
    /// e.g. `"Russian"` for `--slang`.
    #[serde(default)]
    pub subtitle_lang: Option<String>,
    /// Preferred mpv audio track id (`aid`) selected when the file loads.
    #[serde(default)]
    pub audio_track: Option<i64>,
    /// Engine-side token identifying the current item in a native playlist.
    #[serde(default)]
    pub media_id: Option<String>,
    /// Title for the Android media notification / system media controls.
    #[serde(default)]
    pub title: Option<String>,
    /// Subtitle / artist line for the Android media notification.
    #[serde(default)]
    pub subtitle: Option<String>,
}

/// Next item appended to a native playlist (Android Media3) for gapless
/// playback and pre-buffering while the current item is still playing.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NextMedia {
    pub url: String,
    /// Unique per-preload token reported back by the engine's status poll.
    pub media_id: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub subtitle: Option<String>,
}

#[derive(Debug, Clone)]
pub enum PlayerEvent {
    Status(PlayerStatus),
    /// The native playlist switched its current media item (media_id token).
    TrackChanged(String),
    Ended,
    Error(String),
}

/// Engine abstraction: mpv on desktop, Media3 on Android (later).
pub trait PlayerEngine: Send + Sync {
    fn load(&self, url: &str, options: LoadOptions) -> Result<()>;
    fn play(&self) -> Result<()>;
    fn pause(&self) -> Result<()>;
    fn toggle_pause(&self) -> Result<()>;
    fn seek(&self, position_ticks: i64) -> Result<()>;
    fn stop(&self) -> Result<()>;
    fn set_volume(&self, volume: f64) -> Result<()>;
    fn set_muted(&self, muted: bool) -> Result<()>;
    fn set_audio_track(&self, index: Option<i64>) -> Result<()>;
    fn set_subtitle_track(&self, index: Option<i64>) -> Result<()>;
    fn set_fullscreen(&self, fullscreen: bool) -> Result<()>;
    fn set_speed(&self, speed: f64) -> Result<()>;
    /// `true` crops overflowing edges to fill the surface (`panscan=1`);
    /// `false` keeps the whole picture visible (`panscan=0`).
    fn set_video_fill(&self, fill: bool) -> Result<()>;
    /// Enable/disable night-mode audio leveling. Engines remember the mode and
    /// apply it on the next load even if called before playback starts.
    fn set_audio_leveling(&self, _mode: AudioLevelingMode) -> Result<()> {
        Ok(())
    }
    /// Replace the preloaded next item of a native playlist engine (`None`
    /// clears it). Engines without playlist preloading ignore this.
    fn set_next(&self, _next: Option<NextMedia>) -> Result<()> {
        Ok(())
    }
    fn status(&self) -> PlayerStatus;
    fn is_available(&self) -> bool;
    /// Optional backend diagnostics (mpv log tail, versions, render counters).
    fn diagnostics(&self) -> Option<String> {
        None
    }
}
