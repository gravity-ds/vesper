//! Direct RuTracker integration.
//!
//! RuTracker is behind Cloudflare and no longer offers a usable public API, so
//! Vesper keeps a hidden Tauri WebView with the real browser session (cookies,
//! Cloudflare clearance, login form) and extracts pages from it. The hidden
//! window is shown only when Cloudflare requires a human check or a captcha
//! appears. All domain parsing lives in the pure `vesper-rutracker` crate.

use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use base64::Engine as _;
use serde::Deserialize;
use serde_json::Value;
use tauri::{AppHandle, Emitter, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder};
use vesper_rutracker::{
    apply_listing_filters, build_search_url, normalize_category, normalize_mode, parse_search_html,
    parse_title, plan_check, update_progress, CheckPlan, Release, RutrackerSecret, SearchResponse,
    TrackedRelease, TrackedSeries, TrackingAddOptions, TrackingCheckResult, TrackingSnapshot,
    TrackingStore,
};

use crate::state::AppState;

const WEBVIEW_LABEL: &str = "rutracker";

#[derive(Debug, Clone)]
pub struct RutrackerAuth {
    pub base_url: String,
    pub username: String,
    pub password: String,
}

#[derive(Debug, Clone, Default)]
struct RuntimeState {
    logged_in: bool,
    username: Option<String>,
    last_error: Option<String>,
    checking: bool,
}

#[derive(Debug, Clone, Default)]
pub struct RutrackerRuntimeSnapshot {
    pub logged_in: bool,
    pub username: Option<String>,
    pub last_error: Option<String>,
    pub checking: bool,
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct PageState {
    url: String,
    title: String,
    ready: String,
    challenge: bool,
    logged_in: bool,
    login_form: bool,
    captcha: bool,
    stale: bool,
    login_error: String,
    has_tor: bool,
    body_start: String,
    error: Option<String>,
}

impl PageState {
    /// RuTracker pages keep analytics/polling requests open, so `readyState`
    /// often stays `interactive` for a long time. Treat a parsed DOM as ready.
    fn dom_ready(&self) -> bool {
        matches!(self.ready.as_str(), "interactive" | "complete")
    }
}

struct WaitOutcome {
    state: PageState,
    shown: bool,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct DownloadFetchState {
    done: bool,
    error: Option<String>,
    status: Option<u16>,
    content_type: Option<String>,
    content_disposition: Option<String>,
    len: Option<usize>,
    b64: Option<String>,
}

pub struct RutrackerService {
    app: AppHandle,
    tracking_path: PathBuf,
    op_lock: tokio::sync::Mutex<()>,
    store_lock: tokio::sync::Mutex<TrackingStore>,
    runtime: Mutex<RuntimeState>,
}

impl RutrackerService {
    pub fn new(app: AppHandle, data_dir: PathBuf) -> Self {
        let tracking_path = data_dir.join("rutracker_tracking.json");
        let store = vesper_rutracker::load_tracking(&tracking_path);
        Self {
            app,
            tracking_path,
            op_lock: tokio::sync::Mutex::new(()),
            store_lock: tokio::sync::Mutex::new(store),
            runtime: Mutex::new(RuntimeState::default()),
        }
    }

    pub fn runtime_snapshot(&self) -> RutrackerRuntimeSnapshot {
        let guard = self.runtime.lock().unwrap_or_else(|p| p.into_inner());
        RutrackerRuntimeSnapshot {
            logged_in: guard.logged_in,
            username: guard.username.clone(),
            last_error: guard.last_error.clone(),
            checking: guard.checking,
        }
    }

    fn set_session(&self, logged_in: bool, username: Option<String>, error: Option<String>) {
        let mut guard = self.runtime.lock().unwrap_or_else(|p| p.into_inner());
        guard.logged_in = logged_in;
        guard.username = username;
        guard.last_error = error;
    }

    fn set_error(&self, error: Option<String>) {
        let mut guard = self.runtime.lock().unwrap_or_else(|p| p.into_inner());
        guard.last_error = error;
    }

    fn set_checking(&self, value: bool) {
        let mut guard = self.runtime.lock().unwrap_or_else(|p| p.into_inner());
        guard.checking = value;
    }

    fn ensure_webview(&self, _origin: &str) -> Result<WebviewWindow, String> {
        let Some(window) = self.app.get_webview_window(WEBVIEW_LABEL) else {
            let url = url::Url::parse("about:blank")
                .map_err(|e| format!("Некорректный стартовый URL RuTracker: {e}"))?;
            let mut builder = WebviewWindowBuilder::new(
                &self.app,
                WEBVIEW_LABEL,
                WebviewUrl::External(url),
            )
            .title("RuTracker")
            .inner_size(1120.0, 820.0)
            .min_inner_size(720.0, 520.0)
            .visible(false);
            #[cfg(desktop)]
            {
                builder = builder.center();
            }
            return builder
                .build()
                .map_err(|e| format!("Не удалось создать окно RuTracker: {e}"));
        };
        Ok(window)
    }

    fn show_window(&self, webview: &WebviewWindow) {
        let _ = webview.show();
        let _ = webview.set_focus();
    }

    fn notify_needs_action(&self, reason: &str) {
        let _ = self.app.emit(
            "rutracker://needs-action",
            serde_json::json!({ "reason": reason }),
        );
    }

    async fn navigate(&self, webview: &WebviewWindow, url: &str) -> Result<(), String> {
        let parsed = url::Url::parse(url).map_err(|e| format!("Некорректный URL RuTracker: {e}"))?;
        let current_raw = eval_raw(webview, "location.href", 1200).await.unwrap_or_default();
        let current = serde_json::from_str::<String>(&current_raw).unwrap_or_default();
        if !current.is_empty() {
            // Only mark an already initialized document. On a brand-new hidden
            // webview queued evaluations can land on the next document and
            // leave the marker forever.
            let _ = eval_raw(webview, "window.__vesperRtMark = 1; true", 1200).await;
        }
        if current == parsed.as_str() {
            // WKWebView ignores `navigate()` to the current URL; force a reload
            // so the fresh document clears the navigation marker.
            tracing::debug!("rutracker: reloading {url}");
            webview
                .eval("location.reload();")
                .map_err(|e| format!("Не удалось обновить страницу RuTracker: {e}"))
        } else {
            tracing::debug!("rutracker: navigating {current:?} -> {url}");
            webview
                .navigate(parsed)
                .map_err(|e| format!("Не удалось перейти на RuTracker: {e}"))
        }
    }

    async fn wait_page(
        &self,
        webview: &WebviewWindow,
        allow_show: bool,
        timeout_ms: u64,
        expected_url: &str,
    ) -> Result<WaitOutcome, String> {
        let mut deadline = Instant::now() + Duration::from_millis(timeout_ms);
        let mut challenge_since: Option<Instant> = None;
        let mut shown = false;
        let mut last_state: Option<PageState> = None;
        let expected_norm = expected_url.trim_end_matches('/');
        let expected_has_login = expected_norm.contains("login.php");

        loop {
            if self.app.get_webview_window(WEBVIEW_LABEL).is_none() {
                return Err("Окно RuTracker было закрыто".into());
            }
            if Instant::now() > deadline {
                let suffix = last_state
                    .as_ref()
                    .map(|s| format!(" ({} — {})", s.title, s.url))
                    .unwrap_or_default();
                return Err(format!("RuTracker не ответил вовремя{suffix}"));
            }
            match page_state(webview).await {
                Ok(state) => {
                    last_state = Some(state.clone());
                    if state.challenge {
                        let since = *challenge_since.get_or_insert_with(Instant::now);
                        if allow_show {
                            if !shown && since.elapsed() >= Duration::from_secs(6) {
                                self.show_window(webview);
                                self.notify_needs_action("cloudflare");
                                shown = true;
                                deadline = Instant::now() + Duration::from_secs(180);
                            }
                            tokio::time::sleep(Duration::from_millis(250)).await;
                            continue;
                        }
                        if since.elapsed() >= Duration::from_secs(12) {
                            return Err(
                                "Cloudflare проверяет браузер. Откройте раздел «Трекеры» и нажмите «Войти», чтобы пройти проверку в окне RuTracker."
                                    .into(),
                            );
                        }
                        tokio::time::sleep(Duration::from_millis(250)).await;
                        continue;
                    }
                    challenge_since = None;
                    if state.stale
                        || !state.url.starts_with("http")
                        || !state.dom_ready()
                    {
                        tokio::time::sleep(Duration::from_millis(180)).await;
                        continue;
                    }
                    let url_matches = state.url == expected_norm
                        || state.url.starts_with(&format!("{expected_norm}#"))
                        || state.url.contains("/forum/login.php")
                        || (state.logged_in && expected_has_login);
                    if !url_matches {
                        tokio::time::sleep(Duration::from_millis(180)).await;
                        continue;
                    }
                    return Ok(WaitOutcome { state, shown });
                }
                Err(_) => {
                    if self.app.get_webview_window(WEBVIEW_LABEL).is_none() {
                        return Err("Окно RuTracker было закрыто".into());
                    }
                }
            }
            tokio::time::sleep(Duration::from_millis(180)).await;
        }
    }

    async fn get_html(webview: &WebviewWindow) -> Result<String, String> {
        let value = eval_value(
            webview,
            "document.documentElement ? document.documentElement.outerHTML : ''",
            15_000,
        )
        .await?;
        Ok(value.as_str().unwrap_or("").to_string())
    }

    async fn fill_login_form(
        webview: &WebviewWindow,
        username: &str,
        password: &str,
        submit: bool,
    ) -> Result<bool, String> {
        let user = serde_json::to_string(username).unwrap_or_else(|_| "\"\"".into());
        let pass = serde_json::to_string(password).unwrap_or_else(|_| "\"\"".into());
        let submit_literal = if submit { "true" } else { "false" };
        let js = format!(
            r#"(() => {{
  try {{
    const user = document.querySelector('input[name="login_username"]');
    const pass = document.querySelector('input[name="login_password"]');
    if (!user || !pass) return false;
    const setValue = (el, value) => {{
      const proto = el instanceof HTMLTextAreaElement ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype;
      const setter = Object.getOwnPropertyDescriptor(proto, 'value')?.set;
      if (setter) setter.call(el, value); else el.value = value;
      el.dispatchEvent(new Event('input', {{ bubbles: true }}));
      el.dispatchEvent(new Event('change', {{ bubbles: true }}));
    }};
    setValue(user, {user});
    setValue(pass, {pass});
    const remember = document.querySelector('input[name="login_remember"], #login-remember');
    if (remember) remember.checked = true;
    if ({submit_literal}) {{
      const form = user.form || pass.form || document.querySelector('form[action*="login.php"]');
      if (!form) return false;
      window.__vesperRtMark = 1;
      const btn = form.querySelector('input[type="submit"], button[type="submit"], input[name="login"]');
      if (typeof form.requestSubmit === 'function') form.requestSubmit(btn || undefined);
      else if (btn) btn.click();
      else form.submit();
    }}
    return true;
  }} catch (e) {{
    return false;
  }}
}})()"#
        );
        let value = eval_value(webview, &js, 6_000).await?;
        Ok(value.as_bool().unwrap_or(false))
    }

    async fn login_inner(
        &self,
        webview: &WebviewWindow,
        auth: &RutrackerAuth,
        allow_show: bool,
    ) -> Result<(), String> {
        let login_url = format!("{}/forum/login.php", auth.base_url);
        self.navigate(webview, &login_url).await?;
        let outcome = self.wait_page(webview, allow_show, 30_000, &login_url).await?;
        let state = outcome.state;
        let mut shown = outcome.shown;

        if state.logged_in {
            if shown {
                let _ = webview.hide();
            }
            self.set_session(true, Some(auth.username.clone()), None);
            return Ok(());
        }
        if !state.login_form {
            let html = Self::get_html(webview).await.unwrap_or_default();
            if html.contains("logged-in-username") || html.contains("logged-in-as-uname") {
                if shown {
                    let _ = webview.hide();
                }
                self.set_session(true, Some(auth.username.clone()), None);
                return Ok(());
            }
            if shown {
                let _ = webview.hide();
            }
            return Err(format!(
                "Не удалось открыть форму входа RuTracker ({} — {}){}",
                state.title,
                state.url,
                if state.body_start.is_empty() {
                    String::new()
                } else {
                    format!(": {}", state.body_start)
                }
            ));
        }

        if state.captcha {
            // Pre-fill credentials but let the user solve the captcha and submit.
            let _ = Self::fill_login_form(webview, &auth.username, &auth.password, false).await;
            if !shown {
                self.show_window(webview);
                self.notify_needs_action("captcha");
                shown = true;
            }
            let deadline = Instant::now() + Duration::from_secs(180);
            loop {
                if self.app.get_webview_window(WEBVIEW_LABEL).is_none() {
                    return Err("Окно RuTracker было закрыто".into());
                }
                if Instant::now() > deadline {
                    let _ = webview.hide();
                    return Err("Время ожидания входа в RuTracker истекло".into());
                }
                tokio::time::sleep(Duration::from_millis(350)).await;
                let Ok(st) = page_state(webview).await else {
                    continue;
                };
                if st.logged_in {
                    let _ = webview.hide();
                    self.set_session(true, Some(auth.username.clone()), None);
                    return Ok(());
                }
                if st.dom_ready() && !st.challenge && !st.login_error.is_empty() {
                    if shown {
                        let _ = webview.hide();
                    }
                    self.set_session(false, None, Some(st.login_error.clone()));
                    return Err(translate_login_error(&st.login_error));
                }
            }
        }

        let filled = Self::fill_login_form(webview, &auth.username, &auth.password, true).await?;
        if !filled {
            if shown {
                let _ = webview.hide();
            }
            return Err("Не удалось заполнить форму входа RuTracker".into());
        }
        let submitted_at = Instant::now();
        let mut deadline = Instant::now() + Duration::from_secs(30);
        loop {
            if self.app.get_webview_window(WEBVIEW_LABEL).is_none() {
                return Err("Окно RuTracker было закрыто".into());
            }
            if Instant::now() > deadline {
                if allow_show && !shown {
                    self.show_window(webview);
                    self.notify_needs_action("login");
                    shown = true;
                    deadline = Instant::now() + Duration::from_secs(120);
                    continue;
                }
                let _ = webview.hide();
                let err = "Не удалось войти в RuTracker. Проверьте логин и пароль.".to_string();
                self.set_session(false, None, Some(err.clone()));
                return Err(err);
            }
            tokio::time::sleep(Duration::from_millis(300)).await;
            let Ok(st) = page_state(webview).await else {
                continue;
            };
            if st.logged_in {
                if shown {
                    let _ = webview.hide();
                }
                self.set_session(true, Some(auth.username.clone()), None);
                return Ok(());
            }
            if st.dom_ready() && !st.challenge && !st.login_error.is_empty() {
                if shown {
                    let _ = webview.hide();
                }
                let err = translate_login_error(&st.login_error);
                self.set_session(false, None, Some(err.clone()));
                return Err(err);
            }
            if st.challenge {
                if allow_show && !shown && submitted_at.elapsed() >= Duration::from_secs(4) {
                    self.show_window(webview);
                    self.notify_needs_action("cloudflare");
                    shown = true;
                    deadline = Instant::now() + Duration::from_secs(180);
                }
                continue;
            }
            if st.dom_ready()
                && st.login_form
                && !st.captcha
                && allow_show
                && !shown
                && submitted_at.elapsed() >= Duration::from_secs(12)
            {
                // Give the user a chance to finish manually (e.g. Turnstile
                // inside the form or a changed login flow).
                self.show_window(webview);
                self.notify_needs_action("login");
                shown = true;
                deadline = Instant::now() + Duration::from_secs(120);
            }
            if st.captcha && allow_show && !shown {
                self.show_window(webview);
                self.notify_needs_action("captcha");
                shown = true;
                deadline = Instant::now() + Duration::from_secs(180);
            }
        }
    }

    async fn search_inner(
        &self,
        webview: &WebviewWindow,
        auth: &RutrackerAuth,
        query: &str,
        category: &str,
        page: u32,
        allow_show: bool,
        mode: &str,
        quality: Option<&str>,
    ) -> Result<SearchResponse, String> {
        let category_norm = normalize_category(Some(category));
        let page = page.max(1);
        let raw_mode = normalize_mode(Some(mode));
        let effective_mode = if raw_mode == "default" && query.trim().is_empty() {
            "newest"
        } else {
            raw_mode
        };
        let (sort, time): (Option<(&str, &str)>, Option<&str>) = match effective_mode {
            "newest" => (Some(("1", "2")), None),
            "popular_all" => (Some(("4", "2")), None),
            "popular_new" => {
                if query.trim().is_empty() {
                    (Some(("4", "2")), Some("7"))
                } else {
                    (Some(("1", "2")), None)
                }
            }
            _ => (None, None),
        };
        let url = build_search_url(
            &auth.base_url,
            query,
            Some(category_norm),
            page,
            sort,
            time,
        );
        for attempt in 0..2 {
            self.navigate(webview, &url).await?;
            let outcome = self.wait_page(webview, allow_show, 30_000, &url).await?;
            let state = outcome.state;
            let mut logged_in = state.logged_in;
            if !logged_in || state.login_form && !state.has_tor {
                // Session expired or never established: try automatic login with
                // saved credentials, then repeat the search once.
                if attempt == 0 {
                    self.login_inner(webview, auth, allow_show).await?;
                    continue;
                }
                if outcome.shown {
                    let _ = webview.hide();
                }
                self.set_session(false, None, Some("Требуется вход в RuTracker".into()));
                return Err("Требуется вход в RuTracker. Нажмите «Войти» в разделе «Трекеры».".into());
            }
            let html = Self::get_html(webview).await?;
            let parsed = parse_search_html(&html);
            if parsed.login_required {
                if attempt == 0 {
                    self.login_inner(webview, auth, allow_show).await?;
                    continue;
                }
                if outcome.shown {
                    let _ = webview.hide();
                }
                self.set_session(false, None, Some("Требуется вход в RuTracker".into()));
                return Err("Требуется вход в RuTracker. Нажмите «Войти» в разделе «Трекеры».".into());
            }
            logged_in = logged_in || html.contains("logged-in-username");
            if logged_in {
                self.set_session(true, Some(auth.username.clone()), None);
            }
            if outcome.shown {
                let _ = webview.hide();
            }
            let mut items = parsed.items;
            apply_listing_filters(
                &mut items,
                quality,
                effective_mode,
                crate::settings::unix_now(),
            );
            return Ok(SearchResponse {
                items,
                total: parsed.total,
                page,
                has_next: parsed.has_next,
                query: query.to_string(),
                category: category_norm.to_string(),
            });
        }
        Err("Не удалось выполнить поиск на RuTracker".into())
    }

    pub async fn login(&self, auth: &RutrackerAuth) -> Result<(), String> {
        let _guard = self.op_lock.lock().await;
        let webview = self.ensure_webview(&auth.base_url)?;
        let result = self.login_inner(&webview, auth, true).await;
        if let Err(e) = &result {
            self.set_error(Some(e.clone()));
        }
        result
    }

    pub async fn logout(&self, base_url: &str) {
        let _guard = self.op_lock.lock().await;
        self.set_session(false, None, None);
        if let Some(webview) = self.app.get_webview_window(WEBVIEW_LABEL) {
            let url = format!("{}/forum/login.php?logout=1", base_url.trim_end_matches('/'));
            let _ = webview.navigate(url::Url::parse(&url).unwrap_or_else(|_| url::Url::parse("about:blank").unwrap()));
            let _ = webview.hide();
        }
    }

    pub async fn verify_session(&self, auth: &RutrackerAuth) -> Result<bool, String> {
        let _guard = self.op_lock.lock().await;
        let webview = self.ensure_webview(&auth.base_url)?;
        let url = format!("{}/forum/index.php", auth.base_url);
        self.navigate(&webview, &url).await?;
        let outcome = self.wait_page(&webview, false, 18_000, &url).await;
        if let Err(e) = &outcome {
            self.set_error(Some(e.clone()));
            return Err(e.clone());
        }
        let outcome = outcome.unwrap();
        if outcome.shown {
            let _ = webview.hide();
        }
        let logged = outcome.state.logged_in;
        self.set_session(
            logged,
            if logged {
                Some(auth.username.clone())
            } else {
                None
            },
            if logged {
                None
            } else {
                Some("Сессия RuTracker не активна — нажмите «Войти»".into())
            },
        );
        Ok(logged)
    }

    pub async fn search(
        &self,
        auth: &RutrackerAuth,
        query: &str,
        category: &str,
        page: u32,
        allow_show: bool,
        mode: &str,
        quality: Option<&str>,
    ) -> Result<SearchResponse, String> {
        let _guard = self.op_lock.lock().await;
        let webview = self.ensure_webview(&auth.base_url)?;
        let result = self
            .search_inner(
                &webview, auth, query, category, page, allow_show, mode, quality,
            )
            .await;
        if let Err(e) = &result {
            self.set_error(Some(e.clone()));
        }
        result
    }

    pub async fn download_torrent(
        &self,
        auth: &RutrackerAuth,
        topic_id: &str,
        allow_show: bool,
    ) -> Result<Vec<u8>, String> {
        let _guard = self.op_lock.lock().await;
        let webview = self.ensure_webview(&auth.base_url)?;
        self.download_torrent_inner(&webview, auth, topic_id, allow_show)
            .await
    }

    async fn download_torrent_inner(
        &self,
        webview: &WebviewWindow,
        auth: &RutrackerAuth,
        topic_id: &str,
        allow_show: bool,
    ) -> Result<Vec<u8>, String> {
        for attempt in 0..2 {
            let topic_url = format!("{}/forum/viewtopic.php?t={}", auth.base_url, topic_id);
            self.navigate(webview, &topic_url).await?;
            let outcome = self.wait_page(webview, allow_show, 30_000, &topic_url).await?;
            let shown = outcome.shown;
            if !outcome.state.logged_in && attempt == 0 {
                if shown {
                    let _ = webview.hide();
                }
                self.login_inner(webview, auth, allow_show).await?;
                continue;
            }
            if !outcome.state.logged_in {
                if shown {
                    let _ = webview.hide();
                }
                return Err("Требуется вход в RuTracker. Нажмите «Войти» в разделе «Трекеры».".into());
            }

            let js = format!(
                r#"(() => {{
  try {{
    const tid = {id_js};
    window.__vesperRtDl = {{ done: false }};
    fetch('/forum/dl.php?t=' + encodeURIComponent(tid), {{ credentials: 'include', headers: {{ 'Referer': location.href }} }})
      .then(async (r) => {{
        const ct = r.headers.get('content-type') || '';
        const cd = r.headers.get('content-disposition') || '';
        const buf = await r.arrayBuffer();
        const bytes = new Uint8Array(buf);
        let binary = '';
        const chunk = 0x2000;
        for (let i = 0; i < bytes.length; i += chunk) {{
          binary += String.fromCharCode.apply(null, bytes.subarray(i, i + chunk));
        }}
        let b64 = '';
        try {{ b64 = btoa(binary); }} catch (e) {{ b64 = ''; }}
        window.__vesperRtDl = {{ done: true, status: r.status, contentType: ct, contentDisposition: cd, len: bytes.length, b64 }};
      }})
      .catch((e) => {{ window.__vesperRtDl = {{ done: true, error: String(e) }}; }});
    return true;
  }} catch (e) {{
    return false;
  }}
}})()"#,
                id_js = serde_json::to_string(topic_id).unwrap_or_else(|_| "\"\"".into())
            );
            let started = eval_value(webview, &js, 6_000).await?;
            if started.as_bool() != Some(true) {
                if shown {
                    let _ = webview.hide();
                }
                return Err("Не удалось запросить .torrent у RuTracker".into());
            }
            let deadline = Instant::now() + Duration::from_secs(60);
            let mut fetched: Option<DownloadFetchState> = None;
            loop {
                if Instant::now() > deadline {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(200)).await;
                let value = eval_value(
                    webview,
                    "window.__vesperRtDl || { done: false }",
                    15_000,
                )
                .await?;
                let st: DownloadFetchState = serde_json::from_value(value).unwrap_or_default();
                if st.done {
                    fetched = Some(st);
                    break;
                }
            }
            if shown {
                let _ = webview.hide();
            }
            let Some(fetched) = fetched else {
                return Err("RuTracker не отдал .torrent вовремя".into());
            };
            if let Some(err) = fetched.error {
                return Err(format!("Ошибка загрузки .torrent: {err}"));
            }
            let b64 = fetched.b64.unwrap_or_default();
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(b64.as_bytes())
                .map_err(|e| format!("Не удалось декодировать .torrent: {e}"))?;
            if bytes.is_empty() {
                return Err("RuTracker вернул пустой .torrent".into());
            }
            let first = *bytes.first().unwrap_or(&0);
            let content_type = fetched.content_type.unwrap_or_default().to_lowercase();
            if first == b'<' || content_type.contains("text/html") {
                let html = String::from_utf8_lossy(&bytes);
                let parsed = parse_search_html(&html);
                if parsed.login_required && attempt == 0 {
                    self.login_inner(webview, auth, allow_show).await?;
                    continue;
                }
                if html.contains("Один момент") || html.contains("Just a moment") {
                    return Err("Cloudflare не пропустил загрузку .torrent".into());
                }
                return Err(
                    "RuTracker вернул HTML-страницу вместо .torrent (возможно, сессия истекла)".into(),
                );
            }
            if first != b'd' {
                // Some mirrors wrap metadata; still accept .torrent if the
                // header suggests it, otherwise report a clear error.
                let is_torrent = content_type.contains("bittorrent")
                    || fetched
                        .content_disposition
                        .unwrap_or_default()
                        .to_lowercase()
                        .contains(".torrent");
                if !is_torrent {
                    return Err("RuTracker вернул не .torrent".into());
                }
            }
            self.set_session(true, Some(auth.username.clone()), None);
            return Ok(bytes);
        }
        Err("Не удалось скачать .torrent с RuTracker".into())
    }

    fn tracking_store_path(&self) -> &PathBuf {
        &self.tracking_path
    }

    async fn save_store(&self) -> Result<(), String> {
        let store = self.store_lock.lock().await.clone();
        vesper_rutracker::save_tracking(self.tracking_store_path(), &store)
            .map_err(|e| format!("Не удалось сохранить отслеживание: {e}"))
    }

    pub async fn tracking_snapshot(&self) -> TrackingSnapshot {
        let store = self.store_lock.lock().await;
        TrackingSnapshot {
            items: store.items.clone(),
        }
    }

    pub async fn due_tracking_ids(&self, interval: Duration) -> Vec<String> {
        let store = self.store_lock.lock().await;
        let now = crate::settings::unix_now();
        store
            .items
            .iter()
            .filter(|item| {
                item.last_checked_at.is_none()
                    || now - item.last_checked_at.unwrap_or(0) >= interval.as_secs() as i64
            })
            .map(|item| item.id.clone())
            .collect()
    }

    pub async fn tracking_add(
        &self,
        auth: &RutrackerAuth,
        mut release: Release,
        options: TrackingAddOptions,
        now: i64,
    ) -> Result<TrackingCheckResult, String> {
        let parsed = parse_title(&release.title);
        release.parsed = parsed.clone();
        let title = if parsed.primary_name.trim().is_empty() {
            release.title.clone()
        } else {
            parsed.primary_name.clone()
        };
        let aliases = parsed.normalized_names();
        let query = options
            .query
            .map(|q| q.trim().to_string())
            .filter(|q| !q.is_empty())
            .unwrap_or_else(|| title.clone());
        let mut seasons = match options.seasons {
            Some(list) => list,
            None => parsed.seasons.clone(),
        };
        seasons.retain(|s| *s > 0 && *s <= 100);
        seasons.sort_unstable();
        seasons.dedup();
        let quality = options
            .quality
            .map(|q| q.trim().to_string())
            .filter(|q| !q.is_empty());
        let translation = options
            .translation
            .map(|t| t.trim().to_string())
            .filter(|t| !t.is_empty());
        let auto_download = options.auto_download.unwrap_or(true);

        let mut tracked = TrackedSeries {
            id: uuid::Uuid::new_v4().to_string(),
            title,
            query: query.clone(),
            aliases,
            year: parsed.year,
            seasons,
            quality,
            translation,
            auto_download,
            created_at: now,
            updated_at: now,
            last_checked_at: None,
            last_error: None,
            baseline_done: false,
            releases: Vec::new(),
            progress: Vec::new(),
        };

        {
            let store = self.store_lock.lock().await;
            let duplicate = store.items.iter().any(|item| {
                item.query.eq_ignore_ascii_case(&tracked.query)
                    || item.aliases.iter().any(|a| tracked.aliases.contains(a))
            });
            if duplicate {
                return Err("Эта серия уже отслеживается".into());
            }
        }

        // Initial baseline scan: find already released episodes so tracking
        // starts from the current state and only future episodes are grabbed.
        match self
            .search(auth, &tracked.query, "all", 1, true, "newest", None)
            .await
        {
            Ok(result) => {
                let mut candidates = result.items;
                if !candidates
                    .iter()
                    .any(|r| r.topic_id == release.topic_id)
                {
                    candidates.insert(0, release.clone());
                }
                plan_check(&mut tracked, &candidates, now, true);
            }
            Err(e) => {
                tracked.last_error = Some(e);
                tracked.last_checked_at = Some(now);
                let mut stored = TrackedRelease::from_release(&release, now, false);
                stored.grabbed = false;
                tracked.releases.push(stored);
                update_progress(&mut tracked);
            }
        }
        tracked.updated_at = now;

        {
            let mut store = self.store_lock.lock().await;
            store.items.push(tracked.clone());
        }
        self.save_store().await?;
        let snapshot = self.tracking_snapshot().await;
        Ok(TrackingCheckResult {
            snapshot,
            checked: 1,
            new_episodes: 0,
            grabbed: 0,
            errors: tracked.last_error.clone().into_iter().collect(),
        })
    }

    pub async fn tracking_update(
        &self,
        id: &str,
        query: Option<String>,
        seasons: Option<Vec<u32>>,
        quality: Option<String>,
        translation: Option<String>,
        auto_download: Option<bool>,
        now: i64,
    ) -> Result<TrackingSnapshot, String> {
        {
            let mut store = self.store_lock.lock().await;
            let Some(item) = store.items.iter_mut().find(|i| i.id == id) else {
                return Err("Отслеживаемая серия не найдена".into());
            };
            if let Some(q) = query {
                let q = q.trim().to_string();
                if !q.is_empty() && !q.eq_ignore_ascii_case(&item.query) {
                    item.query = q;
                    item.baseline_done = false;
                    item.releases.clear();
                    item.progress.clear();
                    item.last_error = None;
                    item.last_checked_at = None;
                }
            }
            if let Some(list) = seasons {
                let mut s = list;
                s.retain(|v| *v > 0 && *v <= 100);
                s.sort_unstable();
                s.dedup();
                item.seasons = s;
                update_progress(item);
            }
            if let Some(q) = quality {
                item.quality = Some(q.trim().to_string()).filter(|v| !v.is_empty());
                update_progress(item);
            }
            if let Some(t) = translation {
                item.translation = Some(t.trim().to_string()).filter(|v| !v.is_empty());
                update_progress(item);
            }
            if let Some(auto) = auto_download {
                item.auto_download = auto;
            }
            item.updated_at = now;
        }
        self.save_store().await?;
        Ok(self.tracking_snapshot().await)
    }

    pub async fn tracking_remove(&self, id: &str) -> Result<TrackingSnapshot, String> {
        {
            let mut store = self.store_lock.lock().await;
            store.items.retain(|i| i.id != id);
        }
        self.save_store().await?;
        Ok(self.tracking_snapshot().await)
    }

    pub async fn tracking_check(
        &self,
        auth: &RutrackerAuth,
        id: Option<String>,
        allow_show: bool,
        now: i64,
    ) -> Result<TrackingCheckResult, String> {
        let ids: Vec<String> = match id {
            Some(id) => vec![id],
            None => {
                let store = self.store_lock.lock().await;
                store.items.iter().map(|i| i.id.clone()).collect()
            }
        };
        self.tracking_check_ids(auth, ids, allow_show, now).await
    }

    pub async fn tracking_check_ids(
        &self,
        auth: &RutrackerAuth,
        ids: Vec<String>,
        allow_show: bool,
        now: i64,
    ) -> Result<TrackingCheckResult, String> {
        if ids.is_empty() {
            return Ok(TrackingCheckResult {
                snapshot: self.tracking_snapshot().await,
                checked: 0,
                new_episodes: 0,
                grabbed: 0,
                errors: Vec::new(),
            });
        }
        self.set_checking(true);
        let mut checked = 0u32;
        let mut total_new = 0u32;
        let mut total_grabbed = 0u32;
        let mut errors: Vec<String> = Vec::new();

        for id in ids {
            let item_opt = {
                let store = self.store_lock.lock().await;
                store.items.iter().find(|i| i.id == id).cloned()
            };
            let Some(mut item) = item_opt else {
                continue;
            };
            checked += 1;

            let search = self
                .search(auth, &item.query, "all", 1, allow_show, "newest", None)
                .await;
            let candidates = match search {
                Ok(res) => res.items,
                Err(e) => {
                    item.last_error = Some(e.clone());
                    item.last_checked_at = Some(now);
                    errors.push(format!("{}: {e}", item.title));
                    self.replace_tracked_item(item).await?;
                    continue;
                }
            };

            let plan: CheckPlan = plan_check(&mut item, &candidates, now, false);
            total_new += plan.new_episodes;

            if !plan.grab_topic_ids.is_empty() {
                for topic_id in &plan.grab_topic_ids {
                    if !candidates.iter().any(|r| &r.topic_id == topic_id) {
                        continue;
                    }
                    match self.download_torrent(auth, topic_id, allow_show).await {
                        Ok(bytes) => {
                            let state = self.app.state::<AppState>();
                            let category = state
                                .settings_snapshot()
                                .rutracker
                                .default_category
                                .clone();
                            match crate::commands::qb_add_torrent_bytes(
                                &state,
                                &format!("rutracker-{topic_id}.torrent"),
                                bytes,
                                category,
                                None,
                                None,
                            )
                            .await
                            {
                                Ok(_added) => {
                                    if let Some(stored) = item
                                        .releases
                                        .iter_mut()
                                        .find(|r| r.topic_id == *topic_id)
                                    {
                                        stored.grabbed = true;
                                    }
                                    total_grabbed += 1;
                                }
                                Err(e) => {
                                    let msg = format!("{}: qBittorrent — {e}", item.title);
                                    errors.push(msg.clone());
                                    item.last_error = Some(msg);
                                }
                            }
                        }
                        Err(e) => {
                            let msg = format!("{}: {e}", item.title);
                            errors.push(msg.clone());
                            item.last_error = Some(msg);
                        }
                    }
                }
                update_progress(&mut item);
            }
            item.updated_at = now;
            self.replace_tracked_item(item).await?;
        }

        self.set_checking(false);
        let snapshot = self.tracking_snapshot().await;
        Ok(TrackingCheckResult {
            snapshot,
            checked,
            new_episodes: total_new,
            grabbed: total_grabbed,
            errors,
        })
    }

    async fn replace_tracked_item(&self, item: TrackedSeries) -> Result<(), String> {
        {
            let mut store = self.store_lock.lock().await;
            if let Some(existing) = store.items.iter_mut().find(|i| i.id == item.id) {
                *existing = item;
            }
        }
        self.save_store().await
    }

    /// Grab a specific stored release (manual "Скачать" from the tracking tab)
    /// and mark it as grabbed.
    pub async fn tracking_grab(
        &self,
        auth: &RutrackerAuth,
        tracking_id: &str,
        topic_id: &str,
        allow_show: bool,
    ) -> Result<vesper_qbittorrent::QbAddResult, String> {
        let item_opt = {
            let store = self.store_lock.lock().await;
            store
                .items
                .iter()
                .find(|i| i.id == tracking_id)
                .cloned()
        };
        let Some(mut item) = item_opt else {
            return Err("Отслеживаемая серия не найдена".into());
        };
        if !item.releases.iter().any(|r| r.topic_id == topic_id) {
            return Err("Раздача не найдена в отслеживании".into());
        }
        let bytes = self.download_torrent(auth, topic_id, allow_show).await?;
        let state = self.app.state::<AppState>();
        let category = state
            .settings_snapshot()
            .rutracker
            .default_category
            .clone()
            .or_else(|| {
                state
                    .settings_snapshot()
                    .qbittorrent
                    .default_category
                    .clone()
            });
        let added = crate::commands::qb_add_torrent_bytes(
            &state,
            &format!("rutracker-{topic_id}.torrent"),
            bytes,
            category,
            None,
            None,
        )
        .await?;
        if let Some(stored) = item.releases.iter_mut().find(|r| r.topic_id == topic_id) {
            stored.grabbed = true;
        }
        update_progress(&mut item);
        item.last_error = None;
        item.updated_at = crate::settings::unix_now();
        self.replace_tracked_item(item).await?;
        Ok(added)
    }
}

async fn eval_raw(webview: &WebviewWindow, js: &str, timeout_ms: u64) -> Result<String, String> {
    let (tx, rx) = tokio::sync::oneshot::channel::<String>();
    let tx = Mutex::new(Some(tx));
    webview
        .eval_with_callback(js.to_string(), move |value| {
            if let Some(tx) = tx
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .take()
            {
                let _ = tx.send(value);
            }
        })
        .map_err(|e| format!("Ошибка WebView: {e}"))?;
    match tokio::time::timeout(Duration::from_millis(timeout_ms), rx).await {
        Ok(Ok(value)) => Ok(value),
        Ok(Err(_)) => Err("WebView-вызов отменён".into()),
        Err(_) => Err("WebView-вызов не ответил вовремя".into()),
    }
}

async fn eval_value(webview: &WebviewWindow, js: &str, timeout_ms: u64) -> Result<Value, String> {
    let raw = eval_raw(webview, js, timeout_ms).await?;
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(Value::Null);
    }
    Ok(serde_json::from_str(trimmed).unwrap_or(Value::String(raw)))
}

const PAGE_STATE_JS: &str = r#"(() => {
  try {
    const html = document.documentElement ? document.documentElement.outerHTML : '';
    const title = document.title || '';
    const body = document.body ? (document.body.innerText || '') : '';
    const textHead = (title + ' ' + body).slice(0, 2500);
    const challenge = /Один момент|Just a moment|Проверяем, человек ли вы|Выполнение проверки безопасности/i.test(textHead)
      || location.href.includes('__cf_chl')
      || !!document.querySelector('iframe[src*="challenges.cloudflare.com"], #challenge-running, #challenge-stage');
    const loggedIn = !!document.getElementById('logged-in-username') || html.includes('logged-in-username') || html.includes('logged-in-as-uname');
    const loginForm = !!document.querySelector('input[name="login_username"]') && !!document.querySelector('input[name="login_password"]');
    const captcha = !!document.querySelector('img[src*="captcha"], input[name^="cap_code_"], input[name="cap_code"]');
    const stale = typeof window.__vesperRtMark !== 'undefined';
    const errorNode = document.querySelector('h4.warnColor1, .warnColor1, .msg-main, #login-form-full .warn, .error');
    let loginError = errorNode ? (errorNode.innerText || errorNode.textContent || '').trim().slice(0, 220) : '';
    if (!loginError && loginForm && !challenge) {
      const match = body.match(/(Неверн[^\n]{0,120}|неправильн[^\n]{0,120}|ошибк[^\n]{0,120}|заблокир[^\n]{0,120}|введите код[^\n]{0,120})/i);
      if (match) loginError = match[0].trim();
    }
    return {
      url: location.href,
      title,
      ready: document.readyState,
      challenge,
      loggedIn,
      loginForm,
      captcha,
      stale,
      loginError,
      hasTor: html.includes('id="tor-tbl"') || html.includes("id='tor-tbl'"),
      bodyStart: body.replace(/\s+/g, ' ').trim().slice(0, 180)
    };
  } catch (e) {
    return { error: String(e), url: location.href, title: '', ready: '', challenge: false, loggedIn: false, loginForm: false, captcha: false, stale: false, loginError: '', hasTor: false, bodyStart: '' };
  }
})()"#;

async fn page_state(webview: &WebviewWindow) -> Result<PageState, String> {
    let value = eval_value(webview, PAGE_STATE_JS, 6_000).await?;
    if !value.is_object() {
        return Err("Пустой ответ WebView".into());
    }
    serde_json::from_value::<PageState>(value).map_err(|e| format!("Разбор состояния страницы: {e}"))
}

fn translate_login_error(raw: &str) -> String {
    let lower = raw.to_lowercase();
    if lower.contains("капч") || lower.contains("captcha") || lower.contains("код") {
        "RuTracker просит ввести капчу. Пройдите вход в окне RuTracker.".into()
    } else if lower.contains("неверн")
        || lower.contains("неправильн")
        || lower.contains("ошибк")
        || lower.contains("парол")
        || lower.contains("логин")
        || lower.contains("username")
    {
        format!("Ошибка входа в RuTracker: {raw}")
    } else {
        format!("RuTracker отклонил вход: {raw}")
    }
}

// ---------------------------------------------------------------- secret/config helpers

pub fn rt_secret_key() -> String {
    "rutracker".to_string()
}

pub fn load_rt_secret(secrets: &crate::settings::SecretStore) -> RutrackerSecret {
    secrets
        .get(&rt_secret_key())
        .and_then(|raw| serde_json::from_str::<RutrackerSecret>(&raw).ok())
        .unwrap_or_default()
}

pub fn load_auth(state: &AppState) -> Option<RutrackerAuth> {
    let config = state.settings_snapshot().rutracker;
    let username = config
        .username
        .clone()
        .map(|u| u.trim().to_string())
        .filter(|u| !u.is_empty())?;
    let secret = load_rt_secret(&state.secrets);
    let password = secret
        .password
        .clone()
        .filter(|p| !p.is_empty())?;
    Some(RutrackerAuth {
        base_url: config.origin(),
        username,
        password,
    })
}

pub fn save_rt_password(state: &AppState, password: &str) -> Result<(), String> {
    let mut secret = load_rt_secret(&state.secrets);
    secret.password = Some(password.to_string());
    let raw = serde_json::to_string(&secret).map_err(|e| e.to_string())?;
    state
        .secrets
        .set(&rt_secret_key(), &raw)
        .map_err(|e| e.to_string())
}

pub fn clear_rt_password(state: &AppState) {
    state.secrets.delete(&rt_secret_key());
}

// ---------------------------------------------------------------- ticker

pub fn start_ticker(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        let mut ticker = tokio::time::interval(Duration::from_secs(60));
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        ticker.tick().await;
        loop {
            ticker.tick().await;
            if let Err(e) = run_ticker_once(&app).await {
                tracing::debug!("rutracker ticker: {e}");
            }
        }
    });
}

async fn run_ticker_once(app: &AppHandle) -> Result<(), String> {
    let state = app.state::<AppState>();
    let config = state.settings_snapshot().rutracker;
    if !config.auto_check {
        return Ok(());
    }
    let Some(auth) = load_auth(&state) else {
        return Ok(());
    };
    let interval = config.check_interval();
    let due = state.rutracker.due_tracking_ids(interval).await;
    if due.is_empty() {
        return Ok(());
    }
    let result = state
        .rutracker
        .tracking_check_ids(&auth, due, false, crate::settings::unix_now())
        .await?;
    let _ = app.emit("rutracker://tracking", &result);
    Ok(())
}
