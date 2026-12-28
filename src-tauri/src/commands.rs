use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use base64::Engine as _;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, State};
use vesper_cache::CacheStats;
use vesper_core::{normalize_server_url, DeviceIdentity, VesperError};
use vesper_jellyfin::{
    BaseItemDto, ItemQuery, ItemsResult, JellyfinClient, PlayCommand, PlaystateCommand,
    SessionInfoDto, ITEM_FIELDS,
};
use vesper_playback::{RepeatMode, VideoScalingMode};
use vesper_qbittorrent::{
    QbAddResult, QbCategory, QbConfig, QbConnectionInfo, QbSecret, QbTorrent,
};
use vesper_remote::RemoteCommand;
use vesper_rutracker::{
    normalize_base_url, Release, RutrackerConfig, RutrackerConfigView, RutrackerStatus,
    SearchResponse, TrackingAddOptions, TrackingCheckResult, TrackingSnapshot, DEFAULT_BASE_URL,
};

use crate::player::PlayerSnapshot;
use crate::remote::RelayStatus;
use crate::rutracker::{
    clear_rt_password, load_auth, load_rt_secret, rt_secret_key, save_rt_password,
};
use crate::settings::{ActiveSession, qb_secret_key, token_key, unix_now, ServerProfile};
use crate::state::{err_to_string, AppState};
use crate::syncplay::SyncPlaySnapshot;

// ---------------------------------------------------------------- app / auth

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VideoResolution {
    pub width: i32,
    pub height: i32,
}

static SERIES_QUALITY_CACHE: OnceLock<Mutex<HashMap<String, Option<VideoResolution>>>> =
    OnceLock::new();

/// Largest video resolution among a series' first playable episodes; powers
/// the quality badge on series covers (series items carry no MediaSources).
#[tauri::command]
pub async fn series_quality(
    state: State<'_, AppState>,
    series_id: String,
) -> Result<Option<VideoResolution>, String> {
    let session = state.session()?;
    let cache = SERIES_QUALITY_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let key = format!("{}:{series_id}", session.profile.id);
    if let Some(cached) = cache
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .get(&key)
        .copied()
    {
        return Ok(cached);
    }
    let disk_key = format!("quality-v1\u{1f}{}\u{1f}{series_id}", session.profile.id);
    if let Some(blob) = state.cache.get(&disk_key) {
        if let Ok(resolution) = serde_json::from_slice::<Option<VideoResolution>>(&blob.bytes) {
            cache
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .insert(key, resolution);
            return Ok(resolution);
        }
    }
    let resolution = session
        .client
        .get_series_video_resolution(&session.user_id, &series_id)
        .await
        .map_err(|e| e.to_string())?
        .map(|(width, height)| VideoResolution { width, height });
    cache
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .insert(key, resolution);
    if let Ok(bytes) = serde_json::to_vec(&resolution) {
        let cache = Arc::clone(&state.cache);
        tauri::async_runtime::spawn_blocking(move || {
            let _ = cache.put(&disk_key, "application/json", &bytes);
        });
    }
    Ok(resolution)
}

/// Closes the app on Android (hardware/remote Back on the home screen).
#[tauri::command]
pub fn app_exit() -> Result<(), String> {
    #[cfg(target_os = "android")]
    {
        crate::media3::exit_app().map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Hides/shows Android system bars (immersive fullscreen video playback).
#[tauri::command]
pub fn android_set_immersive(hidden: bool) -> Result<(), String> {
    #[cfg(target_os = "android")]
    {
        crate::media3::set_immersive(hidden).map_err(|e| e.to_string())?;
    }
    #[cfg(not(target_os = "android"))]
    let _ = hidden;
    Ok(())
}

/// Tints the mobile status bar and switches its icon contrast. Item pages call
/// this with a tone sampled from the poster; desktop is a no-op.
#[tauri::command]
pub fn set_status_bar_style(color: Option<String>, dark_icons: bool) -> Result<(), String> {
    #[cfg(target_os = "android")]
    {
        crate::media3::set_system_bars(color.as_deref(), dark_icons).map_err(|e| e.to_string())?;
    }
    #[cfg(not(target_os = "android"))]
    let _ = (color, dark_icons);
    Ok(())
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppInfo {
    pub version: String,
    pub platform: String,
    pub device_id: String,
    pub device_name: String,
    pub mpv_available: bool,
    pub mpv_source: Option<String>,
    pub data_dir: String,
    pub cache_dir: String,
}

#[tauri::command]
pub fn app_info(state: State<'_, AppState>) -> AppInfo {
    let settings = state.settings_snapshot();
    AppInfo {
        version: vesper_core::APP_VERSION.to_string(),
        platform: std::env::consts::OS.to_string(),
        device_id: settings.device_id.clone(),
        device_name: settings.tooth_device_name(),
        mpv_available: state.player.backend_available(),
        mpv_source: state.player.backend_source(),
        data_dir: state.paths.data_dir.to_string_lossy().to_string(),
        cache_dir: state.paths.cache_dir.to_string_lossy().to_string(),
    }
}

#[tauri::command]
pub fn set_device_name(
    state: State<'_, AppState>,
    name: String,
) -> Result<AppInfo, String> {
    let trimmed = name.trim().to_string();
    let settings = state.update_settings(|s| {
        s.device_name = if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.clone())
        };
    })?;
    // Rebuild the active client so the new device name is used in auth headers.
    if let Some(session) = state.active.read().unwrap_or_else(|p| p.into_inner()).clone() {
        let device = settings.device();
        if let Ok(rebuilt) = crate::settings::ActiveSession::build(&session.profile, session.token.clone(), device) {
            *state.active.write().unwrap_or_else(|p| p.into_inner()) = Some(rebuilt);
        }
    }
    Ok(app_info(state))
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerProbe {
    pub url: String,
    pub name: String,
    pub version: Option<String>,
    pub server_id: Option<String>,
    pub startup_complete: bool,
}

#[tauri::command]
pub async fn probe_server(url: String) -> Result<ServerProbe, String> {
    let normalized = normalize_server_url(&url).map_err(err_to_string)?;
    let client = JellyfinClient::new(&normalized, None, DeviceIdentity::new("VESPERPROBE"))
        .map_err(err_to_string)?;
    let info = client.public_system_info().await.map_err(friendly_network_error)?;
    Ok(ServerProbe {
        url: normalized,
        name: info
            .server_name
            .filter(|n| !n.trim().is_empty())
            .unwrap_or_else(|| "Jellyfin".into()),
        version: info.version,
        server_id: info.id,
        startup_complete: info.startup_wizard_completed.unwrap_or(true),
    })
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscoveredServerView {
    pub url: String,
    pub name: String,
    pub version: Option<String>,
    pub server_id: Option<String>,
    pub startup_complete: bool,
    pub verified: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscoverResultView {
    pub servers: Vec<DiscoveredServerView>,
    pub diagnostics: vesper_jellyfin::DiscoveryDiagnostics,
}

/// Finds Jellyfin servers on the local network via the UDP discovery protocol
/// (port 7359), then verifies each candidate through `/System/Info/Public` so
/// the UI gets the real URL, server name, version and setup state. Diagnostics
/// describe interfaces, UDP sends, replies and probe failures.
#[tauri::command]
pub async fn discover_servers() -> Result<DiscoverResultView, String> {
    let outcome = vesper_jellyfin::discover_local_detailed(
        std::time::Duration::from_millis(1800),
    )
    .await;
    let mut diagnostics = outcome.diagnostics;
    let mut views = Vec::new();
    if !outcome.servers.is_empty() {
        let device = DeviceIdentity::new("VESPERDISCOVER");
        let probes = outcome.servers.into_iter().map(|server| {
            let device = device.clone();
            async move {
                let normalized =
                    normalize_server_url(&server.url).unwrap_or_else(|_| server.url.clone());
                let mut view = DiscoveredServerView {
                    url: normalized.clone(),
                    name: server.name.clone(),
                    version: None,
                    server_id: server.id.clone(),
                    startup_complete: true,
                    verified: false,
                };
                let mut probe_error: Option<String> = None;
                if let Ok(client) = JellyfinClient::new(&normalized, None, device) {
                    let probe = tokio::time::timeout(
                        std::time::Duration::from_millis(2500),
                        client.public_system_info(),
                    )
                    .await;
                    match probe {
                        Ok(Ok(info)) => {
                            view.url = client.base_url().to_string();
                            if let Some(name) =
                                info.server_name.filter(|n| !n.trim().is_empty())
                            {
                                view.name = name;
                            }
                            view.version = info.version;
                            view.server_id = info.id.or(view.server_id);
                            view.startup_complete =
                                info.startup_wizard_completed.unwrap_or(true);
                            view.verified = true;
                        }
                        Ok(Err(err)) => probe_error = Some(err.to_string()),
                        Err(_) => probe_error = Some("timeout 2.5s".into()),
                    }
                } else {
                    probe_error = Some("некорректный URL".into());
                }
                (view, probe_error)
            }
        });
        for (view, probe_error) in futures_util::future::join_all(probes).await {
            if let Some(error) = probe_error {
                diagnostics.notes.push(format!(
                    "HTTP probe {} failed: {error}",
                    view.url
                ));
            }
            views.push(view);
        }
        views.sort_by(|a, b| {
            b.verified
                .cmp(&a.verified)
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
                .then_with(|| a.url.cmp(&b.url))
        });
    }
    Ok(DiscoverResultView {
        servers: views,
        diagnostics,
    })
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerView {
    pub id: String,
    pub name: String,
    pub url: String,
    pub user_id: String,
    pub user_name: String,
    pub user_image_tag: Option<String>,
    pub server_version: Option<String>,
    pub active: bool,
}

fn server_view(profile: &ServerProfile, active: bool) -> ServerView {
    ServerView {
        id: profile.id.clone(),
        name: profile.name.clone(),
        url: profile.url.clone(),
        user_id: profile.user_id.clone(),
        user_name: profile.user_name.clone(),
        user_image_tag: profile.user_image_tag.clone(),
        server_version: profile.server_version.clone(),
        active,
    }
}

fn friendly_network_error(err: VesperError) -> String {
    match err {
        VesperError::Network(_) => "Не удалось подключиться к серверу. Проверьте адрес и доступность Jellyfin.".into(),
        VesperError::Auth(_) => "Неверный логин или пароль".into(),
        other => other.to_string(),
    }
}

#[tauri::command]
pub fn list_servers(state: State<'_, AppState>) -> Vec<ServerView> {
    let settings = state.settings_snapshot();
    let active = settings.active_server_id.clone();
    let connected = state.active.read().unwrap_or_else(|p| p.into_inner()).is_some();
    settings
        .servers
        .iter()
        .map(|p| server_view(p, connected && active.as_deref() == Some(p.id.as_str())))
        .collect()
}

#[tauri::command]
pub async fn login_server(
    app: AppHandle,
    state: State<'_, AppState>,
    url: String,
    username: String,
    password: String,
) -> Result<ServerView, String> {
    let normalized = normalize_server_url(&url).map_err(err_to_string)?;
    let device = state.device();
    let probe_client = JellyfinClient::new(&normalized, None, device.clone()).map_err(err_to_string)?;
    let info = probe_client
        .public_system_info()
        .await
        .map_err(friendly_network_error)?;
    if info.startup_wizard_completed == Some(false) {
        return Err("Jellyfin ещё не настроен: мастер первого запуска не завершён".into());
    }
    let auth = probe_client
        .authenticate_by_name(username.trim(), &password)
        .await
        .map_err(friendly_network_error)?;
    let token = auth
        .access_token
        .filter(|t| !t.is_empty())
        .ok_or_else(|| "Jellyfin не вернул токен доступа".to_string())?;
    let user = auth
        .user
        .ok_or_else(|| "Jellyfin не вернул данные пользователя".to_string())?;
    let existing = state
        .settings_snapshot()
        .servers
        .into_iter()
        .find(|s| s.url == normalized && s.user_id == user.id);
    let profile = ServerProfile {
        id: existing
            .as_ref()
            .map(|s| s.id.clone())
            .unwrap_or_else(|| uuid::Uuid::new_v4().simple().to_string()),
        name: info
            .server_name
            .clone()
            .filter(|n| !n.trim().is_empty())
            .unwrap_or_else(|| "Jellyfin".into()),
        url: normalized.clone(),
        user_id: user.id.clone(),
        user_name: if user.name.trim().is_empty() {
            username.trim().to_string()
        } else {
            user.name.clone()
        },
        user_image_tag: user.primary_image_tag.clone(),
        server_id: info.id.clone().or(auth.server_id.clone()),
        server_version: info.version.clone(),
        created_at: existing.map(|s| s.created_at).unwrap_or_else(unix_now),
    };
    state
        .secrets
        .set(&token_key(&profile.id), &token)
        .map_err(err_to_string)?;
    state.update_settings(|s| {
        s.servers.retain(|s| s.id != profile.id);
        s.servers.push(profile.clone());
        s.active_server_id = Some(profile.id.clone());
    })?;
    state.activate(&app, &profile)?;
    Ok(server_view(&profile, true))
}

#[tauri::command]
pub fn select_server(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> Result<ServerView, String> {
    let profile = state
        .settings_snapshot()
        .servers
        .into_iter()
        .find(|s| s.id == id)
        .ok_or_else(|| "Сервер не найден".to_string())?;
    state.update_settings(|s| s.active_server_id = Some(profile.id.clone()))?;
    state.activate(&app, &profile)?;
    Ok(server_view(&profile, true))
}

#[tauri::command]
pub fn remove_server(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> Result<Vec<ServerView>, String> {
    let was_active = state.settings_snapshot().active_server_id.as_deref() == Some(id.as_str());
    state.secrets.delete(&token_key(&id));
    state.update_settings(|s| {
        s.servers.retain(|s| s.id != id);
        if s.active_server_id.as_deref() == Some(id.as_str()) {
            s.active_server_id = None;
        }
    })?;
    if was_active {
        state.clear_active(&app);
    }
    Ok(list_servers(state))
}

// ---------------------------------------------------------------- library / items

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct HomeData {
    pub resume: Vec<BaseItemDto>,
    pub next_up: Vec<BaseItemDto>,
    pub latest: Vec<BaseItemDto>,
    /// Home catalog: when something is unfinished, the first entry is the most
    /// recently played unfinished Movie/Series/Episode (one click resumes it);
    /// the rest are unwatched Movies/Series, freshly added first.
    pub catalog: Vec<BaseItemDto>,
    pub libraries: Vec<BaseItemDto>,
}

/// Most recently played unfinished video in the resume list. Episodes stand
/// for their series; `LastPlayedDate` is descending, missing dates go last.
fn last_unfinished(resume: &[BaseItemDto]) -> Option<BaseItemDto> {
    let mut candidates: Vec<&BaseItemDto> = resume
        .iter()
        .filter(|item| matches!(item.item_type.as_deref(), Some("Movie" | "Series" | "Episode")))
        .collect();
    candidates.sort_by(|a, b| {
        let date_a = a
            .user_data
            .as_ref()
            .and_then(|u| u.last_played_date.as_deref())
            .unwrap_or("");
        let date_b = b
            .user_data
            .as_ref()
            .and_then(|u| u.last_played_date.as_deref())
            .unwrap_or("");
        date_b.cmp(date_a)
    });
    candidates.first().map(|item| (*item).clone())
}

/// Keeps only fresh, unwatched Movies/Series for the home catalog.
fn unwatched_catalog(
    items: Vec<BaseItemDto>,
    resume: &[BaseItemDto],
    limit: usize,
) -> Vec<BaseItemDto> {
    use std::collections::HashSet;

    let mut in_progress: HashSet<String> = HashSet::new();
    for item in resume {
        in_progress.insert(item.id.clone());
        if item.item_type.as_deref() == Some("Episode") {
            if let Some(series_id) = &item.series_id {
                in_progress.insert(series_id.clone());
            }
        }
    }
    let mut seen: HashSet<String> = HashSet::new();
    items
        .into_iter()
        .filter(|item| {
            let kind = item.item_type.as_deref().unwrap_or("");
            if kind != "Movie" && kind != "Series" {
                return false;
            }
            if !seen.insert(item.id.clone()) || in_progress.contains(&item.id) {
                return false;
            }
            if item.user_data.as_ref().and_then(|u| u.played) == Some(true) {
                return false;
            }
            if item.playback_position_ticks() > 0 || item.played_percentage() > 0.0 {
                return false;
            }
            true
        })
        .take(limit)
        .collect()
}

fn home_cache_key(profile_id: &str, user_id: &str) -> String {
    format!("home-v1\u{1f}{profile_id}\u{1f}{user_id}")
}

fn persist_home_cache(state: &AppState, session: &ActiveSession, home: &HomeData) {
    let cache = Arc::clone(&state.cache);
    let key = home_cache_key(&session.profile.id, &session.user_id);
    if let Ok(bytes) = serde_json::to_vec(home) {
        tauri::async_runtime::spawn_blocking(move || {
            let _ = cache.put(&key, "application/json", &bytes);
        });
    }
}

async fn load_home_data(session: &ActiveSession) -> Result<HomeData, String> {
    let (resume, next_up, latest, libraries, catalog) = tokio::join!(
        session.client.get_resume(&session.user_id, 12),
        session.client.get_next_up(&session.user_id, 12),
        session.client.get_latest(&session.user_id, 16, None),
        session.client.get_libraries(&session.user_id),
        session.client.get_unwatched_catalog(&session.user_id, 48),
    );
    let first_error = resume
        .as_ref()
        .err()
        .or(next_up.as_ref().err())
        .or(latest.as_ref().err())
        .or(libraries.as_ref().err())
        .map(|e| e.to_string());
    if let Some(err) = first_error {
        return Err(err);
    }
    let resume_items = resume.map(|r| r.items).unwrap_or_default();
    let catalog_items = match catalog {
        Ok(result) => result.items,
        Err(err) => {
            tracing::warn!("home: unwatched catalog request failed: {err}");
            Vec::new()
        }
    };
    let mut full_catalog: Vec<BaseItemDto> = Vec::new();
    let mut seen_catalog: std::collections::HashSet<String> = std::collections::HashSet::new();
    if let Some(pinned) = last_unfinished(&resume_items) {
        seen_catalog.insert(pinned.id.clone());
        full_catalog.push(pinned);
    }
    for item in unwatched_catalog(catalog_items, &resume_items, 24) {
        if seen_catalog.insert(item.id.clone()) {
            full_catalog.push(item);
        }
    }
    Ok(HomeData {
        catalog: full_catalog,
        resume: resume_items,
        next_up: next_up.map(|r| r.items).unwrap_or_default(),
        latest: latest.unwrap_or_default(),
        libraries: libraries.unwrap_or_default(),
    })
}

async fn load_and_persist_home(state: &AppState, session: &ActiveSession) -> Result<HomeData, String> {
    let result = load_home_data(session).await;
    if let Ok(home) = &result {
        persist_home_cache(state, session, home);
    }
    result
}

/// Starts the home network refresh during app setup so it overlaps WebView
/// startup; the `home_data` command awaits this same request.
pub async fn prefetch_home_data(state: &AppState) {
    let Ok(session) = state.session() else {
        return;
    };
    let _ = home_for_session(state, &session).await;
}

async fn home_for_session(state: &AppState, session: &ActiveSession) -> Result<HomeData, String> {
    let key = home_cache_key(&session.profile.id, &session.user_id);
    let cell = {
        let mut guard = state.home_prefetch.lock().unwrap_or_else(|p| p.into_inner());
        match guard.as_ref() {
            Some((cached_key, cell)) if cached_key == &key => Arc::clone(cell),
            _ => {
                let cell = Arc::new(tokio::sync::OnceCell::new());
                *guard = Some((key, Arc::clone(&cell)));
                cell
            }
        }
    };
    let result = cell
        .get_or_init(|| load_and_persist_home(state, session))
        .await;
    result.clone()
}

/// Last successful home payload for the active profile, served straight from
/// the disk cache so the home screen paints before the network round-trips.
#[tauri::command]
pub fn cached_home_data(state: State<'_, AppState>) -> Option<HomeData> {
    let session = state.session().ok()?;
    let key = home_cache_key(&session.profile.id, &session.user_id);
    let blob = state.cache.get(&key)?;
    serde_json::from_slice(&blob.bytes).ok()
}

#[tauri::command]
pub async fn home_data(state: State<'_, AppState>) -> Result<HomeData, String> {
    let session = state.session()?;
    home_for_session(&state, &session).await
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct LibraryQuery {
    pub search: Option<String>,
    pub start_index: Option<i64>,
    pub limit: Option<i64>,
    pub sort_by: Option<String>,
    pub sort_order: Option<String>,
    pub include_item_types: Vec<String>,
    pub genres: Vec<String>,
    pub is_favorite: Option<bool>,
}

fn default_types_for_library(collection_type: Option<&str>) -> Vec<&'static str> {
    match collection_type.unwrap_or("") {
        "movies" => vec!["Movie"],
        "tvshows" => vec!["Series"],
        "music" => vec!["MusicAlbum"],
        "musicvideos" => vec!["MusicVideo"],
        "homevideos" => vec!["Video"],
        "boxsets" => vec!["BoxSet"],
        "books" => vec!["Book"],
        "playlists" => vec!["Playlist"],
        _ => vec![],
    }
}

#[tauri::command]
pub async fn library_items(
    state: State<'_, AppState>,
    library_id: String,
    collection_type: Option<String>,
    query: LibraryQuery,
) -> Result<ItemsResult, String> {
    let session = state.session()?;
    let limit = query.limit.unwrap_or(60).clamp(1, 200);
    let mut q = ItemQuery::new()
        .parent(library_id)
        .recursive(true)
        .page(query.start_index.unwrap_or(0).max(0), limit)
        .sort(
            query.sort_by.as_deref().unwrap_or("SortName"),
            query.sort_order.as_deref().unwrap_or("Ascending"),
        )
        .fields(ITEM_FIELDS)
        .with_images();
    if !query.include_item_types.is_empty() {
        let types: Vec<&str> = query.include_item_types.iter().map(String::as_str).collect();
        q = q.types(&types);
    } else {
        let types = default_types_for_library(collection_type.as_deref());
        if !types.is_empty() {
            q = q.types(&types);
        }
    }
    if let Some(term) = query.search.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
        q = q.search(term);
    }
    if let Some(genre) = query.genres.first().filter(|g| !g.trim().is_empty()) {
        q = q.genre(genre);
    }
    if let Some(fav) = query.is_favorite {
        q.is_favorite = Some(fav);
    }
    session
        .client
        .get_items(&session.user_id, &q)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn get_item(state: State<'_, AppState>, item_id: String) -> Result<BaseItemDto, String> {
    let session = state.session()?;
    session
        .client
        .get_item(&session.user_id, &item_id)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn get_similar(
    state: State<'_, AppState>,
    item_id: String,
    limit: Option<i64>,
) -> Result<Vec<BaseItemDto>, String> {
    let session = state.session()?;
    session
        .client
        .get_similar(&session.user_id, &item_id, limit.unwrap_or(12))
        .await
        .map(|r| r.items)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn get_seasons(
    state: State<'_, AppState>,
    series_id: String,
) -> Result<Vec<BaseItemDto>, String> {
    let session = state.session()?;
    session
        .client
        .get_seasons(&session.user_id, &series_id)
        .await
        .map(|r| r.items)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn get_episodes(
    state: State<'_, AppState>,
    series_id: String,
    season_id: Option<String>,
) -> Result<Vec<BaseItemDto>, String> {
    let session = state.session()?;
    session
        .client
        .get_episodes(&session.user_id, &series_id, season_id.as_deref())
        .await
        .map(|r| r.items)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn search_items(
    state: State<'_, AppState>,
    term: String,
) -> Result<ItemsResult, String> {
    let session = state.session()?;
    session
        .client
        .search(&session.user_id, term.trim(), 40)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn set_played(
    state: State<'_, AppState>,
    item_id: String,
    played: bool,
) -> Result<(), String> {
    let session = state.session()?;
    session
        .client
        .set_played(&session.user_id, &item_id, played)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn set_favorite(
    state: State<'_, AppState>,
    item_id: String,
    favorite: bool,
) -> Result<(), String> {
    let session = state.session()?;
    session
        .client
        .set_favorite(&session.user_id, &item_id, favorite)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn refresh_library(state: State<'_, AppState>) -> Result<(), String> {
    let session = state.session()?;
    session.client.refresh_library().await.map_err(|e| e.to_string())
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CacheInfo {
    #[serde(flatten)]
    pub stats: CacheStats,
    pub data_dir: String,
}

#[tauri::command]
pub fn cache_stats(state: State<'_, AppState>) -> CacheInfo {
    CacheInfo {
        stats: state.cache.stats(),
        data_dir: state.paths.data_dir.to_string_lossy().to_string(),
    }
}

#[tauri::command]
pub fn clear_cache(state: State<'_, AppState>) -> Result<CacheStats, String> {
    state.cache.clear().map_err(err_to_string)?;
    Ok(state.cache.stats())
}

// ---------------------------------------------------------------- player

#[tauri::command]
pub async fn player_play_items(
    state: State<'_, AppState>,
    item_ids: Vec<String>,
    start_index: usize,
    shuffle: bool,
    start_position_ticks: Option<i64>,
) -> Result<PlayerSnapshot, String> {
    state
        .player
        .play_items(item_ids, start_index, shuffle, start_position_ticks)
        .await
}

#[tauri::command]
pub fn player_snapshot(state: State<'_, AppState>) -> PlayerSnapshot {
    state.player.snapshot()
}

#[tauri::command]
pub fn player_live_position(state: State<'_, AppState>) -> i64 {
    state.player.live_position_ticks()
}

#[tauri::command]
pub fn player_diagnostics(state: State<'_, AppState>) -> String {
    state.player.diagnostics()
}

#[tauri::command]
pub fn player_metrics(state: State<'_, AppState>) -> crate::player::PlayerMetrics {
    state.player.snapshot().metrics
}

#[tauri::command]
pub async fn player_toggle(state: State<'_, AppState>) -> Result<PlayerSnapshot, String> {
    state.player.toggle()
}

#[tauri::command]
pub async fn player_play(state: State<'_, AppState>) -> Result<PlayerSnapshot, String> {
    state.player.play()
}

#[tauri::command]
pub async fn player_pause(state: State<'_, AppState>) -> Result<PlayerSnapshot, String> {
    state.player.pause()
}

#[tauri::command]
pub async fn player_seek(
    state: State<'_, AppState>,
    position_ticks: i64,
) -> Result<PlayerSnapshot, String> {
    state.player.seek(position_ticks)
}

#[tauri::command]
pub async fn player_next(state: State<'_, AppState>) -> Result<PlayerSnapshot, String> {
    state.player.next().await
}

#[tauri::command]
pub async fn player_previous(state: State<'_, AppState>) -> Result<PlayerSnapshot, String> {
    state.player.previous().await
}

#[tauri::command]
pub async fn player_stop(state: State<'_, AppState>) -> Result<PlayerSnapshot, String> {
    state.player.stop()
}

#[tauri::command]
pub async fn player_set_volume(
    state: State<'_, AppState>,
    volume: f64,
) -> Result<PlayerSnapshot, String> {
    state.player.set_volume(volume)
}

#[tauri::command]
pub async fn player_set_muted(
    state: State<'_, AppState>,
    muted: bool,
) -> Result<PlayerSnapshot, String> {
    state.player.set_muted(muted)
}

#[tauri::command]
pub async fn player_set_audio_track(
    state: State<'_, AppState>,
    index: Option<i32>,
) -> Result<PlayerSnapshot, String> {
    state.player.set_audio_track(index.map(|i| i as i64))
}

#[tauri::command]
pub async fn player_set_subtitle_track(
    state: State<'_, AppState>,
    index: Option<i32>,
) -> Result<PlayerSnapshot, String> {
    state.player.set_subtitle_track(index.map(|i| i as i64))
}

#[tauri::command]
pub async fn player_set_subtitle_stream_index(
    state: State<'_, AppState>,
    index: i32,
) -> Result<PlayerSnapshot, String> {
    state.player.set_subtitle_stream_index(index)
}

#[tauri::command]
pub async fn player_set_audio_stream_index(
    state: State<'_, AppState>,
    index: i32,
) -> Result<PlayerSnapshot, String> {
    state.player.set_audio_stream_index(index)
}

#[tauri::command]
pub async fn player_set_fullscreen(
    state: State<'_, AppState>,
    enabled: bool,
) -> Result<PlayerSnapshot, String> {
    state.player.set_fullscreen(enabled)
}

#[tauri::command]
pub async fn player_set_speed(
    state: State<'_, AppState>,
    speed: f64,
) -> Result<PlayerSnapshot, String> {
    state.player.set_speed(speed)
}

#[tauri::command]
pub async fn player_set_video_scaling(
    state: State<'_, AppState>,
    mode: VideoScalingMode,
) -> Result<PlayerSnapshot, String> {
    state.update_settings(|s| s.video_scaling = mode)?;
    state.player.set_video_scaling(mode)
}

#[tauri::command]
pub async fn player_refresh_scaling(state: State<'_, AppState>) -> Result<(), String> {
    state.player.refresh_video_scaling()
}

#[tauri::command]
pub async fn player_set_audio_leveling(
    state: State<'_, AppState>,
    mode: vesper_playback::AudioLevelingMode,
) -> Result<PlayerSnapshot, String> {
    state.player.set_audio_leveling(mode)?;
    state.update_settings(|s| s.audio_leveling = mode)?;
    Ok(state.player.snapshot())
}

#[tauri::command]
pub async fn player_set_video_surface_visible(
    state: State<'_, AppState>,
    visible: bool,
) -> Result<(), String> {
    state.player.set_video_surface_visible(visible);
    Ok(())
}

/// Blur strength (0 = sharp, 1 = fully blurred) for the native video surface.
/// Used for the pre-playback blurred frame and its smooth unblur on start.
#[tauri::command]
pub async fn player_set_video_blur(
    state: State<'_, AppState>,
    strength: f64,
    duration_ms: u64,
) -> Result<(), String> {
    state
        .player
        .set_video_blur(strength.clamp(0.0, 1.0) as f32, duration_ms);
    Ok(())
}

#[tauri::command]
pub async fn player_set_repeat(
    state: State<'_, AppState>,
    mode: RepeatMode,
) -> Result<PlayerSnapshot, String> {
    state.player.set_repeat(mode)
}

#[tauri::command]
pub async fn player_play_index(
    state: State<'_, AppState>,
    index: usize,
) -> Result<PlayerSnapshot, String> {
    state.player.play_index(index).await
}

#[tauri::command]
pub async fn player_append_items(
    state: State<'_, AppState>,
    item_ids: Vec<String>,
    next: bool,
) -> Result<PlayerSnapshot, String> {
    state.player.append_items(item_ids, next).await
}

#[tauri::command]
pub async fn player_remove_item(
    state: State<'_, AppState>,
    uid: String,
) -> Result<PlayerSnapshot, String> {
    state.player.remove_queue_item(&uid)
}

// ---------------------------------------------------------------- remote control

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionView {
    pub id: String,
    pub device_name: String,
    pub client: String,
    pub user_name: String,
    pub is_self: bool,
    pub supports_remote_control: bool,
    pub now_playing: Option<BaseItemDto>,
    pub is_paused: bool,
    pub position_ticks: i64,
    pub volume_level: Option<i32>,
    pub is_muted: bool,
}

impl SessionView {
    fn from_session(session: &SessionInfoDto, my_device_id: &str) -> Self {
        let play_state = session.play_state.clone().unwrap_or_default();
        Self {
            id: session.id.clone().unwrap_or_default(),
            device_name: session.device_name.clone().unwrap_or_else(|| "Vesper".into()),
            client: session.client_name().to_string(),
            user_name: session.user_name.clone().unwrap_or_default(),
            is_self: session.device_id.as_deref() == Some(my_device_id),
            supports_remote_control: session.supports_remote_control.unwrap_or(false),
            now_playing: session.now_playing_item.clone(),
            is_paused: play_state.is_paused.unwrap_or(false),
            position_ticks: play_state.position_ticks.unwrap_or(0),
            volume_level: play_state.volume_level,
            is_muted: play_state.is_muted.unwrap_or(false),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteOverview {
    pub sessions: Vec<SessionView>,
    pub relay: RelayStatus,
}

#[tauri::command]
pub fn remote_status(state: State<'_, AppState>) -> RelayStatus {
    state.remote.status()
}

#[tauri::command]
pub async fn remote_connect(
    state: State<'_, AppState>,
    relay_url: Option<String>,
) -> Result<RelayStatus, String> {
    let url = match relay_url {
        Some(url) if !url.trim().is_empty() => {
            state.update_settings(|s| {
                s.relay_url = Some(url.trim().to_string());
            })?;
            url
        }
        _ => state
            .settings_snapshot()
            .relay_url
            .filter(|u| !u.trim().is_empty())
            .ok_or_else(|| "Укажите URL relay (ws:// или wss://)".to_string())?,
    };
    state.remote.connect(url).await
}

#[tauri::command]
pub fn remote_disconnect(state: State<'_, AppState>) -> RelayStatus {
    state.remote.disconnect()
}

/// Issue a general remote command through the Jellyfin server
/// (`POST /Sessions/{sessionId}/Command`). The command (with its arguments)
/// is forwarded by Jellyfin to the target client's WebSocket.
#[tauri::command]
pub async fn remote_command_on_session(
    state: State<'_, AppState>,
    session_id: String,
    command: String,
    arguments: Option<std::collections::HashMap<String, String>>,
) -> Result<(), String> {
    let session = state.session()?;
    let args: Vec<(String, String)> = arguments
        .unwrap_or_default()
        .into_iter()
        .collect();
    let arg_refs: Vec<(&str, &str)> = args
        .iter()
        .map(|(key, value)| (key.as_str(), value.as_str()))
        .collect();
    session
        .client
        .send_general_command_with_args(&session_id, &command, &arg_refs)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn remote_send_command(
    state: State<'_, AppState>,
    peer_id: String,
    command: RemoteCommand,
) -> Result<String, String> {
    state.remote.send_command(&peer_id, command)
}

#[tauri::command]
pub async fn remote_sessions(state: State<'_, AppState>) -> Result<RemoteOverview, String> {
    let session = state.session()?;
    let sessions = session
        .client
        .get_sessions()
        .await
        .map_err(|e| e.to_string())?;
    let my_device_id = session.client.device().id.clone();
    // Only Vesper clients that advertise remote-control support: Jellyfin keeps
    // stale sessions from old test clients/scripts forever, and they otherwise
    // flood the remote page with ghost cards. Also dedupe by device id (keep the
    // most relevant session per device).
    let mut best: std::collections::BTreeMap<String, &vesper_jellyfin::SessionInfoDto> =
        std::collections::BTreeMap::new();
    for candidate in sessions
        .iter()
        .filter(|s| s.is_vesper() && s.supports_remote_control.unwrap_or(false))
    {
        let key = candidate
            .device_id
            .clone()
            .or_else(|| candidate.id.clone())
            .unwrap_or_default();
        let replace = match best.get(&key) {
            None => true,
            Some(current) => {
                let candidate_playing = candidate.now_playing_item.is_some();
                let current_playing = current.now_playing_item.is_some();
                if candidate_playing != current_playing {
                    candidate_playing
                } else {
                    candidate.last_activity_date.as_deref().unwrap_or("")
                        > current.last_activity_date.as_deref().unwrap_or("")
                }
            }
        };
        if replace {
            best.insert(key, candidate);
        }
    }
    let mut views: Vec<SessionView> = best
        .values()
        .map(|s| SessionView::from_session(s, &my_device_id))
        .collect();
    views.sort_by(|a, b| {
        b.is_self
            .cmp(&a.is_self)
            .then_with(|| a.device_name.cmp(&b.device_name))
    });
    Ok(RemoteOverview {
        sessions: views,
        relay: state.remote.status(),
    })
}

fn parse_play_command(value: &str) -> Result<PlayCommand, String> {
    match value {
        "PlayNow" => Ok(PlayCommand::PlayNow),
        "PlayNext" => Ok(PlayCommand::PlayNext),
        "PlayLast" => Ok(PlayCommand::PlayLast),
        "PlayInstantMix" => Ok(PlayCommand::PlayInstantMix),
        "PlayShuffle" => Ok(PlayCommand::PlayShuffle),
        other => Err(format!("Неизвестная команда воспроизведения: {other}")),
    }
}

fn parse_playstate_command(value: &str) -> Result<PlaystateCommand, String> {
    match value {
        "Stop" => Ok(PlaystateCommand::Stop),
        "Pause" => Ok(PlaystateCommand::Pause),
        "Unpause" => Ok(PlaystateCommand::Unpause),
        "NextTrack" => Ok(PlaystateCommand::NextTrack),
        "PreviousTrack" => Ok(PlaystateCommand::PreviousTrack),
        "Seek" => Ok(PlaystateCommand::Seek),
        "Rewind" => Ok(PlaystateCommand::Rewind),
        "FastForward" => Ok(PlaystateCommand::FastForward),
        "PlayPause" => Ok(PlaystateCommand::PlayPause),
        other => Err(format!("Неизвестная команда управления: {other}")),
    }
}

#[tauri::command]
pub async fn remote_play_on_session(
    state: State<'_, AppState>,
    session_id: String,
    item_ids: Vec<String>,
    start_position_ticks: Option<i64>,
    play_command: String,
    media_source_id: Option<String>,
    start_index: Option<usize>,
) -> Result<(), String> {
    let session = state.session()?;
    let command = parse_play_command(&play_command)?;
    session
        .client
        .remote_play(
            &session_id,
            command,
            &item_ids,
            start_position_ticks,
            media_source_id.as_deref(),
            start_index,
        )
        .await
        .map_err(|e| e.to_string())
}

/// Start a seamless hand-off of local playback to another Vesper session
/// (prepares the target paused ahead of the source, synchronizes the position
/// and switches at the exact moment; see `handoff.rs`).
#[tauri::command]
pub async fn handoff_start(
    state: State<'_, AppState>,
    target_session_id: String,
) -> Result<(), String> {
    let player = state.player.clone();
    crate::handoff::start(&player, &target_session_id).await
}

#[tauri::command]
pub async fn remote_playstate_on_session(
    state: State<'_, AppState>,
    session_id: String,
    command: String,
    seek_position_ticks: Option<i64>,
) -> Result<(), String> {
    let session = state.session()?;
    let command = parse_playstate_command(&command)?;
    session
        .client
        .remote_playstate(&session_id, command, seek_position_ticks)
        .await
        .map_err(|e| e.to_string())
}

// ---------------------------------------------------------------- syncplay

#[tauri::command]
pub fn syncplay_status(state: State<'_, AppState>) -> SyncPlaySnapshot {
    state.syncplay.snapshot()
}

#[tauri::command]
pub async fn syncplay_create_group(
    state: State<'_, AppState>,
    name: String,
) -> Result<SyncPlaySnapshot, String> {
    state.syncplay.create_group(name).await
}

#[tauri::command]
pub async fn syncplay_join_group(
    state: State<'_, AppState>,
    group_id: String,
) -> Result<SyncPlaySnapshot, String> {
    state.syncplay.join_group(group_id).await
}

#[tauri::command]
pub async fn syncplay_leave_group(state: State<'_, AppState>) -> Result<SyncPlaySnapshot, String> {
    state.syncplay.leave_group().await
}

#[tauri::command]
pub async fn syncplay_refresh_groups(
    state: State<'_, AppState>,
) -> Result<SyncPlaySnapshot, String> {
    state.syncplay.refresh_groups().await
}

#[tauri::command]
pub async fn syncplay_pause(state: State<'_, AppState>) -> Result<(), String> {
    state.syncplay.pause().await
}

#[tauri::command]
pub async fn syncplay_unpause(state: State<'_, AppState>) -> Result<(), String> {
    state.syncplay.unpause().await
}

#[tauri::command]
pub async fn syncplay_stop(state: State<'_, AppState>) -> Result<(), String> {
    state.syncplay.stop().await
}

#[tauri::command]
pub async fn syncplay_seek(
    state: State<'_, AppState>,
    position_ticks: i64,
) -> Result<(), String> {
    state.syncplay.seek(position_ticks).await
}

#[tauri::command]
pub async fn syncplay_set_playlist_item(
    state: State<'_, AppState>,
    playlist_item_id: String,
) -> Result<(), String> {
    state.syncplay.set_playlist_item(playlist_item_id).await
}

#[tauri::command]
pub async fn syncplay_set_new_queue(
    state: State<'_, AppState>,
    item_ids: Vec<String>,
    playing_item_position: Option<i32>,
    start_position_ticks: Option<i64>,
) -> Result<(), String> {
    state
        .syncplay
        .set_new_queue(
            item_ids,
            playing_item_position.unwrap_or(0),
            start_position_ticks.unwrap_or(0),
        )
        .await
}

// ---------------------------------------------------------------- qBittorrent

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QbConfigView {
    pub config: QbConfig,
    pub has_password: bool,
    pub has_api_key: bool,
    pub secret_in_keyring: bool,
}

fn load_qb_secret(state: &AppState) -> QbSecret {
    state
        .secrets
        .get(&qb_secret_key())
        .and_then(|raw| serde_json::from_str::<QbSecret>(&raw).ok())
        .unwrap_or_default()
}

/// Return a cached qBittorrent client, logging in once per settings/secret pair.
/// The reqwest cookie jar keeps the qBittorrent SID cookie between calls.
pub(crate) async fn qb_ready_client(state: &AppState) -> Result<vesper_qbittorrent::QbClient, String> {
    let config = state.settings_snapshot().qbittorrent;
    let secret = load_qb_secret(state);
    let key = format!("{config:?}|{secret:?}");
    {
        let cache = state.qb_cache.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(entry) = cache.as_ref() {
            if entry.key == key {
                return Ok(entry.client.clone());
            }
        }
    }
    let client = vesper_qbittorrent::QbClient::new(&config, &secret).map_err(|e| e.to_string())?;
    if config.auth_mode == vesper_qbittorrent::QbAuthMode::Password {
        client
            .login(
                config.username.as_deref().unwrap_or(""),
                secret.password.as_deref().unwrap_or(""),
            )
            .await
            .map_err(|e| e.to_string())?;
    }
    *state.qb_cache.lock().unwrap_or_else(|p| p.into_inner()) = Some(crate::state::QbCacheEntry {
        key,
        client: client.clone(),
    });
    Ok(client)
}

#[tauri::command]
pub fn qb_get_config(state: State<'_, AppState>) -> QbConfigView {
    let config = state.settings_snapshot().qbittorrent;
    let secret = load_qb_secret(&state);
    QbConfigView {
        config,
        has_password: secret.password.as_deref().map(|p| !p.is_empty()).unwrap_or(false),
        has_api_key: secret.api_key.as_deref().map(|k| !k.is_empty()).unwrap_or(false),
        secret_in_keyring: state.secrets.get(&qb_secret_key()).is_some(),
    }
}

#[tauri::command]
pub fn qb_save_config(
    state: State<'_, AppState>,
    config: QbConfig,
    password: Option<String>,
    api_key: Option<String>,
    clear_secret: bool,
) -> Result<QbConfigView, String> {
    state.update_settings(|s| s.qbittorrent = config)?;
    *state.qb_cache.lock().unwrap_or_else(|p| p.into_inner()) = None;
    let key = qb_secret_key();
    if clear_secret {
        state.secrets.delete(&key);
    } else {
        let mut secret = load_qb_secret(&state);
        let mut changed = false;
        if let Some(pw) = password.filter(|p| !p.is_empty()) {
            secret.password = Some(pw);
            changed = true;
        }
        if let Some(api) = api_key.filter(|k| !k.trim().is_empty()) {
            secret.api_key = Some(api.trim().to_string());
            changed = true;
        }
        if changed {
            let raw = serde_json::to_string(&secret).map_err(err_to_string)?;
            state.secrets.set(&key, &raw).map_err(err_to_string)?;
        }
    }
    Ok(qb_get_config(state))
}

#[tauri::command]
pub async fn qb_test_connection(state: State<'_, AppState>) -> Result<QbConnectionInfo, String> {
    let config = state.settings_snapshot().qbittorrent;
    let secret = load_qb_secret(&state);
    let client = vesper_qbittorrent::QbClient::new(&config, &secret).map_err(|e| e.to_string())?;
    let info = client
        .test_connection(config.username.as_deref(), secret.password.as_deref())
        .await
        .map_err(|e| e.to_string())?;
    *state.qb_cache.lock().unwrap_or_else(|p| p.into_inner()) = None;
    Ok(info)
}

#[tauri::command]
pub async fn qb_categories(state: State<'_, AppState>) -> Result<Vec<QbCategory>, String> {
    let client = qb_ready_client(&state).await?;
    client.categories().await.map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn qb_create_category(
    state: State<'_, AppState>,
    name: String,
    save_path: String,
) -> Result<(), String> {
    let client = qb_ready_client(&state).await?;
    client
        .create_category(&name, &save_path)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn qb_torrents(state: State<'_, AppState>) -> Result<Vec<QbTorrent>, String> {
    let client = qb_ready_client(&state).await?;
    client.torrents().await.map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn qb_add_magnet(
    state: State<'_, AppState>,
    magnet: String,
    category: Option<String>,
    paused: Option<bool>,
    auto_tmm: Option<bool>,
) -> Result<QbAddResult, String> {
    let config = state.settings_snapshot().qbittorrent;
    let client = qb_ready_client(&state).await?;
    let category = category.or_else(|| config.default_category.clone());
    client
        .add_magnet(
            &magnet,
            category.as_deref().filter(|c| !c.trim().is_empty()),
            paused.unwrap_or(config.default_paused),
            auto_tmm.unwrap_or(config.default_auto_tmm),
        )
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn qb_add_torrent_file(
    state: State<'_, AppState>,
    file_name: String,
    bytes_base64: String,
    category: Option<String>,
    paused: Option<bool>,
    auto_tmm: Option<bool>,
) -> Result<QbAddResult, String> {
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(bytes_base64.as_bytes())
        .map_err(|e| format!("Не удалось декодировать .torrent: {e}"))?;
    let config = state.settings_snapshot().qbittorrent;
    let client = qb_ready_client(&state).await?;
    let category = category.or_else(|| config.default_category.clone());
    client
        .add_torrent_file(
            &file_name,
            bytes,
            category.as_deref().filter(|c| !c.trim().is_empty()),
            paused.unwrap_or(config.default_paused),
            auto_tmm.unwrap_or(config.default_auto_tmm),
        )
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn qb_pause(state: State<'_, AppState>, hashes: Vec<String>) -> Result<(), String> {
    let client = qb_ready_client(&state).await?;
    client.pause(&hashes).await.map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn qb_resume(state: State<'_, AppState>, hashes: Vec<String>) -> Result<(), String> {
    let client = qb_ready_client(&state).await?;
    client.resume(&hashes).await.map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn qb_delete(
    state: State<'_, AppState>,
    hashes: Vec<String>,
    delete_files: bool,
) -> Result<(), String> {
    let client = qb_ready_client(&state).await?;
    client
        .delete(&hashes, delete_files)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn qb_set_category(
    state: State<'_, AppState>,
    hashes: Vec<String>,
    category: String,
) -> Result<(), String> {
    let client = qb_ready_client(&state).await?;
    client
        .set_category(&hashes, &category)
        .await
        .map_err(|e| e.to_string())
}

/// Add a `.torrent` payload to qBittorrent applying the configured defaults.
pub(crate) async fn qb_add_torrent_bytes(
    state: &AppState,
    file_name: &str,
    bytes: Vec<u8>,
    category: Option<String>,
    paused: Option<bool>,
    auto_tmm: Option<bool>,
) -> Result<QbAddResult, String> {
    let config = state.settings_snapshot().qbittorrent;
    let client = qb_ready_client(state).await?;
    let category = category.or_else(|| config.default_category.clone());
    client
        .add_torrent_file(
            file_name,
            bytes,
            category
                .as_deref()
                .map(str::trim)
                .filter(|c| !c.is_empty()),
            paused.unwrap_or(config.default_paused),
            auto_tmm.unwrap_or(config.default_auto_tmm),
        )
        .await
        .map_err(|e| format!("qBittorrent: {e}"))
}

// ---------------------------------------------------------------- RuTracker

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RutrackerGrabResult {
    pub topic_id: String,
    pub title: String,
    pub added: QbAddResult,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RutrackerTrackingGrabResult {
    pub snapshot: TrackingSnapshot,
    pub added: QbAddResult,
}

fn rutracker_config_view(state: &AppState) -> RutrackerConfigView {
    let config = state.settings_snapshot().rutracker;
    let secret = load_rt_secret(&state.secrets);
    RutrackerConfigView {
        config,
        has_password: secret
            .password
            .as_deref()
            .map(|p| !p.is_empty())
            .unwrap_or(false),
        secret_in_keyring: state.secrets.get(&rt_secret_key()).is_some(),
    }
}

fn rutracker_status_now(state: &AppState) -> RutrackerStatus {
    let config = state.settings_snapshot().rutracker;
    let secret = load_rt_secret(&state.secrets);
    let has_password = secret
        .password
        .as_deref()
        .map(|p| !p.is_empty())
        .unwrap_or(false);
    let has_username = config
        .username
        .as_deref()
        .map(|u| !u.trim().is_empty())
        .unwrap_or(false);
    let runtime = state.rutracker.runtime_snapshot();
    RutrackerStatus {
        configured: has_username && has_password,
        has_password,
        logged_in: runtime.logged_in,
        username: runtime.username.or(config.username.filter(|u| !u.trim().is_empty())),
        checking: runtime.checking,
        error: runtime.last_error,
    }
}

#[tauri::command]
pub fn rutracker_get_config(state: State<'_, AppState>) -> RutrackerConfigView {
    rutracker_config_view(&state)
}

#[tauri::command]
pub fn rutracker_save_config(
    state: State<'_, AppState>,
    config: RutrackerConfig,
    password: Option<String>,
    clear_secret: bool,
) -> Result<RutrackerConfigView, String> {
    let mut config = config;
    config.base_url = normalize_base_url(&config.base_url)
        .unwrap_or_else(|| DEFAULT_BASE_URL.to_string());
    config.username = config
        .username
        .map(|u| u.trim().to_string())
        .filter(|u| !u.is_empty());
    config.default_category = config
        .default_category
        .map(|c| c.trim().to_string())
        .filter(|c| !c.is_empty());
    if config.check_interval_min == 0 {
        config.check_interval_min = 30;
    }
    config.check_interval_min = config.check_interval_min.clamp(5, 24 * 60);
    state.update_settings(|s| s.rutracker = config)?;
    if clear_secret {
        clear_rt_password(&state);
    } else if let Some(password) = password.filter(|p| !p.is_empty()) {
        save_rt_password(&state, &password)?;
    }
    Ok(rutracker_config_view(&state))
}

#[tauri::command]
pub async fn rutracker_login(
    state: State<'_, AppState>,
    username: Option<String>,
    password: Option<String>,
) -> Result<RutrackerStatus, String> {
    if let Some(username) = username
        .map(|u| u.trim().to_string())
        .filter(|u| !u.is_empty())
    {
        state.update_settings(|s| s.rutracker.username = Some(username))?;
    }
    if let Some(password) = password.filter(|p| !p.is_empty()) {
        save_rt_password(&state, &password)?;
    }
    let auth = load_auth(&state).ok_or_else(|| "Укажите логин и пароль RuTracker".to_string())?;
    state.rutracker.login(&auth).await?;
    Ok(rutracker_status_now(&state))
}

#[tauri::command]
pub async fn rutracker_logout(state: State<'_, AppState>) -> Result<RutrackerStatus, String> {
    let origin = state.settings_snapshot().rutracker.origin();
    state.rutracker.logout(&origin).await;
    Ok(rutracker_status_now(&state))
}

#[tauri::command]
pub async fn rutracker_status(
    state: State<'_, AppState>,
    verify: Option<bool>,
) -> Result<RutrackerStatus, String> {
    if verify.unwrap_or(false) {
        if let Some(auth) = load_auth(&state) {
            let _ = state.rutracker.verify_session(&auth).await;
        }
    }
    Ok(rutracker_status_now(&state))
}

#[tauri::command]
pub async fn rutracker_search(
    state: State<'_, AppState>,
    query: String,
    category: Option<String>,
    page: Option<u32>,
    mode: Option<String>,
    quality: Option<String>,
) -> Result<SearchResponse, String> {
    let auth = load_auth(&state)
        .ok_or_else(|| "Укажите логин и пароль RuTracker в разделе «Трекеры»".to_string())?;
    let query = query.trim().to_string();
    let category = category.unwrap_or_else(|| "all".to_string());
    let page = page.unwrap_or(1).max(1);
    state
        .rutracker
        .search(
            &auth,
            &query,
            &category,
            page,
            true,
            mode.as_deref().unwrap_or("default"),
            quality.as_deref(),
        )
        .await
}

#[tauri::command]
pub async fn rutracker_download(
    state: State<'_, AppState>,
    topic_id: String,
    title: Option<String>,
    category: Option<String>,
    paused: Option<bool>,
    auto_tmm: Option<bool>,
) -> Result<RutrackerGrabResult, String> {
    let auth = load_auth(&state)
        .ok_or_else(|| "Укажите логин и пароль RuTracker в разделе «Трекеры»".to_string())?;
    let topic_id = topic_id.trim().to_string();
    if topic_id.is_empty() || !topic_id.chars().all(|c| c.is_ascii_digit()) {
        return Err("Некорректный идентификатор раздачи".into());
    }
    let bytes = state
        .rutracker
        .download_torrent(&auth, &topic_id, true)
        .await?;
    let added = qb_add_torrent_bytes(
        &state,
        &format!("rutracker-{topic_id}.torrent"),
        bytes,
        category,
        paused,
        auto_tmm,
    )
    .await?;
    Ok(RutrackerGrabResult {
        topic_id,
        title: title.unwrap_or_default(),
        added,
    })
}

#[tauri::command]
pub async fn rutracker_tracking_list(
    state: State<'_, AppState>,
) -> Result<TrackingSnapshot, String> {
    Ok(state.rutracker.tracking_snapshot().await)
}

#[tauri::command]
pub async fn rutracker_tracking_add(
    state: State<'_, AppState>,
    release: Release,
    options: Option<TrackingAddOptions>,
) -> Result<TrackingCheckResult, String> {
    let auth = load_auth(&state)
        .ok_or_else(|| "Укажите логин и пароль RuTracker в разделе «Трекеры»".to_string())?;
    let mut options = options.unwrap_or_default();
    if options.auto_download.is_none() {
        options.auto_download = Some(state.settings_snapshot().rutracker.default_auto_download);
    }
    state
        .rutracker
        .tracking_add(&auth, release, options, unix_now())
        .await
}

#[tauri::command]
pub async fn rutracker_tracking_update(
    state: State<'_, AppState>,
    id: String,
    query: Option<String>,
    seasons: Option<Vec<u32>>,
    quality: Option<String>,
    translation: Option<String>,
    auto_download: Option<bool>,
) -> Result<TrackingSnapshot, String> {
    state
        .rutracker
        .tracking_update(
            &id,
            query,
            seasons,
            quality,
            translation,
            auto_download,
            unix_now(),
        )
        .await
}

#[tauri::command]
pub async fn rutracker_tracking_remove(
    state: State<'_, AppState>,
    id: String,
) -> Result<TrackingSnapshot, String> {
    state.rutracker.tracking_remove(&id).await
}

#[tauri::command]
pub async fn rutracker_tracking_check(
    state: State<'_, AppState>,
    id: Option<String>,
) -> Result<TrackingCheckResult, String> {
    let auth = load_auth(&state)
        .ok_or_else(|| "Укажите логин и пароль RuTracker в разделе «Трекеры»".to_string())?;
    state
        .rutracker
        .tracking_check(&auth, id, true, unix_now())
        .await
}

#[tauri::command]
pub async fn rutracker_tracking_grab(
    state: State<'_, AppState>,
    tracking_id: String,
    topic_id: String,
) -> Result<RutrackerTrackingGrabResult, String> {
    let auth = load_auth(&state)
        .ok_or_else(|| "Укажите логин и пароль RuTracker в разделе «Трекеры»".to_string())?;
    let added = state
        .rutracker
        .tracking_grab(&auth, &tracking_id, &topic_id, true)
        .await?;
    let snapshot = state.rutracker.tracking_snapshot().await;
    Ok(RutrackerTrackingGrabResult { snapshot, added })
}

// end of commands
