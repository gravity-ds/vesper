//! Exercises the mpv JSON IPC client against a fake `mpv` process that speaks
//! the same protocol. Runs only on Unix (the fake uses a Unix socket).
#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use vesper_playback::{LoadOptions, MpvEngine, PlayerEngine, PlayerEvent, PlayerStatus};

const FAKE_MPV: &str = r#"#!/usr/bin/env python3
import sys, os, socket, json, threading, time

sock_path = None
for a in sys.argv[1:]:
    if a.startswith("--input-ipc-server="):
        sock_path = a.split("=", 1)[1]
if not sock_path:
    sys.exit(2)
if os.path.exists(sock_path):
    os.unlink(sock_path)
srv = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
srv.bind(sock_path)
srv.listen(1)
conn, _ = srv.accept()
lock = threading.Lock()

def send(obj):
    with lock:
        try:
            conn.sendall((json.dumps(obj) + "\n").encode())
        except OSError:
            pass

def prop(name, value):
    send({"event": "property-change", "name": name, "data": value})

state = {"pause": False, "pos": 0.0, "duration": 120.0, "volume": 100.0,
         "mute": False, "playing": False, "speed": 1.0, "aid": 1, "sid": None,
         "fullscreen": False, "idle": True}
stop_flag = False

def ticker():
    while not stop_flag:
        time.sleep(0.05)
        if state["playing"] and not state["pause"]:
            state["pos"] += 0.1 * state["speed"]
            prop("time-pos", state["pos"])

threading.Thread(target=ticker, daemon=True).start()
reader = conn.makefile("r", encoding="utf-8", newline="\n")
for line in reader:
    line = line.strip()
    if not line:
        continue
    try:
        msg = json.loads(line)
    except Exception:
        continue
    cmd = msg.get("command") or []
    if not cmd:
        continue
    head = cmd[0]
    try:
        if head == "observe_property":
            send({"request_id": msg.get("request_id", 0), "error": "success"})
        elif head == "loadfile":
            url = cmd[1]
            opts = cmd[4] if len(cmd) > 4 and isinstance(cmd[4], str) else ""
            state.update({"pos": 0.0, "duration": 120.0, "playing": True, "pause": False,
                          "idle": False, "aid": 1, "sid": None})
            for pair in opts.split(","):
                if pair.startswith("start="):
                    state["pos"] = float(pair.split("=", 1)[1])
                if pair == "pause=yes":
                    state["pause"] = True
            prop("path", url)
            prop("media-title", "Fake title")
            prop("duration", state["duration"])
            prop("pause", state["pause"])
            prop("time-pos", state["pos"])
            prop("volume", state["volume"])
            prop("idle-active", False)
            send({"event": "file-loaded"})
        elif head == "set_property":
            name, value = cmd[1], cmd[2]
            if name in ("pause", "mute", "fullscreen"):
                state[name] = bool(value)
                prop(name, state[name])
            elif name == "volume":
                state["volume"] = float(value)
                prop("volume", state["volume"])
            elif name == "speed":
                state["speed"] = float(value)
                prop("speed", state["speed"])
            elif name == "aid":
                state["aid"] = None if value == "no" else int(value)
                prop("aid", state["aid"])
            elif name == "sid":
                state["sid"] = None if value == "no" else int(value)
                prop("sid", state["sid"])
            send({"request_id": msg.get("request_id", 0), "error": "success"})
        elif head == "seek":
            target = float(cmd[1])
            if target >= state["duration"]:
                state["playing"] = False
                state["idle"] = True
                prop("idle-active", True)
                send({"event": "end-file", "reason": "eof"})
            else:
                state["pos"] = target
                prop("time-pos", state["pos"])
            send({"request_id": msg.get("request_id", 0), "error": "success"})
        elif head == "stop":
            state["playing"] = False
            state["idle"] = True
            prop("idle-active", True)
            send({"event": "end-file", "reason": "stop"})
            send({"request_id": msg.get("request_id", 0), "error": "success"})
        elif head == "quit":
            break
        else:
            send({"request_id": msg.get("request_id", 0), "error": "success"})
    except Exception as exc:
        send({"request_id": msg.get("request_id", 0), "error": str(exc)})
stop_flag = True
"#;

fn wait_for(engine: &MpvEngine, timeout: Duration, pred: impl Fn(&PlayerStatus) -> bool) -> PlayerStatus {
    let started = Instant::now();
    loop {
        let status = engine.status();
        if pred(&status) || started.elapsed() > timeout {
            return status;
        }
        std::thread::sleep(Duration::from_millis(40));
    }
}

#[test]
fn mpv_ipc_engine_controls_fake_mpv() {
    let dir = tempfile::TempDir::new().unwrap();
    let script = dir.path().join("fake-mpv.py");
    std::fs::write(&script, FAKE_MPV).unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();

    // Safe here: this integration test is the only one that spawns mpv.
    std::env::set_var("VESPER_MPV_PATH", &script);

    let events: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let events_cb = Arc::clone(&events);
    let engine = MpvEngine::new(Arc::new(move |event| {
        let label = match event {
            PlayerEvent::Ended => "ended".to_string(),
            PlayerEvent::Error(m) => format!("error:{m}"),
            PlayerEvent::Status(s) => format!("status:loaded={}:paused={}", s.loaded, s.paused),
            PlayerEvent::TrackChanged(id) => format!("track:{id}"),
        };
        events_cb.lock().unwrap().push(label);
    }));

    assert!(engine.is_available(), "fake mpv should be found via VESPER_MPV_PATH");

    engine
        .load(
            "http://example.invalid/stream.mp4",
            LoadOptions {
                paused: false,
                ..Default::default()
            },
        )
        .unwrap();

    let status = wait_for(&engine, Duration::from_secs(3), |s| s.loaded && s.title.is_some());
    assert!(status.loaded, "file-loaded event must mark the engine loaded");
    assert_eq!(status.title.as_deref(), Some("Fake title"));
    assert_eq!(status.duration_ticks, 120 * 10_000_000);
    assert!(!status.paused);

    // time-pos ticks while playing
    let status = wait_for(&engine, Duration::from_secs(2), |s| s.position_ticks > 0);
    assert!(status.position_ticks > 0, "position should advance, got {}", status.position_ticks);

    // pause freezes position
    engine.pause().unwrap();
    assert!(engine.status().paused);
    std::thread::sleep(Duration::from_millis(120));
    let pos_at_pause = engine.status().position_ticks;
    std::thread::sleep(Duration::from_millis(350));
    let pos_later = engine.status().position_ticks;
    assert!(
        (pos_later - pos_at_pause).abs() <= 5_000_000,
        "paused position moved: {pos_at_pause} -> {pos_later}"
    );

    // seek updates the position (~30 s)
    engine.seek(30 * 10_000_000).unwrap();
    std::thread::sleep(Duration::from_millis(150));
    let pos = engine.status().position_ticks;
    assert!(
        (pos - 30 * 10_000_000).abs() < 5 * 10_000_000,
        "seek position ~30s, got {pos}"
    );

    // properties
    engine.set_volume(42.0).unwrap();
    engine.set_muted(true).unwrap();
    engine.set_speed(1.5).unwrap();
    engine.set_audio_track(Some(2)).unwrap();
    engine.set_subtitle_track(None).unwrap();
    engine.set_fullscreen(true).unwrap();
    std::thread::sleep(Duration::from_millis(150));
    let s = engine.status();
    assert_eq!(s.volume, 42.0);
    assert!(s.muted);
    assert_eq!(s.speed, 1.5);
    assert_eq!(s.audio_track, Some(2));
    assert_eq!(s.subtitle_track, None);
    assert!(s.fullscreen);

    // resume and reach EOF by seeking past the duration
    engine.play().unwrap();
    assert!(!engine.status().paused);
    engine.seek(200 * 10_000_000).unwrap();
    let ended = (0..50).any(|_| {
        std::thread::sleep(Duration::from_millis(40));
        events.lock().unwrap().iter().any(|e| e == "ended")
    });
    assert!(ended, "end-file(eof) must produce PlayerEvent::Ended; events={:?}", events.lock().unwrap());

    // stop marks the engine idle/unloaded without an Ended event
    engine.load("http://example.invalid/second.mp4", LoadOptions::default()).unwrap();
    wait_for(&engine, Duration::from_secs(2), |s| s.loaded);
    engine.stop().unwrap();
    let status = wait_for(&engine, Duration::from_secs(2), |s| !s.loaded && s.idle);
    assert!(!status.loaded && status.idle);

    let status_events = events.lock().unwrap().iter().filter(|e| e.starts_with("status:")).count();
    assert!(status_events >= 5, "status events should be emitted, got {status_events}");
}
