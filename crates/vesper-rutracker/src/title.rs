//! Full-featured parser for RuTracker release titles.
//!
//! Example:
//! `Терапия / Shrinking / Сезон: 1 / серии: 1-2 из 10 (Джеймс Понсольдт) [2023, США, комедия, WEB-DLRip] Dub (Iyuno-SDI Group) + Original + Sub Rus`
//!
//! Produces names, year, seasons, episode ranges, total episodes, quality,
//! translation/voice info and display metadata.

use std::sync::LazyLock;

use regex::Regex;

use crate::models::{EpisodeRange, ParsedTitle};

#[derive(Debug, Clone)]
struct GroupSpan {
    start: usize,
    end: usize, // exclusive
    delimiter: char,
    content: String,
}

/// Replace typographic dashes/minus signs with ASCII `-`.
pub fn normalize_dashes(input: &str) -> String {
    input
        .chars()
        .map(|c| match c {
            '\u{2010}' | '\u{2011}' | '\u{2012}' | '\u{2013}' | '\u{2014}' | '\u{2015}' | '\u{2212}' => '-',
            c => c,
        })
        .collect()
}

fn lower_ru(input: &str) -> String {
    normalize_dashes(input).to_lowercase().replace('ё', "е")
}

/// Normalize a title/alias for comparison: lowercase, `ё` -> `е`, only letters
/// and digits separated by single spaces.
pub fn normalize_name(input: &str) -> String {
    let lower = input.to_lowercase().replace('ё', "е");
    let mut out = String::with_capacity(lower.len());
    let mut pending_space = false;
    for ch in lower.chars() {
        if ch.is_alphanumeric() {
            if pending_space && !out.is_empty() {
                out.push(' ');
            }
            out.push(ch);
            pending_space = false;
        } else {
            pending_space = true;
        }
    }
    out
}

/// Find top-level `[...]` and `(...)` groups, respecting nesting of the same
/// delimiter kind.
fn find_groups(input: &str) -> Vec<GroupSpan> {
    let chars: Vec<(usize, char)> = input.char_indices().collect();
    let mut groups = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let (start, ch) = chars[i];
        if ch == '[' || ch == '(' {
            let close = if ch == '[' { ']' } else { ')' };
            let mut depth = 0i32;
            let mut j = i;
            while j < chars.len() {
                let c = chars[j].1;
                if c == ch {
                    depth += 1;
                } else if c == close {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
                j += 1;
            }
            if j < chars.len() && depth == 0 {
                let end = chars[j].0 + chars[j].1.len_utf8();
                let content = input[start + ch.len_utf8()..chars[j].0].to_string();
                groups.push(GroupSpan {
                    start,
                    end,
                    delimiter: ch,
                    content,
                });
                i = j + 1;
                continue;
            }
        }
        i += 1;
    }
    groups
}

fn find_groups_nested(input: &str) -> Vec<GroupSpan> {
    // `find_groups` skips over the whole outer group; nested groups are rarely
    // relevant for title parsing but strip them inside extracted names.
    find_groups(input)
}

fn strip_groups(input: &str) -> String {
    let groups = find_groups_nested(input);
    if groups.is_empty() {
        return input.to_string();
    }
    let mut out = String::with_capacity(input.len());
    let mut pos = 0;
    for g in groups {
        if g.start >= pos {
            out.push_str(&input[pos..g.start]);
            out.push(' ');
            pos = g.end;
        }
    }
    if pos < input.len() {
        out.push_str(&input[pos..]);
    }
    out
}

fn collapse_spaces(input: &str) -> String {
    input.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn trim_punctuation(input: &str) -> String {
    input
        .trim()
        .trim_matches(|c: char| {
            c.is_whitespace()
                || matches!(
                    c,
                    '-' | ':' | ';' | ',' | '.' | '|' | '/' | '\\' | '_' | '=' | '+'
                        | '&' | '"' | '\'' | '«' | '»' | '“' | '”' | '„' | '(' | ')' | '['
                        | ']'
                )
        })
        .to_string()
}

static TECH_CUT_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(web-dlrip|webdlrip|web-dl|webdl|webrip|web-rip|bdremux|blu-ray|bluray|bdrip|brrip|hdrip|dvdrip|hdtvrip|hdtv|satrip|dvbrip|1080p|1080i|720p|576p|480p|2160p|4k|uhd)\b")
        .unwrap()
});
static YEAR_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\b(19\d{2}|20\d{2})\b").unwrap());
static SEASON_WORD_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)(сезон|серии|серия|эпизод|выпуски|выпуск|season|episode)").unwrap());
static SEASON_KEYWORD_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)сезон[а-я]*\s*[:№]?\s*(\d+(?:\s*[-,]\s*\d+)*)").unwrap()
});
static SEASON_BEFORE_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(\d+(?:\s*[-,]\s*\d+)*)\s*(?:-?\s*[йя])?\s*сезон[а-я]*").unwrap()
});
static SEASON_EN_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\bseason\s*[:№]?\s*(\d+(?:\s*[-,]\s*\d+)*)").unwrap()
});
static SEASON_S_RANGE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\bS(\d{1,2})\s*-\s*S?(\d{1,2})\b").unwrap());
static SEASON_S_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\bS(\d{1,2})(?:\s*[.\-_ ]?\s*E\d+|\b)").unwrap());
static SEASON_TV_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\[\s*тв\s*-\s*(\d{1,2})\s*\]").unwrap());
static EPISODE_KEYWORD_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(?:серии|серия|серий|эпизоды|эпизод|выпуски|выпуск)\s*[:№]?\s*(\d+(?:\s*[-,]\s*\d+)*)")
        .unwrap()
});
static EPISODE_BEFORE_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(\d+(?:\s*[-,]\s*\d+)*)\s*(?:-?\s*[яй])?\s*(?:серия|серии|эпизод|выпуск)")
        .unwrap()
});
static EPISODE_OF_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(\d+(?:\s*[-,]\s*\d+)*)\s+из\s+(\d+|[xх?]{1,4})").unwrap()
});
static EPISODE_ANIME_OF_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)(\d+)(?:\+\d+)?\s+из\s+(\d+)(\+\d+)?").unwrap());
static EPISODE_SXXEYY_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\bS(\d{1,2})\s*[.\-_ ]?\s*E(?:P)?\s*(\d{1,3})(?:\s*-\s*E?(\d{1,3}))?").unwrap()
});
static EPISODE_SXXEYY_LIST_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\bS(\d{1,2})((?:\s*[.\-_ ]?\s*E\d{1,3})+)").unwrap()
});
static EPISODE_E_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)E(\d{1,3})").unwrap());
static EPISODE_XXYY_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(\d{1,2})x(\d{1,3})(?:\s*-\s*(\d{1,3}))?\b").unwrap()
});
static EPISODE_EN_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(?:episode|ep\.)\s*(\d{1,3})(?:\s*-\s*(\d{1,3}))?\b").unwrap()
});
static RES_2160_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\b(2160p|4k|uhd)\b").unwrap());
static RES_1080_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\b(1080p|full\s*hd|fullhd|fhd)\b").unwrap());
static RES_1080I_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b1080i\b").unwrap());
static RES_720_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b720p\b").unwrap());
static RES_576_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b576p\b").unwrap());
static RES_480_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b480p\b").unwrap());
static CODEC_HEVC_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\b(x265|h\.?265|hevc)\b").unwrap());
static CODEC_AVC_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\b(x264|h\.?264|avc)\b").unwrap());
static CODEC_AV1_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\bav1\b").unwrap());
static CODEC_XVID_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\b(xvid|divx)\b").unwrap());
static HDR10PLUS_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)hdr10\+").unwrap());
static HDR10_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\bhdr10\b").unwrap());
static HDR_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\bhdr\b").unwrap());
static DOLBY_VISION_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)(dolby\s*vision|\bdovi\b|\bdv\b)").unwrap());
static TRANS_DUB_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\b(dub|mvo|dvo|avo|vo)\b").unwrap());
static TRANS_SUB_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\bsub\s*(rus|eng|ukr|fra|ger|spa|ita|jpn)\b").unwrap()
});
static TRANS_SUB_ONLY_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\bsub\b").unwrap());
static TRANS_ORIGINAL_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\boriginal\b").unwrap());
static TRANS_RU_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(дубляж|многоголосый|двухголосый|одноголосый|авторский|любительский|закадровый)")
        .unwrap()
});
static STUDIO_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(dub|mvo|dvo|avo|vo|дубляж|многоголосый|двухголосый|одноголосый|авторский)\s*\(([^()]+)\)")
        .unwrap()
});

static COUNTRY_NAMES: &[&str] = &[
    "сша", "россия", "ссср", "великобритания", "франция", "германия", "италия", "испания",
    "китай", "япония", "корея", "южная корея", "индия", "турция", "канада", "австралия",
    "новая зеландия", "бразилия", "мексика", "аргентина", "швеция", "норвегия", "дания",
    "финляндия", "польша", "чехия", "венгрия", "румыния", "нидерланды", "бельгия",
    "швейцария", "австрия", "ирландия", "израиль", "иран", "таиланд", "индонезия", "украина",
    "беларусь", "казахстан", "грузия", "армения", "азербайджан", "латвия", "литва", "эстония",
    "чехословакия", "югославия", "гонконг", "тайвань", "сингапур", "филиппины", "вьетнам",
    "египет", "юар", "исландия", "люксембург", "восточная европа", "западная европа",
    "russia", "usa", "uk", "great britain", "france", "germany", "italy", "spain", "japan",
    "china", "korea", "south korea", "india", "turkey", "canada", "australia", "mexico",
    "brazil", "sweden", "norway", "denmark", "finland", "poland", "czech republic", "czechia",
    "hungary", "romania", "netherlands", "belgium", "switzerland", "austria", "ireland",
    "israel", "iran", "thailand", "indonesia", "ukraine", "belarus", "kazakhstan", "georgia",
    "armenia", "azerbaijan", "latvia", "lithuania", "estonia", "czechoslovakia", "yugoslavia",
    "hong kong", "taiwan", "singapore", "philippines", "vietnam", "egypt", "south africa",
    "iceland", "luxembourg",
];

fn looks_like_country(item: &str) -> bool {
    let low = lower_ru(item);
    let low = low.trim();
    COUNTRY_NAMES.contains(&low)
}

fn looks_technical(item: &str) -> bool {
    let low = lower_ru(item);
    [
        "web", "bdrip", "brrip", "bdremux", "remux", "hdrip", "dvdrip", "hdtv", "satrip",
        "dvb", "blu-ray", "bluray", "dvd", "rip", "720p", "1080p", "1080i", "2160p", "4k",
        "uhd", "x264", "x265", "h.264", "h.265", "hevc", "avc", "av1", "xvid", "divx", "hdr",
        "ac3", "dts", "aac", "truehd", "atmos", "dts-hd", "full hd", "fullhd",
    ]
    .iter()
    .any(|token| low.contains(token))
}

fn split_top_level_commas(input: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut depth = 0i32;
    let mut current = String::new();
    for ch in input.chars() {
        match ch {
            '(' | '[' => {
                depth += 1;
                current.push(ch);
            }
            ')' | ']' => {
                depth = (depth - 1).max(0);
                current.push(ch);
            }
            ',' if depth == 0 => {
                parts.push(current.trim().to_string());
                current.clear();
            }
            _ => current.push(ch),
        }
    }
    if !current.trim().is_empty() {
        parts.push(current.trim().to_string());
    }
    parts
}

fn parse_number_spec(spec: &str) -> Vec<u32> {
    let norm = normalize_dashes(spec);
    let re = Regex::new(r"(\d+)(?:\s*-\s*(\d+))?").unwrap();
    let mut out = Vec::new();
    for cap in re.captures_iter(&norm) {
        let Some(a) = cap.get(1).and_then(|m| m.as_str().parse::<u32>().ok()) else {
            continue;
        };
        match cap.get(2).map(|m| m.as_str().parse::<u32>()) {
            Some(Ok(b)) => {
                let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
                if lo == 0 {
                    continue;
                }
                let hi = hi.min(lo.saturating_add(200));
                for n in lo..=hi {
                    out.push(n);
                }
            }
            _ => {
                if a > 0 {
                    out.push(a);
                }
            }
        }
    }
    out.sort_unstable();
    out.dedup();
    out
}

fn parse_episode_spec(spec: &str) -> Vec<EpisodeRange> {
    let norm = normalize_dashes(spec);
    let mut out: Vec<EpisodeRange> = Vec::new();
    for part in norm.split(',') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        if let Some((a, b)) = part.split_once('-') {
            if let (Ok(a), Ok(b)) = (a.trim().parse::<u32>(), b.trim().parse::<u32>()) {
                if a > 0 || b > 0 {
                    out.push(EpisodeRange::new(a.max(1), b.max(1)));
                }
                continue;
            }
        }
        if let Ok(n) = part.parse::<u32>() {
            if n > 0 {
                out.push(EpisodeRange::single(n));
            }
            continue;
        }
        // Some titles write "1 2 3" without commas inside the captured span.
        for token in part.split_whitespace() {
            if let Ok(n) = token.parse::<u32>() {
                if n > 0 {
                    out.push(EpisodeRange::single(n));
                }
            }
        }
    }
    out
}

fn merge_ranges(mut ranges: Vec<EpisodeRange>) -> Vec<EpisodeRange> {
    ranges.sort_by_key(|r| (r.start, r.end));
    let mut merged: Vec<EpisodeRange> = Vec::new();
    for range in ranges {
        if let Some(last) = merged.last_mut() {
            if range.start <= last.end.saturating_add(1) {
                last.end = last.end.max(range.end);
                continue;
            }
        }
        merged.push(range);
    }
    merged
}

fn find_metadata_group(groups: &[GroupSpan]) -> Option<&GroupSpan> {
    groups.iter().find(|g| {
        if g.delimiter != '[' {
            return false;
        }
        let content = g.content.trim();
        let first = content.split(',').next().unwrap_or("").trim();
        let first = first.split('-').next().unwrap_or("").trim();
        let first = first.split(' ').next().unwrap_or("");
        first.len() == 4 && YEAR_RE.is_match(first)
    })
}

fn extract_resolution(low: &str) -> Option<String> {
    if RES_2160_RE.is_match(low) {
        Some("2160p".into())
    } else if RES_1080_RE.is_match(low) {
        Some("1080p".into())
    } else if RES_1080I_RE.is_match(low) {
        Some("1080i".into())
    } else if RES_720_RE.is_match(low) {
        Some("720p".into())
    } else if RES_576_RE.is_match(low) {
        Some("576p".into())
    } else if RES_480_RE.is_match(low) {
        Some("480p".into())
    } else {
        None
    }
}

fn extract_source(input: &str) -> Option<String> {
    let low = lower_ru(input);
    // Ordered from most specific/preferred to generic.
    let checks: &[(&str, &str)] = &[
        ("bdremux", "Remux"),
        ("blu-ray remux", "Remux"),
        ("web-dlrip", "WEB-DL"),
        ("webdlrip", "WEB-DL"),
        ("web-dl", "WEB-DL"),
        ("webdl", "WEB-DL"),
        ("webrip", "WEBRip"),
        ("web-rip", "WEBRip"),
        ("bdrip", "BDRip"),
        ("bd-rip", "BDRip"),
        ("brrip", "BDRip"),
        ("hdrip", "HDRip"),
        ("dvdrip", "DVDRip"),
        ("hdtvrip", "HDTV"),
        ("hdtv", "HDTV"),
        ("satrip", "SATRip"),
        ("dvbrip", "DVB"),
        ("blu-ray", "Blu-Ray"),
        ("bluray", "Blu-Ray"),
        ("dvd", "DVD"),
        ("telesync", "TS"),
        ("camrip", "CAM"),
        ("dvdscr", "DVDScr"),
        ("hdcam", "CAM"),
        ("rip", "Rip"),
    ];
    for (needle, label) in checks {
        if low.contains(needle) {
            // Avoid matching `rip` inside a random word when a real source
            // token is already present: the ordered loop reaches `rip` last.
            return Some((*label).to_string());
        }
    }
    None
}

fn extract_codec(low: &str) -> Option<String> {
    if CODEC_HEVC_RE.is_match(low) {
        return Some("HEVC".into());
    }
    if let Some(m) = CODEC_AVC_RE.find(low) {
        let s = m.as_str().to_ascii_lowercase();
        return Some(if s.contains("264") { "H.264".into() } else { "AVC".into() });
    }
    if CODEC_AV1_RE.is_match(low) {
        return Some("AV1".into());
    }
    if let Some(m) = CODEC_XVID_RE.find(low) {
        let s = m.as_str().to_ascii_lowercase();
        return Some(if s.starts_with("xvid") { "XviD".into() } else { "DivX".into() });
    }
    None
}

fn extract_hdr(low: &str) -> Option<String> {
    if HDR10PLUS_RE.is_match(low) {
        Some("HDR10+".into())
    } else if HDR10_RE.is_match(low) {
        Some("HDR10".into())
    } else if DOLBY_VISION_RE.is_match(low) {
        Some("Dolby Vision".into())
    } else if HDR_RE.is_match(low) {
        Some("HDR".into())
    } else {
        None
    }
}

fn extract_seasons(raw: &str, low: &str) -> Vec<u32> {
    let _ = raw;
    let mut seasons = Vec::new();
    for m in SEASON_KEYWORD_RE.captures_iter(low) {
        if let Some(spec) = m.get(1) {
            seasons.extend(parse_number_spec(spec.as_str()));
        }
    }
    for m in SEASON_BEFORE_RE.captures_iter(low) {
        if let Some(spec) = m.get(1) {
            seasons.extend(parse_number_spec(spec.as_str()));
        }
    }
    for m in SEASON_EN_RE.captures_iter(low) {
        if let Some(spec) = m.get(1) {
            seasons.extend(parse_number_spec(spec.as_str()));
        }
    }
    for m in SEASON_S_RANGE_RE.captures_iter(low) {
        if let (Some(a), Some(b)) = (m.get(1), m.get(2)) {
            if let (Ok(a), Ok(b)) = (a.as_str().parse::<u32>(), b.as_str().parse::<u32>()) {
                seasons.extend(parse_number_spec(&format!("{a}-{b}")));
            }
        }
    }
    for m in SEASON_S_RE.captures_iter(low) {
        if let Some(a) = m.get(1).and_then(|s| s.as_str().parse::<u32>().ok()) {
            seasons.push(a);
        }
    }
    for m in SEASON_TV_RE.captures_iter(low) {
        if let Some(a) = m.get(1).and_then(|s| s.as_str().parse::<u32>().ok()) {
            seasons.push(a);
        }
    }
    // Also handle season inside "S01E01" via S regex (already covered by SEASON_S_RE).
    seasons.retain(|&s| s > 0 && s <= 100);
    seasons.sort_unstable();
    seasons.dedup();
    seasons
}

fn extract_episodes(raw: &str, low: &str, seasons: &[u32]) -> (Vec<EpisodeRange>, Option<u32>, bool) {
    let _ = raw;
    let mut ranges: Vec<EpisodeRange> = Vec::new();
    let mut total: Option<u32> = None;
    let mut complete = false;

    for m in EPISODE_KEYWORD_RE.captures_iter(low) {
        if let Some(spec) = m.get(1) {
            ranges.extend(parse_episode_spec(spec.as_str()));
        }
    }
    for m in EPISODE_BEFORE_RE.captures_iter(low) {
        if let Some(spec) = m.get(1) {
            ranges.extend(parse_episode_spec(spec.as_str()));
        }
    }
    for m in EPISODE_OF_RE.captures_iter(low) {
        if let Some(spec) = m.get(1) {
            let already = ranges.clone();
            let from_of = parse_episode_spec(spec.as_str());
            if from_of.len() == 1 && from_of[0].start == from_of[0].end {
                // "1-2 из 10" keyword regex already captured the range; add if
                // this was a standalone "N из M" form without a keyword.
                let has_kw = EPISODE_KEYWORD_RE.is_match(low) || EPISODE_BEFORE_RE.is_match(low);
                if !has_kw && already.is_empty() {
                    // "[12 из 12]" -> full season; "[5 из 12]" -> episode 5.
                    if let Some(t) = m.get(2).and_then(|s| s.as_str().parse::<u32>().ok()) {
                        let n = from_of[0].start;
                        if n == t {
                            ranges.push(EpisodeRange::new(1, t));
                        } else {
                            ranges.push(EpisodeRange::single(n));
                        }
                        total = Some(t);
                        if n == t {
                            complete = true;
                        }
                        continue;
                    }
                }
            }
            ranges.extend(from_of);
        }
        if let Some(t) = m.get(2).and_then(|s| s.as_str().parse::<u32>().ok()) {
            total = Some(total.map_or(t, |prev| prev.max(t)));
        }
    }
    for m in EPISODE_ANIME_OF_RE.captures_iter(low) {
        if let (Some(a), Some(b)) = (m.get(1), m.get(2)) {
            if let (Ok(a), Ok(b)) = (a.as_str().parse::<u32>(), b.as_str().parse::<u32>()) {
                if m.get(3).is_some() || a == b {
                    // "[12+2 из 12+2]" or "[12 из 12]" -> full season.
                    ranges.push(EpisodeRange::new(1, b.max(1)));
                    total = Some(total.map_or(b, |prev| prev.max(b)));
                    if a == b {
                        complete = true;
                    }
                } else if a < b {
                    // "[01-05 из 12]" is handled by EPISODE_OF_RE; here a
                    // single number like "[05 из 12]" means episode 5.
                    ranges.push(EpisodeRange::single(a));
                    total = Some(total.map_or(b, |prev| prev.max(b)));
                }
            }
        }
    }
    for m in EPISODE_SXXEYY_RE.captures_iter(low) {
        if let (Some(s), Some(e)) = (m.get(1), m.get(2)) {
            if let (Ok(s), Ok(e)) = (s.as_str().parse::<u32>(), e.as_str().parse::<u32>()) {
                if s > 0 {
                    let _ = s; // season captured separately by S regex
                }
                let end = m
                    .get(3)
                    .and_then(|x| x.as_str().parse::<u32>().ok())
                    .unwrap_or(e);
                ranges.push(EpisodeRange::new(e.max(1), end.max(1)));
            }
        }
    }
    for m in EPISODE_SXXEYY_LIST_RE.captures_iter(low) {
        if let Some(list) = m.get(2) {
            for e in EPISODE_E_RE.captures_iter(list.as_str()) {
                if let Some(n) = e.get(1).and_then(|x| x.as_str().parse::<u32>().ok()) {
                    ranges.push(EpisodeRange::single(n.max(1)));
                }
            }
        }
    }
    for m in EPISODE_XXYY_RE.captures_iter(low) {
        if let (Some(s), Some(e)) = (m.get(1), m.get(2)) {
            if let (Ok(s), Ok(e)) = (s.as_str().parse::<u32>(), e.as_str().parse::<u32>()) {
                if s > 0 && e > 0 {
                    let end = m
                        .get(3)
                        .and_then(|x| x.as_str().parse::<u32>().ok())
                        .unwrap_or(e);
                    ranges.push(EpisodeRange::new(e, end));
                    let _ = s;
                }
            }
        }
    }
    for m in EPISODE_EN_RE.captures_iter(low) {
        if let Some(e) = m.get(1).and_then(|x| x.as_str().parse::<u32>().ok()) {
            let end = m
                .get(2)
                .and_then(|x| x.as_str().parse::<u32>().ok())
                .unwrap_or(e);
            ranges.push(EpisodeRange::new(e.max(1), end.max(1)));
        }
    }

    ranges = merge_ranges(ranges);
    let explicit_complete = low.contains("полностью")
        || low.contains("полный сезон")
        || low.contains("весь сезон")
        || low.contains("все серии")
        || low.contains("сезон целиком");
    if explicit_complete {
        complete = true;
    }
    if let Some(t) = total {
        if !ranges.is_empty() {
            let covers_from_one = ranges.iter().any(|r| r.start <= 1);
            let covers_end = ranges.iter().any(|r| r.end >= t);
            if covers_from_one && covers_end {
                complete = true;
            }
        }
    }
    // If a title says "Серии: 1-2 из 10" the keyword regex gives [1-2] and
    // `из` gives total 10. If no ranges were found but total exists, keep as-is.
    let _ = seasons;
    (ranges, total, complete)
}

fn extract_names(raw: &str, low: &str, groups: &[GroupSpan], metadata: Option<&GroupSpan>) -> Vec<String> {
    let mut cut = raw.len();
    if let Some(m) = metadata {
        cut = cut.min(m.start);
    }
    for g in groups {
        if g.delimiter == '[' {
            cut = cut.min(g.start);
        }
    }
    // Earliest season/episode keyword (also catches forms our value regexes miss).
    if let Some(m) = SEASON_WORD_RE.find(low) {
        cut = cut.min(m.start());
    }
    // Also stop at S01E01 / Сезон markers even if not matched by the above.
    if let Some(m) = EPISODE_SXXEYY_RE.find(low) {
        cut = cut.min(m.start());
    }
    if let Some(m) = SEASON_S_RE.find(low) {
        // Only when it looks like an explicit season token followed by E or
        // separated by a title delimiter; avoid cutting "S.T.A.L.K.E.R." style
        // names that do not contain a digit (the regex already requires one).
        cut = cut.min(m.start());
    }
    if let Some(m) = TECH_CUT_RE.find(low) {
        cut = cut.min(m.start());
    }

    let head = &raw[..cut];
    let head = strip_groups(head);
    let mut names: Vec<String> = Vec::new();
    for part in head.split('/') {
        let mut name = trim_punctuation(&collapse_spaces(part));
        if name.is_empty() {
            continue;
        }
        // Remove a trailing "(...)" leftover in case of unbalanced input.
        let low_name = lower_ru(&name);
        if SEASON_WORD_RE.is_match(&low_name) {
            // A chunk that still contains season/episode metadata is not a name.
            if let Some(m) = SEASON_WORD_RE.find(&low_name) {
                name = trim_punctuation(&collapse_spaces(&name[..m.start()]));
            }
        }
        if name.is_empty() || name.chars().all(|c| c.is_ascii_digit() || c.is_whitespace()) {
            continue;
        }
        let normalized = normalize_name(&name);
        if normalized.len() < 2 {
            continue;
        }
        if names.iter().any(|n| normalize_name(n) == normalized) {
            continue;
        }
        names.push(name);
        if names.len() >= 6 {
            break;
        }
    }
    if names.is_empty() {
        // Fallback: strip all groups and take the first readable piece.
        let stripped = trim_punctuation(&collapse_spaces(&strip_groups(raw)));
        let fallback = stripped
            .split('/')
            .next()
            .map(|s| trim_punctuation(&collapse_spaces(s)))
            .unwrap_or_default();
        if !fallback.is_empty() {
            names.push(if fallback.chars().count() > 120 {
                fallback.chars().take(117).collect::<String>() + "..."
            } else {
                fallback
            });
        }
    }
    names
}

fn extract_director(raw: &str, groups: &[GroupSpan], metadata: Option<&GroupSpan>) -> Option<String> {
    let meta_start = metadata.map(|m| m.start).unwrap_or(raw.len());
    for g in groups {
        if g.delimiter != '(' || g.start >= meta_start {
            continue;
        }
        let content = collapse_spaces(&normalize_dashes(&g.content));
        if content.is_empty() {
            continue;
        }
        let low = content.to_lowercase().replace('ё', "е");
        if SEASON_WORD_RE.is_match(&low) {
            continue;
        }
        if YEAR_RE.is_match(&content) && content.chars().all(|c| c.is_ascii_digit() || c == '-' || c.is_whitespace()) {
            continue;
        }
        if looks_technical(&content) {
            continue;
        }
        // Parenthetical that is purely a season/year marker or codec/voice tag.
        return Some(content);
    }
    None
}

fn extract_translations(low: &str, raw: &str, metadata_end: Option<usize>) -> (Vec<String>, Vec<String>, String) {
    let mut translations: Vec<String> = Vec::new();
    for cap in TRANS_DUB_RE.captures_iter(low) {
        let token = cap
            .get(1)
            .map(|m| m.as_str().to_ascii_uppercase())
            .unwrap_or_default();
        if !token.is_empty() && !translations.contains(&token) {
            translations.push(token);
        }
    }
    for cap in TRANS_SUB_RE.captures_iter(low) {
        if let Some(lang) = cap.get(1) {
            let lang = lang.as_str();
            let pretty = match lang {
                "rus" => "Rus",
                "eng" => "Eng",
                "ukr" => "Ukr",
                "fra" => "Fra",
                "ger" => "Ger",
                "spa" => "Spa",
                "ita" => "Ita",
                "jpn" => "Jpn",
                other => other,
            };
            let label = format!("Sub {pretty}");
            if !translations.contains(&label) {
                translations.push(label);
            }
        }
    }
    if TRANS_SUB_ONLY_RE.is_match(low) && !translations.iter().any(|t| t.starts_with("Sub")) {
        translations.push("Sub".into());
    }
    if TRANS_ORIGINAL_RE.is_match(low) && !translations.contains(&"Original".to_string()) {
        translations.push("Original".into());
    }
    for cap in TRANS_RU_RE.captures_iter(low) {
        if let Some(m) = cap.get(1) {
            let token = m.as_str().to_string();
            let exists = translations.iter().any(|t| t.to_lowercase() == token);
            if !exists {
                translations.push(token);
            }
        }
    }

    let mut studios: Vec<String> = Vec::new();
    for cap in STUDIO_RE.captures_iter(raw) {
        if let Some(studio) = cap.get(2) {
            let studio = collapse_spaces(studio.as_str());
            if !studio.is_empty() && !studios.iter().any(|s| s.eq_ignore_ascii_case(&studio)) {
                studios.push(studio);
            }
        }
    }

    let translation_text = match metadata_end {
        Some(end) if end < raw.len() => collapse_spaces(raw[end..].trim()),
        _ => String::new(),
    };
    let translation_text: String = if translation_text.chars().count() > 300 {
        translation_text.chars().take(300).collect()
    } else {
        translation_text
    };
    (translations, studios, translation_text)
}

fn parse_metadata(
    metadata: Option<&GroupSpan>,
) -> (Option<u16>, Option<String>, Vec<String>, Vec<String>) {
    let mut tags = Vec::new();
    let Some(meta) = metadata else {
        return (None, None, Vec::new(), tags);
    };
    let parts = split_top_level_commas(&meta.content);
    let mut year = None;
    let mut rest: Vec<String> = Vec::new();
    for (idx, part) in parts.iter().enumerate() {
        if idx == 0 {
            if let Some(m) = YEAR_RE.find(part) {
                year = m.as_str().parse::<u16>().ok();
            }
            let remainder = YEAR_RE.replace(part, "").to_string();
            let remainder = trim_punctuation(&collapse_spaces(&remainder));
            if !remainder.is_empty() {
                rest.push(remainder);
            }
        } else if !part.trim().is_empty() {
            rest.push(part.trim().to_string());
        }
    }
    let mut country = None;
    let mut genres = Vec::new();
    for part in rest {
        if country.is_none() && looks_like_country(&part) {
            country = Some(part);
            continue;
        }
        if looks_technical(&part) {
            continue;
        }
        if !genres.iter().any(|g: &String| g.eq_ignore_ascii_case(&part)) {
            genres.push(part);
        }
    }
    if let Some(c) = &country {
        let _ = c;
    }
    if year.is_none() {
        // fall through: caller parses year from raw tail if needed
    }
    tags.clear();
    (year, country, genres, tags)
}

/// Parse a release title into structured fields.
pub fn parse_title(raw_title: &str) -> ParsedTitle {
    let raw = collapse_spaces(&normalize_dashes(raw_title.trim()));
    if raw.is_empty() {
        return ParsedTitle::default();
    }
    let low = lower_ru(&raw);
    let groups = find_groups_nested(&raw);
    let metadata = find_metadata_group(&groups);

    let (seasons, episodes, total_episodes, is_complete) = {
        let seasons = extract_seasons(&raw, &low);
        let (episodes, total, complete) = extract_episodes(&raw, &low, &seasons);
        let explicit_complete = low.contains("полностью")
            || low.contains("полный сезон")
            || low.contains("весь сезон")
            || low.contains("все серии")
            || low.contains("сезон целиком");
        (seasons, episodes, total, complete || explicit_complete)
    };

    let names = extract_names(&raw, &low, &groups, metadata);
    let primary_name = names.first().cloned().unwrap_or_default();

    let mut year = parse_metadata(metadata).0;
    if year.is_none() {
        // Try a parenthesized/bracketed year group first, then fall back to
        // the last year-looking token in the title.
        for g in &groups {
            if g.delimiter == '(' && g.content.trim().len() == 4 {
                if let Ok(y) = g.content.trim().parse::<u16>() {
                    if (1900..=2099).contains(&y) {
                        year = Some(y);
                        break;
                    }
                }
            }
        }
    }
    if year.is_none() {
        let years: Vec<u16> = YEAR_RE
            .find_iter(&raw)
            .filter_map(|m| m.as_str().parse::<u16>().ok())
            .filter(|y| (1900..=2099).contains(y))
            .collect();
        year = years.last().copied();
    }

    let (_y2, country, genres, _tags) = parse_metadata(metadata);
    let director = extract_director(&raw, &groups, metadata);

    // Misc bracket tags (excluding the metadata block).
    let mut tags: Vec<String> = Vec::new();
    for g in &groups {
        if g.delimiter != '[' {
            continue;
        }
        if metadata.is_some_and(|m| m.start == g.start && m.end == g.end) {
            continue;
        }
        let content = collapse_spaces(&g.content);
        if !content.is_empty() && !tags.iter().any(|t| t == &content) {
            tags.push(content);
        }
    }
    // Parentheses after metadata contain voice studios, not director; already
    // captured in translation extraction.

    let resolution = extract_resolution(&low);
    let source = extract_source(&low);
    let quality = match (&source, &resolution) {
        (Some(s), Some(r)) => Some(format!("{s} {r}")),
        (Some(s), None) => Some(s.clone()),
        (None, Some(r)) => Some(r.clone()),
        (None, None) => None,
    };
    let codec = extract_codec(&low);
    let hdr = extract_hdr(&low);
    let (translations, studios, translation_text) =
        extract_translations(&low, &raw, metadata.map(|m| m.end));

    let season_keyword = low.contains("сезон")
        || low.contains("серии")
        || SEASON_WORD_RE.is_match(&low)
        || EPISODE_SXXEYY_RE.is_match(&low)
        || EPISODE_XXYY_RE.is_match(&low);
    let is_series = !seasons.is_empty()
        || !episodes.is_empty()
        || total_episodes.is_some()
        || season_keyword
        || contains_ascii_tag(&tags, "tv");

    let season_pack = !seasons.is_empty()
        && episodes.is_empty()
        && total_episodes.is_none()
        && (low.contains("полностью")
            || low.contains("полный")
            || low.contains("весь сезон")
            || low.contains("сезон целиком")
            || low.contains("полный сезон"));

    ParsedTitle {
        raw,
        names,
        primary_name,
        year,
        seasons,
        episodes,
        total_episodes,
        is_complete,
        season_pack,
        is_series,
        quality,
        resolution,
        source,
        codec,
        hdr,
        translations,
        studios,
        translation_text,
        country,
        genres,
        director,
        tags,
    }
}

fn contains_ascii_tag(tags: &[String], needle: &str) -> bool {
    let needle = needle.to_ascii_lowercase();
    tags.iter().any(|t| {
        let low = t.to_ascii_lowercase();
        low == needle || low.starts_with(&format!("{needle}+")) || low.starts_with(&format!("{needle}-"))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn summary(title: &str) -> ParsedTitle {
        parse_title(title)
    }

    #[test]
    fn parses_series_with_season_and_episode_range() {
        let p = summary("Терапия / Shrinking / Сезон: 1 / серии: 1-2 из 10 (Джеймс Понсольдт) [2023, США, комедия, WEB-DLRip] Dub (Iyuno-SDI Group) + Original + Sub Rus");
        assert_eq!(p.names, vec!["Терапия", "Shrinking"]);
        assert_eq!(p.primary_name, "Терапия");
        assert_eq!(p.year, Some(2023));
        assert_eq!(p.seasons, vec![1]);
        assert_eq!(p.episodes, vec![EpisodeRange::new(1, 2)]);
        assert_eq!(p.total_episodes, Some(10));
        assert!(!p.is_complete);
        assert!(p.is_series);
        assert_eq!(p.quality.as_deref(), Some("WEB-DL"), "quality: {:?}", p.quality);
        assert_eq!(p.resolution, None);
        assert_eq!(p.source.as_deref(), Some("WEB-DL"));
        assert_eq!(p.country.as_deref(), Some("США"));
        assert!(p.genres.contains(&"комедия".to_string()));
        assert_eq!(p.director.as_deref(), Some("Джеймс Понсольдт"));
        assert!(p.translations.contains(&"DUB".to_string()));
        assert!(p.translations.contains(&"Original".to_string()));
        assert!(p.translations.contains(&"Sub Rus".to_string()));
        assert!(p.studios.contains(&"Iyuno-SDI Group".to_string()));
    }

    #[test]
    fn parses_series_with_unknown_total_and_season_range() {
        let p = summary("Красный яр / Сезон: 1-8 (Михаил Вассербаум) [2022, детектив, WEBRip-AVC]");
        assert_eq!(p.seasons, vec![1, 2, 3, 4, 5, 6, 7, 8]);
        assert!(p.episodes.is_empty());
        assert_eq!(p.total_episodes, None);
        assert_eq!(p.year, Some(2022));
        assert_eq!(p.quality.as_deref(), Some("WEBRip"));
        assert_eq!(p.source.as_deref(), Some("WEBRip"));
        assert_eq!(p.director.as_deref(), Some("Михаил Вассербаум"));
        assert_eq!(p.names, vec!["Красный яр"]);
    }

    #[test]
    fn parses_russian_episode_keywords() {
        let p = summary("Просто Михалыч / Эпизод: 1-5 из ХХ (Евгений Корчагин) [2022, комедия, WEBRip 720p]");
        assert_eq!(p.episodes, vec![EpisodeRange::new(1, 5)]);
        assert_eq!(p.total_episodes, None);
        assert_eq!(p.resolution.as_deref(), Some("720p"));
        assert_eq!(p.quality.as_deref(), Some("WEBRip 720p"));
        assert!(!p.is_complete);
        let p2 = summary("Открывай, полиция! / Выпуски: 1,2 (Сергей Гинзбург) [2022, комедия, WEBRip]");
        assert_eq!(p2.episodes, vec![EpisodeRange::new(1, 2)]);
        assert_eq!(p2.names, vec!["Открывай, полиция!"]);
    }

    #[test]
    fn parses_english_episode_markers_and_total() {
        let p = summary("Some Show S02E03-E05 [2024, WEB-DL 1080p] MVO (LostFilm) + Sub Eng");
        assert_eq!(p.seasons, vec![2]);
        assert_eq!(p.episodes, vec![EpisodeRange::new(3, 5)]);
        assert_eq!(p.quality.as_deref(), Some("WEB-DL 1080p"));
        assert!(p.names.contains(&"Some Show".to_string()));
        assert_eq!(p.names, vec!["Some Show"]);
        assert!(p.translations.contains(&"MVO".to_string()));
        assert!(p.translations.contains(&"Sub Eng".to_string()));
        assert!(p.studios.contains(&"LostFilm".to_string()));
    }

    #[test]
    fn parses_anime_bracket_and_complete_season() {
        let p = summary("Стать любимой собачкой / Inu ni Nattara Suki na Hito ni Hirowareta / My Life as Inukai-san's Dog [TV+Special] [12+2 из 12+2] [JAP+Sub] [2023, комедия, этти, BDRip] [1080p]");
        assert_eq!(p.seasons, Vec::<u32>::new());
        assert_eq!(p.episodes, vec![EpisodeRange::new(1, 12)]);
        assert_eq!(p.total_episodes, Some(12));
        assert!(p.is_complete);
        assert!(p.is_series);
        assert_eq!(p.year, Some(2023));
        assert_eq!(p.source.as_deref(), Some("BDRip"));
        assert_eq!(p.resolution.as_deref(), Some("1080p"));
        assert!(p.tags.iter().any(|t| t.starts_with("TV")));
        assert!(p.names.iter().any(|n| n.contains("Inukai")));
        assert_eq!(p.names[0], "Стать любимой собачкой");
    }

    #[test]
    fn parses_movie_title_with_director_and_translations() {
        let p = summary("Ирландец / The Irishman (Мартин Скорсезе / Martin Scorsese) [2019, США, криминал, драма, биография, WEB-DL 1080p] Dub (Пифагор) + MVO (Jaskier) + AVO (Юрий Сербин) + Sub Rus, Eng + Original Eng");
        assert_eq!(p.names, vec!["Ирландец", "The Irishman"]);
        assert_eq!(p.year, Some(2019));
        assert_eq!(p.quality.as_deref(), Some("WEB-DL 1080p"));
        assert_eq!(p.director.as_deref(), Some("Мартин Скорсезе / Martin Scorsese"));
        assert_eq!(p.country.as_deref(), Some("США"));
        assert!(p.genres.contains(&"криминал".to_string()));
        assert!(!p.is_series);
        assert!(p.seasons.is_empty());
        assert!(p.episodes.is_empty());
        assert!(p.translations.contains(&"DUB".to_string()));
        assert!(p.translations.contains(&"MVO".to_string()));
        assert!(p.translations.contains(&"AVO".to_string()));
        assert!(p.translations.contains(&"Sub Rus".to_string()));
        assert!(p.studios.contains(&"Пифагор".to_string()));
        assert!(p.studios.contains(&"Jaskier".to_string()));
        assert!(p.studios.contains(&"Юрий Сербин".to_string()));
        assert!(p.translation_text.contains("Dub (Пифагор)"));
    }

    #[test]
    fn parses_full_season_pack() {
        let p = summary("Название / Original / Сезон: 2 (сезон полностью) (Режиссёр) [2024, Россия, драма, WEBRip 1080p] MVO");
        assert_eq!(p.seasons, vec![2]);
        assert!(p.episodes.is_empty());
        assert!(p.season_pack);
        assert!(p.is_series);
        assert_eq!(p.total_episodes, None);
        assert!(p.names.contains(&"Название".to_string()));
        assert!(p.names.contains(&"Original".to_string()));
    }

    #[test]
    fn parses_multiple_episode_ranges_and_lists() {
        let p = summary("Шоу / Сезон: 3 / Серии: 1-2, 4-5 из 10 [2024, WEB-DL] MVO");
        assert_eq!(p.episodes, vec![EpisodeRange::new(1, 2), EpisodeRange::new(4, 5)]);
        assert_eq!(p.total_episodes, Some(10));
        assert_eq!(p.seasons, vec![3]);
    }

    #[test]
    fn extract_quality_variants() {
        let p = summary("Фильм [2024, WEBRip 2160p HDR10 HEVC]");
        assert_eq!(p.resolution.as_deref(), Some("2160p"));
        assert_eq!(p.source.as_deref(), Some("WEBRip"));
        assert_eq!(p.quality.as_deref(), Some("WEBRip 2160p"));
        assert_eq!(p.hdr.as_deref(), Some("HDR10"));
        assert_eq!(p.codec.as_deref(), Some("HEVC"));

        let p2 = summary("Фильм [2020, BDRip 720p x264]");
        assert_eq!(p2.quality.as_deref(), Some("BDRip 720p"));
        assert_eq!(p2.codec.as_deref(), Some("H.264"));

        let p3 = summary("Фильм [2015, DVDRip]");
        assert_eq!(p3.source.as_deref(), Some("DVDRip"));
        assert_eq!(p3.resolution, None);
    }

    #[test]
    fn parses_year_range_and_no_metadata() {
        let p = summary("Название / Original (2021) WEB-DL 1080p");
        assert_eq!(p.year, Some(2021));
        assert_eq!(p.names, vec!["Название", "Original"]);
        let p2 = summary("Фильм 2001: Космическая одиссея [1968, Великобритания, США, фантастика, BDRip 1080p]");
        assert_eq!(p2.year, Some(1968));
        assert_eq!(p2.names, vec!["Фильм 2001: Космическая одиссея"]);
    }

    #[test]
    fn parses_additional_rutracker_patterns() {
        let p = summary("Новичок / Новобранец / The Rookie / сезон: 5 / Серии: 1-14 из ?? (Майкл Гои, Билл Роу) [2022, США, боевик, драма, криминал, WEB-DLRip] MVO (LostFilm) + Original");
        assert_eq!(p.names, vec!["Новичок", "Новобранец", "The Rookie"]);
        assert_eq!(p.seasons, vec![5]);
        assert_eq!(p.episodes, vec![EpisodeRange::new(1, 14)]);
        assert_eq!(p.total_episodes, None);
        assert_eq!(p.quality.as_deref(), Some("WEB-DL"));
        assert_eq!(p.studios, vec!["LostFilm"]);

        let p2 = summary("Шоу / Название (сезон 1) / 1-4 серии [2024, WEBRip 1080p]");
        assert_eq!(p2.seasons, vec![1]);
        assert_eq!(p2.episodes, vec![EpisodeRange::new(1, 4)]);
        assert_eq!(p2.names, vec!["Шоу", "Название"]);

        let p3 = summary("Аниме / [TV] [01-12 из 12] [1080p] [HEVC]");
        assert_eq!(p3.episodes, vec![EpisodeRange::new(1, 12)]);
        assert_eq!(p3.total_episodes, Some(12));
        assert!(p3.is_complete);
        assert!(p3.is_series);
        assert_eq!(p3.names, vec!["Аниме"]);
        assert_eq!(p3.codec.as_deref(), Some("HEVC"));
    }

    #[test]
    fn episode_numbers_expand_and_cap() {
        let p = summary("Шоу / Сезон: 1 / Серии: 1-3 из 10");
        assert_eq!(p.episode_numbers(), vec![1, 2, 3]);
        assert_eq!(p.max_episode(), Some(3));
    }

    #[test]
    fn normalizes_names() {
        assert_eq!(normalize_name("Терапия / Shrinking"), "терапия shrinking");
        assert_eq!(normalize_name("Ёжик  и  Медвежонок!"), "ежик и медвежонок");
        assert_eq!(normalize_name("  The  Rookie "), "the rookie");
    }
}
