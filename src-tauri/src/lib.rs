mod commands;
mod handoff;
mod jellyfin_remote;
mod player;
mod remote;
mod rutracker;
mod settings;
mod state;
mod syncplay;
mod video;
#[cfg(target_os = "android")]
mod media3;

use std::sync::Arc;

use tauri::http;
use tauri::{Manager, UriSchemeContext, UriSchemeResponder};

use state::AppState;

/// Registers the MCP bridge plugin only in dev builds with `--features mcp-bridge`.
/// The bridge binds to localhost and scans ports from 9323 (Vesper's own range,
/// so it never collides with other Tauri apps using the default 9223).
trait MaybeMcpBridge {
    fn maybe_mcp_bridge(self) -> Self;
}

trait MaybeAndroidMedia3 {
    fn maybe_android_media3(self) -> Self;
}

#[cfg(target_os = "android")]
impl MaybeAndroidMedia3 for tauri::Builder<tauri::Wry> {
    fn maybe_android_media3(self) -> Self {
        self.plugin(crate::media3::init())
    }
}

#[cfg(not(target_os = "android"))]
impl<R: tauri::Runtime> MaybeAndroidMedia3 for tauri::Builder<R> {
    fn maybe_android_media3(self) -> Self {
        self
    }
}

impl<R: tauri::Runtime> MaybeMcpBridge for tauri::Builder<R> {
    fn maybe_mcp_bridge(self) -> Self {
        #[cfg(all(debug_assertions, feature = "mcp-bridge"))]
        {
            let port = std::env::var("VESPER_MCP_PORT")
                .ok()
                .and_then(|value| value.parse::<u16>().ok())
                .unwrap_or(9323);
            self.plugin(
                tauri_plugin_mcp_bridge::Builder::new()
                    .bind_address("127.0.0.1")
                    .base_port(port)
                    .build(),
            )
        }
        #[cfg(not(all(debug_assertions, feature = "mcp-bridge")))]
        {
            self
        }
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    init_tracing();
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .maybe_android_media3()
        .register_asynchronous_uri_scheme_protocol("vesperimg", image_protocol)
        .maybe_mcp_bridge()
        .setup(|app| {
            let handle = app.handle().clone();
            let state = AppState::initialize(&handle)
                .map_err(|e| -> Box<dyn std::error::Error> { e.into() })?;
            state.start_socket(&handle);
            state.remote.start_ticker();
            state.syncplay.start_ticker();
            let relay_url = state.settings_snapshot().relay_url;
            let has_session = state.session().is_ok();
            let remote = Arc::clone(&state.remote);
            app.manage(state);
            let prefetch_handle = handle.clone();
            tauri::async_runtime::spawn(async move {
                let state = prefetch_handle.state::<AppState>();
                commands::prefetch_home_data(&state).await;
            });
            rutracker::start_ticker(handle.clone());
            configure_native_window(&handle);
            if let Some(url) = relay_url {
                if has_session {
                    tauri::async_runtime::spawn(async move {
                        let _ = remote.connect(url).await;
                    });
                }
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::app_info,
            commands::app_exit,
            commands::android_set_immersive,
            commands::set_status_bar_style,
            commands::set_device_name,
            commands::probe_server,
            commands::discover_servers,
            commands::list_servers,
            commands::login_server,
            commands::select_server,
            commands::remove_server,
            commands::home_data,
            commands::cached_home_data,
            commands::library_items,
            commands::get_item,
            commands::get_similar,
            commands::get_seasons,
            commands::get_episodes,
            commands::search_items,
            commands::set_played,
            commands::set_favorite,
            commands::refresh_library,
            commands::cache_stats,
            commands::clear_cache,
            commands::player_play_items,
            commands::player_snapshot,
            commands::player_live_position,
            commands::player_diagnostics,
            commands::player_metrics,
            commands::player_toggle,
            commands::player_play,
            commands::player_pause,
            commands::player_seek,
            commands::player_next,
            commands::player_previous,
            commands::player_stop,
            commands::player_set_volume,
            commands::player_set_muted,
            commands::player_set_audio_track,
            commands::player_set_subtitle_track,
            commands::player_set_subtitle_stream_index,
            commands::player_set_audio_stream_index,
            commands::player_set_fullscreen,
            commands::player_set_speed,
            commands::player_set_video_scaling,
            commands::player_refresh_scaling,
            commands::player_set_audio_leveling,
            commands::player_set_video_surface_visible,
            commands::player_set_video_blur,
            commands::player_set_repeat,
            commands::series_quality,
            commands::player_play_index,
            commands::player_append_items,
            commands::player_remove_item,
            commands::remote_status,
            commands::remote_connect,
            commands::remote_disconnect,
            commands::remote_send_command,
            commands::remote_command_on_session,
            commands::remote_sessions,
            commands::remote_play_on_session,
            commands::handoff_start,
            commands::remote_playstate_on_session,
            commands::syncplay_status,
            commands::syncplay_create_group,
            commands::syncplay_join_group,
            commands::syncplay_leave_group,
            commands::syncplay_refresh_groups,
            commands::syncplay_pause,
            commands::syncplay_unpause,
            commands::syncplay_stop,
            commands::syncplay_seek,
            commands::syncplay_set_playlist_item,
            commands::syncplay_set_new_queue,
            commands::qb_get_config,
            commands::qb_save_config,
            commands::qb_test_connection,
            commands::qb_categories,
            commands::qb_create_category,
            commands::qb_torrents,
            commands::qb_add_magnet,
            commands::qb_add_torrent_file,
            commands::qb_pause,
            commands::qb_resume,
            commands::qb_delete,
            commands::qb_set_category,
            commands::rutracker_get_config,
            commands::rutracker_save_config,
            commands::rutracker_login,
            commands::rutracker_logout,
            commands::rutracker_status,
            commands::rutracker_search,
            commands::rutracker_download,
            commands::rutracker_tracking_list,
            commands::rutracker_tracking_add,
            commands::rutracker_tracking_update,
            commands::rutracker_tracking_remove,
            commands::rutracker_tracking_check,
            commands::rutracker_tracking_grab,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Vesper");
}

/// Platform-native window shaping that Tauri's cross-platform config cannot express:
/// macOS keeps the native rounded corners/shadow of a titled window with an
/// overlay titlebar while hiding the system traffic lights (Vesper draws its own);
/// Windows 11 gets DWM rounded corners for the frameless transparent window.
fn configure_native_window(app: &tauri::AppHandle) {
    #[cfg(target_os = "macos")]
    {
        use std::ffi::c_void;
        extern "C" {
            fn vesper_window_configure(ns_window: *mut c_void);
        }
        let Some(window) = app.get_webview_window("main") else {
            return;
        };
        match window.ns_window() {
            Ok(ptr) => unsafe { vesper_window_configure(ptr as *mut c_void) },
            Err(e) => tracing::warn!("window: ns_window unavailable: {e}"),
        }
    }
    #[cfg(target_os = "windows")]
    {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        let Some(window) = app.get_webview_window("main") else {
            return;
        };
        let handle = match window.window_handle() {
            Ok(handle) => handle,
            Err(e) => {
                tracing::warn!("window: hwnd unavailable: {e}");
                return;
            }
        };
        if let RawWindowHandle::Win32(handle) = handle.as_raw() {
            const DWMWA_WINDOW_CORNER_PREFERENCE: u32 = 33;
            const DWMWCP_ROUND: i32 = 2;
            #[link(name = "dwmapi")]
            extern "system" {
                fn DwmSetWindowAttribute(
                    hwnd: *mut core::ffi::c_void,
                    attribute: u32,
                    value: *const core::ffi::c_void,
                    size: u32,
                ) -> i32;
            }
            let preference = DWMWCP_ROUND;
            let result = unsafe {
                DwmSetWindowAttribute(
                    handle.hwnd.get() as *mut core::ffi::c_void,
                    DWMWA_WINDOW_CORNER_PREFERENCE,
                    &preference as *const i32 as *const core::ffi::c_void,
                    std::mem::size_of::<i32>() as u32,
                )
            };
            if result != 0 {
                tracing::debug!("window: DWM rounded corners unavailable (0x{result:08x})");
            }
        }
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = app;
    }
}

fn init_tracing() {
    use tracing_subscriber::EnvFilter;
    let default = if cfg!(debug_assertions) {
        "info,vesper=debug,vesper_playback=debug,vesper_jellyfin=debug,vesper_syncplay=debug,vesper_remote=debug"
    } else {
        "warn"
    };
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new(default));
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr)
        .with_ansi(false)
        .try_init();
}

fn image_protocol(
    ctx: UriSchemeContext<'_, tauri::Wry>,
    request: http::Request<Vec<u8>>,
    responder: UriSchemeResponder,
) {
    let app = ctx.app_handle().clone();
    let uri = request.uri().clone();
    tauri::async_runtime::spawn(async move {
        let response = serve_image(app, uri).await;
        responder.respond(response);
    });
}

fn text_response(status: u16, message: &str) -> http::Response<Vec<u8>> {
    http::Response::builder()
        .status(status)
        .header("Content-Type", "text/plain; charset=utf-8")
        .header("Cache-Control", "no-store")
        .body(message.as_bytes().to_vec())
        .unwrap_or_else(|_| http::Response::new(Vec::new()))
}

fn bytes_response(content_type: String, bytes: Vec<u8>) -> http::Response<Vec<u8>> {
    http::Response::builder()
        .status(200)
        .header("Content-Type", content_type)
        .header("Cache-Control", "public, max-age=86400")
        // Lets the mobile item page sample the poster's top band for the
        // adaptive status bar tone without tainting the canvas.
        .header("Access-Control-Allow-Origin", "*")
        .body(bytes)
        .unwrap_or_else(|_| http::Response::new(Vec::new()))
}

fn percent_decode(value: &str) -> String {
    url::form_urlencoded::parse(format!("v={value}").as_bytes())
        .next()
        .map(|(_, v)| v.to_string())
        .unwrap_or_else(|| value.to_string())
}

async fn serve_image(app: tauri::AppHandle, uri: http::Uri) -> http::Response<Vec<u8>> {
    let path = uri.path().trim_start_matches('/');
    let parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
    // `image/{itemId}/{type}` serves Jellyfin item artwork;
    // `image/user/{userId}/{type}` serves account avatars (`/Users/{id}/Images/...`).
    let (is_user, owner_id, image_type) = match parts.as_slice() {
        ["image", "user", user_id, image_type, ..] => {
            (true, percent_decode(user_id), percent_decode(image_type))
        }
        ["image", item_id, image_type, ..] => {
            (false, percent_decode(item_id), percent_decode(image_type))
        }
        _ => return text_response(404, "unknown image path"),
    };
    if owner_id.is_empty() || image_type.is_empty() || !image_type.chars().all(|c| c.is_ascii_alphabetic()) {
        return text_response(400, "bad image request");
    }
    let mut tag: Option<String> = None;
    let mut index: Option<u32> = None;
    let mut max: Option<u32> = None;
    let mut quality: Option<u8> = None;
    for (key, value) in url::form_urlencoded::parse(uri.query().unwrap_or("").as_bytes()) {
        match key.as_ref() {
            "tag" => tag = Some(value.to_string()),
            "index" => index = value.parse().ok(),
            "max" => max = value.parse().ok(),
            "quality" => quality = value.parse().ok(),
            _ => {}
        }
    }
    let state = app.state::<AppState>();
    let Some(session) = state.active.read().unwrap_or_else(|p| p.into_inner()).clone() else {
        return text_response(503, "no active Jellyfin session");
    };
    let cache = Arc::clone(&state.cache);
    let kind = if is_user { "user" } else { "item" };
    let key = format!(
        "img|{}|{}|{}|{}|{}|{}|{}|{}|{}",
        session.profile.id,
        session.user_id,
        kind,
        owner_id,
        image_type,
        index.unwrap_or(0),
        max.unwrap_or(0),
        tag.clone().unwrap_or_default(),
        quality.unwrap_or(0),
    );
    if let Some(blob) = cache.get(&key) {
        return bytes_response(blob.content_type, blob.bytes);
    }
    let fetched = if is_user {
        session
            .client
            .fetch_user_image(&owner_id, &image_type, index, max, max, tag.as_deref(), quality)
            .await
    } else {
        session
            .client
            .fetch_image(&owner_id, &image_type, index, max, max, tag.as_deref(), quality)
            .await
    };
    match fetched {
        Ok(blob) => {
            let _ = cache.put(&key, &blob.content_type, &blob.bytes);
            bytes_response(blob.content_type, blob.bytes)
        }
        Err(e) => {
            tracing::debug!("image fetch failed {kind} {owner_id}/{image_type}: {e}");
            text_response(404, "image unavailable")
        }
    }
}
