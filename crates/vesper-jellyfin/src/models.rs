//! Jellyfin REST + WebSocket client.
//!
//! All structures use Jellyfin's PascalCase JSON on the wire and snake_case in Rust.
//! Every struct deserializes with defaults, because Jellyfin omits fields liberally.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "PascalCase", default)]
pub struct UserDto {
    pub id: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub server_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub primary_image_tag: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub has_password: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "PascalCase", default)]
pub struct PublicSystemInfo {
    pub id: Option<String>,
    pub server_name: Option<String>,
    pub version: Option<String>,
    pub product_name: Option<String>,
    pub operating_system: Option<String>,
    pub startup_wizard_completed: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "PascalCase", default)]
pub struct AuthenticationResult {
    pub user: Option<UserDto>,
    pub access_token: Option<String>,
    pub server_id: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct AuthenticateByNameRequest {
    pub username: String,
    #[serde(rename = "Pw")]
    pub password: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "PascalCase", default)]
pub struct NameGuidPair {
    pub name: Option<String>,
    pub id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "PascalCase", default)]
pub struct UserItemDataDto {
    pub playback_position_ticks: Option<i64>,
    pub play_count: Option<i32>,
    pub is_favorite: Option<bool>,
    pub played: Option<bool>,
    pub unplayed_item_count: Option<i32>,
    pub last_played_date: Option<String>,
    pub played_percentage: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "PascalCase", default)]
pub struct MediaStream {
    pub index: i32,
    #[serde(rename = "Type")]
    pub stream_type: Option<String>,
    pub codec: Option<String>,
    pub language: Option<String>,
    pub title: Option<String>,
    pub display_title: Option<String>,
    pub is_default: Option<bool>,
    pub is_forced: Option<bool>,
    pub is_external: Option<bool>,
    pub channels: Option<i32>,
    pub channel_layout: Option<String>,
    pub bit_rate: Option<i64>,
    pub width: Option<i32>,
    pub height: Option<i32>,
    pub delivery_method: Option<String>,
    pub delivery_url: Option<String>,
    pub is_text_subtitle_stream: Option<bool>,
    pub profile: Option<String>,
    pub video_range: Option<String>,
}

impl MediaStream {
    pub fn kind(&self) -> &str {
        self.stream_type.as_deref().unwrap_or("")
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "PascalCase", default)]
pub struct MediaSourceInfo {
    pub id: Option<String>,
    pub name: Option<String>,
    pub path: Option<String>,
    pub container: Option<String>,
    pub size: Option<i64>,
    pub bitrate: Option<i64>,
    pub run_time_ticks: Option<i64>,
    pub supports_direct_play: Option<bool>,
    pub supports_direct_stream: Option<bool>,
    pub supports_transcoding: Option<bool>,
    pub is_remote: Option<bool>,
    pub etag: Option<String>,
    pub media_streams: Vec<MediaStream>,
}

impl MediaSourceInfo {
    pub fn audio_streams(&self) -> Vec<&MediaStream> {
        self.media_streams.iter().filter(|s| s.kind() == "Audio").collect()
    }

    pub fn subtitle_streams(&self) -> Vec<&MediaStream> {
        self.media_streams
            .iter()
            .filter(|s| s.kind() == "Subtitle")
            .collect()
    }

    pub fn video_streams(&self) -> Vec<&MediaStream> {
        self.media_streams.iter().filter(|s| s.kind() == "Video").collect()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "PascalCase", default)]
pub struct ChapterInfo {
    pub start_position_ticks: i64,
    pub name: Option<String>,
    pub image_path: Option<String>,
    pub image_tag: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "PascalCase", default)]
pub struct MediaSegmentDto {
    pub id: Option<String>,
    pub item_id: Option<String>,
    #[serde(rename = "Type")]
    pub segment_type: Option<String>,
    pub start_ticks: i64,
    pub end_ticks: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "PascalCase", default)]
pub struct MediaSegmentQueryResult {
    pub items: Vec<MediaSegmentDto>,
    pub total_record_count: i64,
    pub start_index: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "PascalCase", default)]
pub struct PersonDto {
    pub name: Option<String>,
    pub id: Option<String>,
    pub role: Option<String>,
    #[serde(rename = "Type")]
    pub person_type: Option<String>,
    pub primary_image_tag: Option<String>,
}

/// Subset of Jellyfin's huge `BaseItemDto` used by Vesper.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "PascalCase", default)]
pub struct BaseItemDto {
    pub id: String,
    pub name: Option<String>,
    pub original_title: Option<String>,
    #[serde(rename = "Type")]
    pub item_type: Option<String>,
    pub overview: Option<String>,
    pub taglines: Vec<String>,
    pub official_rating: Option<String>,
    pub people: Vec<PersonDto>,
    pub production_year: Option<i32>,
    pub index_number: Option<i32>,
    pub parent_index_number: Option<i32>,
    pub index_number_end: Option<i32>,
    pub run_time_ticks: Option<i64>,
    pub user_data: Option<UserItemDataDto>,
    pub image_tags: HashMap<String, String>,
    pub backdrop_image_tags: Vec<String>,
    pub parent_backdrop_image_tags: Vec<String>,
    pub parent_backdrop_item_id: Option<String>,
    pub primary_image_aspect_ratio: Option<f64>,
    pub primary_image_tag: Option<String>,
    pub series_name: Option<String>,
    pub series_id: Option<String>,
    pub series_primary_image_tag: Option<String>,
    pub season_id: Option<String>,
    pub season_name: Option<String>,
    pub album: Option<String>,
    pub album_artist: Option<String>,
    pub album_id: Option<String>,
    pub artists: Vec<String>,
    pub album_artist_names: Vec<String>,
    pub artist_items: Vec<NameGuidPair>,
    pub genres: Vec<String>,
    pub community_rating: Option<f64>,
    pub critic_rating: Option<f64>,
    pub container: Option<String>,
    pub media_sources: Vec<MediaSourceInfo>,
    pub chapters: Vec<ChapterInfo>,
    pub collection_type: Option<String>,
    pub is_folder: Option<bool>,
    pub playlist_item_id: Option<String>,
    pub can_download: Option<bool>,
    pub premiere_date: Option<String>,
    pub production_locations: Vec<String>,
}

impl BaseItemDto {
    pub fn title(&self) -> &str {
        self.name.as_deref().unwrap_or("")
    }

    pub fn item_type(&self) -> &str {
        self.item_type.as_deref().unwrap_or("")
    }

    pub fn is_audio(&self) -> bool {
        self.item_type() == "Audio"
    }

    pub fn is_video(&self) -> bool {
        matches!(self.item_type(), "Movie" | "Episode" | "Video" | "MusicVideo")
    }

    pub fn primary_tag(&self) -> Option<&str> {
        self.image_tags
            .get("Primary")
            .or(self.primary_image_tag.as_ref())
            .map(String::as_str)
    }

    pub fn backdrop_tag(&self) -> Option<&str> {
        self.backdrop_image_tags.first().map(String::as_str)
    }

    pub fn backdrop_item_id(&self) -> &str {
        self.parent_backdrop_item_id.as_deref().unwrap_or(&self.id)
    }

    pub fn playback_position_ticks(&self) -> i64 {
        self.user_data
            .as_ref()
            .and_then(|u| u.playback_position_ticks)
            .unwrap_or(0)
    }

    pub fn played_percentage(&self) -> f64 {
        self.user_data
            .as_ref()
            .and_then(|u| u.played_percentage)
            .unwrap_or(0.0)
    }

    pub fn is_favorite(&self) -> bool {
        self.user_data.as_ref().and_then(|u| u.is_favorite).unwrap_or(false)
    }

    pub fn artist_line(&self) -> String {
        let mut parts: Vec<String> = Vec::new();
        for artist in &self.artists {
            if !artist.trim().is_empty() {
                parts.push(artist.trim().to_string());
            }
        }
        if parts.is_empty() {
            for artist in &self.album_artist_names {
                if !artist.trim().is_empty() {
                    parts.push(artist.trim().to_string());
                }
            }
        }
        if parts.is_empty() {
            if let Some(album_artist) = &self.album_artist {
                if !album_artist.trim().is_empty() {
                    parts.push(album_artist.trim().to_string());
                }
            }
        }
        parts.join(", ")
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "PascalCase", default)]
pub struct ItemsResult {
    pub items: Vec<BaseItemDto>,
    pub total_record_count: i64,
    pub start_index: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "PascalCase", default)]
pub struct PlayerStateInfo {
    pub position_ticks: Option<i64>,
    pub can_seek: Option<bool>,
    pub is_paused: Option<bool>,
    pub is_muted: Option<bool>,
    pub volume_level: Option<i32>,
    pub audio_stream_index: Option<i32>,
    pub subtitle_stream_index: Option<i32>,
    pub media_source_id: Option<String>,
    pub play_method: Option<String>,
    pub repeat_mode: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "PascalCase", default)]
pub struct SessionInfoDto {
    pub id: Option<String>,
    pub device_id: Option<String>,
    pub device_name: Option<String>,
    pub client: Option<String>,
    pub application_version: Option<String>,
    pub user_id: Option<String>,
    pub user_name: Option<String>,
    pub now_playing_item: Option<BaseItemDto>,
    pub play_state: Option<PlayerStateInfo>,
    pub supports_remote_control: Option<bool>,
    pub is_active: Option<bool>,
    pub last_activity_date: Option<String>,
}

impl SessionInfoDto {
    pub fn client_name(&self) -> &str {
        self.client.as_deref().unwrap_or("")
    }

    pub fn is_vesper(&self) -> bool {
        self.client_name().eq_ignore_ascii_case(crate::CLIENT_NAME)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "PascalCase", default)]
pub struct PlaybackInfoResponse {
    pub media_sources: Vec<MediaSourceInfo>,
    pub play_session_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "PascalCase")]
pub enum PlaystateCommand {
    Stop,
    Pause,
    Unpause,
    NextTrack,
    PreviousTrack,
    Seek,
    Rewind,
    FastForward,
    PlayPause,
}

impl PlaystateCommand {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Stop => "Stop",
            Self::Pause => "Pause",
            Self::Unpause => "Unpause",
            Self::NextTrack => "NextTrack",
            Self::PreviousTrack => "PreviousTrack",
            Self::Seek => "Seek",
            Self::Rewind => "Rewind",
            Self::FastForward => "FastForward",
            Self::PlayPause => "PlayPause",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "PascalCase")]
pub enum PlayCommand {
    PlayNow,
    PlayNext,
    PlayLast,
    PlayInstantMix,
    PlayShuffle,
}

impl PlayCommand {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::PlayNow => "PlayNow",
            Self::PlayNext => "PlayNext",
            Self::PlayLast => "PlayLast",
            Self::PlayInstantMix => "PlayInstantMix",
            Self::PlayShuffle => "PlayShuffle",
        }
    }
}

/// Body for `POST /Sessions/Playing`.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "PascalCase", default)]
pub struct PlaybackStartInfo {
    pub can_seek: bool,
    pub item_id: Option<String>,
    pub media_source_id: Option<String>,
    pub audio_stream_index: Option<i32>,
    pub subtitle_stream_index: Option<i32>,
    pub is_paused: bool,
    pub is_muted: bool,
    pub position_ticks: Option<i64>,
    pub volume_level: Option<i32>,
    pub play_method: Option<String>,
    pub play_session_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub repeat_mode: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub item: Option<BaseItemDto>,
}

/// Body for `POST /Sessions/Playing/Progress` and `POST /Sessions/Playing/Stopped`.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "PascalCase", default)]
pub struct PlaybackProgressInfo {
    pub can_seek: bool,
    pub item_id: Option<String>,
    pub media_source_id: Option<String>,
    pub audio_stream_index: Option<i32>,
    pub subtitle_stream_index: Option<i32>,
    pub is_paused: bool,
    pub is_muted: bool,
    pub position_ticks: Option<i64>,
    pub volume_level: Option<i32>,
    pub play_method: Option<String>,
    pub play_session_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub repeat_mode: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failed: Option<bool>,
}

pub fn default_play_method() -> String {
    "DirectPlay".to_string()
}

// ---------------------------------------------------------------------------
// SyncPlay DTOs (shapes verified against jellyfin-sdk-typescript generated client)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "PascalCase")]
pub enum GroupStateType {
    Idle,
    Waiting,
    Paused,
    Playing,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "PascalCase")]
pub enum SendCommandType {
    Unpause,
    Pause,
    Stop,
    Seek,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "PascalCase")]
pub enum GroupQueueMode {
    Queue,
    QueueNext,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "PascalCase")]
pub enum GroupRepeatMode {
    RepeatNone,
    RepeatOne,
    RepeatAll,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "PascalCase")]
pub enum GroupShuffleMode {
    Sorted,
    Shuffle,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "PascalCase", default)]
pub struct GroupInfoDto {
    pub group_id: Option<String>,
    pub group_name: Option<String>,
    pub state: Option<GroupStateType>,
    pub participants: Vec<String>,
    pub last_updated_at: Option<String>,
}

impl GroupInfoDto {
    pub fn name(&self) -> &str {
        self.group_name.as_deref().unwrap_or("")
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "PascalCase", default)]
pub struct SyncPlayQueueItem {
    pub item_id: Option<String>,
    pub playlist_item_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "PascalCase", default)]
pub struct SendCommand {
    pub group_id: Option<String>,
    pub playlist_item_id: Option<String>,
    pub when: Option<String>,
    pub position_ticks: Option<i64>,
    pub command: Option<SendCommandType>,
    pub emitted_at: Option<String>,
}

/// Payload of an update in `SyncPlayGroupUpdate` websocket messages.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "PascalCase", default)]
pub struct GroupUpdate {
    pub group_id: Option<String>,
    #[serde(rename = "Type")]
    pub update_type: Option<String>,
    pub data: Option<serde_json::Value>,
}

/// Payload of a `SyncPlayGroupUpdate` with `Type = PlayQueue`.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "PascalCase", default)]
pub struct PlayQueueUpdate {
    pub reason: Option<String>,
    pub last_update: Option<String>,
    pub playlist: Vec<SyncPlayQueueItem>,
    pub playing_item_index: Option<usize>,
    pub start_position_ticks: Option<i64>,
    pub is_playing: Option<bool>,
    pub shuffle_mode: Option<String>,
    pub repeat_mode: Option<String>,
}

// Requests -----------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct NewGroupRequest {
    pub group_name: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct JoinGroupRequest {
    pub group_id: String,
}

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "PascalCase", default)]
pub struct ReadyRequest {
    pub when: Option<String>,
    pub position_ticks: Option<i64>,
    pub is_playing: Option<bool>,
    pub playlist_item_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "PascalCase", default)]
pub struct BufferRequest {
    pub when: Option<String>,
    pub position_ticks: Option<i64>,
    pub is_playing: Option<bool>,
    pub playlist_item_id: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct PingRequest {
    pub ping: i64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct SeekRequest {
    pub position_ticks: i64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct IgnoreWaitRequest {
    pub ignore_wait: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct PlayRequestDto {
    pub playing_queue: Vec<String>,
    pub playing_item_position: i32,
    pub start_position_ticks: i64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct SetPlaylistItemRequest {
    pub playlist_item_id: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct MovePlaylistItemRequest {
    pub playlist_item_id: String,
    pub new_index: i32,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct QueueRequest {
    pub item_ids: Vec<String>,
    pub mode: GroupQueueMode,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct RemoveFromPlaylistRequest {
    pub playlist_item_ids: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct SetRepeatModeRequest {
    pub mode: GroupRepeatMode,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct SetShuffleModeRequest {
    pub mode: GroupShuffleMode,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "PascalCase", default)]
pub struct ItemQuery {
    pub parent_id: Option<String>,
    pub include_item_types: Vec<String>,
    pub exclude_item_types: Vec<String>,
    pub recursive: bool,
    pub search_term: Option<String>,
    pub start_index: Option<i64>,
    pub limit: Option<i64>,
    pub sort_by: Option<String>,
    pub sort_order: Option<String>,
    pub fields: Vec<String>,
    pub genres: Vec<String>,
    pub media_types: Vec<String>,
    pub filters: Vec<String>,
    pub image_type_limit: Option<i32>,
    pub enable_image_types: Vec<String>,
    pub is_favorite: Option<bool>,
    pub album_ids: Vec<String>,
    pub artist_ids: Vec<String>,
    pub person_ids: Vec<String>,
    pub min_community_rating: Option<f64>,
}

impl ItemQuery {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn parent(mut self, parent_id: impl Into<String>) -> Self {
        self.parent_id = Some(parent_id.into());
        self
    }

    pub fn types(mut self, types: &[&str]) -> Self {
        self.include_item_types = types.iter().map(|s| s.to_string()).collect();
        self
    }

    pub fn recursive(mut self, recursive: bool) -> Self {
        self.recursive = recursive;
        self
    }

    pub fn search(mut self, term: impl Into<String>) -> Self {
        self.search_term = Some(term.into());
        self
    }

    pub fn page(mut self, start: i64, limit: i64) -> Self {
        self.start_index = Some(start);
        self.limit = Some(limit);
        self
    }

    pub fn sort(mut self, by: &str, order: &str) -> Self {
        self.sort_by = Some(by.to_string());
        self.sort_order = Some(order.to_string());
        self
    }

    pub fn fields(mut self, fields: &[&str]) -> Self {
        self.fields = fields.iter().map(|s| s.to_string()).collect();
        self
    }

    pub fn with_images(mut self) -> Self {
        self.image_type_limit = Some(1);
        self.enable_image_types = vec![
            "Primary".into(),
            "Backdrop".into(),
            "Thumb".into(),
            "Logo".into(),
        ];
        self
    }

    /// Poster/backdrop/thumb tags for card grids (no Logo processing).
    pub fn with_card_images(mut self) -> Self {
        self.image_type_limit = Some(1);
        self.enable_image_types = vec!["Primary".into(), "Backdrop".into(), "Thumb".into()];
        self
    }

    pub fn genre(mut self, genre: impl Into<String>) -> Self {
        self.genres = vec![genre.into()];
        self
    }

    pub fn to_params(&self) -> Vec<(String, String)> {
        let mut params: Vec<(String, String)> = Vec::new();
        let mut push = |k: &str, v: &str| params.push((k.to_string(), v.to_string()));
        if let Some(v) = &self.parent_id {
            push("ParentId", v);
        }
        if !self.include_item_types.is_empty() {
            push("IncludeItemTypes", &self.include_item_types.join(","));
        }
        if !self.exclude_item_types.is_empty() {
            push("ExcludeItemTypes", &self.exclude_item_types.join(","));
        }
        if self.recursive {
            push("Recursive", "true");
        }
        if let Some(v) = &self.search_term {
            push("SearchTerm", v);
        }
        if let Some(v) = self.start_index {
            push("StartIndex", &v.to_string());
        }
        if let Some(v) = self.limit {
            push("Limit", &v.to_string());
        }
        if let Some(v) = &self.sort_by {
            push("SortBy", v);
        }
        if let Some(v) = &self.sort_order {
            push("SortOrder", v);
        }
        if !self.fields.is_empty() {
            push("Fields", &self.fields.join(","));
        }
        if !self.genres.is_empty() {
            push("Genres", &self.genres.join(","));
        }
        if !self.media_types.is_empty() {
            push("MediaTypes", &self.media_types.join(","));
        }
        if !self.filters.is_empty() {
            push("Filters", &self.filters.join(","));
        }
        if let Some(v) = self.image_type_limit {
            push("ImageTypeLimit", &v.to_string());
        }
        if !self.enable_image_types.is_empty() {
            push("EnableImageTypes", &self.enable_image_types.join(","));
        }
        if let Some(v) = self.is_favorite {
            push("IsFavorite", if v { "true" } else { "false" });
        }
        if !self.album_ids.is_empty() {
            push("AlbumIds", &self.album_ids.join(","));
        }
        if !self.artist_ids.is_empty() {
            push("ArtistIds", &self.artist_ids.join(","));
        }
        if !self.person_ids.is_empty() {
            push("PersonIds", &self.person_ids.join(","));
        }
        if let Some(v) = self.min_community_rating {
            push("MinCommunityRating", &v.to_string());
        }
        params
    }
}

/// Fields commonly needed when rendering cards/rows.
pub const ITEM_FIELDS: &[&str] = &[
    "Overview",
    "Genres",
    "MediaSources",
    "MediaStreams",
    "Path",
    "ProductionYear",
    "PremiereDate",
    "CommunityRating",
    "PrimaryImageAspectRatio",
];

/// Lean field set for the home screen: everything the hero/cards/panels show
/// (runtime, artwork tags, user data and official rating come by default)
/// without heavy MediaSources/MediaStreams/Path payloads.
pub const HOME_ITEM_FIELDS: &[&str] = &[
    "Overview",
    "Genres",
    "ProductionYear",
    "PremiereDate",
    "CommunityRating",
    "PrimaryImageAspectRatio",
];

/// Catalog cards also show the movie's own resolution badge, which needs
/// MediaSources (but not the bulky Path/MediaStreams top-level fields).
pub const CATALOG_ITEM_FIELDS: &[&str] = &[
    "Overview",
    "Genres",
    "MediaSources",
    "ProductionYear",
    "PremiereDate",
    "CommunityRating",
    "PrimaryImageAspectRatio",
];

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ImageBlob {
    #[serde(skip)]
    pub content_type: String,
    pub bytes: Vec<u8>,
}
