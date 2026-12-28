//! Android playback engine backed by the native Media3/ExoPlayer plugin.
//!
//! Rust still owns the queue, Jellyfin PlaybackInfo/reports, SyncPlay and the
//! seamless hand-off protocol. `VesperMediaPlugin` (Kotlin) owns decoding and
//! rendering behind the transparent WebView and exposes a small command
//! contract. The engine polls the plugin's status on a background thread so
//! the synchronous `PlayerEngine` trait and `PlayerEvent` stream stay the same
//! as on desktop (mpv/libmpv).

#![cfg(target_os = "android")]

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tauri::plugin::{Builder as PluginBuilder, PluginHandle, TauriPlugin};
use tauri::Wry;
use vesper_core::{Result, VesperError};
use vesper_playback::{
    AudioLevelingMode, LoadOptions, NextMedia, PlayerEngine, PlayerEvent, PlayerStatus,
};

static HANDLE: OnceLock<Mutex<Option<PluginHandle<Wry>>>> = OnceLock::new();

/// Registers the Kotlin `VesperMediaPlugin` (Media3/ExoPlayer bridge).
pub fn init() -> TauriPlugin<Wry> {
    PluginBuilder::<Wry>::new("vesper-media")
        .setup(|_app, api| {
            let handle = api.register_android_plugin("ru.vesper.client", "VesperMediaPlugin")?;
            *HANDLE
                .get_or_init(|| Mutex::new(None))
                .lock()
                .unwrap_or_else(|p| p.into_inner()) = Some(handle);
            Ok(())
        })
        .build()
}

pub fn is_available() -> bool {
    HANDLE
        .get()
        .and_then(|m| m.lock().ok())
        .map(|g| g.is_some())
        .unwrap_or(false)
}

/// Closes the Android activity (hardware Back on the home/setup screen).
pub fn exit_app() -> Result<()> {
    let _: serde_json::Value = call("exitApp", serde_json::json!({}))?;
    Ok(())
}

/// Hides/shows Android system bars while the fullscreen video overlay is open.
pub fn set_immersive(hidden: bool) -> Result<()> {
    let _: serde_json::Value = call("setImmersive", serde_json::json!({ "hidden": hidden }))?;
    Ok(())
}

/// Sets the Android status bar tint and light/dark icon appearance.
pub fn set_system_bars(color: Option<&str>, dark_icons: bool) -> Result<()> {
    let _: serde_json::Value = call(
        "setSystemBars",
        serde_json::json!({ "color": color, "darkIcons": dark_icons }),
    )?;
    Ok(())
}

/// Blurs or unblurs the native video surface (RenderEffect on Android 12+).
pub fn set_video_blur(strength: f32, duration_ms: u64) -> Result<()> {
    let _: serde_json::Value = call(
        "setVideoBlur",
        serde_json::json!({
            "strength": strength.clamp(0.0, 1.0),
            "durationMs": duration_ms,
        }),
    )?;
    Ok(())
}

fn handle() -> Result<PluginHandle<Wry>> {
    HANDLE
        .get()
        .and_then(|m| m.lock().ok())
        .and_then(|g| g.clone())
        .ok_or_else(|| VesperError::NotConfigured("Android Media3 plugin is not registered".into()))
}

fn call<T: serde::de::DeserializeOwned>(
    command: &str,
    payload: impl Serialize,
) -> Result<T> {
    let handle = handle()?;
    handle
        .run_mobile_plugin::<T>(command, payload)
        .map_err(|e| VesperError::Player(format!("Media3 {command} failed: {e}")))
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct NativeStatus {
    loaded: bool,
    idle: bool,
    paused: bool,
    buffering: bool,
    ended: bool,
    position_ticks: i64,
    duration_ticks: i64,
    audio_track: Option<i64>,
    subtitle_track: Option<i64>,
    volume: Option<f64>,
    muted: Option<bool>,
    media_id: Option<String>,
    buffered_ticks: Option<i64>,
    error: Option<String>,
}

pub struct Media3Engine {
    callback: Arc<dyn Fn(PlayerEvent) + Send + Sync>,
    state: Arc<Mutex<PlayerStatus>>,
    stop_polling: Arc<AtomicBool>,
}

impl Media3Engine {
    pub fn new(callback: Arc<dyn Fn(PlayerEvent) + Send + Sync>) -> Self {
        let state = Arc::new(Mutex::new(PlayerStatus::default()));
        let stop_polling = Arc::new(AtomicBool::new(false));
        let engine = Self {
            callback: Arc::clone(&callback),
            state: Arc::clone(&state),
            stop_polling: Arc::clone(&stop_polling),
        };
        let poll_state = Arc::clone(&state);
        let poll_stop = Arc::clone(&stop_polling);
        std::thread::Builder::new()
            .name("vesper-media3-status".into())
            .spawn(move || {
                let mut last_emitted: Option<PlayerStatus> = None;
                let mut last_media_id: Option<String> = None;
                let mut ended_emitted = false;
                let mut last_error: Option<String> = None;
                while !poll_stop.load(Ordering::Relaxed) {
                    match call::<NativeStatus>("status", serde_json::json!({})) {
                        Ok(native) => {
                            let status = PlayerStatus {
                                loaded: native.loaded,
                                idle: native.idle,
                                path: None,
                                title: None,
                                position_ticks: native.position_ticks.max(0),
                                duration_ticks: native.duration_ticks.max(0),
                                buffered_ticks: native.buffered_ticks.unwrap_or(0).max(0),
                                paused: native.paused,
                                buffering: native.buffering,
                                seeking: false,
                                stalled: false,
                                volume: native.volume.unwrap_or(100.0).clamp(0.0, 100.0),
                                muted: native.muted.unwrap_or(false),
                                fullscreen: false,
                                speed: 1.0,
                                audio_track: native.audio_track,
                                subtitle_track: native.subtitle_track,
                                ended: native.ended,
                            };
                            *poll_state.lock().unwrap_or_else(|p| p.into_inner()) =
                                status.clone();
                            if native.media_id != last_media_id {
                                last_media_id = native.media_id.clone();
                                if let Some(media_id) = native.media_id {
                                    callback(PlayerEvent::TrackChanged(media_id));
                                }
                            }
                            if native.ended && !ended_emitted {
                                ended_emitted = true;
                                callback(PlayerEvent::Ended);
                            } else if !native.ended {
                                ended_emitted = false;
                            }
                            if let Some(error) = native.error {
                                if last_error.as_deref() != Some(error.as_str()) {
                                    last_error = Some(error.clone());
                                    callback(PlayerEvent::Error(error));
                                }
                            } else {
                                last_error = None;
                            }
                            if last_emitted.as_ref() != Some(&status) {
                                last_emitted = Some(status.clone());
                                callback(PlayerEvent::Status(status));
                            }
                        }
                        Err(e) => {
                            tracing::debug!("media3 status poll: {e}");
                        }
                    }
                    std::thread::sleep(Duration::from_millis(120));
                }
            })
            .ok();
        engine
    }
}

impl Drop for Media3Engine {
    fn drop(&mut self) {
        self.stop_polling.store(true, Ordering::Relaxed);
        let _: Result<serde_json::Value> = call("stop", serde_json::json!({}));
    }
}

impl PlayerEngine for Media3Engine {
    fn load(&self, url: &str, options: LoadOptions) -> Result<()> {
        let payload = serde_json::json!({
            "url": url,
            "startPositionTicks": options.start_position_ticks.max(0),
            "paused": options.paused,
            "audioOnly": options.audio_only,
            "title": options.title,
            "subtitle": options.subtitle,
            "audioTrack": options.audio_track.map(|v| v as i32),
            "subtitleTrack": serde_json::Value::Null,
            "mediaId": options.media_id,
        });
        let _: serde_json::Value = call("load", payload)?;
        *self.state.lock().unwrap_or_else(|p| p.into_inner()) = PlayerStatus {
            loaded: false,
            idle: false,
            paused: options.paused,
            path: None,
            title: None,
            position_ticks: options.start_position_ticks.max(0),
            duration_ticks: 0,
            buffered_ticks: 0,
            buffering: true,
            seeking: false,
            stalled: false,
            volume: 100.0,
            muted: false,
            fullscreen: false,
            speed: 1.0,
            audio_track: options.audio_track,
            subtitle_track: None,
            ended: false,
        };
        Ok(())
    }

    fn play(&self) -> Result<()> {
        let _: serde_json::Value = call("play", serde_json::json!({}))?;
        self.state.lock().unwrap_or_else(|p| p.into_inner()).paused = false;
        Ok(())
    }

    fn pause(&self) -> Result<()> {
        let _: serde_json::Value = call("pause", serde_json::json!({}))?;
        self.state.lock().unwrap_or_else(|p| p.into_inner()).paused = true;
        Ok(())
    }

    fn toggle_pause(&self) -> Result<()> {
        let paused = self.status().paused;
        if paused {
            self.play()
        } else {
            self.pause()
        }
    }

    fn seek(&self, position_ticks: i64) -> Result<()> {
        let _: serde_json::Value = call(
            "seek",
            serde_json::json!({ "positionTicks": position_ticks.max(0) }),
        )?;
        Ok(())
    }

    fn stop(&self) -> Result<()> {
        let _: serde_json::Value = call("stop", serde_json::json!({}))?;
        *self.state.lock().unwrap_or_else(|p| p.into_inner()) = PlayerStatus::default();
        Ok(())
    }

    fn set_volume(&self, volume: f64) -> Result<()> {
        let _: serde_json::Value = call(
            "setVolume",
            serde_json::json!({ "volume": volume.clamp(0.0, 100.0) }),
        )?;
        self.state.lock().unwrap_or_else(|p| p.into_inner()).volume = volume;
        Ok(())
    }

    fn set_muted(&self, muted: bool) -> Result<()> {
        let _: serde_json::Value = call("setMuted", serde_json::json!({ "muted": muted }))?;
        self.state.lock().unwrap_or_else(|p| p.into_inner()).muted = muted;
        Ok(())
    }

    fn set_audio_track(&self, index: Option<i64>) -> Result<()> {
        let _: serde_json::Value = call(
            "setAudioTrack",
            serde_json::json!({ "index": index.map(|v| v as i32).unwrap_or(-1) }),
        )?;
        self.state.lock().unwrap_or_else(|p| p.into_inner()).audio_track = index;
        Ok(())
    }

    fn set_subtitle_track(&self, index: Option<i64>) -> Result<()> {
        let _: serde_json::Value = call(
            "setSubtitleTrack",
            serde_json::json!({ "index": index.map(|v| v as i32).unwrap_or(-1) }),
        )?;
        self.state.lock().unwrap_or_else(|p| p.into_inner()).subtitle_track = index;
        Ok(())
    }

    fn set_fullscreen(&self, fullscreen: bool) -> Result<()> {
        self.state.lock().unwrap_or_else(|p| p.into_inner()).fullscreen = fullscreen;
        Ok(())
    }

    fn set_speed(&self, speed: f64) -> Result<()> {
        let _: serde_json::Value = call("setSpeed", serde_json::json!({ "speed": speed }))?;
        self.state.lock().unwrap_or_else(|p| p.into_inner()).speed = speed;
        Ok(())
    }

    fn set_video_fill(&self, fill: bool) -> Result<()> {
        let _: serde_json::Value = call("setVideoFill", serde_json::json!({ "fill": fill }))?;
        Ok(())
    }

    fn set_audio_leveling(&self, mode: AudioLevelingMode) -> Result<()> {
        let _: serde_json::Value = call(
            "setAudioLeveling",
            serde_json::json!({ "mode": mode.as_str() }),
        )?;
        Ok(())
    }

    fn set_next(&self, next: Option<NextMedia>) -> Result<()> {
        let payload = match next {
            Some(next) => serde_json::json!({
                "url": next.url,
                "mediaId": next.media_id,
                "title": next.title,
                "subtitle": next.subtitle,
            }),
            None => serde_json::json!({}),
        };
        let _: serde_json::Value = call("setNext", payload)?;
        Ok(())
    }

    fn status(&self) -> PlayerStatus {
        self.state
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }

    fn is_available(&self) -> bool {
        is_available()
    }

    fn diagnostics(&self) -> Option<String> {
        Some(format!(
            "embedded Media3/ExoPlayer (Android)\nstatus={}",
            serde_json::to_string(&self.status()).unwrap_or_default()
        ))
    }
}
