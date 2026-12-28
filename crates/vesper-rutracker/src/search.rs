//! URL building and HTML parsing for RuTracker's `tracker.php` search page.

use std::sync::LazyLock;

use chrono::{NaiveDate, TimeZone, Utc};
use encoding_rs::WINDOWS_1251;
use regex::Regex;
use scraper::{ElementRef, Html, Selector};

use crate::forums::{classify_forum, forum_ids_for_category, normalize_category};
use crate::models::{normalize_base_url, ParsedSearchPage, Release, DEFAULT_BASE_URL, PAGE_SIZE};
use crate::title::parse_title;

/// Percent-encode a query string using Windows-1251 bytes, which is the
/// encoding RuTracker's search form uses for `nm` even though pages are now
/// rendered as UTF-8 after decoding.
pub fn cp1251_percent_encode(input: &str) -> String {
    let mut out = String::new();
    for ch in input.chars() {
        if ch.is_ascii() {
            let b = ch as u8;
            if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
                out.push(ch);
            } else {
                out.push_str(&format!("%{b:02X}"));
            }
            continue;
        }
        let mut buf = [0u8; 4];
        let encoded = ch.encode_utf8(&mut buf);
        let (bytes, _, had_errors) = WINDOWS_1251.encode(encoded);
        if had_errors || bytes.is_empty() {
            out.push_str("%3F");
            continue;
        }
        for b in bytes.iter() {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Build a `tracker.php` search URL.
///
/// `sort` is an optional `(o, s)` pair (`o` = sort field: 1 registered,
/// 2 title, 4 downloads, 7 size, 8 last message, 10 seeds, 11 leechers;
/// `s` = 1 asc / 2 desc).
pub fn build_search_url(
    base_url: &str,
    query: &str,
    category: Option<&str>,
    page: u32,
    sort: Option<(&str, &str)>,
    time_days: Option<&str>,
) -> String {
    let origin = normalize_base_url(base_url).unwrap_or_else(|| DEFAULT_BASE_URL.to_string());
    let category = normalize_category(category);
    let mut parts: Vec<String> = Vec::new();
    let trimmed = query.trim();
    if !trimmed.is_empty() {
        parts.push(format!("nm={}", cp1251_percent_encode(trimmed)));
    }
    let forum_ids = forum_ids_for_category(category);
    if !forum_ids.is_empty() {
        let joined = forum_ids
            .iter()
            .map(|id| id.to_string())
            .collect::<Vec<_>>()
            .join(",");
        parts.push(format!("f={joined}"));
    }
    if let Some((o, s)) = sort {
        parts.push(format!("o={o}&s={s}"));
    }
    if let Some(tm) = time_days {
        if !tm.is_empty() && tm != "-1" {
            parts.push(format!("tm={tm}"));
        }
    }
    let page = page.max(1);
    if page > 1 {
        parts.push(format!("start={}", (page - 1) * PAGE_SIZE));
    }
    format!("{origin}/forum/tracker.php?{}", parts.join("&"))
}

/// URL for checking tracking updates: newest registered releases first.
pub fn build_tracking_search_url(base_url: &str, query: &str) -> String {
    build_search_url(base_url, query, Some("all"), 1, Some(("1", "2")), None)
}

/// Period used by the "Популярные новинки" filter, in days.
pub const POPULAR_NEW_DAYS: u32 = 7;

fn month_from_token(token: &str) -> Option<u32> {
    let low = token.to_lowercase();
    let value = if low.starts_with("янв") || low.starts_with("jan") {
        1
    } else if low.starts_with("фев") || low.starts_with("feb") {
        2
    } else if low.starts_with("мар") || low.starts_with("mar") {
        3
    } else if low.starts_with("апр") || low.starts_with("apr") {
        4
    } else if low.starts_with("май") || low.starts_with("мая") || low.starts_with("may") {
        5
    } else if low.starts_with("июн") || low.starts_with("jun") {
        6
    } else if low.starts_with("июл") || low.starts_with("jul") {
        7
    } else if low.starts_with("авг") || low.starts_with("aug") {
        8
    } else if low.starts_with("сен") || low.starts_with("sep") {
        9
    } else if low.starts_with("окт") || low.starts_with("oct") {
        10
    } else if low.starts_with("ноя") || low.starts_with("nov") {
        11
    } else if low.starts_with("дек") || low.starts_with("dec") {
        12
    } else {
        return None;
    };
    Some(value)
}

/// Parse RuTracker's short date strings like `19-Дек-26` / `25 Ноя 24` into a
/// unix timestamp (UTC midnight). Used when a row has no `data-ts_text` attr.
pub fn parse_registered_timestamp(text: &str, now_ts: i64) -> Option<i64> {
    let low = text.to_lowercase();
    if low.contains("сегодня") || low.contains("today") {
        return Some(now_ts);
    }
    if low.contains("вчера") || low.contains("yesterday") {
        return Some(now_ts - 86_400);
    }
    static DATE_RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(\d{1,2})[\s.\-]+([\p{L}]{3,})[\s.\-]+(\d{2,4})").unwrap());
    let caps = DATE_RE.captures(&low)?;
    let day: u32 = caps.get(1)?.as_str().parse().ok()?;
    let month = month_from_token(caps.get(2)?.as_str())?;
    let raw_year = caps.get(3)?.as_str();
    let year_parsed: i32 = raw_year.parse().ok()?;
    let year = if raw_year.len() <= 2 {
        if year_parsed < 70 {
            2000 + year_parsed
        } else {
            1900 + year_parsed
        }
    } else {
        year_parsed
    };
    let date = NaiveDate::from_ymd_opt(year, month, day)?;
    let datetime = date.and_hms_opt(0, 0, 0)?;
    Some(Utc.from_utc_datetime(&datetime).timestamp())
}

/// Canonical quality-filter key: `any`, `2160p`, `1080p`, `720p` or `sd`.
pub fn normalize_quality(raw: Option<&str>) -> &'static str {
    let value = raw.unwrap_or("").trim().to_ascii_lowercase();
    match value.as_str() {
        "" | "any" | "all" => "any",
        "2160p" | "4k" | "uhd" => "2160p",
        "1080p" | "1080" | "1080i" => "1080p",
        "720p" | "720" => "720p",
        "sd" | "480p" | "576p" => "sd",
        _ => "any",
    }
}

pub fn matches_quality(release: &Release, quality: &str) -> bool {
    let resolution = release.parsed.resolution.as_deref();
    match normalize_quality(Some(quality)) {
        "2160p" => resolution == Some("2160p"),
        "1080p" => matches!(resolution, Some("1080p") | Some("1080i")),
        "720p" => resolution == Some("720p"),
        "sd" => {
            matches!(resolution, Some("576p") | Some("480p"))
                || (resolution.is_none()
                    && matches!(
                        release.parsed.source.as_deref(),
                        Some("DVDRip")
                            | Some("DVD")
                            | Some("SATRip")
                            | Some("DVB")
                            | Some("Rip")
                            | Some("HDTV")
                            | Some("TS")
                            | Some("CAM")
                    ))
        }
        _ => true,
    }
}

/// Canonical listing mode: `default`, `newest`, `popular_new` or `popular_all`.
pub fn normalize_mode(raw: Option<&str>) -> &'static str {
    let value = raw.unwrap_or("").trim().to_ascii_lowercase();
    match value.as_str() {
        "newest" | "new" | "fresh" => "newest",
        "popular_new" | "popular-new" | "popularnew" => "popular_new",
        "popular_all" | "popular-all" | "popularall" | "popular" => "popular_all",
        _ => "default",
    }
}

/// Apply client-side quality/period filters and popularity ordering.
///
/// * `popular_new` keeps only releases registered during the last
///   [`POPULAR_NEW_DAYS`] days and orders them by downloads.
/// * `popular_all` orders by downloads across all time.
/// * `default`/`newest` preserve RuTracker's ordering.
pub fn apply_listing_filters(
    items: &mut Vec<Release>,
    quality: Option<&str>,
    mode: &str,
    now_ts: i64,
) {
    let quality = normalize_quality(quality);
    if quality != "any" {
        items.retain(|release| matches_quality(release, quality));
    }
    let mode = normalize_mode(Some(mode));
    if mode == "popular_new" {
        let cutoff = now_ts - POPULAR_NEW_DAYS as i64 * 86_400;
        items.retain(|release| {
            release
                .registered_at
                .map(|ts| ts >= cutoff)
                .unwrap_or(false)
        });
        items.sort_by(|a, b| {
            b.downloads
                .cmp(&a.downloads)
                .then_with(|| b.seeds.cmp(&a.seeds))
                .then_with(|| b.registered_at.cmp(&a.registered_at))
        });
    } else if mode == "popular_all" {
        items.sort_by(|a, b| {
            b.downloads
                .cmp(&a.downloads)
                .then_with(|| b.seeds.cmp(&a.seeds))
        });
    }
}

fn selector(css: &str) -> Selector {
    Selector::parse(css).unwrap_or_else(|e| panic!("invalid selector {css}: {e}"))
}

fn text_of(el: ElementRef<'_>) -> String {
    let joined = el.text().collect::<Vec<_>>().join(" ");
    joined.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn attr(el: ElementRef<'_>, name: &str) -> Option<String> {
    el.value().attr(name).map(|s| s.trim().to_string())
}

fn parse_u64_digits(raw: &str) -> u64 {
    let digits: String = raw.chars().filter(|c| c.is_ascii_digit()).collect();
    digits.parse::<u64>().unwrap_or(0)
}

fn parse_i64_digits(raw: &str) -> i64 {
    let cleaned: String = raw
        .chars()
        .filter(|c| c.is_ascii_digit() || *c == '-')
        .collect();
    cleaned.parse::<i64>().unwrap_or(0)
}

fn parse_size_text(raw: &str) -> u64 {
    let low = raw.to_lowercase().replace(',', ".");
    let re = Regex::new(r"(\d+(?:\.\d+)?)\s*(tb|gb|mb|kb|b)").unwrap();
    if let Some(cap) = re.captures(&low) {
        let value = cap
            .get(1)
            .and_then(|m| m.as_str().parse::<f64>().ok())
            .unwrap_or(0.0);
        let mult = match cap.get(2).map(|m| m.as_str()) {
            Some("tb") => 1024.0 * 1024.0 * 1024.0 * 1024.0,
            Some("gb") => 1024.0 * 1024.0 * 1024.0,
            Some("mb") => 1024.0 * 1024.0,
            Some("kb") => 1024.0,
            _ => 1.0,
        };
        return (value * mult) as u64;
    }
    parse_u64_digits(raw)
}

fn parse_topic_id(row: ElementRef<'_>, link: ElementRef<'_>, href: &str) -> Option<String> {
    if let Some(id) = attr(row, "data-topic_id").or_else(|| attr(row, "data-topic-id")) {
        if !id.is_empty() {
            return Some(id);
        }
    }
    if let Some(id) = attr(link, "data-topic_id").or_else(|| attr(link, "data-topic-id")) {
        if !id.is_empty() {
            return Some(id);
        }
    }
    static RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[?&]t=(\d+)").unwrap());
    RE.captures(href).and_then(|c| c.get(1)).map(|m| m.as_str().to_string())
}

fn parse_forum_id(href: &str) -> Option<u32> {
    static RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[?&]f=(\d+)").unwrap());
    RE.captures(href)
        .and_then(|c| c.get(1))
        .and_then(|m| m.as_str().parse::<u32>().ok())
}

fn parse_release_row(row: ElementRef<'_>) -> Option<Release> {
    let title_link = row
        .select(&selector("a.tLink"))
        .next()
        .or_else(|| row.select(&selector("a[href*='viewtopic.php?t=']")).next())?;
    let title = text_of(title_link);
    if title.is_empty() {
        return None;
    }
    let href = attr(title_link, "href").unwrap_or_default();
    let topic_id = parse_topic_id(row, title_link, &href)?;

    let forum_link = row
        .select(&selector("td.f-name-col a, td.f-name a, a[href*='viewforum.php?f=']"))
        .next();
    let forum_name = forum_link.map(text_of).unwrap_or_default();
    let forum_href = forum_link.and_then(|l| attr(l, "href")).unwrap_or_default();
    let forum_id = parse_forum_id(&forum_href);

    let author = row
        .select(&selector("td.u-name-col a, td.u-name a, a[href*='profile.php?u=']"))
        .next()
        .map(text_of)
        .unwrap_or_default();

    let size_cell = row.select(&selector("td.tor-size")).next();
    let size_bytes = size_cell
        .and_then(|c| attr(c, "data-ts_text"))
        .and_then(|v| {
            let n = parse_u64_digits(&v);
            if n > 0 {
                Some(n)
            } else {
                None
            }
        })
        .or_else(|| {
            size_cell
                .and_then(|c| c.select(&selector("u")).next())
                .map(|u| parse_u64_digits(&text_of(u)))
                .filter(|v| *v > 0)
        })
        .unwrap_or(0);
    let size_text = size_cell
        .and_then(|c| {
            c.select(&selector("a.tr-dl, a[href*='dl.php']"))
                .next()
                .map(text_of)
        })
        .map(|t| {
            t.trim_start_matches(|ch: char| !ch.is_ascii_digit())
                .trim()
                .to_string()
        })
        .filter(|t| !t.is_empty())
        .or_else(|| {
            size_cell.map(|c| {
                let cell_text = text_of(c);
                let u_text = c.select(&selector("u")).next().map(text_of).unwrap_or_default();
                let without_bytes = if !u_text.is_empty() {
                    cell_text.replace(&u_text, " ")
                } else {
                    cell_text
                };
                without_bytes
                    .trim_start_matches(|ch: char| !ch.is_ascii_digit())
                    .trim()
                    .to_string()
            })
        })
        .filter(|t| !t.is_empty())
        .map(|t| {
            t.trim_matches(|ch: char| !ch.is_alphanumeric() && ch != '.' && ch != ',')
                .to_string()
        })
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| {
            if size_bytes > 0 {
                format!("{size_bytes} B")
            } else {
                String::new()
            }
        });
    let size_bytes = if size_bytes == 0 {
        parse_size_text(&size_text)
    } else {
        size_bytes
    };

    let dl_link = row
        .select(&selector("td.tor-size a.tr-dl, a[href*='dl.php?t=']"))
        .next();
    let download_href = dl_link.and_then(|l| attr(l, "href"));
    let approved = if let Some(cell) = row.select(&selector("td.t-ico, td.tor-type")).next() {
        let joint = format!("{} {}", attr(cell, "title").unwrap_or_default(), text_of(cell));
        let has_img = cell
            .select(&selector("img"))
            .next()
            .map(|img| {
                format!(
                    "{} {}",
                    attr(img, "alt").unwrap_or_default(),
                    attr(img, "src").unwrap_or_default()
                )
            })
            .unwrap_or_default()
            .to_lowercase();
        !(joint.contains("не проверено") || has_img.contains("not_approved"))
    } else {
        true
    };

    let seed_cell = row
        .select(&selector("b.seedmed, td.seedmed b, td.peers b, td.seedmed"))
        .next();
    let seeds = seed_cell
        .map(|c| parse_i64_digits(&text_of(c)).max(0) as u32)
        .unwrap_or(0);
    let leech_cell = row
        .select(&selector("td.leechmed, b.leechmed"))
        .next();
    let leechers = leech_cell
        .map(|c| parse_i64_digits(&text_of(c)).max(0) as u32)
        .unwrap_or(0);
    let downloads = row
        .select(&selector("td.number-format"))
        .next()
        .map(|c| parse_u64_digits(&text_of(c)) as u32)
        .unwrap_or_else(|| {
            // Fallback: the cell after the leechers cell is the downloads count.
            let cells: Vec<ElementRef<'_>> = row.select(&selector("td")).collect();
            let idx = cells
                .iter()
                .position(|c| c.value().classes().any(|cl| cl == "leechmed"));
            idx.and_then(|i| cells.get(i + 1))
                .map(|c| parse_u64_digits(&text_of(*c)) as u32)
                .unwrap_or(0)
        });

    let last_cell = row.select(&selector("td")).last();
    let registered_text = last_cell
        .map(|c| {
            let u_text = c
                .select(&selector("u"))
                .next()
                .map(text_of)
                .filter(|t| !t.is_empty() && !t.chars().all(|ch| ch.is_ascii_digit()));
            let p_text = c
                .select(&selector("p"))
                .next()
                .map(text_of)
                .filter(|t| !t.is_empty());
            let full = u_text.or(p_text).unwrap_or_else(|| text_of(c));
            if full.chars().count() > 40 {
                full.chars().take(40).collect()
            } else {
                full
            }
        })
        .unwrap_or_default();
    let registered_at = last_cell
        .and_then(|c| attr(c, "data-ts_text"))
        .and_then(|v| {
            let n = parse_i64_digits(&v);
            if n > 1_000_000_000 {
                Some(n)
            } else {
                None
            }
        })
        .or_else(|| {
            if registered_text.is_empty() {
                None
            } else {
                parse_registered_timestamp(&registered_text, Utc::now().timestamp())
            }
        });

    let parsed = parse_title(&title);
    let video_kind = classify_forum(forum_id, &parsed).to_string();

    let topic_url = format!("forum/viewtopic.php?t={topic_id}");
    let download_url = download_href
        .filter(|h| !h.is_empty())
        .map(|h| {
            if h.starts_with("http://") || h.starts_with("https://") || h.starts_with("forum/") {
                h
            } else {
                format!("forum/{}", h.trim_start_matches('/'))
            }
        })
        .unwrap_or_else(|| format!("forum/dl.php?t={topic_id}"));

    Some(Release {
        topic_id,
        title,
        topic_url,
        download_url,
        forum_id,
        forum_name,
        video_kind,
        author,
        size_bytes,
        size_text,
        seeds,
        leechers,
        downloads,
        registered_text,
        registered_at,
        approved,
        parsed,
    })
}

/// Parse the HTML of a `tracker.php` search results page.
pub fn parse_search_html(html: &str) -> ParsedSearchPage {
    let has_results_table = html.contains("id=\"tor-tbl\"") || html.contains("id='tor-tbl'");
    let has_logged_in = html.contains("logged-in-username") || html.contains("logged-in-as-uname");
    let has_login_form = html.contains("login_username") && html.contains("login_password");
    if !has_results_table && has_login_form && !has_logged_in {
        return ParsedSearchPage {
            items: Vec::new(),
            total: 0,
            has_next: false,
            login_required: true,
        };
    }

    let doc = Html::parse_document(html);
    let row_selector = selector("#tor-tbl tbody tr");
    let mut items = Vec::new();
    for row in doc.select(&row_selector) {
        if let Some(release) = parse_release_row(row) {
            items.push(release);
        }
    }

    let body_text = doc
        .root_element()
        .text()
        .collect::<Vec<_>>()
        .join(" ");
    let total = {
        static TOTAL_RE: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"Результатов\s+поиска\s*:\s*([\d\s\u{00a0}]+)").unwrap());
        TOTAL_RE
            .captures(&body_text)
            .and_then(|c| c.get(1))
            .map(|m| parse_u64_digits(m.as_str()) as u32)
            .unwrap_or_else(|| {
                if items.is_empty() {
                    0
                } else {
                    items.len() as u32
                }
            })
    };

    let has_next = doc.select(&selector("a.pg")).any(|a| {
        let text = text_of(a).to_lowercase();
        let href = attr(a, "href").unwrap_or_default();
        text.contains("след") || text.contains("next") || href.contains("start=")
    });

    ParsedSearchPage {
        items,
        total,
        has_next,
        login_required: false,
    }
}

/// Compact human size helper for tests / fallbacks.
pub fn format_size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    let mut idx = 0;
    while value >= 1024.0 && idx < UNITS.len() - 1 {
        value /= 1024.0;
        idx += 1;
    }
    if idx == 0 {
        format!("{} {}", bytes, UNITS[idx])
    } else {
        format!("{value:.2} {}", UNITS[idx])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXTURE: &str = r#"
<!DOCTYPE html>
<html><head><title>Поиск :: RuTracker.org</title></head>
<body>
<div id="logged-in-username">test-user</div>
<p class="med bold">Результатов поиска: 2 (max: 500)</p>
<table id="tor-tbl"><tbody>
<tr class="hl-tr" data-topic_id="6831723">
  <td class="tor-type"><img alt="N" src="image/gif/spacer.gif"></td>
  <td class="f-name-col"><a class="f" href="viewforum.php?f=2500">Экшены</a></td>
  <td class="t-name-col"><a class="tLink" href="viewtopic.php?t=6831723">[Action] Grand Theft Auto V (PC) [Rus/Eng] [2015]</a></td>
  <td class="u-name-col"><a href="profile.php?u=999999">releaseur</a></td>
  <td class="tor-size" data-ts_text="75497472000"><a class="tr-dl" href="dl.php?t=6831723">↓ 70.3 GB</a> <u>75497472000</u></td>
  <td class="peers"><b class="seedmed">150</b></td>
  <td class="leechmed">12</td>
  <td class="number-format">1 234</td>
  <td data-ts_text="1732500000"><p>25 Ноя 24</p><u>25 Ноя 24</u></td>
</tr>
<tr class="hl-tr" data-topic_id="7000001">
  <td class="tor-type"></td>
  <td class="f-name-col"><a class="f" href="viewforum.php?f=189">Зарубежные сериалы</a></td>
  <td class="t-name-col"><a class="tLink" href="viewtopic.php?t=7000001">Терапия / Shrinking / Сезон: 1 / серии: 1-2 из 10 (Джеймс Понсольдт) [2023, США, комедия, WEB-DLRip] Dub (Iyuno-SDI Group) + Original + Sub Rus</a></td>
  <td class="u-name-col"><a href="profile.php?u=8">uploader</a></td>
  <td class="tor-size"><a class="tr-dl" href="dl.php?t=7000001">↓ 4.2 GB</a> <u>4509715661</u></td>
  <td class="peers"><b class="seedmed">321</b></td>
  <td class="leechmed"><b class="leechmed">42</b></td>
  <td class="number-format">5 678</td>
  <td data-ts_text="1732600000"><p>26 Ноя 24</p></td>
</tr>
</tbody></table>
<span class="pg"><a class="pg" href="tracker.php?start=50">След.</a></span>
</body></html>
"#;

    #[test]
    fn builds_cp1251_encoded_search_url() {
        let url = build_search_url(
            "https://rutracker.org/",
            "Терапия",
            Some("series"),
            2,
            Some(("1", "2")),
            None,
        );
        assert!(url.starts_with("https://rutracker.org/forum/tracker.php?"));
        assert!(url.contains("nm=%D2%E5%F0%E0%EF%E8%FF"));
        assert!(url.contains("o=1&s=2"));
        assert!(url.contains("start=50"));
        assert!(url.contains("f=9%2C79") || url.contains("f=9,79"));
        let root = build_tracking_search_url("rutracker.org", "matrix");
        assert!(root.starts_with("https://rutracker.org/forum/tracker.php?nm=matrix&f="));
        assert!(root.ends_with("&o=1&s=2"));
        assert_eq!(cp1251_percent_encode("a b+"), "a%20b%2B");
    }

    #[test]
    fn parses_search_results_and_pagination() {
        let page = parse_search_html(FIXTURE);
        assert!(!page.login_required);
        assert_eq!(page.total, 2);
        assert!(page.has_next);
        assert_eq!(page.items.len(), 2);

        let first = &page.items[0];
        assert_eq!(first.topic_id, "6831723");
        assert_eq!(first.title, "[Action] Grand Theft Auto V (PC) [Rus/Eng] [2015]");
        assert_eq!(first.forum_id, Some(2500));
        assert_eq!(first.forum_name, "Экшены");
        assert_eq!(first.author, "releaseur");
        assert_eq!(first.size_bytes, 75_497_472_000);
        assert_eq!(first.size_text, "70.3 GB");
        assert_eq!(first.seeds, 150);
        assert_eq!(first.leechers, 12);
        assert_eq!(first.downloads, 1234);
        assert_eq!(first.registered_text, "25 Ноя 24");
        assert_eq!(first.registered_at, Some(1_732_500_000));
        assert_eq!(first.topic_url, "forum/viewtopic.php?t=6831723");
        assert_eq!(first.download_url, "forum/dl.php?t=6831723");
        assert_eq!(first.video_kind, "other");

        let second = &page.items[1];
        assert_eq!(second.topic_id, "7000001");
        assert_eq!(second.registered_at, Some(1_732_600_000));
        assert_eq!(second.seeds, 321);
        assert_eq!(second.leechers, 42);
        assert_eq!(second.downloads, 5678);
        assert_eq!(second.video_kind, "series");
        assert_eq!(second.parsed.seasons, vec![1]);
        assert_eq!(second.parsed.episodes, vec![crate::models::EpisodeRange::new(1, 2)]);
        assert_eq!(second.parsed.total_episodes, Some(10));
        assert_eq!(second.parsed.source.as_deref(), Some("WEB-DL"));
        assert_eq!(second.parsed.names, vec!["Терапия", "Shrinking"]);
        assert_eq!(second.size_text, "4.2 GB");
        assert_eq!(second.size_bytes, 4_509_715_661);
    }

    #[test]
    fn detects_login_page_and_empty_results() {
        let login = r#"<html><body><form id="login-form-full"><input name="login_username"><input name="login_password"></form></body></html>"#;
        let parsed = parse_search_html(login);
        assert!(parsed.login_required);
        assert!(parsed.items.is_empty());

        let empty = r#"<html><body><div id="logged-in-username">me</div><p>По вашему запросу ничего не найдено</p><table id="tor-tbl"><tbody></tbody></table></body></html>"#;
        let parsed = parse_search_html(empty);
        assert!(!parsed.login_required);
        assert_eq!(parsed.total, 0);
        assert!(parsed.items.is_empty());
        assert!(!parsed.has_next);
    }


    fn sample_release(
        id: &str,
        title: &str,
        registered_at: Option<i64>,
        downloads: u32,
        seeds: u32,
    ) -> Release {
        Release {
            topic_id: id.to_string(),
            title: title.to_string(),
            topic_url: format!("forum/viewtopic.php?t={id}"),
            download_url: format!("forum/dl.php?t={id}"),
            forum_id: Some(189),
            forum_name: "Сериалы".to_string(),
            video_kind: "series".to_string(),
            author: "author".to_string(),
            size_bytes: 1_000_000_000,
            size_text: "1 GB".to_string(),
            seeds,
            leechers: 1,
            downloads,
            registered_text: "19-Дек-26".to_string(),
            registered_at,
            approved: true,
            parsed: parse_title(title),
        }
    }

    #[test]
    fn builds_popularity_and_quality_params() {
        let url = build_search_url(
            "https://rutracker.org",
            "",
            Some("all"),
            1,
            Some(("4", "2")),
            Some("7"),
        );
        assert!(url.contains("o=4&s=2"));
        assert!(url.contains("tm=7"));
        let all_time = build_search_url(
            "https://rutracker.org",
            "Терапия",
            Some("movies"),
            3,
            Some(("4", "2")),
            None,
        );
        assert!(all_time.contains("o=4&s=2"));
        assert!(!all_time.contains("tm="));
        assert!(all_time.contains("start=100"));
        assert_eq!(normalize_quality(Some("4K")), "2160p");
        assert_eq!(normalize_quality(Some("SD")), "sd");
        assert_eq!(normalize_quality(None), "any");
        assert_eq!(normalize_mode(Some("popular-new")), "popular_new");
        assert_eq!(normalize_mode(Some("popular_all")), "popular_all");
        assert_eq!(normalize_mode(Some("newest")), "newest");
        assert_eq!(normalize_mode(None), "default");
    }

    #[test]
    fn parses_russian_registration_dates() {
        assert_eq!(
            parse_registered_timestamp("25 Ноя 24", 1_800_000_000),
            Some(1_732_492_800)
        );
        assert_eq!(
            parse_registered_timestamp("19-Дек-26", 1_800_000_000),
            Some(1_797_638_400)
        );
        assert_eq!(
            parse_registered_timestamp("вчера", 1_800_000_000),
            Some(1_799_913_600)
        );
        assert_eq!(parse_registered_timestamp("что-то", 1_800_000_000), None);
    }

    #[test]
    fn filters_quality_recent_and_sorts_popularity() {
        let now = 1_800_000_000;
        let recent = now - 2 * 86_400;
        let old = now - 30 * 86_400;
        let mut items = vec![
            sample_release("1", "Шоу / Сезон: 1 / Серии: 1 из 10 [2026, WEB-DL 1080p]", Some(recent), 10, 50),
            sample_release("2", "Шоу 4K / Сезон: 1 / Серии: 1 из 10 [2026, WEB-DL 2160p]", Some(recent), 100, 10),
            sample_release("3", "Шоу старое / Сезон: 1 / Серии: 1 из 10 [2020, WEB-DL 1080p]", Some(old), 500, 90),
            sample_release("4", "Шоу 720 / Сезон: 1 / Серии: 1 из 10 [2026, WEB-DL 720p]", Some(recent), 80, 20),
            sample_release("5", "Шоу SD / Сезон: 1 / Серии: 1 из 10 [2026, DVDRip]", Some(recent), 5, 5),
        ];

        apply_listing_filters(&mut items, Some("1080p"), "default", now);
        assert_eq!(items.len(), 2);
        assert!(items.iter().all(|r| r.parsed.resolution.as_deref() == Some("1080p")));

        let mut items = vec![
            sample_release("1", "Шоу [2026, WEB-DL 1080p]", Some(recent), 10, 50),
            sample_release("2", "Шоу [2026, WEB-DL 2160p]", Some(recent), 100, 10),
            sample_release("3", "Шоу [2020, WEB-DL 1080p]", Some(old), 500, 90),
            sample_release("4", "Шоу [2026, WEB-DL 720p]", Some(recent), 80, 20),
        ];
        apply_listing_filters(&mut items, Some("any"), "popular_new", now);
        let ids: Vec<&str> = items.iter().map(|r| r.topic_id.as_str()).collect();
        assert_eq!(ids, vec!["2", "4", "1"]);

        let mut items = vec![
            sample_release("1", "Шоу [2026, WEB-DL 1080p]", Some(recent), 10, 50),
            sample_release("2", "Шоу [2026, WEB-DL 2160p]", Some(recent), 100, 10),
            sample_release("3", "Шоу [2020, WEB-DL 1080p]", Some(old), 500, 90),
        ];
        apply_listing_filters(&mut items, None, "popular_all", now);
        let ids: Vec<&str> = items.iter().map(|r| r.topic_id.as_str()).collect();
        assert_eq!(ids, vec!["3", "2", "1"]);

        let mut items = vec![
            sample_release("1", "Шоу [2026, WEB-DL 1080p]", Some(recent), 10, 50),
            sample_release("2", "Шоу 4K [2026, WEB-DL 2160p]", Some(recent), 100, 10),
        ];
        apply_listing_filters(&mut items, Some("4k"), "popular_all", now);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].topic_id, "2");
    }

    #[test]
    fn parses_size_text() {
        assert_eq!(parse_size_text("70.3 GB"), (70.3 * 1024f64 * 1024f64 * 1024f64) as u64);
        assert_eq!(parse_size_text("1,5 GB"), (1.5 * 1024f64 * 1024f64 * 1024f64) as u64);
        assert_eq!(format_size(1024 * 1024), "1.00 MB");
    }
}
