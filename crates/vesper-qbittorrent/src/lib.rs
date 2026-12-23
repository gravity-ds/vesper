//! qBittorrent WebUI API v2 client (Rust side, avoids CORS and keeps secrets out of the UI).
//!
//! Verified against qBittorrent 5.3.0 / WebAPI 2.16.2; 4.x fallbacks are built in
//! (`paused` + `stopped` on add, `/pause` + `/resume` when `/stop` + `/start`
//! are missing).

use std::time::Duration;

use reqwest::{Client, Response, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum QbError {
    Unreachable { message: String },
    Auth { message: String },
    Api { status: u16, message: String },
    Config { message: String },
    Request { message: String },
}

impl std::fmt::Display for QbError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unreachable { message } => write!(f, "qBittorrent недоступен: {message}"),
            Self::Auth { message } => write!(f, "Ошибка входа в qBittorrent: {message}"),
            Self::Api { status, message } => write!(f, "qBittorrent HTTP {status}: {message}"),
            Self::Config { message } => write!(f, "Неверная настройка qBittorrent: {message}"),
            Self::Request { message } => write!(f, "Ошибка запроса к qBittorrent: {message}"),
        }
    }
}

impl std::error::Error for QbError {}

type QbResult<T> = std::result::Result<T, QbError>;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum QbAuthMode {
    #[default]
    Password,
    ApiKey,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct QbConfig {
    pub base_url: String,
    pub auth_mode: QbAuthMode,
    pub username: Option<String>,
    pub default_category: Option<String>,
    pub default_paused: bool,
    pub default_auto_tmm: bool,
    pub allow_invalid_certs: bool,
    pub refresh_jellyfin: bool,
    pub poll_interval_ms: u64,
}

impl Default for QbConfig {
    fn default() -> Self {
        Self {
            base_url: String::new(),
            auth_mode: QbAuthMode::Password,
            username: None,
            default_category: None,
            default_paused: false,
            default_auto_tmm: true,
            allow_invalid_certs: false,
            refresh_jellyfin: false,
            poll_interval_ms: 2000,
        }
    }
}

impl QbConfig {
    pub fn poll_interval(&self) -> Duration {
        Duration::from_millis(self.poll_interval_ms.clamp(1000, 60_000).max(if self.poll_interval_ms == 0 { 2000 } else { 1000 }))
    }
}

/// Secrets are kept in the OS keychain (or the shell's fallback store), never in config JSON.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct QbSecret {
    pub password: Option<String>,
    pub api_key: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct QbConnectionInfo {
    pub app_version: String,
    pub api_version: String,
    pub default_save_path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct QbCategory {
    pub name: String,
    pub save_path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
#[serde(default)]
pub struct QbTorrent {
    pub hash: String,
    pub name: String,
    pub category: String,
    pub size: i64,
    pub completed: i64,
    pub progress: f64,
    pub dlspeed: i64,
    pub upspeed: i64,
    pub eta: i64,
    pub state: String,
    pub save_path: String,
    pub added_on: i64,
    pub ratio: f64,
    pub num_seeds: i64,
    pub num_leechs: i64,
    pub amount_left: i64,
    /// Total uploaded bytes (all-time, from qBittorrent `torrents/info`).
    #[serde(default)]
    pub uploaded: i64,
    /// Total downloaded bytes in the current session.
    #[serde(default)]
    pub downloaded: i64,
    /// Total active time in seconds.
    #[serde(default)]
    pub time_active: i64,
    pub tracker: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum QbAddStatus {
    Added,
    Duplicate,
    Rejected,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct QbAddResult {
    pub status: QbAddStatus,
    pub added_hashes: Vec<String>,
    pub message: Option<String>,
}

impl QbAddResult {
    fn added(hashes: Vec<String>) -> Self {
        Self {
            status: QbAddStatus::Added,
            added_hashes: hashes,
            message: None,
        }
    }
}

/// Normalize a qBittorrent WebUI URL: add http:// if missing, strip trailing
/// slashes and an accidental `/api/v2` suffix.
pub fn normalize_qb_url(raw: &str) -> QbResult<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(QbError::Config {
            message: "адрес WebUI не указан".into(),
        });
    }
    let with_scheme = if trimmed.contains("://") {
        trimmed.to_string()
    } else {
        format!("http://{trimmed}")
    };
    let mut url = url::Url::parse(&with_scheme).map_err(|e| QbError::Config {
        message: format!("некорректный адрес WebUI: {e}"),
    })?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(QbError::Config {
            message: "адрес WebUI должен начинаться с http:// или https://".into(),
        });
    }
    let mut path = url.path().trim_end_matches('/').to_string();
    if path.ends_with("/api/v2") {
        path.truncate(path.len() - 7);
    }
    url.set_path(&path);
    let mut out = url.to_string();
    while out.ends_with('/') {
        out.pop();
    }
    Ok(out)
}

#[derive(Clone)]
pub struct QbClient {
    http: Client,
    base_url: String,
    api_key: Option<String>,
}

impl QbClient {
    pub fn new(config: &QbConfig, secret: &QbSecret) -> QbResult<Self> {
        let base_url = normalize_qb_url(&config.base_url)?;
        let api_key = match config.auth_mode {
            QbAuthMode::ApiKey => {
                let key = secret.api_key.clone().unwrap_or_default().trim().to_string();
                if key.is_empty() {
                    return Err(QbError::Config {
                        message: "не задан API-ключ qBittorrent".into(),
                    });
                }
                Some(key)
            }
            QbAuthMode::Password => None,
        };
        let mut builder = Client::builder()
            .cookie_store(true)
            .connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(25))
            .user_agent("Vesper/0.1");
        #[cfg(target_os = "android")]
        {
            // reqwest's rustls backend uses rustls-platform-verifier on Android,
            // which requires JNI/Context init; use bundled Mozilla roots instead.
            use std::sync::OnceLock;
            static ROOTS: OnceLock<Vec<reqwest::Certificate>> = OnceLock::new();
            let roots = ROOTS
                .get_or_init(|| {
                    webpki_root_certs::TLS_SERVER_ROOT_CERTS
                        .iter()
                        .filter_map(|der| reqwest::Certificate::from_der(der.as_ref()).ok())
                        .collect()
                })
                .clone();
            builder = builder.tls_certs_only(roots);
        }
        if config.allow_invalid_certs {
            builder = builder.danger_accept_invalid_certs(true);
        }
        let http = builder.build().map_err(|e| QbError::Request {
            message: e.to_string(),
        })?;
        Ok(Self {
            http,
            base_url,
            api_key,
        })
    }

    fn url(&self, path: &str) -> String {
        format!("{}/api/v2/{}", self.base_url, path.trim_start_matches('/'))
    }

    fn auth(&self, builder: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        match &self.api_key {
            Some(key) => builder.header("Authorization", format!("Bearer {key}")),
            None => builder,
        }
    }

    async fn error_from(resp: Response) -> QbError {
        let status = resp.status();
        let text = resp.text().await.unwrap_or_default();
        let message = text.trim().chars().take(240).collect::<String>();
        if status == StatusCode::FORBIDDEN {
            QbError::Auth {
                message: if message.is_empty() {
                    "qBittorrent отклонил вход (403, возможно, IP забанен)".into()
                } else {
                    message
                },
            }
        } else if status == StatusCode::UNAUTHORIZED {
            QbError::Auth {
                message: "неверный логин, пароль или API-ключ".into(),
            }
        } else {
            QbError::Api {
                status: status.as_u16(),
                message: if message.is_empty() {
                    status
                        .canonical_reason()
                        .unwrap_or("ошибка запроса")
                        .to_string()
                } else {
                    message
                },
            }
        }
    }

    async fn send(&self, builder: reqwest::RequestBuilder) -> QbResult<Response> {
        let resp = builder.send().await.map_err(|e| {
            if e.is_timeout() || e.is_connect() {
                QbError::Unreachable {
                    message: e.to_string(),
                }
            } else {
                QbError::Request {
                    message: e.to_string(),
                }
            }
        })?;
        Ok(resp)
    }

    async fn get_text(&self, path: &str) -> QbResult<String> {
        let resp = self.send(self.auth(self.http.get(self.url(path)))).await?;
        if !resp.status().is_success() {
            return Err(Self::error_from(resp).await);
        }
        Ok(resp.text().await.map_err(|e| QbError::Request {
            message: e.to_string(),
        })?)
    }

    async fn get_json(&self, path: &str) -> QbResult<Value> {
        let text = self.get_text(path).await?;
        serde_json::from_str(&text).map_err(|e| QbError::Request {
            message: format!("некорректный JSON от qBittorrent: {e}"),
        })
    }

    async fn post_form(&self, path: &str, form: &[(&str, String)]) -> QbResult<Response> {
        let builder = self
            .auth(self.http.post(self.url(path)))
            .form(&form.to_vec());
        self.send(builder).await
    }

    /// Log in with username/password (cookie `SID` is kept by the cookie jar).
    pub async fn login(&self, username: &str, password: &str) -> QbResult<()> {
        let form = [
            ("username".to_string(), username.to_string()),
            ("password".to_string(), password.to_string()),
        ];
        let resp = self
            .send(self.http.post(self.url("auth/login")).form(&form))
            .await?;
        if !resp.status().is_success() {
            return Err(Self::error_from(resp).await);
        }
        let status = resp.status();
        let text = resp.text().await.unwrap_or_default();
        if text.trim().eq_ignore_ascii_case("Ok.") {
            return Ok(());
        }
        if status == StatusCode::FORBIDDEN {
            return Err(QbError::Auth {
                message: "qBittorrent временно заблокировал вход (403)".into(),
            });
        }
        if text.to_ascii_lowercase().contains("fails") {
            return Err(QbError::Auth {
                message: "неверный логин или пароль".into(),
            });
        }
        Err(QbError::Auth {
            message: format!("неожиданный ответ qBittorrent: {}", text.trim()),
        })
    }

    async fn ensure_auth(&self, username: Option<&str>, password: Option<&str>) -> QbResult<()> {
        if self.api_key.is_some() {
            return Ok(());
        }
        let username = username.unwrap_or("").trim();
        let password = password.unwrap_or("");
        if username.is_empty() {
            return Err(QbError::Config {
                message: "не задан логин qBittorrent".into(),
            });
        }
        self.login(username, password).await
    }

    /// Login (unless using an API key) then verify the connection by reading
    /// qBittorrent's version and default save path.
    pub async fn test_connection(
        &self,
        username: Option<&str>,
        password: Option<&str>,
    ) -> QbResult<QbConnectionInfo> {
        self.ensure_auth(username, password).await?;
        let app_version = self.get_text("app/version").await?.trim().to_string();
        let api_version = self.get_text("app/webapiVersion").await?.trim().to_string();
        let default_save_path = self
            .get_text("app/defaultSavePath")
            .await?
            .trim()
            .to_string();
        Ok(QbConnectionInfo {
            app_version,
            api_version,
            default_save_path,
        })
    }

    pub async fn categories(&self) -> QbResult<Vec<QbCategory>> {
        let value = self.get_json("torrents/categories").await?;
        let mut categories: Vec<QbCategory> = Vec::new();
        match value {
            Value::Object(map) => {
                for (key, item) in map {
                    let name = item
                        .get("name")
                        .and_then(|v| v.as_str())
                        .unwrap_or(&key)
                        .to_string();
                    let save_path = item
                        .get("savePath")
                        .or_else(|| item.get("save_path"))
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    categories.push(QbCategory { name, save_path });
                }
            }
            Value::Array(items) => {
                for item in items {
                    let name = item
                        .get("name")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    let save_path = item
                        .get("savePath")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    if !name.is_empty() {
                        categories.push(QbCategory { name, save_path });
                    }
                }
            }
            _ => {}
        }
        categories.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
        Ok(categories)
    }

    pub async fn create_category(&self, name: &str, save_path: &str) -> QbResult<()> {
        let form: [(&str, String); 2] = [
            ("category", name.to_string()),
            ("savePath", save_path.to_string()),
        ];
        let resp = self.post_form("torrents/createCategory", &form).await?;
        if !resp.status().is_success() {
            return Err(Self::error_from(resp).await);
        }
        Ok(())
    }

    fn parse_add_response(body: &str) -> QbResult<QbAddResult> {
        let trimmed = body.trim();
        if trimmed.starts_with('{') {
            if let Ok(value) = serde_json::from_str::<Value>(trimmed) {
                let added: Vec<String> = value
                    .get("added_torrent_ids")
                    .and_then(|v| v.as_array())
                    .map(|items| {
                        items
                            .iter()
                            .filter_map(|i| i.as_str().map(str::to_string))
                            .collect()
                    })
                    .unwrap_or_default();
                let failures = value
                    .get("failure_count")
                    .and_then(|v| v.as_i64())
                    .unwrap_or(0);
                if !added.is_empty() || failures == 0 {
                    return Ok(QbAddResult::added(added));
                }
                return Ok(QbAddResult {
                    status: QbAddStatus::Duplicate,
                    added_hashes: vec![],
                    message: Some("qBittorrent не принял раздачу (дубликат или неверная ссылка)".into()),
                });
            }
        }
        if trimmed.eq_ignore_ascii_case("Ok.") || trimmed.is_empty() {
            return Ok(QbAddResult::added(vec![]));
        }
        if trimmed.to_ascii_lowercase().contains("fails") {
            return Ok(QbAddResult {
                status: QbAddStatus::Duplicate,
                added_hashes: vec![],
                message: Some("Такая раздача уже есть в qBittorrent".into()),
            });
        }
        Ok(QbAddResult {
            status: QbAddStatus::Rejected,
            added_hashes: vec![],
            message: Some(format!("Ответ qBittorrent: {trimmed}")),
        })
    }

    pub async fn add_magnet(
        &self,
        magnet: &str,
        category: Option<&str>,
        paused: bool,
        auto_tmm: bool,
    ) -> QbResult<QbAddResult> {
        let magnet = magnet.trim();
        if !magnet.starts_with("magnet:?") {
            return Err(QbError::Config {
                message: "ссылка не похожа на magnet-ссылку".into(),
            });
        }
        let mut form: Vec<(&str, String)> = vec![
            ("urls", magnet.to_string()),
            ("paused", paused.to_string()),
            ("stopped", paused.to_string()),
            ("autoTMM", auto_tmm.to_string()),
        ];
        if let Some(category) = category {
            if !category.trim().is_empty() {
                form.push(("category", category.trim().to_string()));
            }
        }
        let resp = self.post_form("torrents/add", &form).await?;
        if !resp.status().is_success() {
            return Err(Self::error_from(resp).await);
        }
        let text = resp.text().await.map_err(|e| QbError::Request {
            message: e.to_string(),
        })?;
        Self::parse_add_response(&text)
    }

    pub async fn add_torrent_file(
        &self,
        file_name: &str,
        bytes: Vec<u8>,
        category: Option<&str>,
        paused: bool,
        auto_tmm: bool,
    ) -> QbResult<QbAddResult> {
        if bytes.is_empty() {
            return Err(QbError::Config {
                message: ".torrent файл пуст".into(),
            });
        }
        let mut form = reqwest::multipart::Form::new()
            .part(
                "torrents",
                reqwest::multipart::Part::bytes(bytes)
                    .file_name(file_name.to_string())
                    .mime_str("application/x-bittorrent")
                    .map_err(|e| QbError::Request {
                        message: e.to_string(),
                    })?,
            )
            .text("paused", paused.to_string())
            .text("stopped", paused.to_string())
            .text("autoTMM", auto_tmm.to_string());
        if let Some(category) = category {
            if !category.trim().is_empty() {
                form = form.text("category", category.trim().to_string());
            }
        }
        let builder = self
            .auth(self.http.post(self.url("torrents/add")))
            .multipart(form);
        let resp = self.send(builder).await?;
        if !resp.status().is_success() {
            return Err(Self::error_from(resp).await);
        }
        let text = resp.text().await.map_err(|e| QbError::Request {
            message: e.to_string(),
        })?;
        Self::parse_add_response(&text)
    }

    pub async fn torrents(&self) -> QbResult<Vec<QbTorrent>> {
        let value = self.get_json("torrents/info").await?;
        let mut torrents: Vec<QbTorrent> = serde_json::from_value(value).map_err(|e| QbError::Request {
            message: format!("не удалось разобрать список раздач: {e}"),
        })?;
        torrents.sort_by(|a, b| b.added_on.cmp(&a.added_on));
        Ok(torrents)
    }

    async fn post_action_with_fallback(
        &self,
        paths: &[&str],
        make_form: impl Fn() -> Vec<(&'static str, String)>,
    ) -> QbResult<()> {
        let mut last_error: Option<QbError> = None;
        for path in paths {
            let form = make_form();
            let resp = self.post_form(path, &form).await?;
            if resp.status().is_success() {
                return Ok(());
            }
            if resp.status() == StatusCode::NOT_FOUND || resp.status() == StatusCode::METHOD_NOT_ALLOWED {
                last_error = Some(Self::error_from(resp).await);
                continue;
            }
            return Err(Self::error_from(resp).await);
        }
        Err(last_error.unwrap_or(QbError::Request {
            message: "ни один из вариантов API qBittorrent не сработал".into(),
        }))
    }

    pub async fn pause(&self, hashes: &[String]) -> QbResult<()> {
        let hashes = hashes.join("|");
        self.post_action_with_fallback(&["torrents/stop", "torrents/pause"], || {
            vec![("hashes", hashes.clone())]
        })
        .await
    }

    pub async fn resume(&self, hashes: &[String]) -> QbResult<()> {
        let hashes = hashes.join("|");
        self.post_action_with_fallback(&["torrents/start", "torrents/resume"], || {
            vec![("hashes", hashes.clone())]
        })
        .await
    }

    pub async fn delete(&self, hashes: &[String], delete_files: bool) -> QbResult<()> {
        let form = [
            ("hashes", hashes.join("|")),
            ("deleteFiles", delete_files.to_string()),
        ];
        let resp = self.post_form("torrents/delete", &form).await?;
        if !resp.status().is_success() {
            return Err(Self::error_from(resp).await);
        }
        Ok(())
    }

    pub async fn set_category(&self, hashes: &[String], category: &str) -> QbResult<()> {
        let form = [
            ("hashes", hashes.join("|")),
            ("category", category.trim().to_string()),
        ];
        let resp = self.post_form("torrents/setCategory", &form).await?;
        if !resp.status().is_success() {
            return Err(Self::error_from(resp).await);
        }
        Ok(())
    }
}

/// Map a qBittorrent torrent state to a human label (Russian UI).
pub fn torrent_state_label(state: &str) -> &'static str {
    match state {
        "metaDL" => "Получение метаданных",
        "queuedDL" | "queuedUP" => "В очереди",
        "downloading" | "forcedDL" | "stalledDL" => "Скачивается",
        "checkingDL" | "checkingUP" | "checkingResumeData" => "Проверка",
        "moving" => "Перемещение",
        "uploading" | "forcedUP" | "stalledUP" => "Раздаётся",
        "pausedDL" | "stoppedDL" | "pausedUP" | "stoppedUP" => "Пауза",
        "error" | "missingFiles" => "Ошибка",
        _ => "Неизвестно",
    }
}

/// Whether a torrent is still downloading (used for UI filters).
pub fn is_active_download(torrent: &QbTorrent) -> bool {
    matches!(
        torrent.state.as_str(),
        "metaDL" | "queuedDL" | "downloading" | "forcedDL" | "stalledDL" | "checkingDL" | "moving" | "pausedDL" | "stoppedDL"
    ) && torrent.progress < 1.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::extract::Form;
    use axum::http::{HeaderMap, StatusCode};
    use axum::routing::{get, post};
    use axum::{Json, Router};
    use serde_json::json;
    use std::collections::HashMap;
    use std::sync::Arc;

    async fn spawn_mock() -> (String, Arc<std::sync::Mutex<Vec<String>>>) {
        let log: Arc<std::sync::Mutex<Vec<String>>> = Arc::new(std::sync::Mutex::new(Vec::new()));
        let log_get = log.clone();
        let log_login = log.clone();
        let log_add = log.clone();
        let log_stop = log.clone();
        let app = Router::new()
            .route(
                "/api/v2/auth/login",
                post(move |Form(form): Form<HashMap<String, String>>| {
                    let log = log_login.clone();
                    async move {
                        log.lock().unwrap().push(format!("login:{:?}", form));
                        if form.get("username").map(String::as_str) == Some("admin")
                            && form.get("password").map(String::as_str) == Some("secret")
                        {
                            ([(axum::http::header::SET_COOKIE, "SID=abc; path=/")], "Ok.")
                        } else {
                            ([(axum::http::header::SET_COOKIE, "SID=; path=/")], "Fails.")
                        }
                    }
                }),
            )
            .route(
                "/api/v2/app/version",
                get({
                    let l = log_get.clone();
                    move |headers: HeaderMap| {
                        let l = l.clone();
                        async move {
                            let cookie_ok = headers
                                .get("cookie")
                                .and_then(|v| v.to_str().ok())
                                .map(|c| c.contains("SID=abc"))
                                .unwrap_or(false);
                            let bearer_ok = headers
                                .get("authorization")
                                .and_then(|v| v.to_str().ok())
                                .map(|a| a == "Bearer api-key-123")
                                .unwrap_or(false);
                            l.lock().unwrap().push(format!("version cookie={cookie_ok} bearer={bearer_ok}"));
                            if cookie_ok || bearer_ok {
                                (StatusCode::OK, "v5.3.0")
                            } else {
                                (StatusCode::FORBIDDEN, "Forbidden")
                            }
                        }
                    }
                }),
            )
            .route("/api/v2/app/webapiVersion", get(|| async { "2.16.2" }))
            .route("/api/v2/app/defaultSavePath", get(|| async { "/downloads" }))
            .route(
                "/api/v2/torrents/categories",
                get(|| async {
                    Json(json!({
                        "movies": {"name": "movies", "savePath": "/downloads/movies"},
                        "music": {"name": "music", "savePath": "/downloads/music"}
                    }))
                }),
            )
            .route(
                "/api/v2/torrents/info",
                get(|| async {
                    Json(json!([
                        {"hash": "aaa", "name": "Ubuntu ISO", "category": "linux", "size": 1000, "completed": 250, "progress": 0.25, "dlspeed": 100, "upspeed": 5, "eta": 60, "state": "downloading", "save_path": "/downloads", "added_on": 10, "ratio": 0.0, "num_seeds": 4, "num_leechs": 2, "amount_left": 750},
                        {"hash": "bbb", "name": "Older", "category": "", "size": 500, "completed": 500, "progress": 1.0, "dlspeed": 0, "upspeed": 10, "eta": 0, "state": "uploading", "save_path": "/downloads", "added_on": 20, "ratio": 1.5, "num_seeds": 0, "num_leechs": 1, "amount_left": 0}
                    ]))
                }),
            )
            .route(
                "/api/v2/torrents/add",
                post(move |Form(form): Form<HashMap<String, String>>| {
                    let log = log_add.clone();
                    async move {
                        log.lock().unwrap().push(format!("add:{:?}", form));
                        "Ok."
                    }
                }),
            )
            // Simulate qBittorrent 4.x: `/stop` missing, `/pause` exists.
            .route(
                "/api/v2/torrents/stop",
                post(move |Form(form): Form<HashMap<String, String>>| {
                    let log = log_stop.clone();
                    async move {
                        log.lock().unwrap().push(format!("stop:{:?}", form));
                        (StatusCode::NOT_FOUND, "Not Found")
                    }
                }),
            )
            .route(
                "/api/v2/torrents/pause",
                post(|Form(_form): Form<HashMap<String, String>>| async { "" }),
            )
            .route(
                "/api/v2/torrents/delete",
                post(|Form(_form): Form<HashMap<String, String>>| async { "" }),
            )
            .route(
                "/api/v2/torrents/setCategory",
                post(|Form(_form): Form<HashMap<String, String>>| async { "" }),
            )
            .with_state(());

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        (format!("http://{addr}"), log)
    }

    #[tokio::test]
    async fn password_flow_uses_cookie_jar_and_parses_data() {
        let (base, log) = spawn_mock().await;
        let config = QbConfig {
            base_url: format!("{base}/api/v2/"),
            ..Default::default()
        };
        let client = QbClient::new(&config, &QbSecret::default()).unwrap();
        let info = client.test_connection(Some("admin"), Some("secret")).await.unwrap();
        assert_eq!(info.app_version, "v5.3.0");
        assert_eq!(info.api_version, "2.16.2");
        assert_eq!(info.default_save_path, "/downloads");

        let categories = client.categories().await.unwrap();
        assert_eq!(categories.len(), 2);
        assert_eq!(categories[0].name, "movies");
        assert_eq!(categories[0].save_path, "/downloads/movies");

        let torrents = client.torrents().await.unwrap();
        assert_eq!(torrents.len(), 2);
        assert_eq!(torrents[0].hash, "bbb"); // sorted by added_on desc
        assert_eq!(torrents[1].name, "Ubuntu ISO");
        assert!(is_active_download(&torrents[1]));
        assert!(!is_active_download(&torrents[0]));
        assert_eq!(torrent_state_label("metaDL"), "Получение метаданных");

        let added = client
            .add_magnet("magnet:?xt=urn:btih:abc", Some("movies"), true, true)
            .await
            .unwrap();
        assert_eq!(added.status, QbAddStatus::Added);

        // qB 4.x fallback: /stop is 404, /pause succeeds.
        client.pause(&["aaa".to_string()]).await.unwrap();
        client.delete(&["aaa".to_string()], true).await.unwrap();
        client.set_category(&["aaa".to_string()], "movies").await.unwrap();

        let log = log.lock().unwrap().clone();
        let add_line = log.iter().find(|l| l.starts_with("add:")).unwrap();
        assert!(add_line.contains("paused") && add_line.contains("stopped") && add_line.contains("autoTMM"));
        assert!(add_line.contains("category") && add_line.contains("movies"));
        assert!(log.iter().any(|l| l.starts_with("version cookie=true")));
        assert!(log.iter().any(|l| l.starts_with("stop:")));
    }

    #[tokio::test]
    async fn wrong_password_and_api_key_mode() {
        let (base, _log) = spawn_mock().await;
        let config = QbConfig {
            base_url: base.clone(),
            ..Default::default()
        };
        let client = QbClient::new(&config, &QbSecret::default()).unwrap();
        let err = client.test_connection(Some("admin"), Some("wrong")).await.unwrap_err();
        assert!(matches!(err, QbError::Auth { .. }));

        // API key mode sends Authorization: Bearer on every request (including multipart add).
        let key_config = QbConfig {
            base_url: base.clone(),
            auth_mode: QbAuthMode::ApiKey,
            ..Default::default()
        };
        let key_client = QbClient::new(
            &key_config,
            &QbSecret {
                password: None,
                api_key: Some("api-key-123".into()),
            },
        )
        .unwrap();
        let info = key_client.test_connection(None, None).await.unwrap();
        assert_eq!(info.app_version, "v5.3.0");
        // Unreachable port -> Unreachable error.
        let dead = QbClient::new(
            &QbConfig {
                base_url: "http://127.0.0.1:1".into(),
                auth_mode: QbAuthMode::ApiKey,
                ..Default::default()
            },
            &QbSecret {
                api_key: Some("k".into()),
                ..Default::default()
            },
        )
        .unwrap();
        let err = dead.test_connection(None, None).await.unwrap_err();
        assert!(matches!(err, QbError::Unreachable { .. } | QbError::Request { .. }));
    }

    #[test]
    fn add_response_parsing() {
        let ok = QbClient::parse_add_response("Ok.").unwrap();
        assert_eq!(ok.status, QbAddStatus::Added);
        let json_added = QbClient::parse_add_response(
            r#"{"added_torrent_ids":["a1"],"failure_count":0,"success_count":1}"#,
        )
        .unwrap();
        assert_eq!(json_added.status, QbAddStatus::Added);
        assert_eq!(json_added.added_hashes, vec!["a1".to_string()]);
        let json_fail = QbClient::parse_add_response(
            r#"{"added_torrent_ids":[],"failure_count":1,"success_count":0}"#,
        )
        .unwrap();
        assert_eq!(json_fail.status, QbAddStatus::Duplicate);
        assert_eq!(QbClient::parse_add_response("Fails.").unwrap().status, QbAddStatus::Duplicate);
        assert_eq!(QbClient::parse_add_response("weird").unwrap().status, QbAddStatus::Rejected);
    }

    #[test]
    fn normalizes_urls() {
        assert_eq!(normalize_qb_url("192.168.1.10:8080/").unwrap(), "http://192.168.1.10:8080");
        assert_eq!(
            normalize_qb_url("https://qb.example.org/api/v2/").unwrap(),
            "https://qb.example.org"
        );
        assert!(normalize_qb_url("ftp://host").is_err());
        assert!(normalize_qb_url("").is_err());
    }

    #[test]
    fn poll_interval_is_bounded() {
        let mut config = QbConfig::default();
        assert_eq!(config.poll_interval(), Duration::from_millis(2000));
        config.poll_interval_ms = 100;
        assert_eq!(config.poll_interval(), Duration::from_millis(1000));
        config.poll_interval_ms = 2000;
        assert_eq!(config.poll_interval(), Duration::from_millis(2000));
    }
}
