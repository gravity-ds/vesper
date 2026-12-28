use std::time::Duration;

use reqwest::{Client, Method, RequestBuilder, Response, StatusCode};
use serde::de::DeserializeOwned;
use serde::Serialize;
use url::Url;
use vesper_core::{normalize_server_url, DeviceIdentity, Result, VesperError, APP_VERSION, CLIENT_NAME};

use crate::models::*;
use crate::socket::JellyfinSocket;

#[derive(Clone)]
pub struct JellyfinClient {
    base_url: String,
    token: Option<String>,
    device: DeviceIdentity,
    http: Client,
}

impl std::fmt::Debug for JellyfinClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("JellyfinClient")
            .field("base_url", &self.base_url)
            .field("device", &self.device)
            .field("has_token", &self.token.is_some())
            .finish()
    }
}

impl JellyfinClient {
    pub fn new(
        base_url: impl AsRef<str>,
        token: Option<String>,
        device: DeviceIdentity,
    ) -> Result<Self> {
        let base_url = normalize_server_url(base_url.as_ref())?;
        let builder = Client::builder()
            .connect_timeout(Duration::from_secs(6))
            .timeout(Duration::from_secs(25))
            .user_agent(format!("{CLIENT_NAME}/{APP_VERSION}"));
        #[cfg(target_os = "android")]
        let builder = builder.tls_certs_only(Self::android_bundled_roots());
        let http = builder
            .build()
            .map_err(|e| VesperError::Network(e.to_string()))?;
        Ok(Self {
            base_url,
            token,
            device,
            http,
        })
    }

    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    /// Mozilla root certificates bundled into the binary: on Android reqwest's
    /// `rustls` feature delegates certificate checks to rustls-platform-verifier
    /// (JNI TrustManager), which panics unless the Android runtime was explicitly
    /// initialized. `tls_certs_only` switches reqwest to its built-in WebPKI
    /// verifier, which works without JNI.
    #[cfg(target_os = "android")]
    fn android_bundled_roots() -> Vec<reqwest::Certificate> {
        use std::sync::OnceLock;
        static ROOTS: OnceLock<Vec<reqwest::Certificate>> = OnceLock::new();
        ROOTS
            .get_or_init(|| {
                webpki_root_certs::TLS_SERVER_ROOT_CERTS
                    .iter()
                    .filter_map(|der| reqwest::Certificate::from_der(der.as_ref()).ok())
                    .collect()
            })
            .clone()
    }

    pub fn device(&self) -> &DeviceIdentity {
        &self.device
    }

    pub fn token(&self) -> Option<&str> {
        self.token.as_deref()
    }

    pub fn set_token(&mut self, token: Option<String>) {
        self.token = token;
    }

    /// Percent-encode a value for the `MediaBrowser ... Key="value"` header.
    /// HTTP header values must be ASCII; Jellyfin decodes percent-escapes, so
    /// device names like `Vesper · macOS · 4F2A` survive intact.
    fn quote_header_value(value: &str) -> String {
        let mut out = String::with_capacity(value.len());
        for byte in value.bytes() {
            match byte {
                b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' | b' ' => {
                    out.push(byte as char);
                }
                other => out.push_str(&format!("%{other:02X}")),
            }
        }
        out
    }

    /// `MediaBrowser Client="Vesper", Device="…", DeviceId="…", Version="…"[, Token="…"]`
    pub fn authorization_header(&self) -> String {
        let mut header = format!(
            "MediaBrowser Client=\"{}\", Device=\"{}\", DeviceId=\"{}\", Version=\"{}\"",
            CLIENT_NAME,
            Self::quote_header_value(&self.device.name),
            Self::quote_header_value(&self.device.id),
            APP_VERSION
        );
        if let Some(token) = &self.token {
            if !token.is_empty() {
                header.push_str(&format!(", Token=\"{}\"", Self::quote_header_value(token)));
            }
        }
        header
    }

    fn url(&self, path: &str) -> String {
        format!(
            "{}/{}",
            self.base_url.trim_end_matches('/'),
            path.trim_start_matches('/')
        )
    }

    fn request(
        &self,
        method: Method,
        path: &str,
        params: &[(String, String)],
    ) -> RequestBuilder {
        let mut builder = self
            .http
            .request(method, self.url(path))
            .header("Authorization", self.authorization_header())
            .header("Accept", "application/json");
        if !params.is_empty() {
            builder = builder.query(params);
        }
        builder
    }

    fn header_without_token(&self) -> String {
        let header = self.authorization_header();
        header
            .split(", Token=")
            .next()
            .unwrap_or(&header)
            .to_string()
    }

    async fn read_error(resp: Response) -> VesperError {
        let status = resp.status();
        let text = resp.text().await.unwrap_or_default();
        let message = extract_error_message(&text);
        if status == StatusCode::UNAUTHORIZED || status == StatusCode::FORBIDDEN {
            VesperError::Auth(if message.is_empty() {
                format!("HTTP {}", status.as_u16())
            } else {
                message
            })
        } else {
            VesperError::Http {
                status: status.as_u16(),
                message: if message.is_empty() {
                    status
                        .canonical_reason()
                        .unwrap_or("request failed")
                        .to_string()
                } else {
                    message
                },
            }
        }
    }

    async fn json<T: DeserializeOwned>(resp: Response) -> Result<T> {
        if !resp.status().is_success() {
            return Err(Self::read_error(resp).await);
        }
        let bytes = resp
            .bytes()
            .await
            .map_err(|e| VesperError::Network(e.to_string()))?;
        serde_json::from_slice(&bytes).map_err(VesperError::from)
    }

    async fn empty(resp: Response) -> Result<()> {
        if !resp.status().is_success() {
            return Err(Self::read_error(resp).await);
        }
        Ok(())
    }

    async fn get_json<T: DeserializeOwned>(&self, path: &str, params: &[(String, String)]) -> Result<T> {
        let resp = self
            .request(Method::GET, path, params)
            .send()
            .await
            .map_err(|e| VesperError::Network(e.to_string()))?;
        Self::json(resp).await
    }

    async fn post_json<B: Serialize + ?Sized, T: DeserializeOwned>(
        &self,
        path: &str,
        params: &[(String, String)],
        body: Option<&B>,
    ) -> Result<T> {
        let mut builder = self.request(Method::POST, path, params);
        builder = match body {
            Some(body) => builder.json(body),
            None => builder.header("Content-Type", "application/json").body("{}"),
        };
        let resp = builder
            .send()
            .await
            .map_err(|e| VesperError::Network(e.to_string()))?;
        Self::json(resp).await
    }

    async fn post_empty<B: Serialize + ?Sized>(
        &self,
        path: &str,
        params: &[(String, String)],
        body: Option<&B>,
    ) -> Result<()> {
        let mut builder = self.request(Method::POST, path, params);
        builder = match body {
            Some(body) => builder.json(body),
            None => builder.header("Content-Type", "application/json").body("{}"),
        };
        let resp = builder
            .send()
            .await
            .map_err(|e| VesperError::Network(e.to_string()))?;
        Self::empty(resp).await
    }

    // ------------------------------------------------------------------ auth

    pub async fn public_system_info(&self) -> Result<PublicSystemInfo> {
        self.get_json("/System/Info/Public", &[]).await
    }

    pub async fn authenticate_by_name(
        &self,
        username: &str,
        password: &str,
    ) -> Result<AuthenticationResult> {
        let body = AuthenticateByNameRequest {
            username: username.trim().to_string(),
            password: password.to_string(),
        };
        // Login must not carry a stale token, and the Authorization header must
        // be sent exactly once (reqwest appends when `.header` is called twice).
        let builder = self
            .http
            .request(Method::POST, self.url("/Users/AuthenticateByName"))
            .header("Authorization", self.header_without_token())
            .header("Accept", "application/json")
            .json(&body);
        let resp = builder
            .send()
            .await
            .map_err(|e| VesperError::Network(e.to_string()))?;
        Self::json(resp).await
    }

    pub async fn get_me(&self) -> Result<UserDto> {
        self.get_json("/Users/Me", &[]).await
    }

    // ----------------------------------------------------------------- items

    pub async fn get_resume(&self, user_id: &str, limit: i64) -> Result<ItemsResult> {
        let params = vec![
            ("Limit".to_string(), limit.to_string()),
            ("Fields".to_string(), HOME_ITEM_FIELDS.join(",")),
            ("ImageTypeLimit".to_string(), "1".to_string()),
            (
                "EnableImageTypes".to_string(),
                "Primary,Backdrop,Thumb".to_string(),
            ),
        ];
        self.get_json(&format!("/Users/{user_id}/Items/Resume"), &params)
            .await
    }

    pub async fn get_next_up(&self, user_id: &str, limit: i64) -> Result<ItemsResult> {
        let params = vec![
            ("UserId".to_string(), user_id.to_string()),
            ("Limit".to_string(), limit.to_string()),
            ("Fields".to_string(), HOME_ITEM_FIELDS.join(",")),
            ("ImageTypeLimit".to_string(), "1".to_string()),
            (
                "EnableImageTypes".to_string(),
                "Primary,Backdrop,Thumb".to_string(),
            ),
        ];
        self.get_json("/Shows/NextUp", &params).await
    }

    pub async fn get_latest(
        &self,
        user_id: &str,
        limit: i64,
        parent_id: Option<&str>,
    ) -> Result<Vec<BaseItemDto>> {
        let mut params = vec![
            ("Limit".to_string(), limit.to_string()),
            ("Fields".to_string(), HOME_ITEM_FIELDS.join(",")),
            ("ImageTypeLimit".to_string(), "1".to_string()),
            (
                "EnableImageTypes".to_string(),
                "Primary,Backdrop,Thumb".to_string(),
            ),
        ];
        if let Some(parent_id) = parent_id {
            params.push(("ParentId".to_string(), parent_id.to_string()));
        }
        self.get_json(&format!("/Users/{user_id}/Items/Latest"), &params)
            .await
    }

    pub async fn get_libraries(&self, user_id: &str) -> Result<Vec<BaseItemDto>> {
        let result: ItemsResult = self.get_json(&format!("/Users/{user_id}/Views"), &[]).await?;
        Ok(result.items)
    }

    /// Unwatched movies and series for the home catalog / hero, freshly added
    /// first. Uses Jellyfin's server-side `IsUnplayed` filter; callers still
    /// exclude in-progress items (`PlaybackPositionTicks > 0`, resume items).
    pub async fn get_unwatched_catalog(&self, user_id: &str, limit: i64) -> Result<ItemsResult> {
        let mut query = ItemQuery::new()
            .recursive(true)
            .types(&["Movie", "Series"])
            .page(0, limit)
            .sort("DateCreated,SortName", "Descending")
            .fields(CATALOG_ITEM_FIELDS)
            .with_card_images();
        query.filters = vec!["IsUnplayed".to_string()];
        self.get_items(user_id, &query).await
    }

    pub async fn get_items(&self, user_id: &str, query: &ItemQuery) -> Result<ItemsResult> {
        let params = query.to_params();
        self.get_json(&format!("/Users/{user_id}/Items"), &params)
            .await
    }

    pub async fn get_item(&self, user_id: &str, item_id: &str) -> Result<BaseItemDto> {
        // Full item pages render the cast and age rating; ask for them
        // explicitly so servers that trim the default payload still include them.
        let params = vec![("Fields".to_string(), "People".to_string())];
        self.get_json(&format!("/Users/{user_id}/Items/{item_id}"), &params)
            .await
    }

    pub async fn get_similar(
        &self,
        user_id: &str,
        item_id: &str,
        limit: i64,
    ) -> Result<ItemsResult> {
        let params = vec![
            ("UserId".to_string(), user_id.to_string()),
            ("Limit".to_string(), limit.to_string()),
            ("Fields".to_string(), ITEM_FIELDS.join(",")),
            ("ImageTypeLimit".to_string(), "1".to_string()),
            (
                "EnableImageTypes".to_string(),
                "Primary,Backdrop,Thumb".to_string(),
            ),
        ];
        self.get_json(&format!("/Items/{item_id}/Similar"), &params)
            .await
    }

    pub async fn get_seasons(&self, user_id: &str, series_id: &str) -> Result<ItemsResult> {
        let params = vec![
            ("UserId".to_string(), user_id.to_string()),
            ("Fields".to_string(), ITEM_FIELDS.join(",")),
            ("ImageTypeLimit".to_string(), "1".to_string()),
            ("EnableImageTypes".to_string(), "Primary,Backdrop".to_string()),
        ];
        self.get_json(&format!("/Shows/{series_id}/Seasons"), &params)
            .await
    }

    pub async fn get_episodes(
        &self,
        user_id: &str,
        series_id: &str,
        season_id: Option<&str>,
    ) -> Result<ItemsResult> {
        let mut params = vec![
            ("UserId".to_string(), user_id.to_string()),
            ("Fields".to_string(), ITEM_FIELDS.join(",")),
            ("ImageTypeLimit".to_string(), "1".to_string()),
            ("EnableImageTypes".to_string(), "Primary,Backdrop".to_string()),
        ];
        if let Some(season_id) = season_id {
            params.push(("SeasonId".to_string(), season_id.to_string()));
        }
        self.get_json(&format!("/Shows/{series_id}/Episodes"), &params)
            .await
    }

    /// Sample the first playable episodes of a series and return the largest
    /// video stream resolution found. Series items themselves carry no
    /// `MediaSources`, so this is used for quality badges on series covers.
    pub async fn get_series_video_resolution(
        &self,
        user_id: &str,
        series_id: &str,
    ) -> Result<Option<(i32, i32)>> {
        let params = vec![
            ("UserId".to_string(), user_id.to_string()),
            ("Fields".to_string(), "MediaSources,MediaStreams".to_string()),
            ("Limit".to_string(), "16".to_string()),
            ("IsMissing".to_string(), "false".to_string()),
        ];
        let result: ItemsResult = self
            .get_json(&format!("/Shows/{series_id}/Episodes"), &params)
            .await?;
        let mut best: Option<(i32, i32)> = None;
        for episode in &result.items {
            for source in &episode.media_sources {
                for stream in source.video_streams() {
                    if let (Some(width), Some(height)) = (stream.width, stream.height) {
                        if width > 0 && height > 0 {
                            let area = width as i64 * height as i64;
                            let is_better = best
                                .map(|(bw, bh)| area > bw as i64 * bh as i64)
                                .unwrap_or(true);
                            if is_better {
                                best = Some((width, height));
                            }
                        }
                    }
                }
            }
        }
        Ok(best)
    }

    /// Jellyfin Media Segments (Intro/Outro/Recap/Preview/Commercial) for an
    /// item; an empty list is normal when no segment provider is installed.
    pub async fn get_media_segments(&self, item_id: &str) -> Result<Vec<MediaSegmentDto>> {
        let result: MediaSegmentQueryResult = self
            .get_json(&format!("/MediaSegments/{item_id}"), &[])
            .await?;
        Ok(result.items)
    }

    /// Fetch an item's embedded chapters (`Fields=Chapters`), used as a
    /// fallback for timeline markers when Jellyfin has no Media Segments.
    pub async fn get_item_chapters(
        &self,
        user_id: &str,
        item_id: &str,
    ) -> Result<Vec<ChapterInfo>> {
        let params = vec![("Fields".to_string(), "Chapters".to_string())];
        let item: BaseItemDto = self
            .get_json(&format!("/Users/{user_id}/Items/{item_id}"), &params)
            .await?;
        Ok(item.chapters)
    }

    pub async fn search(&self, user_id: &str, term: &str, limit: i64) -> Result<ItemsResult> {
        let query = ItemQuery::new()
            .search(term)
            .recursive(true)
            .page(0, limit)
            .sort("SortName", "Ascending")
            .types(&[
                "Movie", "Series", "Episode", "MusicAlbum", "Audio", "MusicArtist", "MusicVideo",
                "BoxSet", "Playlist",
            ])
            .fields(ITEM_FIELDS)
            .with_images();
        self.get_items(user_id, &query).await
    }

    pub async fn set_played(&self, user_id: &str, item_id: &str, played: bool) -> Result<()> {
        let method = if played { Method::POST } else { Method::DELETE };
        let resp = self
            .request(method, &format!("/Users/{user_id}/PlayedItems/{item_id}"), &[])
            .send()
            .await
            .map_err(|e| VesperError::Network(e.to_string()))?;
        Self::empty(resp).await
    }

    pub async fn set_favorite(&self, user_id: &str, item_id: &str, favorite: bool) -> Result<()> {
        let method = if favorite { Method::POST } else { Method::DELETE };
        let resp = self
            .request(method, &format!("/Users/{user_id}/FavoriteItems/{item_id}"), &[])
            .send()
            .await
            .map_err(|e| VesperError::Network(e.to_string()))?;
        Self::empty(resp).await
    }

    /// Ask Jellyfin to refresh its library (admin permission required).
    pub async fn refresh_library(&self) -> Result<()> {
        self.post_empty("/Library/Refresh", &[], None::<&()>).await
    }

    // --------------------------------------------------------------- playback

    pub async fn get_playback_info(
        &self,
        user_id: &str,
        item_id: &str,
    ) -> Result<PlaybackInfoResponse> {
        let params = vec![("UserId".to_string(), user_id.to_string())];
        self.get_json(&format!("/Items/{item_id}/PlaybackInfo"), &params)
            .await
    }

    /// Build a direct-play stream URL for mpv/Media3. The token stays on the Rust side;
    /// only the native player process receives this URL.
    pub fn stream_url(
        &self,
        item: &BaseItemDto,
        media_source: Option<&MediaSourceInfo>,
    ) -> Result<String> {
        let token = self
            .token
            .as_deref()
            .ok_or_else(|| VesperError::NotConfigured("missing access token".into()))?;
        let media_source_id = media_source.and_then(|m| m.id.clone());
        let kind = if item.is_audio() { "Audio" } else { "Videos" };
        let mut url = Url::parse(&format!("{}/{}/{}/stream", self.base_url, kind, item.id))
            .map_err(|e| VesperError::InvalidInput(format!("bad stream url: {e}")))?;
        {
            let mut pairs = url.query_pairs_mut();
            pairs.append_pair("static", "true");
            pairs.append_pair("api_key", token);
            pairs.append_pair("DeviceId", &self.device.id);
            if let Some(id) = &media_source_id {
                pairs.append_pair("MediaSourceId", id);
            }
        }
        Ok(url.to_string())
    }

    /// Fetch an item image (`/Items/{id}/Images/{type}`) with auth headers;
    /// returns bytes and content type.
    pub async fn fetch_image(
        &self,
        item_id: &str,
        image_type: &str,
        index: Option<u32>,
        max_width: Option<u32>,
        max_height: Option<u32>,
        tag: Option<&str>,
        quality: Option<u8>,
    ) -> Result<ImageBlob> {
        let path = match index {
            Some(i) if i > 0 => format!("/Items/{item_id}/Images/{image_type}/{i}"),
            _ => format!("/Items/{item_id}/Images/{image_type}"),
        };
        self.fetch_image_path(&path, max_width, max_height, tag, quality)
            .await
    }

    /// Fetch a user profile image (`/Users/{id}/Images/{type}`), e.g. the
    /// account avatar shown on the home screen.
    pub async fn fetch_user_image(
        &self,
        user_id: &str,
        image_type: &str,
        index: Option<u32>,
        max_width: Option<u32>,
        max_height: Option<u32>,
        tag: Option<&str>,
        quality: Option<u8>,
    ) -> Result<ImageBlob> {
        let path = match index {
            Some(i) if i > 0 => format!("/Users/{user_id}/Images/{image_type}/{i}"),
            _ => format!("/Users/{user_id}/Images/{image_type}"),
        };
        self.fetch_image_path(&path, max_width, max_height, tag, quality)
            .await
    }

    async fn fetch_image_path(
        &self,
        path: &str,
        max_width: Option<u32>,
        max_height: Option<u32>,
        tag: Option<&str>,
        quality: Option<u8>,
    ) -> Result<ImageBlob> {
        let mut params: Vec<(String, String)> = Vec::new();
        if let Some(w) = max_width {
            params.push(("maxWidth".into(), w.to_string()));
        }
        if let Some(h) = max_height {
            params.push(("maxHeight".into(), h.to_string()));
        }
        if let Some(q) = quality {
            params.push(("quality".into(), q.to_string()));
        }
        if let Some(tag) = tag {
            if !tag.is_empty() {
                params.push(("tag".into(), tag.to_string()));
            }
        }
        // Build the request from scratch: reqwest appends duplicate headers when
        // `.header()` is called on top of `request()`, and some reverse proxies
        // (openresty/nginx in front of Jellyfin) reject duplicate Authorization.
        let mut builder = self
            .http
            .request(Method::GET, self.url(path))
            .header("Authorization", self.authorization_header())
            .header("Accept", "image/*,*/*;q=0.8");
        if !params.is_empty() {
            builder = builder.query(&params);
        }
        let resp = builder
            .send()
            .await
            .map_err(|e| VesperError::Network(e.to_string()))?;
        if !resp.status().is_success() {
            return Err(Self::read_error(resp).await);
        }
        let content_type = resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("application/octet-stream")
            .to_string();
        let bytes = resp
            .bytes()
            .await
            .map_err(|e| VesperError::Network(e.to_string()))?
            .to_vec();
        Ok(ImageBlob {
            content_type,
            bytes,
        })
    }

    // ------------------------------------------------------------ sessions/remote

    /// `POST /Sessions/Capabilities/Full` — advertise remote-control support
    /// (audio/video playback plus the general commands Vesper can handle).
    /// Without this Jellyfin marks the session as not remote-controllable and
    /// hides remote buttons on the server dashboard.
    pub async fn report_capabilities(&self) -> Result<()> {
        let supported_commands = [
            "VolumeUp",
            "VolumeDown",
            "Mute",
            "Unmute",
            "ToggleMute",
            "SetVolume",
            "SetAudioStreamIndex",
            "SetSubtitleStreamIndex",
            "ToggleFullscreen",
            "SetRepeatMode",
            "SetShuffleQueue",
            "DisplayMessage",
            "PlayState",
            "Play",
            "PlayNext",
        ];
        let body = serde_json::json!({
            "PlayableMediaTypes": ["Audio", "Video"],
            "SupportedCommands": supported_commands,
            "SupportsMediaControl": true,
            "SupportsPersistentIdentifier": true,
        });
        self.post_empty("/Sessions/Capabilities/Full", &[], Some(&body))
            .await
    }

    pub async fn get_sessions(&self) -> Result<Vec<SessionInfoDto>> {
        self.get_json("/Sessions", &[]).await
    }

    /// `POST /Sessions/{sessionId}/Playing` — start playback on another Jellyfin session.
    pub async fn remote_play(
        &self,
        session_id: &str,
        play_command: PlayCommand,
        item_ids: &[String],
        start_position_ticks: Option<i64>,
        media_source_id: Option<&str>,
        start_index: Option<usize>,
    ) -> Result<()> {
        let mut params: Vec<(String, String)> = vec![(
            "playCommand".into(),
            play_command.as_str().to_string(),
        )];
        for id in item_ids {
            params.push(("itemIds".into(), id.clone()));
        }
        if let Some(ticks) = start_position_ticks {
            params.push(("startPositionTicks".into(), ticks.to_string()));
        }
        if let Some(msid) = media_source_id {
            params.push(("mediaSourceId".into(), msid.to_string()));
        }
        if let Some(index) = start_index {
            params.push(("startIndex".into(), index.to_string()));
        }
        self.post_empty(&format!("/Sessions/{session_id}/Playing"), &params, None::<&()>)
            .await
    }

    pub async fn remote_playstate(
        &self,
        session_id: &str,
        command: PlaystateCommand,
        seek_position_ticks: Option<i64>,
    ) -> Result<()> {
        let mut params: Vec<(String, String)> = Vec::new();
        if let Some(ticks) = seek_position_ticks {
            params.push(("seekPositionTicks".into(), ticks.to_string()));
        }
        self.post_empty(
            &format!("/Sessions/{session_id}/Playing/{}", command.as_str()),
            &params,
            None::<&()>,
        )
        .await
    }

    pub async fn send_general_command(&self, session_id: &str, command: &str) -> Result<()> {
        self.post_empty(
            &format!("/Sessions/{session_id}/Command/{command}"),
            &[],
            None::<&()>,
        )
        .await
    }

    /// `POST /Sessions/{sessionId}/Command` — general command with arguments
    /// (SetVolume `Volume`, SetAudioStreamIndex/SetSubtitleStreamIndex `Index`,
    /// SetRepeatMode `RepeatMode`, ...). The server forwards it to the target
    /// client's Jellyfin WebSocket as a `GeneralCommand` message.
    pub async fn send_general_command_with_args(
        &self,
        session_id: &str,
        command: &str,
        arguments: &[(&str, &str)],
    ) -> Result<()> {
        let mut args = serde_json::Map::new();
        for (key, value) in arguments {
            args.insert((*key).to_string(), serde_json::Value::String((*value).to_string()));
        }
        let body = serde_json::json!({
            "Name": command,
            "Arguments": args,
        });
        self.post_empty(
            &format!("/Sessions/{session_id}/Command"),
            &[],
            Some(&body),
        )
        .await
    }

    pub async fn report_playback_start(&self, info: &PlaybackStartInfo) -> Result<()> {
        self.post_empty("/Sessions/Playing", &[], Some(info)).await
    }

    pub async fn report_playback_progress(&self, info: &PlaybackProgressInfo) -> Result<()> {
        self.post_empty("/Sessions/Playing/Progress", &[], Some(info))
            .await
    }

    pub async fn report_playback_stopped(&self, info: &PlaybackProgressInfo) -> Result<()> {
        self.post_empty("/Sessions/Playing/Stopped", &[], Some(info))
            .await
    }

    // ---------------------------------------------------------------- SyncPlay

    pub async fn syncplay_create_group(&self, group_name: &str) -> Result<GroupInfoDto> {
        self.post_json(
            "/SyncPlay/New",
            &[],
            Some(&NewGroupRequest {
                group_name: group_name.to_string(),
            }),
        )
        .await
    }

    pub async fn syncplay_join_group(&self, group_id: &str) -> Result<()> {
        self.post_empty(
            "/SyncPlay/Join",
            &[],
            Some(&JoinGroupRequest {
                group_id: group_id.to_string(),
            }),
        )
        .await
    }

    pub async fn syncplay_leave_group(&self) -> Result<()> {
        self.post_empty("/SyncPlay/Leave", &[], None::<&()>).await
    }

    pub async fn syncplay_get_group(&self, group_id: &str) -> Result<GroupInfoDto> {
        self.get_json(&format!("/SyncPlay/{group_id}"), &[]).await
    }

    pub async fn syncplay_list_groups(&self) -> Result<Vec<GroupInfoDto>> {
        self.get_json("/SyncPlay/List", &[]).await
    }

    pub async fn syncplay_ping(&self, ping_ms: i64) -> Result<()> {
        self.post_empty("/SyncPlay/Ping", &[], Some(&PingRequest { ping: ping_ms }))
            .await
    }

    pub async fn syncplay_ready(
        &self,
        playlist_item_id: &str,
        position_ticks: Option<i64>,
        when: Option<&str>,
        is_playing: bool,
    ) -> Result<()> {
        let body = ReadyRequest {
            when: when.map(str::to_string),
            position_ticks,
            is_playing: Some(is_playing),
            playlist_item_id: Some(playlist_item_id.to_string()),
        };
        self.post_empty("/SyncPlay/Ready", &[], Some(&body)).await
    }

    pub async fn syncplay_buffering(
        &self,
        playlist_item_id: &str,
        position_ticks: i64,
        is_playing: bool,
    ) -> Result<()> {
        let body = BufferRequest {
            when: None,
            position_ticks: Some(position_ticks),
            is_playing: Some(is_playing),
            playlist_item_id: Some(playlist_item_id.to_string()),
        };
        self.post_empty("/SyncPlay/Buffering", &[], Some(&body)).await
    }

    pub async fn syncplay_pause(&self) -> Result<()> {
        self.post_empty("/SyncPlay/Pause", &[], None::<&()>).await
    }

    pub async fn syncplay_unpause(&self) -> Result<()> {
        self.post_empty("/SyncPlay/Unpause", &[], None::<&()>).await
    }

    pub async fn syncplay_stop(&self) -> Result<()> {
        self.post_empty("/SyncPlay/Stop", &[], None::<&()>).await
    }

    pub async fn syncplay_seek(&self, position_ticks: i64) -> Result<()> {
        self.post_empty(
            "/SyncPlay/Seek",
            &[],
            Some(&SeekRequest { position_ticks }),
        )
        .await
    }

    pub async fn syncplay_set_playlist_item(&self, playlist_item_id: &str) -> Result<()> {
        self.post_empty(
            "/SyncPlay/SetPlaylistItem",
            &[],
            Some(&SetPlaylistItemRequest {
                playlist_item_id: playlist_item_id.to_string(),
            }),
        )
        .await
    }

    pub async fn syncplay_set_new_queue(
        &self,
        item_ids: &[String],
        playing_item_position: i32,
        start_position_ticks: i64,
    ) -> Result<()> {
        let body = PlayRequestDto {
            playing_queue: item_ids.to_vec(),
            playing_item_position,
            start_position_ticks,
        };
        self.post_empty("/SyncPlay/SetNewQueue", &[], Some(&body)).await
    }

    pub async fn syncplay_queue(&self, item_ids: &[String], mode: GroupQueueMode) -> Result<()> {
        let body = QueueRequest {
            item_ids: item_ids.to_vec(),
            mode,
        };
        self.post_empty("/SyncPlay/Queue", &[], Some(&body)).await
    }

    pub async fn syncplay_next_item(&self, playlist_item_id: &str) -> Result<()> {
        self.post_empty(
            "/SyncPlay/NextItem",
            &[],
            Some(&SetPlaylistItemRequest {
                playlist_item_id: playlist_item_id.to_string(),
            }),
        )
        .await
    }

    pub async fn syncplay_previous_item(&self, playlist_item_id: &str) -> Result<()> {
        self.post_empty(
            "/SyncPlay/PreviousItem",
            &[],
            Some(&SetPlaylistItemRequest {
                playlist_item_id: playlist_item_id.to_string(),
            }),
        )
        .await
    }

    pub async fn syncplay_set_ignore_wait(&self, ignore_wait: bool) -> Result<()> {
        self.post_empty(
            "/SyncPlay/SetIgnoreWait",
            &[],
            Some(&IgnoreWaitRequest { ignore_wait }),
        )
        .await
    }

    pub async fn syncplay_move_playlist_item(
        &self,
        playlist_item_id: &str,
        new_index: i32,
    ) -> Result<()> {
        self.post_empty(
            "/SyncPlay/MovePlaylistItem",
            &[],
            Some(&MovePlaylistItemRequest {
                playlist_item_id: playlist_item_id.to_string(),
                new_index,
            }),
        )
        .await
    }

    pub async fn syncplay_remove_from_playlist(&self, playlist_item_ids: &[String]) -> Result<()> {
        self.post_empty(
            "/SyncPlay/RemoveFromPlaylist",
            &[],
            Some(&RemoveFromPlaylistRequest {
                playlist_item_ids: playlist_item_ids.to_vec(),
            }),
        )
        .await
    }

    pub async fn syncplay_set_repeat_mode(&self, mode: GroupRepeatMode) -> Result<()> {
        self.post_empty("/SyncPlay/SetRepeatMode", &[], Some(&SetRepeatModeRequest { mode }))
            .await
    }

    pub async fn syncplay_set_shuffle_mode(&self, mode: GroupShuffleMode) -> Result<()> {
        self.post_empty(
            "/SyncPlay/SetShuffleMode",
            &[],
            Some(&SetShuffleModeRequest { mode }),
        )
        .await
    }

    // ---------------------------------------------------------------- websocket

    pub fn socket_url(&self) -> Result<String> {
        let token = self
            .token
            .as_deref()
            .ok_or_else(|| VesperError::NotConfigured("missing access token".into()))?;
        let mut url = Url::parse(&self.base_url)
            .map_err(|e| VesperError::InvalidInput(format!("bad server url: {e}")))?;
        let scheme = match url.scheme() {
            "https" => "wss",
            _ => "ws",
        };
        url.set_scheme(scheme)
            .map_err(|_| VesperError::InvalidInput("cannot build websocket url".into()))?;
        let path = format!("{}/socket", url.path().trim_end_matches('/'));
        url.set_path(&path);
        url.query_pairs_mut()
            .append_pair("api_key", token)
            .append_pair("deviceId", &self.device.id);
        Ok(url.to_string())
    }

    pub async fn connect_socket(&self) -> Result<JellyfinSocket> {
        let url = self.socket_url()?;
        JellyfinSocket::connect_with_auth(&url, Some(&self.authorization_header())).await
    }
}

fn extract_error_message(body: &str) -> String {
    let trimmed = body.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if let Ok(value) = serde_json::from_str::<serde_json::Value>(trimmed) {
        for key in ["message", "Message", "error", "Error", "detail"] {
            if let Some(text) = value.get(key).and_then(|v| v.as_str()) {
                if !text.trim().is_empty() {
                    return text.trim().to_string();
                }
            }
        }
    }
    let compact = trimmed.replace(['\n', '\r'], " ");
    compact.chars().take(240).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auth_header_has_client_device_and_token() {
        let client = JellyfinClient::new(
            "http://localhost:8096/",
            Some("secret-token".into()),
            DeviceIdentity::new("AB12CD34EF56"),
        )
        .unwrap();
        let header = client.authorization_header();
        assert!(header.starts_with("MediaBrowser "));
        assert!(header.contains("Client=\"Vesper\""));
        assert!(header.contains("DeviceId=\"AB12CD34EF56\""));
        assert!(header.contains("Token=\"secret-token\""));
        assert_eq!(client.base_url(), "http://localhost:8096");
    }

    #[test]
    fn auth_header_is_ascii_safe_and_percent_encodes() {
        let device = DeviceIdentity::with_name("ID1234", "My \"TV\"\\box · 4F2A");
        let client = JellyfinClient::new("http://h:8096", None, device).unwrap();
        let header = client.authorization_header();
        assert!(header.is_ascii());
        assert!(header.contains("Device=\"My %22TV%22%5Cbox %C2%B7 4F2A\""));
        assert!(!header.contains("Token="));

        // Default device names (with `·`) must produce a valid HTTP header.
        let client = JellyfinClient::new(
            "http://h:8096",
            Some("tok".into()),
            DeviceIdentity::new("AB12CD34EF56"),
        )
        .unwrap();
        let header = client.authorization_header();
        assert!(header.is_ascii());
        assert!(header.contains("%C2%B7"));
    }

    #[test]
    fn socket_url_uses_ws_and_query() {
        let client = JellyfinClient::new(
            "https://jel.example.org/base/",
            Some("tok".into()),
            DeviceIdentity::new("DEVID"),
        )
        .unwrap();
        let url = client.socket_url().unwrap();
        assert_eq!(
            url,
            "wss://jel.example.org/base/socket?api_key=tok&deviceId=DEVID"
        );
    }

    #[test]
    fn stream_url_contains_static_and_token() {
        let client = JellyfinClient::new(
            "http://localhost:8096",
            Some("tok".into()),
            DeviceIdentity::new("DEVID"),
        )
        .unwrap();
        let mut item = BaseItemDto::default();
        item.id = "item1".into();
        item.item_type = Some("Audio".into());
        let url = client.stream_url(&item, None).unwrap();
        assert!(url.starts_with("http://localhost:8096/Audio/item1/stream?"));
        assert!(url.contains("static=true"));
        assert!(url.contains("api_key=tok"));

        item.item_type = Some("Movie".into());
        let url = client.stream_url(&item, None).unwrap();
        assert!(url.starts_with("http://localhost:8096/Videos/item1/stream?"));
    }
}
