use std::collections::HashMap;
use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use vesper_core::{default_device_name, generate_device_id, DeviceIdentity, Result, VesperError};
use vesper_jellyfin::JellyfinClient;
use vesper_qbittorrent::QbConfig;
use vesper_rutracker::RutrackerConfig;
use vesper_playback::{AudioLevelingMode, VideoScalingMode};

const KEYRING_SERVICE: &str = "ru.vesper.client";

#[derive(Debug, Clone)]
pub struct AppPaths {
    pub data_dir: PathBuf,
    pub cache_dir: PathBuf,
}

impl AppPaths {
    pub fn resolve() -> Result<Self> {
        // Env overrides make it possible to run a second Vesper instance for
        // multi-client testing (separate device id, settings, cache).
        let data_dir = match std::env::var_os("VESPER_DATA_DIR") {
            Some(dir) if !dir.is_empty() => PathBuf::from(dir),
            _ => dirs::data_dir()
                .ok_or_else(|| VesperError::Other("cannot resolve OS data directory".into()))?
                .join("ru.vesper.client"),
        };
        let cache_dir = match std::env::var_os("VESPER_CACHE_DIR") {
            Some(dir) if !dir.is_empty() => PathBuf::from(dir),
            _ => dirs::cache_dir()
                .ok_or_else(|| VesperError::Other("cannot resolve OS cache directory".into()))?
                .join("ru.vesper.client"),
        };
        fs::create_dir_all(&data_dir)?;
        fs::create_dir_all(&cache_dir)?;
        Ok(Self {
            data_dir,
            cache_dir,
        })
    }

    pub fn settings_file(&self) -> PathBuf {
        self.data_dir.join("settings.json")
    }

    pub fn secrets_file(&self) -> PathBuf {
        self.data_dir.join("secrets.json")
    }

    pub fn image_cache_dir(&self) -> PathBuf {
        self.cache_dir.join("images")
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ServerProfile {
    pub id: String,
    pub name: String,
    pub url: String,
    pub user_id: String,
    pub user_name: String,
    #[serde(default)]
    pub user_image_tag: Option<String>,
    #[serde(default)]
    pub server_id: Option<String>,
    #[serde(default)]
    pub server_version: Option<String>,
    #[serde(default)]
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AppSettings {
    pub device_id: String,
    pub device_name: Option<String>,
    pub active_server_id: Option<String>,
    pub servers: Vec<ServerProfile>,
    pub relay_url: Option<String>,
    pub image_cache_mb: u64,
    pub audio_language: Option<String>,
    pub subtitle_language: Option<String>,
    pub video_scaling: VideoScalingMode,
    pub audio_leveling: AudioLevelingMode,
    pub qbittorrent: QbConfig,
    pub rutracker: RutrackerConfig,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            device_id: String::new(),
            device_name: None,
            active_server_id: None,
            servers: Vec::new(),
            relay_url: None,
            image_cache_mb: 256,
            audio_language: None,
            subtitle_language: None,
            video_scaling: VideoScalingMode::Auto,
            audio_leveling: AudioLevelingMode::Off,
            qbittorrent: QbConfig::default(),
            rutracker: RutrackerConfig::default(),
        }
    }
}

impl AppSettings {
    pub fn load(paths: &AppPaths) -> Result<Self> {
        let file = paths.settings_file();
        let mut settings: Self = if file.is_file() {
            let text = fs::read_to_string(&file)?;
            serde_json::from_str(&text).unwrap_or_default()
        } else {
            Self::default()
        };
        if settings.device_id.trim().is_empty() {
            settings.device_id = generate_device_id();
            settings.save(paths)?;
        }
        if settings.image_cache_mb == 0 {
            settings.image_cache_mb = 256;
        }
        Ok(settings)
    }

    pub fn save(&self, paths: &AppPaths) -> Result<()> {
        let json = serde_json::to_vec_pretty(self)?;
        let tmp = paths.settings_file().with_extension("json.tmp");
        {
            let mut f = fs::File::create(&tmp)?;
            f.write_all(&json)?;
            f.sync_all()?;
        }
        fs::rename(tmp, paths.settings_file())?;
        Ok(())
    }

    pub fn device(&self) -> DeviceIdentity {
        DeviceIdentity::with_name(
            self.device_id.clone(),
            self.device_name.clone().unwrap_or_default(),
        )
    }

    pub fn tooth_device_name(&self) -> String {
        self.device_name
            .clone()
            .filter(|n| !n.trim().is_empty())
            .unwrap_or_else(|| default_device_name(&self.device_id))
    }

    pub fn active_profile(&self) -> Option<&ServerProfile> {
        self.active_server_id
            .as_ref()
            .and_then(|id| self.servers.iter().find(|s| &s.id == id))
    }
}

/// Tokens and passwords: OS keychain when available, otherwise a 0600 JSON file.
///
/// * Release builds use the OS keychain by default; `VESPER_DISABLE_KEYRING=1`
///   forces the 0600 file fallback.
/// * Debug builds use the 0600 file fallback by default so dev/testing never
///   blocks on a macOS keychain prompt (the binary's signature changes on every
///   rebuild). Set `VESPER_USE_KEYRING=1` to test the keychain in debug builds.
pub struct SecretStore {
    file: PathBuf,
    fallback: Mutex<HashMap<String, String>>,
    use_keyring: bool,
}

impl SecretStore {
    pub fn new(paths: &AppPaths) -> Self {
        let use_keyring = if cfg!(debug_assertions) {
            std::env::var("VESPER_USE_KEYRING")
                .map(|v| v == "1")
                .unwrap_or(false)
        } else {
            std::env::var("VESPER_DISABLE_KEYRING")
                .map(|v| v != "1")
                .unwrap_or(true)
        };
        let file = paths.secrets_file();
        let fallback = fs::read_to_string(&file)
            .ok()
            .and_then(|text| serde_json::from_str::<HashMap<String, String>>(&text).ok())
            .unwrap_or_default();
        Self {
            file,
            fallback: Mutex::new(fallback),
            use_keyring,
        }
    }

    #[cfg(not(target_os = "android"))]
    fn entry(key: &str) -> std::result::Result<keyring::Entry, keyring::Error> {
        keyring::Entry::new(KEYRING_SERVICE, key)
    }

    pub fn get(&self, key: &str) -> Option<String> {
        #[cfg(not(target_os = "android"))]
        if self.use_keyring {
            if let Ok(entry) = Self::entry(key) {
                if let Ok(password) = entry.get_password() {
                    return Some(password);
                }
            }
        }
        self.fallback
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .get(key)
            .cloned()
    }

    pub fn set(&self, key: &str, value: &str) -> Result<()> {
        #[allow(unused_mut)]
        let mut stored_in_keyring = false;
        #[cfg(not(target_os = "android"))]
        if self.use_keyring {
            if let Ok(entry) = Self::entry(key) {
                if entry.set_password(value).is_ok() {
                    stored_in_keyring = true;
                }
            }
        }
        let should_persist = {
            let mut map = self.fallback.lock().unwrap_or_else(|p| p.into_inner());
            if stored_in_keyring {
                map.remove(key).is_some()
            } else {
                map.insert(key.to_string(), value.to_string());
                true
            }
        };
        if should_persist {
            self.persist()?;
        }
        Ok(())
    }

    pub fn delete(&self, key: &str) {
        #[cfg(not(target_os = "android"))]
        if self.use_keyring {
            if let Ok(entry) = Self::entry(key) {
                let _ = entry.delete_credential();
            }
        }
        let removed = self
            .fallback
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .remove(key)
            .is_some();
        if removed {
            let _ = self.persist();
        }
    }

    fn persist(&self) -> Result<()> {
        let map = self.fallback.lock().unwrap_or_else(|p| p.into_inner()).clone();
        let json = serde_json::to_vec_pretty(&map)?;
        let tmp = self.file.with_extension("json.tmp");
        {
            let mut f = fs::File::create(&tmp)?;
            f.write_all(&json)?;
            f.sync_all()?;
        }
        fs::rename(&tmp, &self.file)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&self.file, fs::Permissions::from_mode(0o600));
        }
        Ok(())
    }
}

/// A connected Jellyfin profile (token included). Cloneable and cheap.
#[derive(Clone)]
pub struct ActiveSession {
    pub profile: ServerProfile,
    pub client: JellyfinClient,
    pub user_id: String,
    #[allow(dead_code)]
    pub user_name: String,
    pub token: String,
}

impl ActiveSession {
    pub fn build(profile: &ServerProfile, token: String, device: DeviceIdentity) -> Result<Self> {
        let client = JellyfinClient::new(&profile.url, Some(token.clone()), device)?;
        Ok(Self {
            profile: profile.clone(),
            client,
            user_id: profile.user_id.clone(),
            user_name: profile.user_name.clone(),
            token,
        })
    }

    pub fn room_key(&self) -> String {
        let server = self
            .profile
            .server_id
            .clone()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| self.profile.url.clone());
        format!("{}:{}", server, self.user_id)
    }
}

pub fn token_key(profile_id: &str) -> String {
    format!("jellyfin_token:{profile_id}")
}

pub fn qb_secret_key() -> String {
    "qbittorrent".to_string()
}

pub fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

pub fn unix_now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}
