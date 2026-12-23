//! Live libmpv (in-process) smoke test against a real Jellyfin server.
//!
//! Verifies the direct client API path (no child process, no JSON IPC):
//! init → load → play → pause → seek → stop, using a null video output since
//! this example plays an audio track.
//!
//! Usage:
//!   JELLYFIN_URL=... JELLYFIN_USER=... JELLYFIN_PASSWORD=... \
//!     cargo run -p vesper --example libmpv_smoke

use std::sync::Arc;
use std::time::{Duration, Instant};

use vesper_core::DeviceIdentity;
use vesper_jellyfin::{ItemQuery, JellyfinClient, ITEM_FIELDS};
use vesper_playback::libmpv::{self, MpvCore};
use vesper_playback::{CoreFactory, LibMpvEngine, LoadOptions, PlayerEngine, PlayerEvent};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let url = std::env::var("JELLYFIN_URL")?;
    let user = std::env::var("JELLYFIN_USER")?;
    let password = std::env::var("JELLYFIN_PASSWORD")?;

    println!("libmpv: {:?}", libmpv::find_libmpv());
    let mut client = JellyfinClient::new(
        &url,
        None,
        DeviceIdentity::with_name("VESPERLIB01", "Vesper · LibmpvTest · 01"),
    )?;
    let auth = client.authenticate_by_name(&user, &password).await?;
    client.set_token(auth.access_token.clone());
    let uid = auth.user.map(|u| u.id).unwrap_or_default();

    let tracks = client
        .get_items(
            &uid,
            &ItemQuery::new()
                .recursive(true)
                .page(0, 5)
                .sort("SortName", "Ascending")
                .types(&["Audio"])
                .fields(ITEM_FIELDS),
        )
        .await?;
    let track = tracks.items.first().ok_or("no audio tracks on server")?.clone();
    println!("track: {:?} runtime_ticks={:?}", track.name, track.run_time_ticks);
    let pi = client.get_playback_info(&uid, &track.id).await?;
    let source = pi.media_sources.first().ok_or("no media source")?.clone();
    let stream_url = client.stream_url(&track, Some(&source))?;

    let vo = std::env::var("SMOKE_VO").unwrap_or_else(|_| "null".to_string());
    let factory: CoreFactory = Arc::new(move || {
        let api = libmpv::load_api()?;
        MpvCore::create(
            api,
            &[
                ("config", "no"),
                ("load-scripts", "no"),
                ("idle", "yes"),
                ("terminal", "no"),
                ("input-default-bindings", "no"),
                ("input-vo-keyboard", "no"),
                ("osc", "no"),
                ("osd-level", "0"),
                ("vo", &vo),
                ("cache", "yes"),
                ("cache-secs", "30"),
                ("network-timeout", "30"),
            ],
        )
    });
    let engine = LibMpvEngine::new(
        Arc::new(|event| {
            if let PlayerEvent::Error(message) = event {
                println!("[event] error: {message}");
            }
        }),
        factory,
    );
    println!("available: {}", engine.is_available());
    engine.set_volume(15.0)?;
    engine.load(
        &stream_url,
        LoadOptions {
            start_position_ticks: 0,
            paused: false,
            audio_only: true,
            audio_lang: None,
            subtitle_lang: None,
            audio_track: None,
            media_id: None,
            title: None,
            subtitle: None,
        },
    )?;

    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        let s = engine.status();
        if s.loaded {
            println!("loaded: title={:?} duration={}s", s.title, s.duration_ticks / 10_000_000);
            break;
        }
        if Instant::now() > deadline {
            return Err("libmpv did not load the stream in time".into());
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    tokio::time::sleep(Duration::from_millis(2200)).await;
    let s = engine.status();
    println!(
        "playing: pos={}s paused={} buffering={}",
        s.position_ticks / 10_000_000,
        s.paused,
        s.buffering
    );
    if s.position_ticks <= 0 {
        return Err("playback position did not advance".into());
    }
    engine.pause()?;
    tokio::time::sleep(Duration::from_millis(300)).await;
    println!("paused: {}", engine.status().paused);
    engine.seek(6 * 10_000_000)?;
    tokio::time::sleep(Duration::from_millis(800)).await;
    let s = engine.status();
    println!("after seek: pos={}s paused={}", s.position_ticks / 10_000_000, s.paused);
    if s.position_ticks < 5 * 10_000_000 {
        return Err("seek did not move playback position".into());
    }
    engine.play()?;
    tokio::time::sleep(Duration::from_millis(900)).await;
    let s = engine.status();
    println!("after play: paused={} pos={}s", s.paused, s.position_ticks / 10_000_000);
    engine.stop()?;
    tokio::time::sleep(Duration::from_millis(500)).await;
    let s = engine.status();
    println!("after stop: loaded={} idle={}", s.loaded, s.idle);
    println!("LIBMPV SMOKE OK");
    Ok(())
}
