//! Pure RuTracker domain logic: models, URL building, HTML parsing, release
//! title parser and episode tracking. Networking/session handling lives in the
//! Tauri shell because RuTracker is behind Cloudflare and requires a real
//! browser WebView session.

pub mod forums;
pub mod models;
pub mod search;
pub mod title;
pub mod tracking;

pub use forums::{
    classify_forum, forum_ids_for_category, normalize_category, CATEGORIES,
    MOVIES_FORUM_IDS, SERIES_FORUM_IDS, CARTOONS_FORUM_IDS, ANIME_FORUM_IDS, DOCS_TV_FORUM_IDS,
};
pub use models::*;
pub use search::{
    apply_listing_filters, build_search_url, build_tracking_search_url, cp1251_percent_encode,
    format_size, matches_quality, normalize_mode, normalize_quality, parse_registered_timestamp,
    parse_search_html, POPULAR_NEW_DAYS,
};
pub use title::{normalize_dashes, normalize_name, parse_title};
pub use tracking::{
    compute_progress, contribution_for_season, format_episode_ranges, load_tracking,
    normalize_episode_ranges, plan_check, release_matches, save_tracking, score_release,
    target_seasons, update_progress, CheckPlan, ReleaseContribution,
};
