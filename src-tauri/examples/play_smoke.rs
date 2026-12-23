//! Live mpv playback smoke test against a real Jellyfin server.
//!
//! Usage:
//!   JELLYFIN_URL=... JELLYFIN_USER=... JELLYFIN_PASSWORD=... \
//!     cargo run -p vesper --example play_smoke

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use vesper_core::DeviceIdentity;
use vesper_jellyfin::{ItemQuery, JellyfinClient, ITEM_FIELDS};
use vesper_playback::mpv::find_mpv;
use vesper_playback::{LoadOptions, MpvEngine, PlayerEngine, PlayerEvent};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let url = std::env::var("JELLYFIN_URL")?;
    let user = std::env::var("JELLYFIN_USER")?;
    let password = std::env::var("JELLYFIN_PASSWORD")?;

    println!("mpv: {:?}", find_mpv());
    let mut client = JellyfinClient::new(
        &url,
        None,
        DeviceIdentity::with_name("VESPERPLAY01", "Vesper · PlayTest · 01"),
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
    println!(
        "source: container={:?} direct_play={:?} streams={}",
        source.container,
        source.supports_direct_play,
        source.media_streams.len()
    );
    let stream_url = client.stream_url(&track, Some(&source))?;

    let ended = Arc::new(AtomicBool::new(false));
    let ended_cb = Arc::clone(&ended);
    let engine = MpvEngine::new(Arc::new(move |event| match event {
        PlayerEvent::Ended => {
            ended_cb.store(true, Ordering::SeqCst);
            println!("[event] ended");
        }
        PlayerEvent::Error(message) => println!("[event] error: {message}"),
        PlayerEvent::TrackChanged(_) => {}
        PlayerEvent::Status(_) => {}
    }));
    println!("mpv available: {}", engine.is_available());
    // Keep the smoke test quiet but audible.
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

    let mut loaded = false;
    for _ in 0..60 {
        tokio::time::sleep(Duration::from_millis(500)).await;
        let status = engine.status();
        if status.loaded && !loaded {
            loaded = true;
            println!(
                "loaded: title={:?} duration={}s volume={} speed={} paused={}",
                status.title,
                status.duration_ticks / 10_000_000,
                status.volume,
                status.speed,
                status.paused
            );
        }
        if loaded && status.position_ticks > 20_000_000 {
            println!(
                "playing: position={}s paused={} audio_track={:?} buffering={}",
                status.position_ticks / 10_000_000,
                status.paused,
                status.audio_track,
                status.buffering
            );
            break;
        }
    }
    if !loaded {
        return Err("mpv did not load the stream in time".into());
    }

    engine.pause()?;
    tokio::time::sleep(Duration::from_millis(700)).await;
    let paused = engine.status().paused;
    println!("after pause: paused={paused} pos={}s", engine.status().position_ticks / 10_000_000);
    if !paused {
        return Err("pause did not take effect".into());
    }

    engine.seek(60_000_000)?;
    tokio::time::sleep(Duration::from_millis(600)).await;
    let pos_after_seek = engine.status().position_ticks;
    println!("after seek(6s): pos={}s", pos_after_seek / 10_000_000);
    engine.set_volume(45.0)?;
    engine.play()?;
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let status = engine.status();
    println!(
        "after play: paused={} pos={}s volume={} speed={}",
        status.paused,
        status.position_ticks / 10_000_000,
        status.volume,
        status.speed
    );
    engine.stop()?;
    tokio::time::sleep(Duration::from_millis(400)).await;
    println!(
        "after stop: loaded={} idle={} ended_event={}",
        engine.status().loaded,
        engine.status().idle,
        ended.load(Ordering::SeqCst)
    );
    println!("MPV SMOKE OK");
    Ok(())
}
