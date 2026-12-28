//! Manual smoke test against a real Jellyfin server.
//! Usage: JELLYFIN_URL=... JELLYFIN_USER=... JELLYFIN_PASSWORD=... cargo run -p vesper-jellyfin --example smoke

use vesper_core::DeviceIdentity;
use vesper_jellyfin::{ItemQuery, JellyfinClient, PlaystateCommand, ITEM_FIELDS};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let url = std::env::var("JELLYFIN_URL")?;
    let user = std::env::var("JELLYFIN_USER")?;
    let password = std::env::var("JELLYFIN_PASSWORD")?;

    let mut client = JellyfinClient::new(
        &url,
        None,
        DeviceIdentity::with_name("VESPERDEV0001", "Vesper · Dev · 0001"),
    )?;

    let info = client.public_system_info().await?;
    println!("public: name={:?} version={:?} startup={:?}", info.server_name, info.version, info.startup_wizard_completed);

    let auth = client.authenticate_by_name(&user, &password).await?;
    let token = auth.access_token.clone().ok_or("no token")?;
    let uid = auth.user.as_ref().map(|u| u.id.clone()).ok_or("no user")?;
    println!("auth: user={:?} id_len={} token_len={}", auth.user.as_ref().map(|u| u.name.clone()), uid.len(), token.len());
    client.set_token(Some(token));

    let me = client.get_me().await?;
    println!("me: {:?}", me.name);

    let libs = client.get_libraries(&uid).await?;
    for lib in &libs {
        println!("library: {:?} type={:?} id={}", lib.name, lib.collection_type, lib.id);
    }

    let resume = client.get_resume(&uid, 5).await?;
    println!("resume: total={} items={}", resume.total_record_count, resume.items.len());

    let next_up = client.get_next_up(&uid, 5).await?;
    println!("next_up: total={} items={}", next_up.total_record_count, next_up.items.len());

    let latest = client.get_latest(&uid, 8, None).await?;
    println!("latest: {}", latest.len());

    let query = ItemQuery::new()
        .recursive(true)
        .page(0, 10)
        .sort("SortName", "Ascending")
        .types(&["Movie", "Series", "MusicAlbum", "Audio"])
        .fields(ITEM_FIELDS)
        .with_images();
    let items = client.get_items(&uid, &query).await?;
    println!("items: total={} got={}", items.total_record_count, items.items.len());
    if let Some(first) = items.items.first() {
        println!("first: {:?} type={:?} runtime={:?} artists={:?}", first.name, first.item_type, first.run_time_ticks, first.artists);
    }
    let movies = client.get_items(&uid, &ItemQuery::new().recursive(true).page(0, 3).types(&["Movie"]).fields(ITEM_FIELDS).with_images()).await?;
    println!("movies: total={} got={}", movies.total_record_count, movies.items.len());
    if let Some(movie) = movies.items.first() {
        println!("movie: {:?} runtime={:?} sources={}", movie.name, movie.run_time_ticks, movie.media_sources.len());
        let pi = client.get_playback_info(&uid, &movie.id).await?;
        println!("playback_info: sources={} play_session={:?}", pi.media_sources.len(), pi.play_session_id);
        if let Some(ms) = pi.media_sources.first() {
            println!("  source: id={:?} container={:?} direct_play={:?} streams={}", ms.id, ms.container, ms.supports_direct_play, ms.media_streams.len());
            let stream = client.stream_url(movie, Some(ms))?;
            println!("  stream_url ok prefix={} len={}", stream.starts_with(client.base_url()), stream.len());
        }
    }

    let search = client.search(&uid, "a", 5).await?;
    println!("search 'a': total={} returned={}", search.total_record_count, search.items.len());

    let sessions = client.get_sessions().await?;
    println!("sessions: {}", sessions.len());
    for s in sessions.iter().filter(|s| s.is_vesper()) {
        println!("  vesper session: device={:?} id={:?}", s.device_name, s.id);
    }

    match client.syncplay_list_groups().await {
        Ok(groups) => println!("syncplay groups: {}", groups.len()),
        Err(e) => println!("syncplay groups error: {e}"),
    }

    // Remote playstate on a random non-existent session should fail with HTTP error, not a parse error.
    match client.remote_playstate("00000000000000000000000000000000", PlaystateCommand::Stop, None).await {
        Ok(()) => println!("remote playstate: unexpected ok"),
        Err(e) => println!("remote playstate error (expected): {e}"),
    }
    Ok(())
}
