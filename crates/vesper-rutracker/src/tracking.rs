//! Episode tracking: matching releases to a tracked series, computing season
//! coverage and planning automatic grabs for newly discovered episodes.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Write;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::models::{
    EpisodeRange, ParsedTitle, Release, SeasonProgress, TrackedRelease, TrackedSeries,
    TrackingStore,
};
use crate::title::normalize_name;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReleaseContribution {
    /// Episodes described by the title (empty when the title only says "season pack").
    pub episodes: Vec<u32>,
    pub complete: bool,
    pub total: Option<u32>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckPlan {
    /// Newly discovered release topic ids in this check.
    pub new_release_ids: Vec<String>,
    /// Topic ids selected for auto-download (best release per uncovered episode).
    pub grab_topic_ids: Vec<String>,
    /// Number of newly covered episodes (plus newly completed seasons without numbers).
    pub new_episodes: u32,
    /// Human summaries like "S1 3-4".
    pub new_episode_labels: Vec<String>,
    /// True when this check only seeded the initial baseline.
    pub baseline: bool,
}

fn alias_list(tracked: &TrackedSeries) -> Vec<String> {
    if !tracked.aliases.is_empty() {
        return tracked.aliases.clone();
    }
    let fallback = normalize_name(&tracked.query);
    if fallback.is_empty() {
        Vec::new()
    } else {
        vec![fallback]
    }
}

/// Whether a search result belongs to the tracked series (names/aliases match
/// and the release looks like a series, not a movie with the same name).
pub fn release_matches(tracked: &TrackedSeries, release: &Release) -> bool {
    if !release.is_series_like() {
        return false;
    }
    let aliases = alias_list(tracked);
    if aliases.is_empty() {
        return false;
    }
    let names = release.parsed.normalized_names();
    if names.is_empty() {
        let fallback = normalize_name(&release.title);
        return aliases.contains(&fallback);
    }
    aliases.iter().any(|a| names.iter().any(|n| n == a))
}

/// Seasons of a release that the tracked series monitors. Empty means this
/// release is for a season the user does not monitor.
pub fn target_seasons(tracked: &TrackedSeries, parsed: &ParsedTitle) -> Vec<u32> {
    let mut seasons = parsed.seasons.clone();
    if seasons.is_empty() {
        if tracked.seasons.len() == 1 {
            seasons.push(tracked.seasons[0]);
        } else if tracked.seasons.is_empty() || tracked.seasons.contains(&1) {
            seasons.push(1);
        } else {
            // Unknown season but the tracked show has several explicit seasons:
            // assign it to the first monitored season only if there is no hint.
            seasons.push(tracked.seasons[0]);
        }
    }
    if !tracked.seasons.is_empty() {
        seasons.retain(|s| tracked.seasons.contains(s));
    }
    seasons.sort_unstable();
    seasons.dedup();
    seasons
}

pub fn contribution_for_season(parsed: &ParsedTitle, _season: u32) -> ReleaseContribution {
    let episodes = parsed.episode_numbers();
    let total = parsed.total_episodes;
    let mut complete = parsed.is_complete || parsed.season_pack;
    if !episodes.is_empty() {
        let max_ep = episodes.iter().copied().max().unwrap_or(0);
        if let Some(t) = total {
            if episodes.contains(&1) && max_ep >= t {
                complete = true;
            }
        }
        if parsed.is_complete && total.is_none() && episodes.contains(&1) {
            complete = true;
        }
    } else if total.is_some() {
        complete = true;
    }
    let episodes = if episodes.is_empty() && complete {
        if let Some(t) = total {
            (1..=t.min(500)).collect()
        } else {
            Vec::new()
        }
    } else {
        episodes
    };
    ReleaseContribution {
        episodes,
        complete,
        total,
    }
}

fn sort_releases(releases: &mut [TrackedRelease]) {
    releases.sort_by(|a, b| {
        b.first_seen_at
            .cmp(&a.first_seen_at)
            .then_with(|| b.is_new.cmp(&a.is_new))
            .then_with(|| b.seeds.cmp(&a.seeds))
            .then_with(|| b.topic_id.cmp(&a.topic_id))
    });
}

/// Recompute per-season coverage from stored releases.
pub fn compute_progress(tracked: &TrackedSeries) -> Vec<SeasonProgress> {
    #[derive(Default)]
    struct Aggregate {
        episodes: BTreeSet<u32>,
        old_episodes: BTreeSet<u32>,
        new_raw: BTreeSet<u32>,
        grabbed: BTreeSet<u32>,
        new: BTreeSet<u32>,
        total: Option<u32>,
        complete: bool,
    }
    let mut by_season: BTreeMap<u32, Aggregate> = BTreeMap::new();
    for release in &tracked.releases {
        for season in target_seasons(tracked, &release.parsed) {
            let contribution = contribution_for_season(&release.parsed, season);
            let agg = by_season.entry(season).or_default();
            for ep in &contribution.episodes {
                agg.episodes.insert(*ep);
                if release.grabbed {
                    agg.grabbed.insert(*ep);
                }
                if release.is_new {
                    agg.new_raw.insert(*ep);
                } else {
                    agg.old_episodes.insert(*ep);
                }
            }
            if contribution.complete {
                agg.complete = true;
            }
            if let Some(total) = contribution.total {
                agg.total = Some(agg.total.map_or(total, |prev| prev.max(total)));
            }
        }
    }
    for agg in by_season.values_mut() {
        agg.new = agg
            .new_raw
            .iter()
            .copied()
            .filter(|e| !agg.old_episodes.contains(e))
            .collect();
    }
    by_season
        .into_iter()
        .map(|(season, agg)| SeasonProgress {
            season,
            episodes: agg.episodes.into_iter().collect(),
            grabbed_episodes: agg.grabbed.into_iter().collect(),
            new_episodes: agg.new.into_iter().collect(),
            total: agg.total,
            complete: agg.complete,
        })
        .collect()
}

fn format_ranges(values: &[u32]) -> String {
    if values.is_empty() {
        return String::new();
    }
    let mut sorted = values.to_vec();
    sorted.sort_unstable();
    sorted.dedup();
    let mut parts: Vec<String> = Vec::new();
    let mut start = sorted[0];
    let mut prev = sorted[0];
    for &v in sorted.iter().skip(1) {
        if v == prev + 1 {
            prev = v;
            continue;
        }
        parts.push(if start == prev {
            start.to_string()
        } else {
            format!("{start}-{prev}")
        });
        start = v;
        prev = v;
    }
    parts.push(if start == prev {
        start.to_string()
    } else {
        format!("{start}-{prev}")
    });
    parts.join(", ")
}

/// Recompute `tracked.progress` from `tracked.releases`.
pub fn update_progress(tracked: &mut TrackedSeries) {
    tracked.progress = compute_progress(tracked);
}

fn coverage_snapshot(tracked: &TrackedSeries) -> (BTreeMap<u32, BTreeSet<u32>>, BTreeSet<u32>) {
    let mut episodes: BTreeMap<u32, BTreeSet<u32>> = BTreeMap::new();
    let mut complete: BTreeSet<u32> = BTreeSet::new();
    for release in &tracked.releases {
        for season in target_seasons(tracked, &release.parsed) {
            let c = contribution_for_season(&release.parsed, season);
            let set = episodes.entry(season).or_default();
            for ep in c.episodes {
                set.insert(ep);
            }
            if c.complete {
                complete.insert(season);
            }
        }
    }
    (episodes, complete)
}

fn resolution_rank(res: Option<&str>) -> i32 {
    match res.unwrap_or("").to_ascii_lowercase().as_str() {
        "2160p" | "4k" | "uhd" => 4,
        "1080p" | "1080i" | "fullhd" | "full hd" | "fhd" => 3,
        "720p" => 2,
        "576p" => 1,
        "480p" | "dvdrip" => 0,
        _ => -1,
    }
}

fn source_rank(source: Option<&str>) -> i32 {
    match source.unwrap_or("") {
        "Remux" => 8,
        "WEB-DL" => 7,
        "WEBRip" => 6,
        "BDRip" => 6,
        "HDRip" => 5,
        "HDTV" => 4,
        "DVDRip" => 3,
        "Blu-Ray" => 4,
        "DVD" => 2,
        "DVB" => 2,
        "SATRip" => 1,
        "TS" | "CAM" => 0,
        "Rip" => 1,
        _ => 0,
    }
}

/// Score a release for auto-download based on user preferences and seeds.
pub fn score_release(tracked: &TrackedSeries, release: &Release) -> i64 {
    let mut score: i64 = (release.seeds.min(5000) as i64) * 2;
    let parsed = &release.parsed;

    if let Some(pref) = tracked.quality.as_deref().map(str::trim).filter(|q| !q.is_empty()) {
        let pref_low = pref.to_lowercase();
        let parsed_low = format!(
            "{} {} {}",
            parsed.quality.clone().unwrap_or_default(),
            parsed.resolution.clone().unwrap_or_default(),
            parsed.source.clone().unwrap_or_default()
        )
        .to_lowercase();
        if parsed_low.contains(&pref_low) || release.title.to_lowercase().contains(&pref_low) {
            score += 50_000;
        } else {
            let pref_rank = resolution_rank(Some(pref));
            let res_rank = resolution_rank(parsed.resolution.as_deref());
            if pref_rank >= 0 && res_rank >= 0 {
                let diff = (pref_rank - res_rank).unsigned_abs() as i64;
                score += (10 - diff).max(0) * 1_500;
                if pref_rank >= 3 && res_rank == 4 {
                    // Prefer 4K slightly over lower-than-preferred, but exact 1080p
                    // still wins through the exact-match bonus.
                    score += 500;
                }
            }
        }
    }

    if let Some(pref) = tracked
        .translation
        .as_deref()
        .map(str::trim)
        .filter(|t| !t.is_empty())
    {
        let pref_low = pref.to_lowercase();
        let raw_low = release.title.to_lowercase();
        let studio_match = parsed
            .studios
            .iter()
            .any(|s| s.to_lowercase().contains(&pref_low) || pref_low.contains(&s.to_lowercase()));
        let trans_match = parsed
            .translations
            .iter()
            .any(|t| t.to_lowercase() == pref_low || pref_low.contains(&t.to_lowercase()));
        if studio_match || trans_match || raw_low.contains(&pref_low) {
            score += 30_000;
        }
    }

    score += resolution_rank(parsed.resolution.as_deref()).max(-1) as i64 * 500;
    score += source_rank(parsed.source.as_deref()) as i64 * 100;
    if parsed.hdr.is_some() {
        score += 150;
    }
    if parsed.codec.as_deref() == Some("HEVC") {
        score += 50;
    }
    score
}

/// Apply a search result set to a tracked series.
///
/// * On the first successful check (`baseline_done == false` or `baseline == true`)
///   all matching releases become the baseline and nothing is grabbed.
/// * Later checks add unseen topic ids as `is_new` and, when `auto_download` is
///   on, select the best-scoring release(s) covering episodes that were not
///   covered by any previously seen release.
pub fn plan_check(
    tracked: &mut TrackedSeries,
    candidates: &[Release],
    now: i64,
    baseline: bool,
) -> CheckPlan {
    let mut plan = CheckPlan::default();
    let baseline_run = baseline || !tracked.baseline_done;

    if baseline_run {
        let existing_ids: BTreeSet<String> =
            tracked.releases.iter().map(|r| r.topic_id.clone()).collect();
        let mut seen: BTreeSet<String> = existing_ids;
        for release in candidates {
            if !release_matches(tracked, release) {
                continue;
            }
            if target_seasons(tracked, &release.parsed).is_empty() {
                continue;
            }
            if !seen.insert(release.topic_id.clone()) {
                continue;
            }
            let mut stored = TrackedRelease::from_release(release, now, false);
            stored.grabbed = false;
            tracked.releases.push(stored);
        }
        for r in &mut tracked.releases {
            r.is_new = false;
        }
        sort_releases(&mut tracked.releases);
        tracked.baseline_done = true;
        tracked.last_checked_at = Some(now);
        tracked.last_error = None;
        update_progress(tracked);
        plan.baseline = true;
        return plan;
    }

    // Existing releases are no longer "new" from previous checks.
    for r in &mut tracked.releases {
        r.is_new = false;
    }
    let existing_ids: BTreeSet<String> =
        tracked.releases.iter().map(|r| r.topic_id.clone()).collect();
    let (mut covered, mut complete_seasons) = coverage_snapshot(tracked);

    let mut new_releases: Vec<TrackedRelease> = Vec::new();
    for release in candidates {
        if !release_matches(tracked, release) {
            continue;
        }
        if existing_ids.contains(&release.topic_id) {
            continue;
        }
        if target_seasons(tracked, &release.parsed).is_empty() {
            continue;
        }
        if new_releases
            .iter()
            .any(|r| r.topic_id == release.topic_id)
        {
            continue;
        }
        new_releases.push(TrackedRelease::from_release(release, now, true));
    }

    if new_releases.is_empty() {
        tracked.last_checked_at = Some(now);
        tracked.last_error = None;
        update_progress(tracked);
        return plan;
    }

    // Determine which releases introduce episodes not covered before.
    new_releases.sort_by(|a, b| {
        release_score_lookup(tracked, b, candidates)
            .cmp(&release_score_lookup(tracked, a, candidates))
            .then_with(|| b.seeds.cmp(&a.seeds))
    });

    let mut grab_ids: BTreeSet<String> = BTreeSet::new();
    let mut new_by_season: BTreeMap<u32, BTreeSet<u32>> = BTreeMap::new();
    let mut new_complete_without_numbers: BTreeSet<u32> = BTreeSet::new();

    for stored in &new_releases {
        for season in target_seasons(tracked, &stored.parsed) {
            let c = contribution_for_season(&stored.parsed, season);
            let already = covered.entry(season).or_default();
            let new_eps: Vec<u32> = c
                .episodes
                .iter()
                .copied()
                .filter(|e| !already.contains(e))
                .collect();
            if !new_eps.is_empty() {
                let set = new_by_season.entry(season).or_default();
                for e in &new_eps {
                    set.insert(*e);
                }
            } else if c.complete
                && !complete_seasons.contains(&season)
                && c.total.is_none()
                && already.is_empty()
            {
                new_complete_without_numbers.insert(season);
            }
            if c.complete {
                complete_seasons.insert(season);
            }
            for e in &c.episodes {
                already.insert(*e);
            }
        }
        plan.new_release_ids.push(stored.topic_id.clone());
    }

    if tracked.auto_download {
        // Reset coverage to pre-check state and greedily pick releases that
        // cover new episodes, best scored first.
        let (mut covered, mut complete_seasons) = coverage_snapshot(tracked);
        for stored in &new_releases {
            let mut adds = false;
            for season in target_seasons(tracked, &stored.parsed) {
                let c = contribution_for_season(&stored.parsed, season);
                let already = covered.entry(season).or_default();
                let adds_episode = c.episodes.iter().any(|e| !already.contains(e));
                let completes_unknown = c.complete
                    && !complete_seasons.contains(&season)
                    && c.total.is_none()
                    && already.is_empty();
                if adds_episode || completes_unknown {
                    adds = true;
                }
            }
            if !adds {
                continue;
            }
            for season in target_seasons(tracked, &stored.parsed) {
                let c = contribution_for_season(&stored.parsed, season);
                let already = covered.entry(season).or_default();
                for e in &c.episodes {
                    already.insert(*e);
                }
                if c.complete {
                    complete_seasons.insert(season);
                }
            }
            grab_ids.insert(stored.topic_id.clone());
        }
        plan.grab_topic_ids = new_releases
            .iter()
            .filter(|r| grab_ids.contains(&r.topic_id))
            .map(|r| r.topic_id.clone())
            .collect();
    }

    tracked.releases.extend(new_releases);
    if tracked.releases.len() > 120 {
        // Keep the newest 120 releases, never dropping grabbed history silently
        // beyond that cap.
        tracked.releases.sort_by_key(|r| std::cmp::Reverse(r.first_seen_at));
        tracked.releases.truncate(120);
    }
    sort_releases(&mut tracked.releases);
    tracked.last_checked_at = Some(now);
    tracked.last_error = None;
    update_progress(tracked);

    plan.new_episodes = new_by_season.values().map(|s| s.len() as u32).sum();
    if plan.new_episodes == 0 && !new_complete_without_numbers.is_empty() {
        plan.new_episodes = new_complete_without_numbers.len() as u32;
    }
    for (season, eps) in new_by_season {
        if eps.is_empty() {
            continue;
        }
        let list: Vec<u32> = eps.into_iter().collect();
        plan.new_episode_labels
            .push(format!("S{season} {}", format_ranges(&list)));
    }
    if plan.new_episode_labels.is_empty() && !new_complete_without_numbers.is_empty() {
        for season in new_complete_without_numbers {
            plan.new_episode_labels.push(format!("S{season} полностью"));
        }
    }
    plan
}

fn release_score_lookup(tracked: &TrackedSeries, release: &TrackedRelease, candidates: &[Release]) -> i64 {
    candidates
        .iter()
        .find(|r| r.topic_id == release.topic_id)
        .map(|r| score_release(tracked, r))
        .unwrap_or_else(|| (release.seeds.min(5000) as i64) * 2)
}

/// Load `rutracker_tracking.json`, falling back to an empty store.
pub fn load_tracking(path: &Path) -> TrackingStore {
    fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str::<TrackingStore>(&text).ok())
        .unwrap_or_default()
}

/// Atomically persist `rutracker_tracking.json` (0600 on Unix).
pub fn save_tracking(path: &Path, store: &TrackingStore) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let json = serde_json::to_vec_pretty(store).map_err(std::io::Error::other)?;
    let tmp = path.with_extension("json.tmp");
    {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(&json)?;
        f.sync_all()?;
    }
    fs::rename(&tmp, path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

/// Format a sorted episode list as compact ranges ("1-2, 5").
pub fn format_episode_ranges(episodes: &[u32]) -> String {
    format_ranges(episodes)
}

/// Merge adjacent/overlapping episode ranges (helper for display/tests).
pub fn normalize_episode_ranges(ranges: &[EpisodeRange]) -> Vec<EpisodeRange> {
    let mut sorted = ranges.to_vec();
    sorted.sort_by_key(|r| (r.start, r.end));
    let mut out: Vec<EpisodeRange> = Vec::new();
    for r in sorted {
        if let Some(last) = out.last_mut() {
            if r.start <= last.end.saturating_add(1) {
                last.end = last.end.max(r.end);
                continue;
            }
        }
        out.push(r);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{ParsedTitle, Release, TrackingAddOptions};
    use crate::title::parse_title;

    fn release(id: &str, title: &str, seeds: u32) -> Release {
        let parsed = parse_title(title);
        let video_kind = if parsed.is_series { "series" } else { "movie" };
        Release {
            topic_id: id.into(),
            title: title.into(),
            topic_url: format!("forum/viewtopic.php?t={id}"),
            download_url: format!("forum/dl.php?t={id}"),
            forum_id: Some(189),
            forum_name: "Зарубежные сериалы".into(),
            video_kind: video_kind.into(),
            author: String::new(),
            size_bytes: 1_000_000_000,
            size_text: "1 GB".into(),
            seeds,
            leechers: 10,
            downloads: 100,
            registered_text: String::new(),
            registered_at: Some(1_700_000_000),
            approved: true,
            parsed,
        }
    }

    fn tracked_from(title: &str) -> TrackedSeries {
        let parsed = parse_title(title);
        TrackedSeries {
            id: "t1".into(),
            title: parsed.primary_name.clone(),
            query: parsed.primary_name.clone(),
            aliases: parsed.normalized_names(),
            year: parsed.year,
            seasons: parsed.seasons.clone(),
            quality: None,
            translation: None,
            auto_download: true,
            created_at: 1,
            updated_at: 1,
            last_checked_at: None,
            last_error: None,
            baseline_done: false,
            releases: Vec::new(),
            progress: Vec::new(),
        }
    }

    #[test]
    fn matches_titles_across_names() {
        let tracked = tracked_from("Терапия / Shrinking / Сезон: 1 / серии: 1-2 из 10 (Джеймс Понсольдт) [2023, США, комедия, WEB-DLRip]");
        let r = release("1", "Shrinking / Сезон: 1 / Серии: 3-4 из 10 [2023, WEB-DL 1080p] MVO", 50);
        assert!(release_matches(&tracked, &r));
        let movie = release("2", "Терапия [2024, WEB-DL 1080p]", 50);
        assert!(!release_matches(&tracked, &movie));
        let other = release("3", "Другой сериал / Сезон: 1 / Серии: 1-2 [2024, WEB-DL]", 50);
        assert!(!release_matches(&tracked, &other));
    }

    #[test]
    fn baseline_then_new_episodes_and_auto_grab() {
        let mut tracked = tracked_from("Шоу / Сезон: 1 / Серии: 1-2 из 10 [2024, WEBRip 720p]");
        let r1 = release("1", "Шоу / Сезон: 1 / Серии: 1-2 из 10 [2024, WEBRip 720p] MVO", 100);
        let stage1 = vec![r1.clone()];
        let plan = plan_check(&mut tracked, &stage1, 100, false);
        assert!(plan.baseline);
        assert!(plan.grab_topic_ids.is_empty());
        assert_eq!(tracked.releases.len(), 1);
        assert!(tracked.baseline_done);
        assert_eq!(tracked.progress[0].episodes, vec![1, 2]);
        assert_eq!(tracked.progress[0].total, Some(10));
        assert!(tracked.progress[0].new_episodes.is_empty());

        // Next check: 3-4 appears, plus an alternative 720p and preferred 1080p.
        let r2 = release("2", "Шоу / Сезон: 1 / Серии: 1-4 из 10 [2024, WEBRip 1080p] MVO (LostFilm)", 80);
        let r3 = release("3", "Шоу / Сезон: 1 / Серии: 1-4 из 10 [2024, WEBRip 720p] MVO", 500);
        tracked.quality = Some("1080p".into());
        tracked.translation = Some("LostFilm".into());
        let plan = plan_check(&mut tracked, &[r1, r2.clone(), r3.clone()], 200, false);
        assert!(!plan.baseline);
        assert_eq!(plan.new_release_ids.len(), 2);
        assert_eq!(plan.new_episodes, 2);
        assert_eq!(plan.new_episode_labels, vec!["S1 3-4".to_string()]);
        // Best score should be 1080p + LostFilm -> topic 2.
        assert_eq!(plan.grab_topic_ids, vec!["2".to_string()]);
        assert_eq!(tracked.progress[0].episodes, vec![1, 2, 3, 4]);
        assert_eq!(tracked.progress[0].new_episodes, vec![3, 4]);

        // Mark grabbed release and run check with no new releases: new flags reset.
        for r in &mut tracked.releases {
            if r.topic_id == "2" {
                r.grabbed = true;
            }
        }
        let plan = plan_check(&mut tracked, &[r3], 300, false);
        assert!(plan.new_release_ids.is_empty());
        assert_eq!(plan.new_episodes, 0);
        assert!(tracked.progress[0].new_episodes.is_empty());
        assert_eq!(tracked.progress[0].grabbed_episodes, vec![1, 2, 3, 4]);
        assert_eq!(tracked.last_checked_at, Some(300));
    }

    #[test]
    fn auto_grab_disabled_does_not_grab() {
        let mut tracked = tracked_from("Шоу / Сезон: 1 / Серии: 1-2 из 10 [2024, WEBRip 720p]");
        tracked.auto_download = false;
        let r1 = release("1", "Шоу / Сезон: 1 / Серии: 1-2 из 10 [2024, WEBRip 720p]", 100);
        plan_check(&mut tracked, std::slice::from_ref(&r1), 100, false);
        let r2 = release("2", "Шоу / Сезон: 1 / Серии: 3-4 из 10 [2024, WEBRip 720p]", 100);
        let plan = plan_check(&mut tracked, &[r1, r2], 200, false);
        assert!(plan.grab_topic_ids.is_empty());
        assert_eq!(plan.new_episodes, 2);
        assert_eq!(tracked.progress[0].episodes, vec![1, 2, 3, 4]);
    }

    #[test]
    fn season_pack_and_unknown_season() {
        let tracked = tracked_from("Шоу / Сезон: 2 / Серии: 1-2 из 8 [2024, WEBRip 720p]");
        assert_eq!(tracked.seasons, vec![2]);
        // Release without explicit season marker gets assigned to tracked season 2.
        let no_season = release("1", "Шоу / Серии: 1-2 из 8 [2024, WEBRip 720p]", 10);
        assert_eq!(target_seasons(&tracked, &no_season.parsed), vec![2]);
        // Release for season 1 is ignored when tracking season 2 only.
        let s1 = release("2", "Шоу / Сезон: 1 / Серии: 1-2 из 8 [2024, WEBRip 720p]", 10);
        assert!(target_seasons(&tracked, &s1.parsed).is_empty());
        let pack = release("3", "Шоу / Сезон: 2 (сезон полностью) [2024, WEBRip 1080p]", 10);
        assert!(pack.parsed.season_pack);
        assert_eq!(target_seasons(&tracked, &pack.parsed), vec![2]);
        let mut store = tracked.clone();
        plan_check(&mut store, std::slice::from_ref(&pack), 100, false);
        assert_eq!(store.releases.len(), 1);
        assert!(store.progress[0].complete);
    }

    #[test]
    fn progress_formats_ranges() {
        assert_eq!(format_ranges(&[1, 2, 3, 5, 7, 8]), "1-3, 5, 7-8");
        assert_eq!(format_ranges(&[]), "");
        let merged = normalize_episode_ranges(&[
            EpisodeRange::new(4, 5),
            EpisodeRange::new(1, 2),
            EpisodeRange::new(3, 3),
        ]);
        assert_eq!(merged, vec![EpisodeRange::new(1, 5)]);
    }

    #[test]
    fn tracking_store_roundtrip() {
        let dir = std::env::temp_dir().join(format!("vesper-rt-test-{}", std::process::id()));
        let path = dir.join("tracking.json");
        let store = TrackingStore {
            items: vec![tracked_from("Шоу / Сезон: 1 / Серии: 1-2 из 10 [2024]")],
        };
        save_tracking(&path, &store).unwrap();
        let loaded = load_tracking(&path);
        assert_eq!(loaded.items.len(), 1);
        assert_eq!(loaded.items[0].query, "Шоу");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn extra_parsed_title_helpers() {
        let p: ParsedTitle = parse_title("Шоу / Сезон: 1 / Серии: 1-2 из 10 [2024]");
        assert!(p.is_series);
        assert_eq!(p.max_episode(), Some(2));
        let opts = TrackingAddOptions::default();
        assert!(opts.query.is_none());
    }
}
