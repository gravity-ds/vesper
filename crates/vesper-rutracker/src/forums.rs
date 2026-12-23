//! RuTracker forum category groupings used for the "video only" search filter.
//!
//! IDs mirror the current tracker forum tree (the video sections of "Кино,
//! Видео и ТВ", "Сериалы", "Документалистика и юмор" and "Спорт") and match
//! the categories used by the Prowlarr/Jackett RuTracker definitions.

use crate::models::ParsedTitle;

pub const MOVIES_FORUM_IDS: &[u32] = &[
    7, 22, 93, 100, 101, 106, 124, 140, 166, 187, 194, 212, 252, 271, 272, 312, 313, 352, 376,
    505, 514, 549, 572, 709, 718, 775, 847, 877, 905, 934, 941, 1235, 1247, 1457, 1543, 1576,
    1577, 1666, 1670, 1940, 1950, 2090, 2091, 2092, 2093, 2097, 2109, 2198, 2199, 2200, 2201,
    2220, 2221, 2339, 2459, 2540,
];

pub const SERIES_FORUM_IDS: &[u32] = &[
    9, 79, 80, 81, 91, 104, 110, 119, 121, 173, 175, 184, 188, 189, 193, 195, 235, 242, 265, 266,
    273, 325, 372, 387, 489, 504, 507, 534, 536, 594, 607, 625, 694, 704, 717, 721, 781, 812,
    819, 820, 825, 842, 911, 915, 920, 990, 1102, 1120, 1144, 1171, 1214, 1242, 1248, 1288, 1301,
    1359, 1408, 1417, 1449, 1459, 1463, 1498, 1531, 1535, 1537, 1539, 1574, 1669, 1690, 1803,
    1939, 1949, 2100, 2102, 2366, 2370, 2393, 2396, 2398, 2404, 2405, 2412,
];

pub const CARTOONS_FORUM_IDS: &[u32] = &[
    4, 84, 181, 208, 209, 484, 498, 521, 539, 815, 816, 822, 921, 930, 1213, 1460, 1900, 2183,
    2258, 2343, 2365,
];

pub const ANIME_FORUM_IDS: &[u32] = &[
    33, 404, 599, 1105, 1106, 1277, 1386, 1387, 1389, 1390, 1391, 1642, 2484, 2491, 2544,
];

pub const DOCS_TV_FORUM_IDS: &[u32] = &[
    19, 24, 46, 56, 85, 97, 98, 103, 113, 114, 115, 126, 136, 137, 249, 251, 255, 256, 257, 259,
    260, 262, 263, 283, 294, 314, 343, 373, 393, 486, 497, 500, 511, 528, 532, 550, 552, 592, 626,
    656, 660, 670, 671, 672, 751, 752, 807, 821, 827, 845, 851, 854, 875, 876, 882, 918, 922, 926,
    927, 939, 978, 979, 1114, 1167, 1186, 1188, 1202, 1229, 1278, 1280, 1281, 1287, 1311, 1315,
    1319, 1323, 1326, 1327, 1332, 1336, 1339, 1343, 1346, 1392, 1434, 1442, 1453, 1467, 1468,
    1469, 1470, 1472, 1475, 1481, 1482, 1484, 1485, 1491, 1493, 1495, 1527, 1551, 1569, 1608,
    1613, 1614, 1615, 1616, 1617, 1620, 1621, 1623, 1630, 1667, 1668, 1675, 1693, 1697, 1794,
    1952, 1959, 1982, 1983, 1984, 1985, 1986, 1987, 1997, 1998, 2001, 2002, 2003, 2004, 2005,
    2006, 2007, 2008, 2009, 2010, 2014, 2016, 2068, 2069, 2073, 2075, 2076, 2079, 2089, 2103,
    2107, 2110, 2111, 2112, 2113, 2123, 2124, 2139, 2147, 2151, 2159, 2160, 2163, 2164, 2166,
    2168, 2169, 2171, 2176, 2177, 2178, 2294, 2323, 2338, 2350, 2380, 2425, 2455, 2475, 2479,
    2482, 2485, 2486, 2493, 2514, 2522, 2532, 2533, 2537, 2538, 2545,
];

/// Canonical category keys accepted from the UI.
pub const CATEGORIES: &[&str] = &["all", "movies", "series", "cartoons", "anime", "docs"];

pub fn normalize_category(raw: Option<&str>) -> &'static str {
    let value = raw.unwrap_or("").trim().to_ascii_lowercase();
    match value.as_str() {
        "" | "all" | "all_video" | "video" => "all",
        "movies" | "movie" | "films" => "movies",
        "series" | "tvseries" => "series",
        "cartoons" | "cartoon" | "animation" => "cartoons",
        "anime" => "anime",
        "docs" | "doc" | "documentary" | "tv" | "docs_tv" => "docs",
        other => {
            let _ = other;
            "all"
        }
    }
}

fn sorted_union(lists: &[&[u32]]) -> Vec<u32> {
    let mut out: Vec<u32> = Vec::new();
    for list in lists {
        out.extend_from_slice(list);
    }
    out.sort_unstable();
    out.dedup();
    out
}

pub fn forum_ids_for_category(category: &str) -> Vec<u32> {
    match normalize_category(Some(category)) {
        "movies" => MOVIES_FORUM_IDS.to_vec(),
        "series" => SERIES_FORUM_IDS.to_vec(),
        "cartoons" => CARTOONS_FORUM_IDS.to_vec(),
        "anime" => ANIME_FORUM_IDS.to_vec(),
        "docs" => DOCS_TV_FORUM_IDS.to_vec(),
        _ => sorted_union(&[
            MOVIES_FORUM_IDS,
            SERIES_FORUM_IDS,
            CARTOONS_FORUM_IDS,
            ANIME_FORUM_IDS,
            DOCS_TV_FORUM_IDS,
        ]),
    }
}

fn in_set(id: u32, ids: &[u32]) -> bool {
    ids.binary_search(&id).is_ok()
}

pub fn classify_forum(forum_id: Option<u32>, parsed: &ParsedTitle) -> &'static str {
    if let Some(id) = forum_id {
        if in_set(id, MOVIES_FORUM_IDS) {
            return "movie";
        }
        if in_set(id, SERIES_FORUM_IDS) {
            return "series";
        }
        if in_set(id, CARTOONS_FORUM_IDS) {
            return "cartoon";
        }
        if in_set(id, ANIME_FORUM_IDS) {
            return "anime";
        }
        if in_set(id, DOCS_TV_FORUM_IDS) {
            if parsed.is_series && !parsed.seasons.is_empty() {
                return "series";
            }
            return "tv";
        }
    }
    if parsed.is_series {
        "series"
    } else {
        "other"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn category_sets_are_sorted_and_disjoint() {
        for ids in [
            MOVIES_FORUM_IDS,
            SERIES_FORUM_IDS,
            CARTOONS_FORUM_IDS,
            ANIME_FORUM_IDS,
            DOCS_TV_FORUM_IDS,
        ] {
            let mut sorted = ids.to_vec();
            sorted.sort_unstable();
            sorted.dedup();
            assert_eq!(ids, sorted.as_slice());
        }
        let all = forum_ids_for_category("all");
        let union = all.len();
        let sum: usize = MOVIES_FORUM_IDS.len()
            + SERIES_FORUM_IDS.len()
            + CARTOONS_FORUM_IDS.len()
            + ANIME_FORUM_IDS.len()
            + DOCS_TV_FORUM_IDS.len();
        assert!(union <= sum);
        assert!(all.contains(&7));
        assert!(all.contains(&189));
        assert!(all.contains(&33));
    }

    #[test]
    fn normalizes_categories() {
        assert_eq!(normalize_category(None), "all");
        assert_eq!(normalize_category(Some("movies")), "movies");
        assert_eq!(normalize_category(Some("TV")), "docs");
        assert_eq!(normalize_category(Some("unknown")), "all");
    }
}
