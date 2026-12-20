//! Global zero-key news engine:
//! - Full Tier 1 & Tier 2 `NEWS_SOURCES` registry (56 free public broadcaster & regional feeds)
//! - Stable FNV-1a 64-bit IDs derived from canonical query-stripped URLs
//! - Hardened gazetteer: ~180 ISO countries (reusing `events::country_centroid`), demonyms,
//!   100+ major cities/capitals/chokepoints, case-sensitive `US`/`UK`/`UAE` matching,
//!   longest-match disambiguation, 3x headline weighting, and single-country `default_region` fallback
//! - Story clustering (same country/macro_region, within 36h, title-token Jaccard >= 0.50)
//! - Macro-region minimum quotas + per-country cap (max 8 pins) + 240-item merged buffer
//! - Deterministic spiral pin spread (`0.55°` land / `0.35°` maritime, `1.6°` max radial cap)
//! - Precomputed `lod_rank` and `NewsFilter` / `news_visible` visibility rules

use std::collections::{HashMap, HashSet};

use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::feeds::events::{
    clean_xml_cdata, contains_word_phrase, country_centroid, extract_article_body_from_html,
    extract_xml_tag_text, is_maritime_region, LocationPrecision, NewsItem,
};

pub const MERGED_NEWS_LIMIT: usize = 240;
pub const MAX_PINS_PER_COUNTRY: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NewsFormat {
    Rss,
    SpaceflightJson,
}

#[derive(Debug, Clone, Copy)]
pub struct NewsSource {
    pub id: &'static str,
    pub label: &'static str,
    pub macro_region: &'static str,
    pub url: &'static str,
    pub relay_route: &'static str,
    pub format: NewsFormat,
    /// `(label, iso2, macro_region, lat, lon)` fallback for single-country feeds.
    pub default_region: Option<(&'static str, &'static str, &'static str, f64, f64)>,
}

pub const NEWS_SOURCES: &[NewsSource] = &[
    // --- Existing core global outlets ---
    NewsSource {
        id: "AL-JAZEERA",
        label: "Al Jazeera",
        macro_region: "MENA",
        url: "https://www.aljazeera.com/xml/rss/all.xml",
        relay_route: "/api/news/aljazeera",
        format: NewsFormat::Rss,
        default_region: None,
    },
    NewsSource {
        id: "DW-WORLD",
        label: "DW World",
        macro_region: "EUROPE",
        url: "https://rss.dw.com/xml/rss-en-world",
        relay_route: "/api/news/dw",
        format: NewsFormat::Rss,
        default_region: None,
    },
    NewsSource {
        id: "NPR-WORLD",
        label: "NPR World",
        macro_region: "AMERICAS",
        url: "https://feeds.npr.org/1004/rss.xml",
        relay_route: "/api/news/npr",
        format: NewsFormat::Rss,
        default_region: None,
    },
    NewsSource {
        id: "ABC-AU",
        label: "ABC Australia",
        macro_region: "OCEANIA",
        url: "https://www.abc.net.au/news/feed/51120/rss.xml",
        relay_route: "/api/news/abc-au",
        format: NewsFormat::Rss,
        default_region: None,
    },
    NewsSource {
        id: "SUBTEL-CABLE",
        label: "SubTel Forum",
        macro_region: "GLOBAL",
        url: "https://subtelforum.com/category/cable-faults-maintenance/feed/",
        relay_route: "/api/news/subtelforum",
        format: NewsFormat::Rss,
        default_region: None,
    },
    // --- Tier 1 Regional: BBC World (6) ---
    NewsSource {
        id: "BBC-AFRICA",
        label: "BBC Africa",
        macro_region: "AFRICA",
        url: "https://feeds.bbci.co.uk/news/world/africa/rss.xml",
        relay_route: "/api/news/bbc-africa",
        format: NewsFormat::Rss,
        default_region: None,
    },
    NewsSource {
        id: "BBC-ASIA",
        label: "BBC Asia",
        macro_region: "ASIA_PAC",
        url: "https://feeds.bbci.co.uk/news/world/asia/rss.xml",
        relay_route: "/api/news/bbc-asia",
        format: NewsFormat::Rss,
        default_region: None,
    },
    NewsSource {
        id: "BBC-LATAM",
        label: "BBC Latin America",
        macro_region: "LATAM",
        url: "https://feeds.bbci.co.uk/news/world/latin_america/rss.xml",
        relay_route: "/api/news/bbc-latam",
        format: NewsFormat::Rss,
        default_region: None,
    },
    NewsSource {
        id: "BBC-MENA",
        label: "BBC Middle East",
        macro_region: "MENA",
        url: "https://feeds.bbci.co.uk/news/world/middle_east/rss.xml",
        relay_route: "/api/news/bbc-mena",
        format: NewsFormat::Rss,
        default_region: None,
    },
    NewsSource {
        id: "BBC-EUROPE",
        label: "BBC Europe",
        macro_region: "EUROPE",
        url: "https://feeds.bbci.co.uk/news/world/europe/rss.xml",
        relay_route: "/api/news/bbc-europe",
        format: NewsFormat::Rss,
        default_region: None,
    },
    NewsSource {
        id: "BBC-US-CA",
        label: "BBC US & Canada",
        macro_region: "AMERICAS",
        url: "https://feeds.bbci.co.uk/news/world/us_and_canada/rss.xml",
        relay_route: "/api/news/bbc-us-canada",
        format: NewsFormat::Rss,
        default_region: None,
    },
    // --- Tier 1 Regional: France 24 (5) ---
    NewsSource {
        id: "F24-AFRICA",
        label: "France 24 Africa",
        macro_region: "AFRICA",
        url: "https://www.france24.com/en/africa/rss",
        relay_route: "/api/news/france24-africa",
        format: NewsFormat::Rss,
        default_region: None,
    },
    NewsSource {
        id: "F24-AMERICAS",
        label: "France 24 Americas",
        macro_region: "AMERICAS",
        url: "https://www.france24.com/en/americas/rss",
        relay_route: "/api/news/france24-americas",
        format: NewsFormat::Rss,
        default_region: None,
    },
    NewsSource {
        id: "F24-ASIAPAC",
        label: "France 24 Asia-Pac",
        macro_region: "ASIA_PAC",
        url: "https://www.france24.com/en/asia-pacific/rss",
        relay_route: "/api/news/france24-asiapac",
        format: NewsFormat::Rss,
        default_region: None,
    },
    NewsSource {
        id: "F24-MENA",
        label: "France 24 Middle East",
        macro_region: "MENA",
        url: "https://www.france24.com/en/middle-east/rss",
        relay_route: "/api/news/france24-mena",
        format: NewsFormat::Rss,
        default_region: None,
    },
    NewsSource {
        id: "F24-EUROPE",
        label: "France 24 Europe",
        macro_region: "EUROPE",
        url: "https://www.france24.com/en/europe/rss",
        relay_route: "/api/news/france24-europe",
        format: NewsFormat::Rss,
        default_region: None,
    },
    // --- Tier 1 Regional: The Guardian (5) ---
    NewsSource {
        id: "GDN-AFRICA",
        label: "Guardian Africa",
        macro_region: "AFRICA",
        url: "https://www.theguardian.com/world/africa/rss",
        relay_route: "/api/news/guardian-africa",
        format: NewsFormat::Rss,
        default_region: None,
    },
    NewsSource {
        id: "GDN-AMERICAS",
        label: "Guardian Americas",
        macro_region: "AMERICAS",
        url: "https://www.theguardian.com/world/americas/rss",
        relay_route: "/api/news/guardian-americas",
        format: NewsFormat::Rss,
        default_region: None,
    },
    NewsSource {
        id: "GDN-ASIA",
        label: "Guardian Asia",
        macro_region: "ASIA_PAC",
        url: "https://www.theguardian.com/world/asia/rss",
        relay_route: "/api/news/guardian-asia",
        format: NewsFormat::Rss,
        default_region: None,
    },
    NewsSource {
        id: "GDN-MENA",
        label: "Guardian Middle East",
        macro_region: "MENA",
        url: "https://www.theguardian.com/world/middleeast/rss",
        relay_route: "/api/news/guardian-mena",
        format: NewsFormat::Rss,
        default_region: None,
    },
    NewsSource {
        id: "GDN-EUROPE",
        label: "Guardian Europe",
        macro_region: "EUROPE",
        url: "https://www.theguardian.com/world/europe-news/rss",
        relay_route: "/api/news/guardian-europe",
        format: NewsFormat::Rss,
        default_region: None,
    },
    // --- Tier 1 Regional: UN News (5, including Asia-Pacific!) ---
    NewsSource {
        id: "UN-AFRICA",
        label: "UN News Africa",
        macro_region: "AFRICA",
        url: "https://news.un.org/feed/subscribe/en/news/region/africa/feed/rss.xml",
        relay_route: "/api/news/un-africa",
        format: NewsFormat::Rss,
        default_region: None,
    },
    NewsSource {
        id: "UN-AMERICAS",
        label: "UN News Americas",
        macro_region: "LATAM",
        url: "https://news.un.org/feed/subscribe/en/news/region/americas/feed/rss.xml",
        relay_route: "/api/news/un-americas",
        format: NewsFormat::Rss,
        default_region: None,
    },
    NewsSource {
        id: "UN-ASIAPAC",
        label: "UN News Asia-Pacific",
        macro_region: "ASIA_PAC",
        url: "https://news.un.org/feed/subscribe/en/news/region/asia-pacific/feed/rss.xml",
        relay_route: "/api/news/un-asiapac",
        format: NewsFormat::Rss,
        default_region: None,
    },
    NewsSource {
        id: "UN-EUROPE",
        label: "UN News Europe",
        macro_region: "EUROPE",
        url: "https://news.un.org/feed/subscribe/en/news/region/europe/feed/rss.xml",
        relay_route: "/api/news/un-europe",
        format: NewsFormat::Rss,
        default_region: None,
    },
    NewsSource {
        id: "UN-MENA",
        label: "UN News Middle East",
        macro_region: "MENA",
        url: "https://news.un.org/feed/subscribe/en/news/region/middle-east/feed/rss.xml",
        relay_route: "/api/news/un-mena",
        format: NewsFormat::Rss,
        default_region: None,
    },
    // --- Tier 2 Regional Outlets ---
    NewsSource {
        id: "AFRICANEWS",
        label: "Africanews",
        macro_region: "AFRICA",
        url: "https://www.africanews.com/feed/rss",
        relay_route: "/api/news/africanews",
        format: NewsFormat::Rss,
        default_region: None,
    },
    NewsSource {
        id: "ALLAFRICA",
        label: "AllAfrica",
        macro_region: "AFRICA",
        url: "https://allafrica.com/tools/headlines/rdf/latest/headlines.rdf",
        relay_route: "/api/news/allafrica",
        format: NewsFormat::Rss,
        default_region: None,
    },
    NewsSource {
        id: "DAILY-MAVERICK",
        label: "Daily Maverick",
        macro_region: "AFRICA",
        url: "https://www.dailymaverick.co.za/dmrss/",
        relay_route: "/api/news/dailymaverick",
        format: NewsFormat::Rss,
        default_region: Some(("South Africa", "ZA", "AFRICA", -30.56, 22.94)),
    },
    NewsSource {
        id: "BA-TIMES",
        label: "Buenos Aires Times",
        macro_region: "LATAM",
        url: "https://www.batimes.com.ar/feed",
        relay_route: "/api/news/batimes",
        format: NewsFormat::Rss,
        default_region: Some(("Argentina", "AR", "LATAM", -38.42, -63.62)),
    },
    NewsSource {
        id: "MERCOPRESS",
        label: "MercoPress",
        macro_region: "LATAM",
        url: "https://en.mercopress.com/rss/",
        relay_route: "/api/news/mercopress",
        format: NewsFormat::Rss,
        default_region: None,
    },
    NewsSource {
        id: "AGENCIA-BR",
        label: "Agencia Brasil EN",
        macro_region: "LATAM",
        url: "https://agenciabrasil.ebc.com.br/rss/internacional/feed.xml",
        relay_route: "/api/news/agenciabrasil",
        format: NewsFormat::Rss,
        default_region: Some(("Brazil", "BR", "LATAM", -14.24, -51.93)),
    },
    NewsSource {
        id: "MEXICO-NEWS",
        label: "Mexico News Daily",
        macro_region: "LATAM",
        url: "https://mexiconewsdaily.com/feed/",
        relay_route: "/api/news/mexiconewsdaily",
        format: NewsFormat::Rss,
        default_region: Some(("Mexico", "MX", "LATAM", 23.63, -102.55)),
    },
    NewsSource {
        id: "CARIBBEAN-NG",
        label: "Caribbean News Global",
        macro_region: "LATAM",
        url: "https://www.caribbeannewsglobal.com/feed/",
        relay_route: "/api/news/caribbean",
        format: NewsFormat::Rss,
        default_region: None,
    },
    NewsSource {
        id: "CBC-CANADA",
        label: "CBC Canada",
        macro_region: "AMERICAS",
        url: "https://www.cbc.ca/webfeed/rss/rss-canada",
        relay_route: "/api/news/cbc-canada",
        format: NewsFormat::Rss,
        default_region: Some(("Canada", "CA", "AMERICAS", 56.13, -106.35)),
    },
    NewsSource {
        id: "CBC-WORLD",
        label: "CBC World",
        macro_region: "AMERICAS",
        url: "https://www.cbc.ca/webfeed/rss/rss-world",
        relay_route: "/api/news/cbc-world",
        format: NewsFormat::Rss,
        default_region: None,
    },
    NewsSource {
        id: "PBS-WORLD",
        label: "PBS NewsHour World",
        macro_region: "AMERICAS",
        url: "https://www.pbs.org/newshour/feeds/rss/world",
        relay_route: "/api/news/pbs-world",
        format: NewsFormat::Rss,
        default_region: None,
    },
    NewsSource {
        id: "YONHAP",
        label: "Yonhap EN",
        macro_region: "ASIA_PAC",
        url: "https://en.yna.co.kr/RSS/news.xml",
        relay_route: "/api/news/yonhap",
        format: NewsFormat::Rss,
        default_region: Some(("South Korea", "KR", "ASIA_PAC", 35.91, 127.77)),
    },
    NewsSource {
        id: "JAPAN-TIMES",
        label: "Japan Times",
        macro_region: "ASIA_PAC",
        url: "https://www.japantimes.co.jp/feed/",
        relay_route: "/api/news/japantimes",
        format: NewsFormat::Rss,
        default_region: Some(("Japan", "JP", "ASIA_PAC", 36.20, 138.25)),
    },
    NewsSource {
        id: "TAIPEI-TIMES",
        label: "Taipei Times",
        macro_region: "ASIA_PAC",
        url: "https://www.taipeitimes.com/xml/index.rss",
        relay_route: "/api/news/taipeitimes",
        format: NewsFormat::Rss,
        default_region: Some(("Taiwan", "TW", "ASIA_PAC", 23.70, 120.96)),
    },
    NewsSource {
        id: "THE-HINDU",
        label: "The Hindu",
        macro_region: "SOUTH_ASIA",
        url: "https://www.thehindu.com/news/national/feeder/default.rss",
        relay_route: "/api/news/thehindu",
        format: NewsFormat::Rss,
        default_region: Some(("India", "IN", "SOUTH_ASIA", 20.59, 78.96)),
    },
    NewsSource {
        id: "DAWN",
        label: "Dawn",
        macro_region: "SOUTH_ASIA",
        url: "https://www.dawn.com/feeds/home",
        relay_route: "/api/news/dawn",
        format: NewsFormat::Rss,
        default_region: Some(("Pakistan", "PK", "SOUTH_ASIA", 30.38, 69.35)),
    },
    NewsSource {
        id: "STRAITS-TIMES",
        label: "Straits Times Asia",
        macro_region: "ASIA_PAC",
        url: "https://www.straitstimes.com/news/asia/rss.xml",
        relay_route: "/api/news/straitstimes",
        format: NewsFormat::Rss,
        default_region: None,
    },
    NewsSource {
        id: "CNA-ASIA",
        label: "CNA Asia",
        macro_region: "ASIA_PAC",
        url: "https://www.channelnewsasia.com/api/v1/rss-outbound-feed?_format=xml&category=6511",
        relay_route: "/api/news/cna-asia",
        format: NewsFormat::Rss,
        default_region: None,
    },
    NewsSource {
        id: "BANGKOK-POST",
        label: "Bangkok Post",
        macro_region: "ASIA_PAC",
        url: "https://www.bangkokpost.com/rss/data/topstories.xml",
        relay_route: "/api/news/bangkokpost",
        format: NewsFormat::Rss,
        default_region: None,
    },
    NewsSource {
        id: "RNZ-PACIFIC",
        label: "RNZ Pacific",
        macro_region: "OCEANIA",
        url: "https://www.rnz.co.nz/rss/pacific.xml",
        relay_route: "/api/news/rnz-pacific",
        format: NewsFormat::Rss,
        default_region: None,
    },
    NewsSource {
        id: "RNZ-NATIONAL",
        label: "RNZ National",
        macro_region: "OCEANIA",
        url: "https://www.rnz.co.nz/rss/national.xml",
        relay_route: "/api/news/rnz-national",
        format: NewsFormat::Rss,
        default_region: Some(("New Zealand", "NZ", "OCEANIA", -40.90, 174.89)),
    },
    NewsSource {
        id: "EURONEWS",
        label: "Euronews",
        macro_region: "EUROPE",
        url: "https://www.euronews.com/rss?format=mrss&level=theme&name=news",
        relay_route: "/api/news/euronews",
        format: NewsFormat::Rss,
        default_region: None,
    },
    NewsSource {
        id: "BALKAN-INSIGHT",
        label: "Balkan Insight",
        macro_region: "EUROPE",
        url: "https://balkaninsight.com/feed/",
        relay_route: "/api/news/balkaninsight",
        format: NewsFormat::Rss,
        default_region: None,
    },
    NewsSource {
        id: "RFERL",
        label: "RFE/RL",
        macro_region: "EURASIA",
        url: "https://www.rferl.org/api/z$qimet$_km",
        relay_route: "/api/news/rferl",
        format: NewsFormat::Rss,
        default_region: None,
    },
    NewsSource {
        id: "CENTRAL-ASIA",
        label: "Times of Central Asia",
        macro_region: "EURASIA",
        url: "https://timesca.com/feed/",
        relay_route: "/api/news/timesca",
        format: NewsFormat::Rss,
        default_region: None,
    },
    NewsSource {
        id: "MOSCOW-TIMES",
        label: "Moscow Times",
        macro_region: "EURASIA",
        url: "https://www.themoscowtimes.com/rss/news",
        relay_route: "/api/news/moscowtimes",
        format: NewsFormat::Rss,
        default_region: None,
    },
    NewsSource {
        id: "ARAB-NEWS",
        label: "Arab News",
        macro_region: "MENA",
        url: "https://www.arabnews.com/rss.xml",
        relay_route: "/api/news/arabnews",
        format: NewsFormat::Rss,
        default_region: None,
    },
    NewsSource {
        id: "GLOBAL-VOICES",
        label: "Global Voices",
        macro_region: "GLOBAL",
        url: "https://globalvoices.org/feed/",
        relay_route: "/api/news/globalvoices",
        format: NewsFormat::Rss,
        default_region: None,
    },
    NewsSource {
        id: "GCAPTAIN",
        label: "gCaptain",
        macro_region: "GLOBAL",
        url: "https://gcaptain.com/feed/",
        relay_route: "/api/news/gcaptain",
        format: NewsFormat::Rss,
        default_region: None,
    },
    NewsSource {
        id: "SPACEFLIGHT-V4",
        label: "Spaceflight News",
        macro_region: "GLOBAL",
        url: "https://api.spaceflightnewsapi.net/v4/articles/?limit=15",
        relay_route: "/api/news/spaceflight",
        format: NewsFormat::SpaceflightJson,
        default_region: None,
    },
];

pub fn find_source(id: &str) -> Option<&'static NewsSource> {
    NEWS_SOURCES.iter().find(|s| s.id.eq_ignore_ascii_case(id))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum NewsFilter {
    All,
    Military,
    Americas,
    Europe,
    Mena,
    Africa,
    AsiaPac,
    Oceania,
}

impl NewsFilter {
    pub fn label(self) -> &'static str {
        match self {
            Self::All => "ALL",
            Self::Military => "MILITARY",
            Self::Americas => "AMERICAS",
            Self::Europe => "EUROPE",
            Self::Mena => "MENA",
            Self::Africa => "AFRICA",
            Self::AsiaPac => "ASIA-PAC",
            Self::Oceania => "OCEANIA",
        }
    }

    pub fn matches(self, item: &NewsItem) -> bool {
        match self {
            Self::All => true,
            Self::Military => item.is_military_related,
            Self::Americas => matches!(item.macro_region.as_str(), "AMERICAS" | "LATAM"),
            Self::Europe => matches!(item.macro_region.as_str(), "EUROPE" | "EURASIA"),
            Self::Mena => item.macro_region == "MENA",
            Self::Africa => item.macro_region == "AFRICA",
            Self::AsiaPac => matches!(item.macro_region.as_str(), "ASIA_PAC" | "SOUTH_ASIA"),
            Self::Oceania => item.macro_region == "OCEANIA",
        }
    }
}

/// Level-of-detail visibility predicate for map pins based on camera altitude & active filter.
pub fn news_visible(item: &NewsItem, alt_km: f64, filter: NewsFilter) -> bool {
    if !filter.matches(item) {
        return false;
    }
    let max_rank: u16 = if alt_km >= 14_000.0 {
        36
    } else if alt_km >= 8_000.0 {
        72
    } else if alt_km >= 3_500.0 {
        130
    } else if alt_km >= 1_200.0 {
        190
    } else {
        u16::MAX
    };
    item.lod_rank <= max_rank
}

/// Deterministic FNV-1a 64-bit hash.
pub fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

/// Canonicalize a URL by stripping query/fragment, lowercasing scheme+host, and trimming trailing `/`.
pub fn canonicalize_url(url: &str) -> String {
    let trimmed = url.trim();
    let no_frag = trimmed.split('#').next().unwrap_or(trimmed);
    let no_query = no_frag.split('?').next().unwrap_or(no_frag);
    let no_slash = no_query.trim_end_matches('/');
    if let Some((scheme, rest)) = no_slash.split_once("://") {
        let (host, path) = match rest.find('/') {
            Some(i) => (&rest[..i], &rest[i..]),
            None => (rest, ""),
        };
        format!("{}://{}{}", scheme.to_ascii_lowercase(), host.to_ascii_lowercase(), path)
    } else {
        no_slash.to_ascii_lowercase()
    }
}

/// Stable news item ID derived from canonical query-stripped URL (`news_{hash:016x}`).
pub fn canonical_news_id(url: &str, fallback_source: &str, fallback_title: &str) -> String {
    let canon = canonicalize_url(url);
    let key = if !canon.is_empty() {
        canon
    } else {
        format!("{}|{}", fallback_source.to_ascii_lowercase(), fallback_title.trim().to_ascii_lowercase())
    };
    format!("news_{:016x}", fnv1a64(key.as_bytes()))
}

// ============================================================================
// Hardened Global Gazetteer (~180 ISO Countries + Demonyms + 100+ Cities)
// ============================================================================

#[derive(Debug, Clone)]
pub struct GeoMatch {
    pub label: String,
    pub iso2: String,
    pub macro_region: &'static str,
    pub lat: f64,
    pub lon: f64,
    pub precision: LocationPrecision,
}

pub fn iso2_to_macro_region(iso2: &str) -> &'static str {
    match iso2 {
        "US" | "CA" | "GL" => "AMERICAS",
        "MX" | "GT" | "BZ" | "HN" | "SV" | "NI" | "CR" | "PA" | "CU" | "JM" | "HT" | "DO"
        | "BS" | "BB" | "TT" | "PR" | "AG" | "DM" | "GD" | "CO" | "VE" | "GY" | "SR" | "EC"
        | "PE" | "BR" | "BO" | "PY" | "CL" | "AR" | "UY" => "LATAM",
        "GB" | "UK" | "IE" | "FR" | "DE" | "ES" | "PT" | "IT" | "CH" | "AT" | "NL" | "BE"
        | "LU" | "DK" | "NO" | "SE" | "FI" | "IS" | "PL" | "CZ" | "SK" | "HU" | "RO" | "BG"
        | "GR" | "HR" | "SI" | "RS" | "BA" | "ME" | "MK" | "AL" | "XK" | "MT" | "CY" | "EE"
        | "LV" | "LT" | "AD" | "UA" | "MD" | "BY" => "EUROPE",
        "RU" | "KZ" | "UZ" | "TM" | "KG" | "TJ" | "GE" | "AM" | "AZ" => "EURASIA",
        "TR" | "SY" | "LB" | "IL" | "PS" | "JO" | "IQ" | "IR" | "SA" | "YE" | "OM" | "AE"
        | "QA" | "BH" | "KW" | "EG" | "LY" | "TN" | "DZ" | "MA" => "MENA",
        "MR" | "ML" | "NE" | "TD" | "SD" | "SS" | "ER" | "DJ" | "SO" | "ET" | "SN" | "GM"
        | "GW" | "GN" | "SL" | "LR" | "CI" | "GH" | "TG" | "BJ" | "NG" | "CM" | "CF" | "GQ"
        | "GA" | "CG" | "CD" | "UG" | "KE" | "RW" | "BI" | "TZ" | "AO" | "ZM" | "MW" | "MZ"
        | "ZW" | "BW" | "NA" | "ZA" | "LS" | "SZ" | "MG" | "MU" | "BF" | "CV" => "AFRICA",
        "IN" | "PK" | "AF" | "BD" | "NP" | "BT" | "LK" | "MV" => "SOUTH_ASIA",
        "CN" | "HK" | "MO" | "TW" | "JP" | "KR" | "KP" | "MN" | "MM" | "TH" | "LA" | "KH"
        | "VN" | "MY" | "SG" | "BN" | "ID" | "TL" | "PH" => "ASIA_PAC",
        "AU" | "NZ" | "PG" | "FJ" | "SB" | "VU" | "NC" => "OCEANIA",
        _ => "GLOBAL",
    }
}

/// Cities, capitals & strategic chokepoints (checked with word boundaries; city precision).
const CITY_GAZETTEER: &[(&str, &str, &str, f64, f64)] = &[
    // Europe & Eurasia
    ("london", "London, UK", "GB", 51.51, -0.13),
    ("edinburgh", "Edinburgh, UK", "GB", 55.95, -3.19),
    ("manchester", "Manchester, UK", "GB", 53.48, -2.24),
    ("belfast", "Belfast, UK", "GB", 54.60, -5.93),
    ("dublin", "Dublin, Ireland", "IE", 53.35, -6.26),
    ("paris", "Paris, France", "FR", 48.86, 2.35),
    ("marseille", "Marseille, France", "FR", 43.30, 5.37),
    ("berlin", "Berlin, Germany", "DE", 52.52, 13.41),
    ("munich", "Munich, Germany", "DE", 48.14, 11.58),
    ("hamburg", "Hamburg, Germany", "DE", 53.55, 9.99),
    ("frankfurt", "Frankfurt, Germany", "DE", 50.11, 8.68),
    ("brussels", "Brussels, Belgium", "BE", 50.85, 4.35),
    ("amsterdam", "Amsterdam, NL", "NL", 52.37, 4.90),
    ("the hague", "The Hague, NL", "NL", 52.07, 4.30),
    ("zurich", "Zurich, Switzerland", "CH", 47.38, 8.54),
    ("geneva", "Geneva, Switzerland", "CH", 46.20, 6.14),
    ("vienna", "Vienna, Austria", "AT", 48.21, 16.37),
    ("rome", "Rome, Italy", "IT", 41.90, 12.50),
    ("milan", "Milan, Italy", "IT", 45.46, 9.19),
    ("madrid", "Madrid, Spain", "ES", 40.42, -3.70),
    ("barcelona", "Barcelona, Spain", "ES", 41.39, 2.17),
    ("lisbon", "Lisbon, Portugal", "PT", 38.72, -9.14),
    ("warsaw", "Warsaw, Poland", "PL", 52.23, 21.01),
    ("prague", "Prague, Czechia", "CZ", 50.08, 14.44),
    ("budapest", "Budapest, Hungary", "HU", 47.50, 19.04),
    ("bucharest", "Bucharest, Romania", "RO", 44.43, 26.10),
    ("sofia", "Sofia, Bulgaria", "BG", 42.70, 23.32),
    ("belgrade", "Belgrade, Serbia", "RS", 44.79, 20.45),
    ("sarajevo", "Sarajevo, Bosnia", "BA", 43.86, 18.41),
    ("zagreb", "Zagreb, Croatia", "HR", 45.81, 15.98),
    ("athens", "Athens, Greece", "GR", 37.98, 23.73),
    ("stockholm", "Stockholm, Sweden", "SE", 59.33, 18.07),
    ("oslo", "Oslo, Norway", "NO", 59.91, 10.75),
    ("helsinki", "Helsinki, Finland", "FI", 60.17, 24.94),
    ("copenhagen", "Copenhagen, Denmark", "DK", 55.68, 12.57),
    ("reykjavik", "Reykjavik, Iceland", "IS", 64.15, -21.94),
    ("kyiv", "Kyiv, Ukraine", "UA", 50.45, 30.52),
    ("kharkiv", "Kharkiv, Ukraine", "UA", 49.99, 36.23),
    ("odesa", "Odesa, Ukraine", "UA", 46.48, 30.72),
    ("lviv", "Lviv, Ukraine", "UA", 49.84, 24.03),
    ("crimea", "Crimea", "UA", 45.30, 34.40),
    ("minsk", "Minsk, Belarus", "BY", 53.90, 27.57),
    ("chisinau", "Chisinau, Moldova", "MD", 47.01, 28.86),
    ("moscow", "Moscow, Russia", "RU", 55.76, 37.62),
    ("st petersburg", "St Petersburg, RU", "RU", 59.93, 30.34),
    ("tbilisi", "Tbilisi, Georgia", "GE", 41.72, 44.79),
    ("yerevan", "Yerevan, Armenia", "AM", 40.18, 44.51),
    ("baku", "Baku, Azerbaijan", "AZ", 40.41, 49.87),
    ("astana", "Astana, Kazakhstan", "KZ", 51.16, 71.47),
    ("almaty", "Almaty, Kazakhstan", "KZ", 43.24, 76.89),
    ("tashkent", "Tashkent, Uzbekistan", "UZ", 41.30, 69.24),
    ("istanbul", "Istanbul, Turkey", "TR", 41.01, 28.98),
    ("ankara", "Ankara, Turkey", "TR", 39.93, 32.86),
    // MENA
    ("gaza", "Gaza", "PS", 31.50, 34.47),
    ("ramallah", "Ramallah, Palestine", "PS", 31.90, 35.20),
    ("west bank", "West Bank", "PS", 31.95, 35.23),
    ("jerusalem", "Jerusalem", "IL", 31.77, 35.21),
    ("tel aviv", "Tel Aviv, Israel", "IL", 32.09, 34.78),
    ("beirut", "Beirut, Lebanon", "LB", 33.89, 35.50),
    ("damascus", "Damascus, Syria", "SY", 33.51, 36.28),
    ("aleppo", "Aleppo, Syria", "SY", 36.20, 37.13),
    ("amman", "Amman, Jordan", "JO", 31.95, 35.93),
    ("baghdad", "Baghdad, Iraq", "IQ", 33.31, 44.36),
    ("erbil", "Erbil, Iraq", "IQ", 36.19, 44.01),
    ("tehran", "Tehran, Iran", "IR", 35.69, 51.39),
    ("riyadh", "Riyadh, Saudi Arabia", "SA", 24.71, 46.68),
    ("jeddah", "Jeddah, Saudi Arabia", "SA", 21.49, 39.19),
    ("dubai", "Dubai, UAE", "AE", 25.20, 55.27),
    ("abu dhabi", "Abu Dhabi, UAE", "AE", 24.45, 54.38),
    ("doha", "Doha, Qatar", "QA", 25.29, 51.53),
    ("muscat", "Muscat, Oman", "OM", 23.59, 58.41),
    ("sanaa", "Sanaa, Yemen", "YE", 15.37, 44.19),
    ("aden", "Aden, Yemen", "YE", 12.79, 45.02),
    ("cairo", "Cairo, Egypt", "EG", 30.04, 31.24),
    ("tripoli", "Tripoli, Libya", "LY", 32.89, 13.19),
    ("tunis", "Tunis, Tunisia", "TN", 36.81, 10.18),
    ("algiers", "Algiers, Algeria", "DZ", 36.75, 3.06),
    ("rabat", "Rabat, Morocco", "MA", 34.02, -6.84),
    ("casablanca", "Casablanca, Morocco", "MA", 33.57, -7.59),
    // Africa
    ("khartoum", "Khartoum, Sudan", "SD", 15.50, 32.56),
    ("juba", "Juba, South Sudan", "SS", 4.86, 31.58),
    ("addis ababa", "Addis Ababa, ET", "ET", 9.03, 38.74),
    ("mogadishu", "Mogadishu, Somalia", "SO", 2.05, 45.32),
    ("nairobi", "Nairobi, Kenya", "KE", -1.29, 36.82),
    ("kampala", "Kampala, Uganda", "UG", 0.35, 32.58),
    ("kigali", "Kigali, Rwanda", "RW", -1.94, 30.06),
    ("dar es salaam", "Dar es Salaam, TZ", "TZ", -6.79, 39.21),
    ("kinshasa", "Kinshasa, DRC", "CD", -4.44, 15.27),
    ("goma", "Goma, DRC", "CD", -1.66, 29.22),
    ("lagos", "Lagos, Nigeria", "NG", 6.52, 3.38),
    ("abuja", "Abuja, Nigeria", "NG", 9.06, 7.50),
    ("accra", "Accra, Ghana", "GH", 5.60, -0.19),
    ("dakar", "Dakar, Senegal", "SN", 14.72, -17.47),
    ("abidjan", "Abidjan, Cote d'Ivoire", "CI", 5.36, -4.01),
    ("bamako", "Bamako, Mali", "ML", 12.64, -8.00),
    ("niamey", "Niamey, Niger", "NE", 13.51, 2.13),
    ("ouagadougou", "Ouagadougou, BF", "BF", 12.37, -1.52),
    ("luanda", "Luanda, Angola", "AO", -8.84, 13.23),
    ("lusaka", "Lusaka, Zambia", "ZM", -15.39, 28.32),
    ("harare", "Harare, Zimbabwe", "ZW", -17.83, 31.05),
    ("maputo", "Maputo, Mozambique", "MZ", -25.97, 32.57),
    ("johannesburg", "Johannesburg, SA", "ZA", -26.20, 28.05),
    ("cape town", "Cape Town, SA", "ZA", -33.92, 18.42),
    ("pretoria", "Pretoria, SA", "ZA", -25.75, 28.23),
    // South Asia & Asia-Pacific
    ("new delhi", "New Delhi, India", "IN", 28.61, 77.21),
    ("delhi", "New Delhi, India", "IN", 28.61, 77.21),
    ("mumbai", "Mumbai, India", "IN", 19.08, 72.88),
    ("bengaluru", "Bengaluru, India", "IN", 12.97, 77.59),
    ("kolkata", "Kolkata, India", "IN", 22.57, 88.36),
    ("islamabad", "Islamabad, Pakistan", "PK", 33.69, 73.05),
    ("karachi", "Karachi, Pakistan", "PK", 24.86, 67.00),
    ("lahore", "Lahore, Pakistan", "PK", 31.52, 74.36),
    ("kabul", "Kabul, Afghanistan", "AF", 34.56, 69.21),
    ("dhaka", "Dhaka, Bangladesh", "BD", 23.81, 90.41),
    ("colombo", "Colombo, Sri Lanka", "LK", 6.93, 79.86),
    ("kathmandu", "Kathmandu, Nepal", "NP", 27.72, 85.32),
    ("beijing", "Beijing, China", "CN", 39.90, 116.41),
    ("shanghai", "Shanghai, China", "CN", 31.23, 121.47),
    ("shenzhen", "Shenzhen, China", "CN", 22.54, 114.06),
    ("hong kong", "Hong Kong", "HK", 22.32, 114.17),
    ("taipei", "Taipei, Taiwan", "TW", 25.03, 121.57),
    ("tokyo", "Tokyo, Japan", "JP", 35.68, 139.65),
    ("osaka", "Osaka, Japan", "JP", 34.69, 135.50),
    ("seoul", "Seoul, South Korea", "KR", 37.57, 126.98),
    ("pyongyang", "Pyongyang, DPRK", "KP", 39.04, 125.76),
    ("manila", "Manila, Philippines", "PH", 14.60, 120.98),
    ("jakarta", "Jakarta, Indonesia", "ID", -6.21, 106.85),
    ("kuala lumpur", "Kuala Lumpur, MY", "MY", 3.14, 101.69),
    ("singapore", "Singapore", "SG", 1.35, 103.82),
    ("bangkok", "Bangkok, Thailand", "TH", 13.76, 100.50),
    ("hanoi", "Hanoi, Vietnam", "VN", 21.03, 105.85),
    ("ho chi minh", "Ho Chi Minh City, VN", "VN", 10.82, 106.63),
    ("yangon", "Yangon, Myanmar", "MM", 16.87, 96.20),
    ("phnom penh", "Phnom Penh, KH", "KH", 11.56, 104.92),
    // Oceania
    ("sydney", "Sydney, Australia", "AU", -33.87, 151.21),
    ("melbourne", "Melbourne, Australia", "AU", -37.81, 144.96),
    ("canberra", "Canberra, Australia", "AU", -35.28, 149.13),
    ("brisbane", "Brisbane, Australia", "AU", -27.47, 153.03),
    ("perth", "Perth, Australia", "AU", -31.95, 115.86),
    ("auckland", "Auckland, NZ", "NZ", -36.85, 174.76),
    ("wellington", "Wellington, NZ", "NZ", -41.29, 174.78),
    ("port moresby", "Port Moresby, PG", "PG", -9.44, 147.18),
    ("suva", "Suva, Fiji", "FJ", -18.14, 178.44),
    // Americas & LATAM
    ("washington", "Washington DC, US", "US", 38.91, -77.04),
    ("pentagon", "Pentagon, US", "US", 38.87, -77.05),
    ("new york", "New York, US", "US", 40.71, -74.01),
    ("los angeles", "Los Angeles, US", "US", 34.05, -118.24),
    ("chicago", "Chicago, US", "US", 41.88, -87.63),
    ("seattle", "Seattle, US", "US", 47.61, -122.33),
    ("san francisco", "San Francisco, US", "US", 37.77, -122.42),
    ("miami", "Miami, US", "US", 25.76, -80.19),
    ("houston", "Houston, US", "US", 29.76, -95.37),
    ("ottawa", "Ottawa, Canada", "CA", 45.42, -75.70),
    ("toronto", "Toronto, Canada", "CA", 43.65, -79.38),
    ("montreal", "Montreal, Canada", "CA", 45.50, -73.57),
    ("vancouver", "Vancouver, Canada", "CA", 49.28, -123.12),
    ("mexico city", "Mexico City, MX", "MX", 19.43, -99.13),
    ("havana", "Havana, Cuba", "CU", 23.11, -82.37),
    ("port-au-prince", "Port-au-Prince, HT", "HT", 18.59, -72.31),
    ("bogota", "Bogota, Colombia", "CO", 4.71, -74.07),
    ("caracas", "Caracas, Venezuela", "VE", 10.48, -66.90),
    ("quito", "Quito, Ecuador", "EC", -0.18, -78.47),
    ("lima", "Lima, Peru", "PE", -12.05, -77.04),
    ("santiago", "Santiago, Chile", "CL", -33.45, -70.67),
    ("buenos aires", "Buenos Aires, AR", "AR", -34.60, -58.38),
    ("montevideo", "Montevideo, Uruguay", "UY", -34.90, -56.16),
    ("brasilia", "Brasilia, Brazil", "BR", -15.79, -47.88),
    ("sao paulo", "Sao Paulo, Brazil", "BR", -23.55, -46.63),
    ("rio de janeiro", "Rio de Janeiro, BR", "BR", -22.91, -43.17),
    // Strategic maritime chokepoints
    ("strait of hormuz", "Strait of Hormuz", "OM", 26.57, 56.25),
    ("hormuz", "Strait of Hormuz", "OM", 26.57, 56.25),
    ("bab el-mandeb", "Bab el-Mandeb", "YE", 12.60, 43.33),
    ("suez canal", "Suez Canal", "EG", 30.45, 32.35),
    ("red sea", "Red Sea", "EG", 20.00, 38.50),
    ("south china sea", "South China Sea", "CN", 14.50, 114.50),
    ("taiwan strait", "Taiwan Strait", "TW", 24.00, 119.50),
    ("black sea", "Black Sea", "UA", 43.40, 34.30),
    ("baltic sea", "Baltic Sea", "SE", 58.00, 20.00),
    ("panama canal", "Panama Canal", "PA", 9.08, -79.68),
    ("strait of malacca", "Strait of Malacca", "SG", 2.50, 101.20),
];

/// Full country-name aliases (~180 countries/territories) mapped to ISO-2 codes
/// (resolved dynamically through `events::country_centroid`!).
const COUNTRY_NAMES: &[(&str, &str, &str)] = &[
    // Longest / disambiguated names first (we also prefer longest matched phrase in scoring)
    ("democratic republic of the congo", "DR Congo", "CD"),
    ("democratic republic of congo", "DR Congo", "CD"),
    ("bosnia and herzegovina", "Bosnia and Herzegovina", "BA"),
    ("trinidad and tobago", "Trinidad and Tobago", "TT"),
    ("antigua and barbuda", "Antigua and Barbuda", "AG"),
    ("central african republic", "Central African Republic", "CF"),
    ("republic of the congo", "Republic of Congo", "CG"),
    ("dominican republic", "Dominican Republic", "DO"),
    ("equatorial guinea", "Equatorial Guinea", "GQ"),
    ("papua new guinea", "Papua New Guinea", "PG"),
    ("united arab emirates", "UAE", "AE"),
    ("united kingdom", "United Kingdom", "GB"),
    ("united states", "United States", "US"),
    ("north macedonia", "North Macedonia", "MK"),
    ("solomon islands", "Solomon Islands", "SB"),
    ("guinea-bissau", "Guinea-Bissau", "GW"),
    ("burkina faso", "Burkina Faso", "BF"),
    ("sierra leone", "Sierra Leone", "SL"),
    ("south africa", "South Africa", "ZA"),
    ("south sudan", "South Sudan", "SS"),
    ("saudi arabia", "Saudi Arabia", "SA"),
    ("north korea", "North Korea", "KP"),
    ("south korea", "South Korea", "KR"),
    ("new zealand", "New Zealand", "NZ"),
    ("new caledonia", "New Caledonia", "NC"),
    ("netherlands", "Netherlands", "NL"),
    ("philippines", "Philippines", "PH"),
    ("switzerland", "Switzerland", "CH"),
    ("cote d'ivoire", "Cote d'Ivoire", "CI"),
    ("ivory coast", "Cote d'Ivoire", "CI"),
    ("el salvador", "El Salvador", "SV"),
    ("costa rica", "Costa Rica", "CR"),
    ("puerto rico", "Puerto Rico", "PR"),
    ("timor-leste", "Timor-Leste", "TL"),
    ("east timor", "Timor-Leste", "TL"),
    ("sri lanka", "Sri Lanka", "LK"),
    ("cape verde", "Cape Verde", "CV"),
    ("cabo verde", "Cape Verde", "CV"),
    ("dr congo", "DR Congo", "CD"),
    ("afghanistan", "Afghanistan", "AF"),
    ("azerbaijan", "Azerbaijan", "AZ"),
    ("bangladesh", "Bangladesh", "BD"),
    ("kazakhstan", "Kazakhstan", "KZ"),
    ("kyrgyzstan", "Kyrgyzstan", "KG"),
    ("luxembourg", "Luxembourg", "LU"),
    ("madagascar", "Madagascar", "MG"),
    ("mauritania", "Mauritania", "MR"),
    ("montenegro", "Montenegro", "ME"),
    ("mozambique", "Mozambique", "MZ"),
    ("tajikistan", "Tajikistan", "TJ"),
    ("uzbekistan", "Uzbekistan", "UZ"),
    ("turkmenistan", "Turkmenistan", "TM"),
    ("argentina", "Argentina", "AR"),
    ("australia", "Australia", "AU"),
    ("greenland", "Greenland", "GL"),
    ("guatemala", "Guatemala", "GT"),
    ("indonesia", "Indonesia", "ID"),
    ("lithuania", "Lithuania", "LT"),
    ("mauritius", "Mauritius", "MU"),
    ("nicaragua", "Nicaragua", "NI"),
    ("palestine", "Palestine", "PS"),
    ("singapore", "Singapore", "SG"),
    ("venezuela", "Venezuela", "VE"),
    ("barbados", "Barbados", "BB"),
    ("botswana", "Botswana", "BW"),
    ("bulgaria", "Bulgaria", "BG"),
    ("cambodia", "Cambodia", "KH"),
    ("cameroon", "Cameroon", "CM"),
    ("colombia", "Colombia", "CO"),
    ("djibouti", "Djibouti", "DJ"),
    ("dominica", "Dominica", "DM"),
    ("ethiopia", "Ethiopia", "ET"),
    ("honduras", "Honduras", "HN"),
    ("malaysia", "Malaysia", "MY"),
    ("maldives", "Maldives", "MV"),
    ("mongolia", "Mongolia", "MN"),
    ("pakistan", "Pakistan", "PK"),
    ("paraguay", "Paraguay", "PY"),
    ("portugal", "Portugal", "PT"),
    ("slovakia", "Slovakia", "SK"),
    ("slovenia", "Slovenia", "SI"),
    ("tanzania", "Tanzania", "TZ"),
    ("thailand", "Thailand", "TH"),
    ("zimbabwe", "Zimbabwe", "ZW"),
    ("albania", "Albania", "AL"),
    ("algeria", "Algeria", "DZ"),
    ("andorra", "Andorra", "AD"),
    ("armenia", "Armenia", "AM"),
    ("austria", "Austria", "AT"),
    ("bahamas", "Bahamas", "BS"),
    ("bahrain", "Bahrain", "BH"),
    ("belarus", "Belarus", "BY"),
    ("belgium", "Belgium", "BE"),
    ("bolivia", "Bolivia", "BO"),
    ("britain", "United Kingdom", "GB"),
    ("burundi", "Burundi", "BI"),
    ("croatia", "Croatia", "HR"),
    ("czechia", "Czechia", "CZ"),
    ("denmark", "Denmark", "DK"),
    ("ecuador", "Ecuador", "EC"),
    ("eritrea", "Eritrea", "ER"),
    ("estonia", "Estonia", "EE"),
    ("finland", "Finland", "FI"),
    ("georgia", "Georgia", "GE"),
    ("germany", "Germany", "DE"),
    ("grenada", "Grenada", "GD"),
    ("hungary", "Hungary", "HU"),
    ("iceland", "Iceland", "IS"),
    ("ireland", "Ireland", "IE"),
    ("jamaica", "Jamaica", "JM"),
    ("lebanon", "Lebanon", "LB"),
    ("lesotho", "Lesotho", "LS"),
    ("liberia", "Liberia", "LR"),
    ("moldova", "Moldova", "MD"),
    ("morocco", "Morocco", "MA"),
    ("myanmar", "Myanmar", "MM"),
    ("namibia", "Namibia", "NA"),
    ("nigeria", "Nigeria", "NG"),
    ("romania", "Romania", "RO"),
    ("senegal", "Senegal", "SN"),
    ("somalia", "Somalia", "SO"),
    ("tunisia", "Tunisia", "TN"),
    ("turkiye", "Turkey", "TR"),
    ("ukraine", "Ukraine", "UA"),
    ("uruguay", "Uruguay", "UY"),
    ("vanuatu", "Vanuatu", "VU"),
    ("vietnam", "Vietnam", "VN"),
    ("angola", "Angola", "AO"),
    ("belize", "Belize", "BZ"),
    ("bhutan", "Bhutan", "BT"),
    ("brazil", "Brazil", "BR"),
    ("brunei", "Brunei", "BN"),
    ("canada", "Canada", "CA"),
    ("cyprus", "Cyprus", "CY"),
    ("france", "France", "FR"),
    ("gambia", "Gambia", "GM"),
    ("greece", "Greece", "GR"),
    ("guinea", "Guinea", "GN"),
    ("guyana", "Guyana", "GY"),
    ("israel", "Israel", "IL"),
    ("jordan", "Jordan", "JO"),
    ("kosovo", "Kosovo", "XK"),
    ("kuwait", "Kuwait", "KW"),
    ("latvia", "Latvia", "LV"),
    ("malawi", "Malawi", "MW"),
    ("mexico", "Mexico", "MX"),
    ("norway", "Norway", "NO"),
    ("panama", "Panama", "PA"),
    ("poland", "Poland", "PL"),
    ("russia", "Russia", "RU"),
    ("rwanda", "Rwanda", "RW"),
    ("serbia", "Serbia", "RS"),
    ("sweden", "Sweden", "SE"),
    ("taiwan", "Taiwan", "TW"),
    ("turkey", "Turkey", "TR"),
    ("uganda", "Uganda", "UG"),
    ("zambia", "Zambia", "ZM"),
    ("benin", "Benin", "BJ"),
    ("chile", "Chile", "CL"),
    ("china", "China", "CN"),
    ("congo", "DR Congo", "CD"),
    ("egypt", "Egypt", "EG"),
    ("gabon", "Gabon", "GA"),
    ("ghana", "Ghana", "GH"),
    ("haiti", "Haiti", "HT"),
    ("india", "India", "IN"),
    ("italy", "Italy", "IT"),
    ("japan", "Japan", "JP"),
    ("kenya", "Kenya", "KE"),
    ("libya", "Libya", "LY"),
    ("malta", "Malta", "MT"),
    ("nepal", "Nepal", "NP"),
    ("niger", "Niger", "NE"),
    ("qatar", "Qatar", "QA"),
    ("spain", "Spain", "ES"),
    ("sudan", "Sudan", "SD"),
    ("syria", "Syria", "SY"),
    ("yemen", "Yemen", "YE"),
    ("chad", "Chad", "TD"),
    ("cuba", "Cuba", "CU"),
    ("fiji", "Fiji", "FJ"),
    ("iran", "Iran", "IR"),
    ("iraq", "Iraq", "IQ"),
    ("laos", "Laos", "LA"),
    ("mali", "Mali", "ML"),
    ("oman", "Oman", "OM"),
    ("peru", "Peru", "PE"),
    ("togo", "Togo", "TG"),
    ("suriname", "Suriname", "SR"),
    ("eswatini", "Eswatini", "SZ"),
    ("america", "United States", "US"),
    ("burma", "Myanmar", "MM"),
    ("england", "United Kingdom", "GB"),
    ("scotland", "United Kingdom", "GB"),
    ("wales", "United Kingdom", "GB"),
    ("macau", "Macau", "MO"),
];

/// Major demonyms mapped to country label & ISO-2 code.
const DEMONYMS: &[(&str, &str, &str)] = &[
    ("south african", "South Africa", "ZA"),
    ("brazilian", "Brazil", "BR"),
    ("nigerian", "Nigeria", "NG"),
    ("japanese", "Japan", "JP"),
    ("ukrainian", "Ukraine", "UA"),
    ("iranian", "Iran", "IR"),
    ("mexican", "Mexico", "MX"),
    ("indian", "India", "IN"),
    ("kenyan", "Kenya", "KE"),
    ("turkish", "Turkey", "TR"),
    ("canadian", "Canada", "CA"),
    ("korean", "South Korea", "KR"),
    ("filipino", "Philippines", "PH"),
    ("vietnamese", "Vietnam", "VN"),
    ("indonesian", "Indonesia", "ID"),
    ("argentine", "Argentina", "AR"),
    ("colombian", "Colombia", "CO"),
    ("algerian", "Algeria", "DZ"),
    ("belgian", "Belgium", "BE"),
    ("australian", "Australia", "AU"),
    ("british", "United Kingdom", "GB"),
    ("french", "France", "FR"),
    ("german", "Germany", "DE"),
    ("spanish", "Spain", "ES"),
    ("italian", "Italy", "IT"),
    ("polish", "Poland", "PL"),
    ("swedish", "Sweden", "SE"),
    ("norwegian", "Norway", "NO"),
    ("egyptian", "Egypt", "EG"),
    ("saudi", "Saudi Arabia", "SA"),
    ("israeli", "Israel", "IL"),
    ("palestinian", "Palestine", "PS"),
    ("syrian", "Syria", "SY"),
    ("iraqi", "Iraq", "IQ"),
    ("pakistani", "Pakistan", "PK"),
    ("bangladeshi", "Bangladesh", "BD"),
    ("thai", "Thailand", "TH"),
    ("malaysian", "Malaysia", "MY"),
    ("taiwanese", "Taiwan", "TW"),
    ("chinese", "China", "CN"),
    ("russian", "Russia", "RU"),
    ("ethiopian", "Ethiopia", "ET"),
    ("ghanaian", "Ghana", "GH"),
    ("moroccan", "Morocco", "MA"),
    ("chilean", "Chile", "CL"),
    ("peruvian", "Peru", "PE"),
    ("venezuelan", "Venezuela", "VE"),
    ("cuban", "Cuba", "CU"),
];

/// Case-sensitive tokens matched ONLY against original casing so `"with us"` never pins to USA!
const CASE_SENSITIVE_CODES: &[(&str, &str, &str)] = &[
    ("U.S.A.", "United States", "US"),
    ("USA", "United States", "US"),
    ("U.S.", "United States", "US"),
    ("US", "United States", "US"),
    ("U.K.", "United Kingdom", "GB"),
    ("UK", "United Kingdom", "GB"),
    ("UAE", "UAE", "AE"),
    ("NATO", "Brussels / NATO", "BE"),
];

fn contains_case_sensitive_word(haystack: &str, needle: &str) -> bool {
    let bytes = haystack.as_bytes();
    let nlen = needle.len();
    let mut start = 0usize;
    while let Some(pos) = haystack[start..].find(needle) {
        let abs = start + pos;
        let left_ok = abs == 0 || !bytes[abs - 1].is_ascii_alphanumeric();
        let right_idx = abs + nlen;
        let right_ok = right_idx >= bytes.len() || !bytes[right_idx].is_ascii_alphanumeric();
        if left_ok && right_ok {
            return true;
        }
        start = abs + 1;
    }
    false
}

/// Hardened geolocation scoring headline hits 3x higher than summary hits, with
/// longest-match disambiguation and case-sensitive `US`/`UK`/`UAE` matching.
pub fn geolocate_headline_summary(
    title: &str,
    summary: &str,
    default_region: Option<(&'static str, &'static str, &'static str, f64, f64)>,
) -> Option<GeoMatch> {
    let title_low = title.to_ascii_lowercase();
    let sum_low = summary.to_ascii_lowercase();

    // Key: (iso2, label) -> (score, best_precision, lat, lon, longest_len)
    let mut scores: HashMap<(&'static str, &'static str), (u32, LocationPrecision, f64, f64, usize)> =
        HashMap::new();

    let mut add_hit = |iso2: &'static str,
                       label: &'static str,
                       lat: f64,
                       lon: f64,
                       prec: LocationPrecision,
                       weight: u32,
                       mlen: usize| {
        let entry = scores
            .entry((iso2, label))
            .or_insert((0, prec, lat, lon, mlen));
        entry.0 += weight;
        if mlen > entry.4 {
            entry.4 = mlen;
        }
        if matches!(prec, LocationPrecision::City) {
            entry.1 = LocationPrecision::City;
            entry.2 = lat;
            entry.3 = lon;
        }
    };

    // 1. Cities & chokepoints (highest specificity, bonus for longest match)
    for &(needle, label, iso2, lat, lon) in CITY_GAZETTEER {
        if contains_word_phrase(&title_low, needle) {
            add_hit(iso2, label, lat, lon, LocationPrecision::City, 12 + needle.len() as u32 / 4, needle.len());
        } else if contains_word_phrase(&sum_low, needle) {
            add_hit(iso2, label, lat, lon, LocationPrecision::City, 4 + needle.len() as u32 / 6, needle.len());
        }
    }

    // 2. Countries (track longest matched phrase per text so "South Sudan" suppresses "Sudan")
    let mut title_country_spans: Vec<&'static str> = Vec::new();
    let mut sum_country_spans: Vec<&'static str> = Vec::new();
    for &(needle, label, iso2) in COUNTRY_NAMES {
        let Some((lat, lon)) = country_centroid(iso2) else {
            continue;
        };
        let suppressed_in_title = title_country_spans
            .iter()
            .any(|longer| longer.len() > needle.len() && longer.contains(needle));
        if !suppressed_in_title && contains_word_phrase(&title_low, needle) {
            title_country_spans.push(needle);
            add_hit(iso2, label, lat, lon, LocationPrecision::Country, 9 + needle.len() as u32 / 4, needle.len());
            continue;
        }
        let suppressed_in_sum = sum_country_spans
            .iter()
            .any(|longer| longer.len() > needle.len() && longer.contains(needle));
        if !suppressed_in_sum && contains_word_phrase(&sum_low, needle) {
            sum_country_spans.push(needle);
            add_hit(iso2, label, lat, lon, LocationPrecision::Country, 3 + needle.len() as u32 / 6, needle.len());
        }
    }

    // 3. Demonyms
    for &(needle, label, iso2) in DEMONYMS {
        let Some((lat, lon)) = country_centroid(iso2) else {
            continue;
        };
        if contains_word_phrase(&title_low, needle) {
            add_hit(iso2, label, lat, lon, LocationPrecision::Country, 9, needle.len());
        } else if contains_word_phrase(&sum_low, needle) {
            add_hit(iso2, label, lat, lon, LocationPrecision::Country, 3, needle.len());
        }
    }

    // 4. Case-sensitive abbreviations on ORIGINAL text ("with us" NEVER matches US!)
    for &(needle, label, iso2) in CASE_SENSITIVE_CODES {
        let Some((lat, lon)) = country_centroid(iso2) else {
            continue;
        };
        if contains_case_sensitive_word(title, needle) {
            add_hit(iso2, label, lat, lon, LocationPrecision::Country, 9, needle.len());
        } else if contains_case_sensitive_word(summary, needle) {
            add_hit(iso2, label, lat, lon, LocationPrecision::Country, 3, needle.len());
        }
    }

    if let Some(((iso2, label), (_score, prec, lat, lon, _))) = scores.into_iter().max_by(|a, b| {
        a.1 .0
            .cmp(&b.1 .0)
            .then_with(|| a.1 .4.cmp(&b.1 .4))
            .then_with(|| {
                let pa = u8::from(a.1 .1 == LocationPrecision::City);
                let pb = u8::from(b.1 .1 == LocationPrecision::City);
                pa.cmp(&pb)
            })
    }) {
        return Some(GeoMatch {
            label: label.to_string(),
            iso2: iso2.to_string(),
            macro_region: iso2_to_macro_region(iso2),
            lat: lat.clamp(-85.0, 85.0),
            lon: lon.clamp(-179.5, 179.5),
            precision: prec,
        });
    }

    default_region.map(|(label, iso2, macro_region, lat, lon)| GeoMatch {
        label: label.to_string(),
        iso2: iso2.to_string(),
        macro_region,
        lat: lat.clamp(-85.0, 85.0),
        lon: lon.clamp(-179.5, 179.5),
        precision: LocationPrecision::Region,
    })
}

fn is_military_headline(text: &str) -> bool {
    let low = text.to_ascii_lowercase();
    [
        "military", "troop", "navy", "warship", "missile", "strike", "exercise", "drill",
        "nato", "army", "air force", "drone", "carrier", "defense", "defence", "deployment",
        "fighter jet", "artillery", "ceasefire", "soldier", "submarine", "nuclear",
    ]
    .iter()
    .any(|kw| low.contains(kw))
}

fn skip_stub_url(url: &str) -> bool {
    let url_low = url.to_ascii_lowercase();
    url_low.contains("/video/")
        || url_low.contains("/videos/")
        || url_low.contains("/gallery/")
        || url_low.contains("/program/")
        || url_low.contains("/av/")
        || url_low.contains("/podcasts/")
}

/// Parse RSS/RDF XML for a registered `NewsSource` using stable IDs and hardened geolocation.
pub fn parse_news_source_xml(xml: &str, src: &NewsSource, now: DateTime<Utc>) -> Vec<NewsItem> {
    let mut out = Vec::new();
    let mut cursor = 0usize;

    while let Some(rel) = xml[cursor..].find("<item") {
        let start = cursor + rel;
        let Some(end_rel) = xml[start..].find("</item>") else {
            break;
        };
        let item = &xml[start..start + end_rel + "</item>".len()];
        cursor = start + end_rel + "</item>".len();

        let title = extract_xml_tag_text(item, "title")
            .map(clean_xml_cdata)
            .unwrap_or_default();
        if title.is_empty() {
            continue;
        }
        let summary = extract_xml_tag_text(item, "description")
            .map(clean_xml_cdata)
            .unwrap_or_default();
        let url = extract_xml_tag_text(item, "link")
            .map(clean_xml_cdata)
            .unwrap_or_default();
        if skip_stub_url(&url) {
            continue;
        }
        let Some(geo) = geolocate_headline_summary(&title, &summary, src.default_region) else {
            continue;
        };
        let parsed_dt = extract_xml_tag_text(item, "pubDate")
            .or_else(|| extract_xml_tag_text(item, "dc:date"))
            .map(clean_xml_cdata)
            .and_then(|s| {
                DateTime::parse_from_rfc2822(s.trim())
                    .or_else(|_| DateTime::parse_from_rfc3339(s.trim()))
                    .ok()
            })
            .map(|dt| dt.with_timezone(&Utc));
        let date_known = parsed_dt.is_some();
        let time_utc = parsed_dt.unwrap_or_else(|| now - Duration::hours(12));

        let combined = format!("{title} {summary}");
        let is_military_related = is_military_headline(&combined);

        let inline_article_body = extract_xml_tag_text(item, "content:encoded")
            .or_else(|| {
                let raw_desc = extract_xml_tag_text(item, "description")?;
                if raw_desc.len() >= 450 && raw_desc.contains("<p") {
                    Some(raw_desc)
                } else {
                    None
                }
            })
            .and_then(|raw_html| {
                let unwrapped = raw_html
                    .trim()
                    .strip_prefix("<![CDATA[")
                    .and_then(|x| x.strip_suffix("]]>"))
                    .unwrap_or(raw_html);
                extract_article_body_from_html(unwrapped)
            });

        let id = canonical_news_id(&url, src.id, &title);
        let importance = compute_importance(is_military_related, geo.precision, date_known, 1);

        out.push(NewsItem {
            id,
            title,
            summary: summary.chars().take(600).collect(),
            source: src.id.to_string(),
            region_label: geo.label,
            country_iso2: geo.iso2,
            macro_region: geo.macro_region.to_string(),
            cluster_id: 0,
            corroboration_count: 1,
            corroborating_sources: Vec::new(),
            lat_deg: geo.lat,
            lon_deg: geo.lon,
            anchor_lat: geo.lat,
            anchor_lon: geo.lon,
            importance,
            lod_rank: 0,
            date_known,
            location_precision: geo.precision,
            street_address: None,
            time_utc,
            url,
            is_military_related,
            article_body: inline_article_body,
            article_fetching: false,
            geocode_attempted: false,
        });
        if out.len() >= 18 {
            break;
        }
    }
    out
}

/// Parse Spaceflight News API v4 JSON (`/v4/articles/?limit=15`).
pub fn parse_spaceflight_json(json: &str, src: &NewsSource, now: DateTime<Utc>) -> Vec<NewsItem> {
    let Ok(root) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    let Some(results) = root.get("results").and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in results.iter().take(15) {
        let title = entry
            .get("title")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        if title.is_empty() {
            continue;
        }
        let summary = entry
            .get("summary")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        let url = entry
            .get("url")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        let Some(geo) = geolocate_headline_summary(&title, &summary, src.default_region) else {
            continue;
        };
        let parsed_dt = entry
            .get("published_at")
            .and_then(|v| v.as_str())
            .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
            .map(|dt| dt.with_timezone(&Utc));
        let date_known = parsed_dt.is_some();
        let time_utc = parsed_dt.unwrap_or_else(|| now - Duration::hours(12));
        let is_military_related = is_military_headline(&format!("{title} {summary}"));
        let id = canonical_news_id(&url, src.id, &title);
        let importance = compute_importance(is_military_related, geo.precision, date_known, 1);

        out.push(NewsItem {
            id,
            title,
            summary: summary.chars().take(600).collect(),
            source: src.id.to_string(),
            region_label: geo.label,
            country_iso2: geo.iso2,
            macro_region: geo.macro_region.to_string(),
            cluster_id: 0,
            corroboration_count: 1,
            corroborating_sources: Vec::new(),
            lat_deg: geo.lat,
            lon_deg: geo.lon,
            anchor_lat: geo.lat,
            anchor_lon: geo.lon,
            importance,
            lod_rank: 0,
            date_known,
            location_precision: geo.precision,
            street_address: None,
            time_utc,
            url,
            is_military_related,
            article_body: None,
            article_fetching: false,
            geocode_attempted: false,
        });
    }
    out
}

/// Compact normalized bundle payload returned by `terra-relay` `/api/news/bundle`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct NewsBundleItem {
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub published_unix: Option<i64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct NewsBundleResponse {
    #[serde(default)]
    pub updated_unix: i64,
    #[serde(default)]
    pub sources_ok: usize,
    #[serde(default)]
    pub sources_total: usize,
    #[serde(default)]
    pub items: Vec<NewsBundleItem>,
}

/// Parse `/api/news/bundle` JSON into geolocated `NewsItem`s ready for `merge_and_balance_news`.
pub fn parse_news_bundle_json(json: &str, now: DateTime<Utc>) -> Vec<NewsItem> {
    let Ok(bundle) = serde_json::from_str::<NewsBundleResponse>(json) else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(bundle.items.len());
    for raw in bundle.items {
        let title = crate::feeds::events::decode_html_entities_clean(&raw.title);
        let summary = crate::feeds::events::decode_html_entities_clean(&raw.summary);
        if title.trim().is_empty() || skip_stub_url(&raw.url) {
            continue;
        }
        let default_region = find_source(&raw.source).and_then(|s| s.default_region);
        let Some(geo) = geolocate_headline_summary(&title, &summary, default_region) else {
            continue;
        };
        let (date_known, time_utc) = match raw.published_unix {
            Some(ts) if ts > 0 => (
                true,
                DateTime::from_timestamp(ts, 0).unwrap_or_else(|| now - Duration::hours(12)),
            ),
            _ => (false, now - Duration::hours(12)),
        };
        let is_military_related = is_military_headline(&format!("{title} {summary}"));
        let id = canonical_news_id(&raw.url, &raw.source, &title);
        let importance = compute_importance(is_military_related, geo.precision, date_known, 1);

        out.push(NewsItem {
            id,
            title,
            summary: summary.chars().take(400).collect(),
            source: raw.source,
            region_label: geo.label,
            country_iso2: geo.iso2,
            macro_region: geo.macro_region.to_string(),
            cluster_id: 0,
            corroboration_count: 1,
            corroborating_sources: Vec::new(),
            lat_deg: geo.lat,
            lon_deg: geo.lon,
            anchor_lat: geo.lat,
            anchor_lon: geo.lon,
            importance,
            lod_rank: 0,
            date_known,
            location_precision: geo.precision,
            street_address: None,
            time_utc,
            url: raw.url,
            is_military_related,
            article_body: None,
            article_fetching: false,
            geocode_attempted: false,
        });
    }
    out
}

fn compute_importance(
    is_military: bool,
    precision: LocationPrecision,
    date_known: bool,
    corroboration_count: u16,
) -> f32 {
    let mut score = 1.0_f32;
    if is_military {
        score += 0.45;
    }
    if matches!(precision, LocationPrecision::City | LocationPrecision::Landmark | LocationPrecision::Street) {
        score += 0.25;
    } else if matches!(precision, LocationPrecision::Region) {
        score += 0.1;
    }
    if date_known {
        score += 0.15;
    }
    score += (corroboration_count.saturating_sub(1) as f32) * 0.6;
    score
}

fn title_tokens(title: &str) -> HashSet<String> {
    const STOP: &[&str] = &[
        "the", "and", "for", "with", "that", "this", "from", "into", "over", "after", "says",
        "said", "will", "have", "has", "been", "were", "what", "when", "where", "about", "more",
        "than", "amid", "as", "in", "on", "at", "of", "to", "by", "is", "are", "was", "be",
    ];
    title
        .split(|c: char| !c.is_alphanumeric())
        .map(|s| s.to_ascii_lowercase())
        .filter(|s| s.len() >= 3 && !STOP.contains(&s.as_str()))
        .collect()
}

fn jaccard_similarity(a: &HashSet<String>, b: &HashSet<String>) -> f32 {
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    let inter = a.intersection(b).count();
    let union = a.len() + b.len() - inter;
    if union == 0 {
        0.0
    } else {
        inter as f32 / union as f32
    }
}

/// Deduplicate by stable ID, cluster similar stories (same country or macro_region within 36h,
/// Jaccard >= 0.50), enforce macro-region minimum quotas & per-country cap (max 8 pins),
/// preserve `article_body` & `geocode_attempted` from `existing`, spread overlapping pins
/// deterministically around `anchor_lat`/`anchor_lon`, and assign `lod_rank`.
pub fn merge_and_balance_news(existing: &[NewsItem], incoming: Vec<NewsItem>) -> Vec<NewsItem> {
    // 1. Index existing article bodies & geocode flags by stable ID
    let mut prev_meta: HashMap<&str, (&Option<String>, bool, &Option<String>, Option<(f64, f64, LocationPrecision)>)> =
        HashMap::with_capacity(existing.len());
    for ex in existing {
        let precise_override = if matches!(ex.location_precision, LocationPrecision::Street | LocationPrecision::Landmark) {
            Some((ex.anchor_lat, ex.anchor_lon, ex.location_precision))
        } else {
            None
        };
        prev_meta.insert(
            ex.id.as_str(),
            (&ex.article_body, ex.geocode_attempted, &ex.street_address, precise_override),
        );
    }

    // 2. Deduplicate exact stable IDs, keeping richest/freshest item
    let mut by_id: HashMap<String, NewsItem> = HashMap::with_capacity(incoming.len());
    for mut item in incoming {
        if let Some((prev_body, prev_geo, prev_addr, prev_pos)) = prev_meta.get(item.id.as_str()) {
            if item.article_body.is_none() && prev_body.is_some() {
                item.article_body = (*prev_body).clone();
            }
            if *prev_geo {
                item.geocode_attempted = true;
            }
            if item.street_address.is_none() && prev_addr.is_some() {
                item.street_address = (*prev_addr).clone();
            }
            if let Some((la, lo, prec)) = prev_pos {
                item.anchor_lat = *la;
                item.anchor_lon = *lo;
                item.location_precision = *prec;
            }
        }
        item.lat_deg = item.anchor_lat;
        item.lon_deg = item.anchor_lon;
        if item.macro_region.is_empty() && !item.country_iso2.is_empty() {
            item.macro_region = iso2_to_macro_region(&item.country_iso2).to_string();
        }
        let replace = match by_id.get(&item.id) {
            None => true,
            Some(cur) => {
                (item.date_known, item.time_utc, item.summary.len())
                    > (cur.date_known, cur.time_utc, cur.summary.len())
            }
        };
        if replace {
            by_id.insert(item.id.clone(), item);
        }
    }

    let mut items: Vec<NewsItem> = by_id.into_values().collect();
    // Sort freshest + richest first before clustering so primary pin is strongest candidate
    items.sort_by(|a, b| {
        b.date_known
            .cmp(&a.date_known)
            .then_with(|| b.time_utc.cmp(&a.time_utc))
            .then_with(|| b.summary.len().cmp(&a.summary.len()))
            .then_with(|| a.id.cmp(&b.id))
    });

    // 3. Story clustering: same country_iso2 (or macro_region if empty) within 36h, Jaccard >= 0.50
    let mut clusters: Vec<NewsItem> = Vec::with_capacity(items.len());
    let mut cluster_tokens: Vec<HashSet<String>> = Vec::with_capacity(items.len());
    for item in items {
        let toks = title_tokens(&item.title);
        let mut matched_idx: Option<usize> = None;
        for (i, primary) in clusters.iter().enumerate() {
            let same_geo = if !item.country_iso2.is_empty() && !primary.country_iso2.is_empty() {
                item.country_iso2 == primary.country_iso2
            } else {
                item.macro_region == primary.macro_region
            };
            if !same_geo {
                continue;
            }
            let age_diff_s = (primary.time_utc - item.time_utc).num_seconds().abs();
            if age_diff_s > 36 * 3600 {
                continue;
            }
            if jaccard_similarity(&toks, &cluster_tokens[i]) >= 0.50 {
                matched_idx = Some(i);
                break;
            }
        }
        if let Some(idx) = matched_idx {
            let primary = &mut clusters[idx];
            if primary.source != item.source
                && !primary.corroborating_sources.iter().any(|s| s == &item.source)
            {
                primary.corroborating_sources.push(item.source.clone());
                primary.corroboration_count = primary.corroboration_count.saturating_add(1);
            }
            if primary.article_body.is_none() && item.article_body.is_some() {
                primary.article_body = item.article_body;
            }
            if item.summary.len() > primary.summary.len() {
                primary.summary = item.summary;
            }
            if item.is_military_related {
                primary.is_military_related = true;
            }
            primary.importance = compute_importance(
                primary.is_military_related,
                primary.location_precision,
                primary.date_known,
                primary.corroboration_count,
            );
        } else {
            let mut primary = item;
            primary.cluster_id = fnv1a64(primary.id.as_bytes());
            primary.importance = compute_importance(
                primary.is_military_related,
                primary.location_precision,
                primary.date_known,
                primary.corroboration_count,
            );
            clusters.push(primary);
            cluster_tokens.push(toks);
        }
    }

    // Rank clusters by importance then freshness (military is a bonus, never hard truncation!)
    clusters.sort_by(|a, b| {
        b.importance
            .partial_cmp(&a.importance)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| b.time_utc.cmp(&a.time_utc))
            .then_with(|| a.cluster_id.cmp(&b.cluster_id))
    });

    // 4. Macro-region minimum quotas + per-country cap (max 8 pins/country) up to MERGED_NEWS_LIMIT (240)
    const REGION_QUOTAS: &[(&str, usize)] = &[
        ("AMERICAS", 16),
        ("LATAM", 16),
        ("EUROPE", 20),
        ("MENA", 18),
        ("AFRICA", 20),
        ("SOUTH_ASIA", 14),
        ("ASIA_PAC", 20),
        ("EURASIA", 10),
        ("OCEANIA", 10),
    ];

    let mut selected: Vec<NewsItem> = Vec::with_capacity(MERGED_NEWS_LIMIT);
    let mut used = vec![false; clusters.len()];
    let mut country_counts: HashMap<String, usize> = HashMap::new();

    // Pass 1: satisfy minimum quotas per macro region
    for &(region, quota) in REGION_QUOTAS {
        let mut taken = 0usize;
        for (idx, item) in clusters.iter().enumerate() {
            if taken >= quota || selected.len() >= MERGED_NEWS_LIMIT {
                break;
            }
            if used[idx] || item.macro_region != region {
                continue;
            }
            if !item.country_iso2.is_empty() {
                let c = country_counts.entry(item.country_iso2.clone()).or_insert(0);
                if *c >= MAX_PINS_PER_COUNTRY {
                    continue;
                }
                *c += 1;
            }
            used[idx] = true;
            selected.push(item.clone());
            taken += 1;
        }
    }

    // Pass 2: fill remaining buffer up to 240 respecting per-country cap
    for (idx, item) in clusters.iter().enumerate() {
        if selected.len() >= MERGED_NEWS_LIMIT {
            break;
        }
        if used[idx] {
            continue;
        }
        if !item.country_iso2.is_empty() {
            let c = country_counts.entry(item.country_iso2.clone()).or_insert(0);
            if *c >= MAX_PINS_PER_COUNTRY {
                continue;
            }
            *c += 1;
        }
        used[idx] = true;
        selected.push(item.clone());
    }

    // 5. Sort by importance + freshness to assign stable `lod_rank` (1..=N)
    selected.sort_by(|a, b| {
        b.corroboration_count
            .cmp(&a.corroboration_count)
            .then_with(|| {
                b.importance
                    .partial_cmp(&a.importance)
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .then_with(|| b.time_utc.cmp(&a.time_utc))
            .then_with(|| a.cluster_id.cmp(&b.cluster_id))
    });
    for (i, item) in selected.iter_mut().enumerate() {
        item.lod_rank = (i + 1) as u16;
    }

    // 6. Deterministic spiral spread sorted by stable `cluster_id` while preserving `anchor_lat`/`anchor_lon`
    spread_pins_deterministic(&mut selected);

    // Final order: `lod_rank` ascending (most important/corroborated/fresh first)
    selected.sort_by_key(|it| it.lod_rank);
    selected
}

/// Deterministic golden-angle spiral pin spread (`0.55°` land / `0.35°` maritime,
/// max radial cap `1.6°`) ordered by stable `cluster_id` while preserving `anchor_lat`/`anchor_lon`.
pub fn spread_pins_deterministic(items: &mut [NewsItem]) {
    const GOLDEN_ANGLE: f64 = 2.399_963_229_728_653;
    const MAX_RADIUS_DEG: f64 = 1.6;

    items.sort_by_key(|it| it.cluster_id);
    let mut placed: Vec<(f64, f64)> = Vec::with_capacity(items.len());

    for item in items.iter_mut() {
        let base_lat = item.anchor_lat;
        let base_lon = item.anchor_lon;
        let is_maritime = is_maritime_region(&item.region_label)
            || item.source == "SUBTEL-CABLE"
            || item.source == "GCAPTAIN";
        let step_r = if is_maritime { 0.35_f64 } else { 0.55_f64 };
        let min_sep = step_r * 0.92;
        let cos_lat = base_lat.to_radians().cos().abs().max(0.25);

        let mut cand_lat = base_lat;
        let mut cand_lon = base_lon;
        for ring in 0..24usize {
            let collides = placed.iter().any(|&(pl, po)| {
                let dlat = cand_lat - pl;
                let dlon = (cand_lon - po) * cos_lat;
                (dlat * dlat + dlon * dlon).sqrt() < min_sep
            });
            if !collides {
                break;
            }
            let r = (step_r * ((ring + 1) as f64).sqrt()).min(MAX_RADIUS_DEG);
            let ang = (ring as f64 + 1.0) * GOLDEN_ANGLE;
            cand_lat = (base_lat + r * ang.sin()).clamp(-84.5, 84.5);
            cand_lon = (base_lon + (r * ang.cos()) / cos_lat).clamp(-179.5, 179.5);
        }
        item.lat_deg = cand_lat;
        item.lon_deg = cand_lon;
        placed.push((cand_lat, cand_lon));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_item(id_url: &str, source: &str, title: &str, summary: &str, dt: DateTime<Utc>) -> NewsItem {
        let geo = geolocate_headline_summary(title, summary, None).unwrap();
        let mil = is_military_headline(&format!("{title} {summary}"));
        let id = canonical_news_id(id_url, source, title);
        NewsItem {
            id,
            title: title.into(),
            summary: summary.into(),
            source: source.into(),
            region_label: geo.label,
            country_iso2: geo.iso2,
            macro_region: geo.macro_region.into(),
            cluster_id: 0,
            corroboration_count: 1,
            corroborating_sources: Vec::new(),
            lat_deg: geo.lat,
            lon_deg: geo.lon,
            anchor_lat: geo.lat,
            anchor_lon: geo.lon,
            importance: 1.0,
            lod_rank: 0,
            date_known: true,
            location_precision: geo.precision,
            street_address: None,
            time_utc: dt,
            url: id_url.into(),
            is_military_related: mil,
            article_body: None,
            article_fetching: false,
            geocode_attempted: false,
        }
    }

    #[test]
    fn lowercase_with_us_never_pins_to_united_states() {
        assert!(geolocate_headline_summary("Come celebrate with us at the summit", "Join us today", None).is_none());
        let us_hit = geolocate_headline_summary("US envoy arrives for talks", "Details follow", None).unwrap();
        assert_eq!(us_hit.iso2, "US");
        let uk_hit = geolocate_headline_summary("UK inflation eases in October", "", None).unwrap();
        assert_eq!(uk_hit.iso2, "GB");
        let uae_hit = geolocate_headline_summary("UAE signs solar pact", "", None).unwrap();
        assert_eq!(uae_hit.iso2, "AE");
    }

    #[test]
    fn seattle_and_chelsea_are_never_maritime() {
        assert!(!is_maritime_region("Seattle, US"));
        assert!(!is_maritime_region("Chelsea, London"));
        assert!(is_maritime_region("Red Sea"));
        assert!(is_maritime_region("Baltic Sea"));
        assert!(is_maritime_region("Strait of Hormuz"));
    }

    #[test]
    fn stable_fnv1a_id_is_order_and_query_independent() {
        let a = canonical_news_id("https://www.BBC.co.uk/news/world-123/?utm_source=rss&ref=1", "BBC", "Headline A");
        let b = canonical_news_id("https://www.bbc.co.uk/news/world-123#top", "BBC", "Headline B");
        assert_eq!(a, b);
        assert!(a.starts_with("news_") && a.len() == 21);
    }

    #[test]
    fn demonyms_longest_match_and_headline_weighting() {
        let br = geolocate_headline_summary("Brazilian exporters boost soybean shipments", "", None).unwrap();
        assert_eq!(br.iso2, "BR");
        let ng = geolocate_headline_summary("Nigerian senate passes power bill", "", None).unwrap();
        assert_eq!(ng.iso2, "NG");
        let ss = geolocate_headline_summary("South Sudan peace monitors deploy", "", None).unwrap();
        assert_eq!(ss.iso2, "SS");
        let pg = geolocate_headline_summary("Papua New Guinea volcano advisory", "", None).unwrap();
        assert_eq!(pg.iso2, "PG");
        // Headline hit (Japan, 3x weight) beats summary hit (France)
        let weighted = geolocate_headline_summary("Japan opens new rail corridor", "Analysts in France react", None).unwrap();
        assert_eq!(weighted.iso2, "JP");
    }

    #[test]
    fn default_region_fallback_uses_region_precision_and_missing_date_backdates() {
        let src = find_source("DAILY-MAVERICK").unwrap();
        let now = Utc::now();
        let rss = r#"<rss><channel><item>
            <title>Local grid maintenance scheduled overnight</title>
            <description>Technicians inspect substation relays.</description>
            <link>https://www.dailymaverick.co.za/article/grid-1/</link>
        </item></channel></rss>"#;
        let items = parse_news_source_xml(rss, src, now);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].country_iso2, "ZA");
        assert_eq!(items[0].location_precision, LocationPrecision::Region);
        assert!(!items[0].date_known);
        let age_h = (now - items[0].time_utc).num_hours();
        assert!((11..=13).contains(&age_h), "undated item should fall back to ~now-12h, got {age_h}h");
    }

    #[test]
    fn jaccard_clustering_corroborates_and_preserves_body() {
        let now = Utc::now();
        let mut ex = mk_item(
            "https://www.bbc.co.uk/news/ukraine-rail-1",
            "BBC-EUROPE",
            "Ukraine restores major railway power line overnight",
            "Engineers repaired damaged substations.",
            now,
        );
        ex.article_body = Some("Full saved editorial body.".into());
        ex.geocode_attempted = true;

        let inc1 = mk_item(
            "https://www.bbc.co.uk/news/ukraine-rail-1?utm=x",
            "BBC-EUROPE",
            "Ukraine restores major railway power line overnight",
            "Short summary.",
            now,
        );
        let inc2 = mk_item(
            "https://www.theguardian.com/world/ukraine-rail-2",
            "GDN-EUROPE",
            "Ukraine restores major railway power line after overnight repairs",
            "Longer corroborating summary from Guardian.",
            now - Duration::hours(2),
        );
        let merged = merge_and_balance_news(&[ex], vec![inc1, inc2]);
        assert_eq!(merged.len(), 1, "near-duplicate stories within 36h should cluster");
        assert_eq!(merged[0].corroboration_count, 2);
        assert_eq!(merged[0].corroborating_sources, vec!["GDN-EUROPE".to_string()]);
        assert_eq!(merged[0].article_body.as_deref(), Some("Full saved editorial body."));
        assert!(merged[0].geocode_attempted);
    }

    #[test]
    fn macro_region_quotas_prevent_flood_and_cap_country() {
        let now = Utc::now();
        let mut incoming = Vec::new();
        // Flood 40 stories in US
        for i in 0..40 {
            incoming.push(mk_item(
                &format!("https://npr.org/us-{i}"),
                "NPR-WORLD",
                &format!("Washington policy debate topic number {i} alpha{i} beta{i}"),
                "US domestic news",
                now - Duration::minutes(i),
            ));
        }
        // Add 6 distinct regional stories each from Africa, LATAM, Oceania
        let af_topics = [
            "Nairobi commuter rail opens new station",
            "Kenya expands geothermal drilling in Rift Valley",
            "Mombasa port records container cargo surge",
            "Kenyan parliament debates agricultural subsidies",
            "Kisumu ferry fleet upgrades sonar navigation",
            "Kenya launches mobile drought insurance program",
        ];
        let la_topics = [
            "Buenos Aires subway extends evening hours",
            "Argentina signs lithium export framework deal",
            "Patagonia wind farm connects to national grid",
            "Cordoba aerospace lab tests small satellite",
            "Rosario grain terminal dredges river channel",
            "Mendoza vineyards adopt drip irrigation sensors",
        ];
        let oc_topics = [
            "Wellington coastal tide gauges transmit live data",
            "Auckland harbour bridge schedules steel painting",
            "New Zealand approves offshore seabed survey",
            "Christchurch hospital opens solar backup wing",
            "Dunedin marine center tags southern right whales",
            "Hamilton rail depot deploys electric locomotives",
        ];
        for i in 0..6 {
            incoming.push(mk_item(
                &format!("https://africanews.com/kenya-{i}"),
                "AFRICANEWS",
                af_topics[i],
                "Kenya regional update",
                now - Duration::hours(4) - Duration::minutes(i as i64),
            ));
            incoming.push(mk_item(
                &format!("https://batimes.com.ar/ar-{i}"),
                "BA-TIMES",
                la_topics[i],
                "Argentina regional update",
                now - Duration::hours(5) - Duration::minutes(i as i64),
            ));
            incoming.push(mk_item(
                &format!("https://rnz.co.nz/nz-{i}"),
                "RNZ-NATIONAL",
                oc_topics[i],
                "New Zealand update",
                now - Duration::hours(6) - Duration::minutes(i as i64),
            ));
        }
        let merged = merge_and_balance_news(&[], incoming);
        let us_count = merged.iter().filter(|n| n.country_iso2 == "US").count();
        let af_count = merged.iter().filter(|n| n.macro_region == "AFRICA").count();
        let la_count = merged.iter().filter(|n| n.macro_region == "LATAM").count();
        let oc_count = merged.iter().filter(|n| n.macro_region == "OCEANIA").count();
        assert!(us_count <= MAX_PINS_PER_COUNTRY, "US should be capped at {MAX_PINS_PER_COUNTRY}, got {us_count}");
        assert_eq!(af_count, 6);
        assert_eq!(la_count, 6);
        assert_eq!(oc_count, 6);
    }

    #[test]
    fn news_visible_respects_lod_rank_and_filter() {
        let now = Utc::now();
        let mut item = mk_item("https://bbc.co.uk/nairobi-1", "BBC-AFRICA", "Nairobi rail launch", "", now);
        item.lod_rank = 50;
        assert!(!news_visible(&item, 18_000.0, NewsFilter::All));
        assert!(news_visible(&item, 9_000.0, NewsFilter::All));
        assert!(news_visible(&item, 9_000.0, NewsFilter::Africa));
        assert!(!news_visible(&item, 9_000.0, NewsFilter::Europe));
        assert!(!news_visible(&item, 9_000.0, NewsFilter::Military));
    }

    #[test]
    fn registry_excludes_banned_providers_and_includes_un_asiapac() {
        for src in NEWS_SOURCES {
            let low = src.url.to_ascii_lowercase();
            assert!(!low.contains("gdeltproject.org"), "banned GDELT found");
            assert!(!low.contains("news.google.com"), "banned Google News redirect found");
            assert!(!low.contains("reliefweb.int"), "banned ReliefWeb found");
        }
        assert!(find_source("UN-ASIAPAC").is_some(), "UN News Asia-Pacific must stay wired");
        assert!(find_source("SPACEFLIGHT-V4").is_some());
    }
}
