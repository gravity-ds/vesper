use std::io::{BufRead, BufReader, Write};
#[cfg(target_os = "macos")]
use std::path::Path;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use vesper_core::{seconds_to_ticks, ticks_to_seconds, Result, VesperError};

use crate::audio_leveling::{self, NORMALIZE_DOWNMIX_PROPERTY};
use crate::engine::{
    AudioLevelingMode, LoadOptions, PlayerEngine, PlayerEvent, PlayerStatus,
};

pub type EventCallback = Arc<dyn Fn(PlayerEvent) + Send + Sync>;

static INSTANCE_SEQ: AtomicU64 = AtomicU64::new(1);

#[cfg(unix)]
mod ipc {
    pub type Stream = std::os::unix::net::UnixStream;
    pub fn connect(path: &std::path::Path) -> std::io::Result<Stream> {
        Stream::connect(path)
    }
    pub fn try_clone(stream: &Stream) -> std::io::Result<Stream> {
        stream.try_clone()
    }
}

#[cfg(windows)]
mod ipc {
    use std::fs::{File, OpenOptions};
    use std::io::{self, Read, Write};
    use std::path::Path;

    pub struct Stream(File);
    impl Read for Stream {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            self.0.read(buf)
        }
    }
    impl Write for Stream {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.0.write(buf)
        }
        fn flush(&mut self) -> io::Result<()> {
            self.0.flush()
        }
    }
    pub fn connect(path: &Path) -> io::Result<Stream> {
        OpenOptions::new().read(true).write(true).open(path).map(Stream)
    }
    pub fn try_clone(stream: &Stream) -> io::Result<Stream> {
        stream.0.try_clone().map(Stream)
    }
}

/// Application-bundled mpv locations, tried before PATH so the app always uses
/// its own native player when it ships one.
static BUNDLED_DIRS: std::sync::OnceLock<Vec<PathBuf>> = std::sync::OnceLock::new();

/// Register directories that may contain a bundled `mpv` binary (`<dir>/mpv` or
/// `<dir>/mpv.exe`). Call once during app setup (resource dir, dev resources).
pub fn set_bundled_mpv_dirs(dirs: Vec<PathBuf>) {
    let _ = BUNDLED_DIRS.set(dirs);
}

pub(crate) fn bundled_dirs() -> Vec<PathBuf> {
    BUNDLED_DIRS.get().cloned().unwrap_or_default()
}

fn bundled_candidates() -> Vec<PathBuf> {
    let exe = if cfg!(windows) { "mpv.exe" } else { "mpv" };
    let mut out = Vec::new();
    if let Some(dirs) = BUNDLED_DIRS.get() {
        for dir in dirs {
            out.push(dir.join(exe));
            out.push(dir.join("bin").join(exe));
        }
    }
    out
}

/// Locate the native mpv executable, in priority order:
/// 1. `VESPER_MPV_PATH` override (developer/system choice)
/// 2. bundled player in the app resources
/// 3. `mpv` in `PATH`
/// 4. common macOS Homebrew locations
pub fn find_mpv() -> Option<PathBuf> {
    if let Some(explicit) = std::env::var_os("VESPER_MPV_PATH") {
        let path = PathBuf::from(explicit);
        if path.is_file() {
            return Some(path);
        }
    }
    for candidate in bundled_candidates() {
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    let exe = if cfg!(windows) { "mpv.exe" } else { "mpv" };
    if let Some(paths) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&paths) {
            let candidate = dir.join(exe);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    #[cfg(target_os = "macos")]
    {
        for candidate in ["/opt/homebrew/bin/mpv", "/usr/local/bin/mpv"] {
            let path = Path::new(candidate);
            if path.is_file() {
                return Some(path.to_path_buf());
            }
        }
    }
    None
}

/// Human-readable source of the native engine for settings/diagnostics.
pub fn mpv_source() -> Option<String> {
    let path = find_mpv()?;
    let bundled = bundled_candidates().iter().any(|c| c == &path);
    let text = path.to_string_lossy().to_string();
    if bundled {
        Some(format!("bundled: {text}"))
    } else {
        Some(text)
    }
}

struct EngineState {
    child: Child,
    writer: Box<dyn Write + Send>,
    #[cfg(unix)]
    socket_path: PathBuf,
}

/// mpv player controlled over its JSON IPC socket.
pub struct MpvEngine {
    state: Mutex<Option<EngineState>>,
    status: Arc<Mutex<PlayerStatus>>,
    callback: EventCallback,
    instance: u64,
    audio_leveling: Mutex<AudioLevelingMode>,
    /// Whether the most recent load was audio-only (music), so live leveling
    /// toggles can keep music untouched.
    audio_only: Mutex<bool>,
}

impl MpvEngine {
    pub fn new(callback: EventCallback) -> Self {
        let initial = PlayerStatus::default();
        Self {
            state: Mutex::new(None),
            status: Arc::new(Mutex::new(initial)),
            callback,
            instance: INSTANCE_SEQ.fetch_add(1, Ordering::Relaxed),
            audio_leveling: Mutex::new(AudioLevelingMode::Off),
            audio_only: Mutex::new(false),
        }
    }

    fn socket_path(&self) -> PathBuf {
        #[cfg(windows)]
        {
            PathBuf::from(format!(
                r"\\.\pipe\vesper-mpv-{}-{}",
                std::process::id(),
                self.instance
            ))
        }
        #[cfg(not(windows))]
        {
            std::env::temp_dir().join(format!(
                "vesper-mpv-{}-{}.sock",
                std::process::id(),
                self.instance
            ))
        }
    }

    fn emit_status(&self) {
        let status = self.snapshot();
        (self.callback)(PlayerEvent::Status(status));
    }

    fn snapshot(&self) -> PlayerStatus {
        self.status
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }

    fn ensure_started(&self) -> Result<()> {
        let mut guard = self.state.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(state) = guard.as_mut() {
            match state.child.try_wait() {
                Ok(None) => return Ok(()),
                _ => {
                    *guard = None;
                }
            }
        }

        let mpv = find_mpv().ok_or_else(|| {
            VesperError::Player(
                "mpv не найден. Установите mpv (macOS: brew install mpv) или задайте VESPER_MPV_PATH"
                    .into(),
            )
        })?;
        let socket_path = self.socket_path();
        #[cfg(unix)]
        let _ = std::fs::remove_file(&socket_path);

        let mut command = Command::new(&mpv);
        command
            .arg("--no-config")
            .arg("--idle=yes")
            .arg("--no-terminal")
            .arg("--keep-open=no")
            .arg("--osd-level=1")
            .arg("--really-quiet")
            // Playback performance/smoothness defaults. `--no-config` means the
            // user's mpv.conf is ignored, so we must enable hardware decoding
            // ourselves: without it mpv decodes in software (default hwdec=no),
            // which stutters on 4K HEVC/AV1 and other high-bitrate files.
            .arg("--hwdec=auto-safe")
            // Generous network cache + demuxer read-ahead so high-bitrate
            // direct-play streams (4K remuxes, ~80-100 Mbit/s) do not run dry
            // on short network bursts or slow Jellyfin transcodes.
            .arg("--cache=yes")
            .arg("--cache-secs=30")
            .arg("--demuxer-readahead-secs=30")
            .arg("--demuxer-max-bytes=402653184") // 384 MiB
            .arg("--demuxer-max-back-bytes=134217728") // 128 MiB
            .arg("--network-timeout=30")
            .arg(format!("--input-ipc-server={}", socket_path.display()))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let child = command.spawn().map_err(|e| {
            VesperError::Player(format!("не удалось запустить mpv ({}): {e}", mpv.display()))
        })?;

        let mut connected = None;
        for _ in 0..80 {
            if let Ok(stream) = ipc::connect(&socket_path) {
                connected = Some(stream);
                break;
            }
            thread::sleep(Duration::from_millis(50));
        }
        let stream = match connected {
            Some(s) => s,
            None => {
                let mut child = child;
                let _ = child.kill();
                return Err(VesperError::Player(
                    "mpv запущен, но IPC-сокет не ответил".into(),
                ));
            }
        };
        let reader_stream = ipc::try_clone(&stream).map_err(|e| VesperError::Player(e.to_string()))?;
        let writer: Box<dyn Write + Send> = Box::new(stream);

        *guard = Some(EngineState {
            child,
            writer,
            #[cfg(unix)]
            socket_path,
        });
        drop(guard);

        // Start from a clean slate for the new file.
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
            status.audio_track = None;
            status.subtitle_track = None;
        }

        let status = Arc::clone(&self.status);
        let callback = Arc::clone(&self.callback);
        thread::Builder::new()
            .name("vesper-mpv-ipc".into())
            .spawn(move || reader_loop(reader_stream, status, callback))
            .map_err(|e| VesperError::Player(format!("cannot spawn mpv reader: {e}")))?;

        for property in [
            "pause",
            "time-pos",
            "duration",
            "volume",
            "mute",
            "media-title",
            "fullscreen",
            "aid",
            "sid",
            "speed",
            "idle-active",
            "paused-for-cache",
            "path",
        ] {
            self.write_value(&json!({"command": ["observe_property", property_id(property), property]}))?;
        }
        let _ = self.write_value(&json!({
            "command": ["set_property", "volume", self.snapshot().volume]
        }));
        Ok(())
    }

    fn write_value(&self, value: &Value) -> Result<()> {
        let mut guard = self.state.lock().unwrap_or_else(|p| p.into_inner());
        let Some(state) = guard.as_mut() else {
            return Err(VesperError::Player("mpv не запущен".into()));
        };
        let line = format!("{}\n", serde_json::to_string(value)?);
        state
            .writer
            .write_all(line.as_bytes())
            .and_then(|_| state.writer.flush())
            .map_err(|e| VesperError::Player(format!("mpv IPC write failed: {e}")))
    }

    fn command(&self, command: Value) -> Result<()> {
        self.ensure_started()?;
        self.write_value(&json!({ "command": command }))
    }

    fn apply_audio_leveling(&self, audio_only: bool) -> Result<()> {
        let mode = *self
            .audio_leveling
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        let filter = audio_leveling::mpv_filter(mode, audio_only);
        let af_value = filter.unwrap_or("");
        let result = self.command(json!(["set_property", "af", af_value]));
        if let Err(e) = &result {
            tracing::warn!("audio leveling: mpv rejected audio filter (mode={mode:?}): {e}");
            let _ = self.command(json!(["set_property", "af", ""]));
            return result;
        }
        let normalize = if filter.is_some() { "yes" } else { "no" };
        if let Err(e) = self.command(json!(["set_property", NORMALIZE_DOWNMIX_PROPERTY, normalize]))
        {
            tracing::debug!("audio leveling: normalize-downmix not set: {e}");
        }
        Ok(())
    }

    fn update_status(&self, f: impl FnOnce(&mut PlayerStatus)) {
        let mut status = self.status.lock().unwrap_or_else(|p| p.into_inner());
        f(&mut status);
    }
}

pub(crate) const PROPERTY_NAMES: &[&str] = &[
    "pause",
    "time-pos",
    "duration",
    "volume",
    "mute",
    "media-title",
    "fullscreen",
    "aid",
    "sid",
    "speed",
    "idle-active",
    "paused-for-cache",
    "path",
];

fn property_id(name: &str) -> i64 {
    PROPERTY_NAMES
        .iter()
        .position(|p| *p == name)
        .map(|i| i as i64 + 1)
        .unwrap_or(0)
}

fn reader_loop(
    stream: ipc::Stream,
    status: Arc<Mutex<PlayerStatus>>,
    callback: EventCallback,
) {
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    let mut last_position_emit = Instant::now() - Duration::from_secs(5);
    let mut loaded_at: Option<Instant> = None;
    let mut loaded_pos_ticks: i64 = 0;
    let mut first_move_emitted = false;
    loop {
        line.clear();
        match reader.read_line(&mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        let Ok(value) = serde_json::from_str::<Value>(line.trim()) else {
            continue;
        };
        let event = value.get("event").and_then(|v| v.as_str()).unwrap_or("");
        if event == "property-change" {
            let name = value.get("name").and_then(|v| v.as_str()).unwrap_or("");
            let data = value.get("data").cloned().unwrap_or(Value::Null);
            {
                let mut s = status.lock().unwrap_or_else(|p| p.into_inner());
                match name {
                    "pause" => s.paused = data.as_bool().unwrap_or(false),
                    "time-pos" => {
                        if let Some(secs) = data.as_f64() {
                            s.position_ticks = seconds_to_ticks(secs);
                        }
                    }
                    "duration" => {
                        if let Some(secs) = data.as_f64() {
                            s.duration_ticks = seconds_to_ticks(secs);
                        }
                    }
                    "volume" => {
                        if let Some(v) = data.as_f64() {
                            s.volume = v;
                        }
                    }
                    "mute" => s.muted = data.as_bool().unwrap_or(false),
                    "media-title" => s.title = data.as_str().map(str::to_string),
                    "fullscreen" => s.fullscreen = data.as_bool().unwrap_or(false),
                    "aid" => s.audio_track = data.as_i64(),
                    "sid" => s.subtitle_track = data.as_i64(),
                    "speed" => {
                        if let Some(v) = data.as_f64() {
                            s.speed = v;
                        }
                    }
                    "idle-active" => {
                        let idle = data.as_bool().unwrap_or(true);
                        s.idle = idle;
                        if idle {
                            s.loaded = false;
                        }
                    }
                    "paused-for-cache" => s.buffering = data.as_bool().unwrap_or(false),
                    "path" => s.path = data.as_str().map(str::to_string),
                    _ => {}
                }
            }
            if name == "time-pos" {
                let initial_move = if !first_move_emitted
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
                if initial_move || last_position_emit.elapsed() >= Duration::from_millis(500) {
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
        } else if event == "file-loaded" {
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
        } else if event == "end-file" {
            loaded_at = None;
            first_move_emitted = false;
            let reason = value
                .get("reason")
                .and_then(|v| v.as_str())
                .unwrap_or("eof")
                .to_string();
            {
                let mut s = status.lock().unwrap_or_else(|p| p.into_inner());
                s.loaded = false;
                s.idle = true;
                s.ended = reason == "eof";
            }
            if reason == "error" {
                callback(PlayerEvent::Error("mpv не смог воспроизвести файл".into()));
            } else if reason == "eof" {
                callback(PlayerEvent::Ended);
            }
            let snapshot = status.lock().unwrap_or_else(|p| p.into_inner()).clone();
            callback(PlayerEvent::Status(snapshot));
        }
    }
}

impl PlayerEngine for MpvEngine {
    fn load(&self, url: &str, options: LoadOptions) -> Result<()> {
        self.ensure_started()?;
        {
            let mut status = self.status.lock().unwrap_or_else(|p| p.into_inner());
            status.loaded = false;
            status.ended = false;
            status.position_ticks = options.start_position_ticks;
            status.duration_ticks = 0;
            status.title = None;
            status.paused = options.paused;
            status.path = None;
        }
        // `pause` persists across `loadfile` in the external mpv process too.
        self.command(json!(["set_property", "pause", options.paused]))?;
        *self.audio_only.lock().unwrap_or_else(|p| p.into_inner()) = options.audio_only;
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
        let command = if opts.is_empty() {
            json!(["loadfile", url, "replace"])
        } else {
            json!(["loadfile", url, "replace", "-1", opts.join(",")])
        };
        self.write_value(&json!({ "command": command }))?;
        self.emit_status();
        Ok(())
    }

    fn play(&self) -> Result<()> {
        self.command(json!(["set_property", "pause", false]))?;
        self.update_status(|s| s.paused = false);
        self.emit_status();
        Ok(())
    }

    fn pause(&self) -> Result<()> {
        self.command(json!(["set_property", "pause", true]))?;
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
        let seconds = ticks_to_seconds(position_ticks.max(0));
        self.command(json!(["seek", seconds, "absolute"]))?;
        self.update_status(|s| s.position_ticks = position_ticks.max(0));
        self.emit_status();
        Ok(())
    }

    fn stop(&self) -> Result<()> {
        self.command(json!(["stop"]))?;
        Ok(())
    }

    fn set_volume(&self, volume: f64) -> Result<()> {
        let volume = volume.clamp(0.0, 130.0);
        self.command(json!(["set_property", "volume", volume]))?;
        self.update_status(|s| s.volume = volume);
        self.emit_status();
        Ok(())
    }

    fn set_muted(&self, muted: bool) -> Result<()> {
        self.command(json!(["set_property", "mute", muted]))?;
        self.update_status(|s| s.muted = muted);
        self.emit_status();
        Ok(())
    }

    fn set_audio_track(&self, index: Option<i64>) -> Result<()> {
        let value = match index {
            Some(i) => json!(i),
            None => json!("no"),
        };
        self.command(json!(["set_property", "aid", value]))?;
        self.update_status(|s| s.audio_track = index);
        self.emit_status();
        Ok(())
    }

    fn set_subtitle_track(&self, index: Option<i64>) -> Result<()> {
        let value = match index {
            Some(i) => json!(i),
            None => json!("no"),
        };
        self.command(json!(["set_property", "sid", value]))?;
        self.update_status(|s| s.subtitle_track = index);
        self.emit_status();
        Ok(())
    }

    fn set_fullscreen(&self, fullscreen: bool) -> Result<()> {
        self.command(json!(["set_property", "fullscreen", fullscreen]))?;
        self.update_status(|s| s.fullscreen = fullscreen);
        self.emit_status();
        Ok(())
    }

    fn set_speed(&self, speed: f64) -> Result<()> {
        let speed = speed.clamp(0.25, 4.0);
        self.command(json!(["set_property", "speed", speed]))?;
        self.update_status(|s| s.speed = speed);
        self.emit_status();
        Ok(())
    }

    fn set_video_fill(&self, fill: bool) -> Result<()> {
        let value = if fill { 1.0 } else { 0.0 };
        self.command(json!(["set_property", "panscan", value]))?;
        Ok(())
    }

    fn set_audio_leveling(&self, mode: AudioLevelingMode) -> Result<()> {
        *self
            .audio_leveling
            .lock()
            .unwrap_or_else(|p| p.into_inner()) = mode;
        let running = self
            .state
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .is_some();
        if running {
            let audio_only = *self.audio_only.lock().unwrap_or_else(|p| p.into_inner());
            self.apply_audio_leveling(audio_only)?;
        }
        Ok(())
    }

    fn status(&self) -> PlayerStatus {
        self.snapshot()
    }

    fn is_available(&self) -> bool {
        find_mpv().is_some()
    }
}

impl Drop for MpvEngine {
    fn drop(&mut self) {
        let mut guard = self.state.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(mut state) = guard.take() {
            let _ = state.child.kill();
            let _ = state.child.wait();
            #[cfg(unix)]
            let _ = std::fs::remove_file(&state.socket_path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn property_ids_are_unique_and_stable() {
        for (i, name) in PROPERTY_NAMES.iter().enumerate() {
            assert_eq!(property_id(name), i as i64 + 1);
        }
        assert_eq!(property_id("missing"), 0);
    }

    #[test]
    fn engine_has_sane_defaults() {
        let callback = Arc::new(|_| {});
        let engine = MpvEngine::new(callback);
        let status = engine.status();
        assert_eq!(status.volume, 100.0);
        assert_eq!(status.speed, 1.0);
        assert!(status.idle);
        assert!(!status.loaded);
    }
}
