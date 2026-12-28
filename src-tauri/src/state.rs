use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use tauri::{AppHandle, Emitter, Manager};
use vesper_cache::DiskCache;

use crate::player::PlayerService;
use crate::remote::RemoteService;
use crate::rutracker::RutrackerService;
use crate::settings::{
    token_key, ActiveSession, AppPaths, AppSettings, SecretStore, ServerProfile,
};
use crate::syncplay::SyncPlayService;

pub struct AppState {
    pub paths: AppPaths,
    pub settings: Mutex<AppSettings>,
    pub secrets: Arc<SecretStore>,
    pub cache: Arc<DiskCache>,
    pub active: Arc<RwLock<Option<ActiveSession>>>,
    pub player: Arc<PlayerService>,
    pub remote: Arc<RemoteService>,
    pub syncplay: Arc<SyncPlayService>,
    pub rutracker: Arc<RutrackerService>,
    pub socket_task: Mutex<Option<tauri::async_runtime::JoinHandle<()>>>,
    pub socket_generation: Arc<AtomicU64>,
    pub qb_cache: Mutex<Option<QbCacheEntry>>,
    /// Startup home_data request shared between the background prefetch and
    /// the frontend command so the network fetch is not duplicated. Reset on
    /// account/server switches.
    pub home_prefetch: Mutex<
        Option<(
            String,
            Arc<tokio::sync::OnceCell<Result<crate::commands::HomeData, String>>>,
        )>,
    >,
}

/// Cached, already-authenticated qBittorrent client (keeps the SID cookie).
pub struct QbCacheEntry {
    pub key: String,
    pub client: vesper_qbittorrent::QbClient,
}

impl AppState {
    pub fn initialize(app: &AppHandle) -> Result<Self, String> {
        // Native player lookup order: bundled mpv (app resources / repo resources
        // in dev) first, then VESPER_MPV_PATH/PATH as a fallback.
        let mut mpv_dirs: Vec<std::path::PathBuf> = Vec::new();
        if let Ok(resource_dir) = app.path().resource_dir() {
            mpv_dirs.push(resource_dir.join("mpv"));
            mpv_dirs.push(resource_dir.join("resources").join("mpv"));
        }
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                mpv_dirs.push(dir.join("mpv"));
                mpv_dirs.push(dir.join("..").join("Resources").join("mpv"));
            }
        }
        mpv_dirs.push(
            std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("resources")
                .join("mpv"),
        );
        vesper_playback::mpv::set_bundled_mpv_dirs(mpv_dirs);

        #[cfg(target_os = "android")]
        let paths = {
            let data_dir = app.path().app_data_dir().map_err(|e| e.to_string())?;
            let cache_dir = app.path().app_cache_dir().map_err(|e| e.to_string())?;
            std::fs::create_dir_all(&data_dir).map_err(|e| e.to_string())?;
            std::fs::create_dir_all(&cache_dir).map_err(|e| e.to_string())?;
            AppPaths { data_dir, cache_dir }
        };
        #[cfg(not(target_os = "android"))]
        let paths = AppPaths::resolve().map_err(|e| e.to_string())?;
        let settings = AppSettings::load(&paths).map_err(|e| e.to_string())?;
        let secrets = Arc::new(SecretStore::new(&paths));
        let cache_mb = settings.image_cache_mb.max(16);
        let cache = Arc::new(
            DiskCache::open(paths.image_cache_dir(), cache_mb * 1024 * 1024)
                .map_err(|e| e.to_string())?,
        );

        let device = settings.device();
        let active_session = settings
            .active_profile()
            .and_then(|profile| {
                secrets
                    .get(&token_key(&profile.id))
                    .and_then(|token| ActiveSession::build(profile, token, device.clone()).ok())
            });
        let active = Arc::new(RwLock::new(active_session));

        let video = crate::video::VideoController::attach(app);
        let player = Arc::new(PlayerService::new(
            app.clone(),
            Arc::clone(&active),
            video,
            settings.video_scaling,
            settings.audio_leveling,
        ));
        let remote = RemoteService::new(app.clone(), Arc::clone(&active), Arc::clone(&player));
        remote.set_configured_url(settings.relay_url.clone());
        let syncplay = SyncPlayService::new(app.clone(), Arc::clone(&active), Arc::clone(&player));
        let rutracker = Arc::new(RutrackerService::new(app.clone(), paths.data_dir.clone()));

        Ok(Self {
            paths,
            settings: Mutex::new(settings),
            secrets,
            cache,
            active,
            player,
            remote,
            syncplay,
            rutracker,
            socket_task: Mutex::new(None),
            socket_generation: Arc::new(AtomicU64::new(0)),
            qb_cache: Mutex::new(None),
            home_prefetch: Mutex::new(None),
        })
    }

    pub fn settings_snapshot(&self) -> AppSettings {
        self.settings
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }

    pub fn update_settings(
        &self,
        f: impl FnOnce(&mut AppSettings),
    ) -> Result<AppSettings, String> {
        let snapshot = {
            let mut guard = self.settings.lock().unwrap_or_else(|p| p.into_inner());
            f(&mut guard);
            guard.save(&self.paths).map_err(|e| e.to_string())?;
            guard.clone()
        };
        Ok(snapshot)
    }

    pub fn session(&self) -> Result<ActiveSession, String> {
        self.active
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
            .ok_or_else(|| "Нет активного подключения к Jellyfin".to_string())
    }

    pub fn device(&self) -> vesper_core::DeviceIdentity {
        self.settings_snapshot().device()
    }

    /// Activate a saved server profile: rebuild client, start WebSocket, reconnect relay.
    pub fn activate(&self, app: &AppHandle, profile: &ServerProfile) -> Result<ActiveSession, String> {
        let token = self
            .secrets
            .get(&token_key(&profile.id))
            .ok_or_else(|| "Токен входа не найден, войдите заново".to_string())?;
        let device = self.device();
        let session = ActiveSession::build(profile, token, device).map_err(|e| e.to_string())?;
        // Stop old playback before swapping the active session so its "stopped"
        // report goes to the old server.
        let _ = self.player.stop();
        *self.active.write().unwrap_or_else(|p| p.into_inner()) = Some(session.clone());
        *self.home_prefetch.lock().unwrap_or_else(|p| p.into_inner()) = None;
        self.start_socket(app);
        self.remote.disconnect();
        if let Some(url) = self.settings_snapshot().relay_url {
            let remote = Arc::clone(&self.remote);
            tauri::async_runtime::spawn(async move {
                let _ = remote.connect(url).await;
            });
        }
        Ok(session)
    }

    pub fn clear_active(&self, app: &AppHandle) {
        let _ = self.player.stop();
        *self.active.write().unwrap_or_else(|p| p.into_inner()) = None;
        *self.home_prefetch.lock().unwrap_or_else(|p| p.into_inner()) = None;
        self.stop_socket();
        self.remote.disconnect();
        let _ = app;
    }

    pub fn stop_socket(&self) {
        self.socket_generation.fetch_add(1, Ordering::SeqCst);
        if let Some(task) = self
            .socket_task
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .take()
        {
            task.abort();
        }
    }

    /// Start (or restart) the Jellyfin WebSocket listener for the active session.
    pub fn start_socket(&self, app: &AppHandle) {
        self.stop_socket();
        let Some(session) = self
            .active
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
        else {
            return;
        };
        let generation = self.socket_generation.fetch_add(1, Ordering::SeqCst) + 1;
        let generation_counter = Arc::clone(&self.socket_generation);
        let syncplay = Arc::clone(&self.syncplay);
        let player = Arc::clone(&self.player);
        let app = app.clone();
        let task = tauri::async_runtime::spawn(async move {
            if let Err(e) = session.client.report_capabilities().await {
                tracing::debug!("jellyfin capabilities report failed: {e}");
            }
            let mut backoff = Duration::from_millis(800);
            loop {
                if generation_counter.load(Ordering::SeqCst) != generation {
                    break;
                }
                match session.client.connect_socket().await {
                    Ok(mut socket) => {
                        backoff = Duration::from_millis(800);
                        let _ = app.emit("jellyfin://socket-status", serde_json::json!({"connected": true}));
                        loop {
                            if generation_counter.load(Ordering::SeqCst) != generation {
                                socket.close().await;
                                return;
                            }
                            match socket.next().await {
                                Ok(Some(message)) => {
                                    let _ = app.emit("jellyfin://socket", &message);
                                    syncplay.handle_socket_message(&message);
                                    // Remote control sent through the Jellyfin server:
                                    // Playstate / GeneralCommand / Play messages.
                                    if matches!(
                                        message.message_type.as_str(),
                                        "Playstate" | "GeneralCommand" | "Play"
                                    ) {
                                        let player = Arc::clone(&player);
                                        let message = message.clone();
                                        tauri::async_runtime::spawn(async move {
                                            if let Err(e) = crate::jellyfin_remote::handle_socket_message(
                                                &player, &message,
                                            )
                                            .await
                                            {
                                                tracing::warn!(
                                                    "jellyfin remote message {} failed: {e}",
                                                    message.message_type
                                                );
                                            }
                                        });
                                    }
                                }
                                Ok(None) => break,
                                Err(e) => {
                                    tracing::debug!("jellyfin socket closed: {e}");
                                    break;
                                }
                            }
                        }
                        let _ = app.emit("jellyfin://socket-status", serde_json::json!({"connected": false}));
                    }
                    Err(e) => {
                        tracing::debug!("jellyfin socket connect failed: {e}");
                    }
                }
                if generation_counter.load(Ordering::SeqCst) != generation {
                    break;
                }
                tokio::time::sleep(backoff).await;
                backoff = (backoff * 2).min(Duration::from_secs(15));
            }
        });
        *self.socket_task.lock().unwrap_or_else(|p| p.into_inner()) = Some(task);
    }
}

pub fn err_to_string(e: impl std::fmt::Display) -> String {
    let text = e.to_string();
    if text.is_empty() {
        "Неизвестная ошибка".to_string()
    } else {
        text
    }
}
