//! Domain models shared between the Rust core and the Vue UI.

use std::time::Duration;

use serde::{Deserialize, Serialize};

pub const DEFAULT_BASE_URL: &str = "https://rutracker.org";
pub const PAGE_SIZE: u32 = 50;

fn default_base_url() -> String {
    DEFAULT_BASE_URL.to_string()
}

fn default_auto_check() -> bool {
    true
}

fn default_check_interval_min() -> u64 {
    30
}

fn default_auto_download() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RutrackerConfig {
    #[serde(default = "default_base_url")]
    pub base_url: String,
    #[serde(default)]
    pub username: Option<String>,
    #[serde(default = "default_auto_check")]
    pub auto_check: bool,
    #[serde(default = "default_check_interval_min")]
    pub check_interval_min: u64,
    #[serde(default = "default_auto_download")]
    pub default_auto_download: bool,
    #[serde(default)]
    pub default_category: Option<String>,
}

impl Default for RutrackerConfig {
    fn default() -> Self {
        Self {
            base_url: default_base_url(),
            username: None,
            auto_check: true,
            check_interval_min: 30,
            default_auto_download: true,
            default_category: None,
        }
    }
}

impl RutrackerConfig {
    /// Origin used for all requests (`https://rutracker.org`).
    pub fn origin(&self) -> String {
        normalize_base_url(&self.base_url).unwrap_or_else(|| DEFAULT_BASE_URL.to_string())
    }

    pub fn forum_url(&self, path: &str) -> String {
        format!("{}/forum/{}", self.origin(), path.trim_start_matches('/'))
    }

    pub fn check_interval(&self) -> Duration {
        let minutes = if self.check_interval_min == 0 {
            default_check_interval_min()
        } else {
            self.check_interval_min.clamp(5, 24 * 60)
        };
        Duration::from_secs(minutes * 60)
    }
}

/// Normalize a user supplied mirror/base URL to its origin, e.g.
/// `https://rutracker.org/forum/index.php` -> `https://rutracker.org`.
pub fn normalize_base_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let candidate = if trimmed.contains("://") {
        trimmed.to_string()
    } else {
        format!("https://{trimmed}")
    };
    let url = url::Url::parse(&candidate).ok()?;
    if !matches!(url.scheme(), "http" | "https") {
        return None;
    }
    let host = url.host_str()?;
    if host.is_empty() {
        return None;
    }
    let mut origin = format!("{}://{}", url.scheme(), host);
    if let Some(port) = url.port() {
        origin.push_str(&format!(":{port}"));
    }
    Some(origin)
}

/// Secret stored in the OS keychain / 0600 fallback store, never in settings.json.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct RutrackerSecret {
    pub password: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct EpisodeRange {
    pub start: u32,
    pub end: u32,
}

impl EpisodeRange {
    pub fn single(n: u32) -> Self {
        Self { start: n, end: n }
    }

    pub fn new(start: u32, end: u32) -> Self {
        if start <= end {
            Self { start, end }
        } else {
            Self {
                start: end,
                end: start,
            }
        }
    }

    pub fn contains(&self, n: u32) -> bool {
        self.start <= n && n <= self.end
    }
}

/// Result of parsing a RuTracker release title.
///
/// RuTracker titles are free-form strings that combine the localized and
/// original names, season/episode descriptions, crew names, a metadata block
/// (`[year, country, genres, quality]`) and a voice-over/translation block.
/// The parser extracts all of that into structured fields so releases can be
/// matched across a season and used for episode tracking.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ParsedTitle {
    pub raw: String,
    /// Extracted localized + original names, in title order.
    pub names: Vec<String>,
    /// First extracted name (used for display and as default search query).
    pub primary_name: String,
    pub year: Option<u16>,
    /// Explicit season numbers mentioned in the title, expanded (S01-03 -> [1,2,3]).
    pub seasons: Vec<u32>,
    /// Episode ranges covered by the release, normalized and sorted.
    pub episodes: Vec<EpisodeRange>,
    pub total_episodes: Option<u32>,
    /// True when the title explicitly says the season/episode range is complete.
    pub is_complete: bool,
    /// True when the title describes a season pack without an episode range.
    pub season_pack: bool,
    /// Heuristic: looks like a TV series / cartoon series / anime release.
    pub is_series: bool,
    /// Human quality summary, e.g. "WEB-DL 1080p".
    pub quality: Option<String>,
    pub resolution: Option<String>,
    pub source: Option<String>,
    pub codec: Option<String>,
    pub hdr: Option<String>,
    /// Normalized translation tags: "Dub", "MVO", "DVO", "AVO", "VO",
    /// "Sub Rus", "Sub Eng", "Original", ...
    pub translations: Vec<String>,
    /// Voice-over / dubbing studios found in the title.
    pub studios: Vec<String>,
    /// Raw trailing translation summary (trimmed for display).
    pub translation_text: String,
    pub country: Option<String>,
    pub genres: Vec<String>,
    pub director: Option<String>,
    /// Misc bracket tags like "TV", "TV+Special", "1080p", "BDRip", ...
    pub tags: Vec<String>,
}

impl ParsedTitle {
    /// Expand all episode ranges into individual episode numbers (capped to
    /// keep malformed titles from producing huge arrays).
    pub fn episode_numbers(&self) -> Vec<u32> {
        let mut out = Vec::new();
        for range in &self.episodes {
            let start = range.start.max(1);
            let end = range.end.min(start.saturating_add(499));
            for n in start..=end {
                out.push(n);
            }
            if out.len() >= 500 {
                out.truncate(500);
                break;
            }
        }
        out.sort_unstable();
        out.dedup();
        out
    }

    pub fn max_episode(&self) -> Option<u32> {
        self.episodes.iter().map(|r| r.end).max()
    }

    /// Whether this release covers a complete season without listing episodes.
    pub fn is_full_season(&self) -> bool {
        self.season_pack || (self.is_complete && self.episodes.is_empty())
    }

    /// All normalized name aliases used for matching a tracked series.
    pub fn normalized_names(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for name in &self.names {
            let normalized = crate::title::normalize_name(name);
            if normalized.len() >= 2 && !out.contains(&normalized) {
                out.push(normalized);
            }
        }
        out
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Release {
    pub topic_id: String,
    pub title: String,
    pub topic_url: String,
    pub download_url: String,
    pub forum_id: Option<u32>,
    pub forum_name: String,
    /// "movie" | "series" | "cartoon" | "anime" | "tv" | "other"
    pub video_kind: String,
    pub author: String,
    pub size_bytes: u64,
    pub size_text: String,
    pub seeds: u32,
    pub leechers: u32,
    pub downloads: u32,
    pub registered_text: String,
    /// Registration timestamp (unix seconds), used by "popular new" filtering.
    pub registered_at: Option<i64>,
    pub approved: bool,
    pub parsed: ParsedTitle,
}

impl Release {
    pub fn is_series_like(&self) -> bool {
        self.parsed.is_series
            || matches!(
                self.video_kind.as_str(),
                "series" | "cartoon" | "anime"
            )
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ParsedSearchPage {
    pub items: Vec<Release>,
    pub total: u32,
    pub has_next: bool,
    pub login_required: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SearchResponse {
    pub items: Vec<Release>,
    pub total: u32,
    pub page: u32,
    pub has_next: bool,
    pub query: String,
    pub category: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SeasonProgress {
    pub season: u32,
    /// Episodes covered by any matched release.
    pub episodes: Vec<u32>,
    /// Episodes covered by releases already sent to qBittorrent.
    pub grabbed_episodes: Vec<u32>,
    /// Episodes first seen in the last check.
    pub new_episodes: Vec<u32>,
    pub total: Option<u32>,
    pub complete: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TrackedRelease {
    pub topic_id: String,
    pub title: String,
    pub forum_name: String,
    pub size_bytes: u64,
    pub size_text: String,
    pub seeds: u32,
    pub leechers: u32,
    pub registered_text: String,
    pub parsed: ParsedTitle,
    pub first_seen_at: i64,
    /// Discovered after the initial baseline scan.
    pub is_new: bool,
    /// Successfully added to qBittorrent.
    pub grabbed: bool,
}

impl TrackedRelease {
    pub fn from_release(release: &Release, first_seen_at: i64, is_new: bool) -> Self {
        Self {
            topic_id: release.topic_id.clone(),
            title: release.title.clone(),
            forum_name: release.forum_name.clone(),
            size_bytes: release.size_bytes,
            size_text: release.size_text.clone(),
            seeds: release.seeds,
            leechers: release.leechers,
            registered_text: release.registered_text.clone(),
            parsed: release.parsed.clone(),
            first_seen_at,
            is_new,
            grabbed: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackedSeries {
    pub id: String,
    pub title: String,
    pub query: String,
    /// Normalized aliases used to match releases of this series.
    pub aliases: Vec<String>,
    pub year: Option<u16>,
    /// Monitored seasons; empty means all seasons.
    pub seasons: Vec<u32>,
    /// Preferred resolution/quality token ("2160p", "1080p", "720p", ...).
    pub quality: Option<String>,
    /// Preferred translation/studio substring (case-insensitive).
    pub translation: Option<String>,
    pub auto_download: bool,
    pub created_at: i64,
    pub updated_at: i64,
    pub last_checked_at: Option<i64>,
    pub last_error: Option<String>,
    /// Initial search seeded the "already available" state.
    pub baseline_done: bool,
    pub releases: Vec<TrackedRelease>,
    pub progress: Vec<SeasonProgress>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct TrackingStore {
    #[serde(default)]
    pub items: Vec<TrackedSeries>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct TrackingSnapshot {
    pub items: Vec<TrackedSeries>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TrackingAddOptions {
    pub query: Option<String>,
    pub seasons: Option<Vec<u32>>,
    pub quality: Option<String>,
    pub translation: Option<String>,
    pub auto_download: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct TrackingCheckResult {
    pub snapshot: TrackingSnapshot,
    pub checked: u32,
    pub new_episodes: u32,
    pub grabbed: u32,
    pub errors: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RutrackerConfigView {
    pub config: RutrackerConfig,
    pub has_password: bool,
    pub secret_in_keyring: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RutrackerStatus {
    pub configured: bool,
    pub has_password: bool,
    pub logged_in: bool,
    pub username: Option<String>,
    pub checking: bool,
    pub error: Option<String>,
}
