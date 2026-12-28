//! Shared primitives for every Vesper crate: errors, device identity, time helpers.

use serde::{Deserialize, Serialize};
use thiserror::Error;

pub const APP_NAME: &str = "Vesper";
/// Name reported to Jellyfin as `Client`. Remote/peer filters rely on it.
pub const CLIENT_NAME: &str = "Vesper";
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const TICKS_PER_SECOND: i64 = 10_000_000;

#[derive(Debug, Error)]
pub enum VesperError {
    #[error("not configured: {0}")]
    NotConfigured(String),
    #[error("invalid input: {0}")]
    InvalidInput(String),
    #[error("authentication failed: {0}")]
    Auth(String),
    #[error("http error {status}: {message}")]
    Http { status: u16, message: String },
    #[error("network error: {0}")]
    Network(String),
    #[error("serialization error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("cache error: {0}")]
    Cache(String),
    #[error("player error: {0}")]
    Player(String),
    #[error("qBittorrent error: {0}")]
    Qbittorrent(String),
    #[error("remote error: {0}")]
    Remote(String),
    #[error("{0}")]
    Other(String),
}

impl VesperError {
    pub fn other(message: impl Into<String>) -> Self {
        Self::Other(message.into())
    }
}

pub type Result<T> = std::result::Result<T, VesperError>;

/// Stable per-installation identity. Stored in app settings by the shell.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DeviceIdentity {
    pub id: String,
    pub name: String,
}

impl DeviceIdentity {
    pub fn new(id: impl Into<String>) -> Self {
        let id = id.into();
        let name = default_device_name(&id);
        Self { id, name }
    }

    pub fn with_name(id: impl Into<String>, name: impl Into<String>) -> Self {
        let id = id.into();
        let trimmed = name.into().trim().to_string();
        let name = if trimmed.is_empty() {
            default_device_name(&id)
        } else {
            trimmed
        };
        Self { id, name }
    }
}

/// Human readable platform label used in device names.
pub fn platform_label() -> &'static str {
    match std::env::consts::OS {
        "macos" => "macOS",
        "windows" => "Windows",
        "linux" => "Linux",
        "android" => "Android",
        "ios" => "iOS",
        other => other,
    }
}

/// Random, stable installation id (12 hex characters).
pub fn generate_device_id() -> String {
    let raw = uuid::Uuid::new_v4().simple().to_string();
    raw[..12].to_uppercase()
}

/// `Vesper · macOS · 4F2A` — readable in Jellyfin's device/session lists.
pub fn default_device_name(device_id: &str) -> String {
    let compact: String = device_id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect::<String>()
        .to_uppercase();
    let suffix: String = compact
        .chars()
        .rev()
        .take(4)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    let suffix = if suffix.is_empty() {
        "0000".to_string()
    } else {
        suffix
    };
    format!("{} · {} · {}", APP_NAME, platform_label(), suffix)
}

/// Normalize a user-entered Jellyfin server URL.
///
/// * trims whitespace and a trailing `/web` or slashes
/// * prefixes `http://` when no scheme was given
/// * accepts only http/https
pub fn normalize_server_url(raw: &str) -> Result<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(VesperError::InvalidInput("server URL is empty".into()));
    }
    let with_scheme = if trimmed.contains("://") {
        trimmed.to_string()
    } else {
        format!("http://{trimmed}")
    };
    let mut url = url::Url::parse(&with_scheme)
        .map_err(|e| VesperError::InvalidInput(format!("invalid server URL: {e}")))?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(VesperError::InvalidInput(
            "server URL must use http or https".into(),
        ));
    }
    if url.host_str().is_none() {
        return Err(VesperError::InvalidInput("server URL has no host".into()));
    }
    if url.query().is_some() || url.fragment().is_some() {
        return Err(VesperError::InvalidInput(
            "server URL must not contain query or fragment".into(),
        ));
    }
    let mut path = url.path().trim_end_matches('/').to_string();
    if path.ends_with("/web") {
        path.truncate(path.len() - 4);
    }
    url.set_path(&path);
    let mut out = url.to_string();
    while out.ends_with('/') {
        out.pop();
    }
    Ok(out)
}

pub fn ticks_to_seconds(ticks: i64) -> f64 {
    ticks as f64 / TICKS_PER_SECOND as f64
}

pub fn seconds_to_ticks(seconds: f64) -> i64 {
    (seconds * TICKS_PER_SECOND as f64).round() as i64
}

/// `1:02:03` style formatting for UI-agnostic logging and tests.
pub fn format_ticks(ticks: i64) -> String {
    let total = (ticks.max(0) / TICKS_PER_SECOND) as u64;
    let h = total / 3600;
    let m = (total % 3600) / 60;
    let s = total % 60;
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn device_name_is_readable_and_stable() {
        let id = "AB12CD34EF56";
        let name = default_device_name(id);
        assert!(name.starts_with("Vesper · "));
        assert!(name.ends_with("EF56"));
        assert_eq!(name, default_device_name(id));
        assert_eq!(DeviceIdentity::new(id).name, name);
    }

    #[test]
    fn device_name_has_0000_fallback() {
        assert!(default_device_name("!!!").ends_with("0000"));
    }

    #[test]
    fn normalizes_urls() {
        assert_eq!(
            normalize_server_url("  jellyfin.local:8096/web/ ").unwrap(),
            "http://jellyfin.local:8096"
        );
        assert_eq!(
            normalize_server_url("https://jellyfin.example.com/").unwrap(),
            "https://jellyfin.example.com"
        );
        assert_eq!(
            normalize_server_url("http://127.0.0.1:8096/base/").unwrap(),
            "http://127.0.0.1:8096/base"
        );
        assert!(normalize_server_url("ftp://host").is_err());
        assert!(normalize_server_url("   ").is_err());
        assert!(normalize_server_url("https://host/?x=1").is_err());
    }

    #[test]
    fn tick_formatting() {
        assert_eq!(format_ticks(0), "0:00");
        assert_eq!(format_ticks(65 * TICKS_PER_SECOND), "1:05");
        assert_eq!(format_ticks(3_723 * TICKS_PER_SECOND), "1:02:03");
        assert_eq!(seconds_to_ticks(1.5), 15_000_000);
        assert!((ticks_to_seconds(15_000_000) - 1.5).abs() < 1e-9);
    }
}
