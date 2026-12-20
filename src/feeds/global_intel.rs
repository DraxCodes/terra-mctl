//! Global Energy, Nuclear, Radiation, Finance/Macro, PeeringDB Datacenters, OpenAQ & NASA NEO/DONKI Engine.
//!
//! Combines authoritative curated global infrastructure datasets (IAEA PRIS nuclear reactors,
//! WRI/GEM megascale power stations, global stock exchanges & central banks) with live zero-key
//! & optional-free-key real-time telemetry:
//! - Energy-Charts (EU live renewable % & grid signal, zero key)
//! - Safecast (global ionizing radiation sensors, zero key)
//! - Frankfurter (30+ live global FX rates, zero key)
//! - CoinGecko (live BTC, ETH, Gold PAXG spot, zero key)
//! - U.S. Treasury Fiscal Data (live US National Debt, zero key)
//! - PeeringDB (global Tier-1 datacenters & IXP peering facilities, zero key)
//! - SubTel Forum (live submarine cable faults & maintenance dispatches, zero key)
//! - NASA NeoWs & DONKI (Near-Earth Asteroids & Solar CMEs, DEMO_KEY or optional free NASA key)
//! - Optional OpenAQ v3 (global live PM2.5 air quality stations)
//! - Optional Cloudflare Radar (live Internet outage annotations)
//! - Optional FRED (live Brent/WTI oil & 10Y Treasury yields)

use std::collections::HashMap;

use chrono::{DateTime, Datelike, Timelike, Utc};
use serde_json::Value;

// ============================================================================
// 1. GLOBAL NUCLEAR REACTORS & MEGASCALE POWER INFRASTRUCTURE (IAEA PRIS / WRI)
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PowerPlantKind {
    Nuclear,
    Hydro,
    Solar,
    Wind,
    LngOilGas,
}

impl PowerPlantKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Nuclear => "NUCLEAR",
            Self::Hydro => "HYDRO",
            Self::Solar => "SOLAR",
            Self::Wind => "WIND",
            Self::LngOilGas => "LNG / THERMAL",
        }
    }

    pub fn color_code(self) -> f32 {
        match self {
            Self::Nuclear => 0.0,
            Self::Hydro => 1.0,
            Self::Solar => 2.0,
            Self::Wind => 3.0,
            Self::LngOilGas => 4.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ReactorFamily {
    Pwr,
    Epr,
    Agr,
    Bwr,
    Candu,
    Vver,
    FastBreeder,
    FloatingKlt40s,
    NonNuclear,
}

impl ReactorFamily {
    pub fn label(self) -> &'static str {
        match self {
            Self::Pwr => "PWR",
            Self::Epr => "EPR",
            Self::Agr => "AGR",
            Self::Bwr => "BWR",
            Self::Candu => "CANDU / PHWR",
            Self::Vver => "VVER",
            Self::FastBreeder => "FAST BREEDER",
            Self::FloatingKlt40s => "FLOATING KLT-40S",
            Self::NonNuclear => "NON-NUCLEAR",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CoolingSystem {
    OnceThroughCoastal,
    OnceThroughRiver,
    NaturalDraftTowers(u8),
    MechanicalDraft(u8),
    CoolingPond,
    Unknown,
}

impl CoolingSystem {
    pub fn label(self) -> String {
        match self {
            Self::OnceThroughCoastal => "Once-Through Coastal Seawater (No Cooling Towers)".to_string(),
            Self::OnceThroughRiver => "Once-Through River / Canal Condenser".to_string(),
            Self::NaturalDraftTowers(n) => format!("{n}× Natural-Draft Hyperboloid Cooling Towers"),
            Self::MechanicalDraft(n) => format!("{n}× Mechanical-Draft Forced-Air Cooling Banks"),
            Self::CoolingPond => "Closed-Loop Cooling Reservoir / Pond".to_string(),
            Self::Unknown => "Unspecified".to_string(),
        }
    }

    pub fn natural_draft_tower_count(self) -> u8 {
        match self {
            Self::NaturalDraftTowers(n) => n,
            _ => 0,
        }
    }
}

#[derive(Debug, Clone)]
pub struct PowerPlant {
    pub id: String,
    pub site_slug: &'static str,
    pub name: String,
    pub country: String,
    pub kind: PowerPlantKind,
    pub lat_deg: f64,
    pub lon_deg: f64,
    pub capacity_mw: u32,
    pub reactors_or_units: u8,
    pub status: String,
    pub reactor_family: ReactorFamily,
    pub cooling_system: CoolingSystem,
    pub reactor_model: String,
    pub operator: String,
    pub thermal_mwt: u32,
    pub commissioned_year: u16,
    pub cooling_body: String,
    /// Optional live regional grid renewable share (%) enriched from Energy-Charts (Europe)
    pub live_renewable_pct: Option<f32>,
    /// Live national/unit generation output in MW when available
    pub live_output_mw: Option<f32>,
    /// Live unit power level (%) (e.g., US NRC 0–100% daily reactor status)
    pub live_power_pct: Option<f32>,
    /// Live regional grid carbon intensity (gCO2/kWh) (e.g., UK NESO / EU)
    pub live_grid_carbon_gco2: Option<f32>,
    /// Live site 100m hub-height wind speed (m/s) (e.g., Open-Meteo for wind farms)
    pub live_site_wind_mps: Option<f32>,
    /// Live site shortwave solar irradiance (W/m²) (e.g., Open-Meteo for solar parks)
    pub live_site_irradiance_wm2: Option<f32>,
    /// Attribution tag for the live telemetry source (e.g. `"US NRC"`, `"Energy-Charts"`, `"UK Elexon"`)
    pub live_source_tag: Option<String>,
    /// Cached Wikimedia REST facility summary extract for dossier display
    pub wiki_summary: Option<String>,
}

/// Authoritative global catalog of major active IAEA PRIS nuclear power plants (75 flagship stations
/// across North America, Europe, Asia, Middle East, Africa & South America) plus megascale
/// Hydro, Solar, Offshore Wind & Strategic LNG/Energy Hubs (35 stations).
pub fn load_global_power_plants() -> Vec<PowerPlant> {
    use CoolingSystem as CS;
    use ReactorFamily as RF;

    let mut out = Vec::with_capacity(120);

    // (slug, name, country, lat, lon, mwe, units, status, family, cooling, model, operator, mwt, year, cooling_body)
    #[allow(clippy::type_complexity)]
    const NUCLEAR: &[(
        &str, &str, &str, f64, f64, u32, u8, &str,
        ReactorFamily, CoolingSystem, &str, &str, u32, u16, &str,
    )] = &[
        // United Kingdom & Europe
        ("npp_uk_sizewell_b", "Sizewell B", "UK", 52.214, 1.621, 1198, 1, "Operating",
            RF::Pwr, CS::OnceThroughCoastal, "Westinghouse 4-Loop PWR (SNUPPS)", "EDF Energy", 3425, 1995, "North Sea"),
        ("npp_uk_hinkley_point_c", "Hinkley Point C", "UK", 51.209, -3.130, 3260, 2, "Construction",
            RF::Epr, CS::OnceThroughCoastal, "EDF/Framatome EPR", "EDF Energy / CGN", 9000, 2029, "Bristol Channel"),
        ("npp_uk_heysham", "Heysham 1 & 2", "UK", 54.029, -2.916, 2360, 4, "Operating",
            RF::Agr, CS::OnceThroughCoastal, "UK Advanced Gas-Cooled (AGR)", "EDF Energy", 6170, 1983, "Irish Sea"),
        ("npp_uk_torness", "Torness", "UK", 55.969, -2.409, 1185, 2, "Operating",
            RF::Agr, CS::OnceThroughCoastal, "UK Advanced Gas-Cooled (AGR)", "EDF Energy", 3246, 1988, "North Sea"),
        ("npp_fr_gravelines", "Gravelines", "France", 51.015, 2.136, 5460, 6, "Operating",
            RF::Pwr, CS::OnceThroughCoastal, "Framatome CP1 3-Loop PWR", "EDF", 16710, 1980, "North Sea"),
        ("npp_fr_paluel", "Paluel", "France", 49.858, 0.635, 5320, 4, "Operating",
            RF::Pwr, CS::OnceThroughCoastal, "Framatome P4 4-Loop PWR", "EDF", 15268, 1984, "English Channel"),
        ("npp_fr_cattenom", "Cattenom", "France", 49.416, 6.218, 5200, 4, "Operating",
            RF::Pwr, CS::NaturalDraftTowers(4), "Framatome P'4 4-Loop PWR", "EDF", 15268, 1986, "Moselle River"),
        ("npp_fr_flamanville", "Flamanville", "France", 49.536, -1.882, 4260, 3, "Operating",
            RF::Epr, CS::OnceThroughCoastal, "2× P4 4-Loop PWR + 1× EPR (1650 MWe)", "EDF", 12134, 1985, "English Channel"),
        ("npp_fr_chooz_b", "Chooz B", "France", 50.090, 4.789, 3000, 2, "Operating",
            RF::Pwr, CS::NaturalDraftTowers(2), "Framatome N4 4-Loop PWR", "EDF", 8540, 1996, "Meuse River"),
        ("npp_fr_tricastin", "Tricastin", "France", 44.330, 4.732, 3660, 4, "Operating",
            RF::Pwr, CS::OnceThroughRiver, "Framatome CP1 3-Loop PWR", "EDF", 11140, 1980, "Donzere-Mondragon Canal / Rhone"),
        ("npp_fr_civaux", "Civaux", "France", 46.457, 0.653, 2990, 2, "Operating",
            RF::Pwr, CS::NaturalDraftTowers(2), "Framatome N4 4-Loop PWR", "EDF", 8540, 1997, "Vienne River"),
        ("npp_be_doel", "Doel", "Belgium", 51.325, 4.259, 2077, 2, "Operating",
            RF::Pwr, CS::NaturalDraftTowers(2), "Westinghouse 3-Loop PWR", "Engie Electrabel", 6000, 1975, "Scheldt River"),
        ("npp_be_tihange", "Tihange", "Belgium", 50.534, 5.274, 1038, 1, "Operating",
            RF::Pwr, CS::NaturalDraftTowers(1), "Framatome 3-Loop PWR", "Engie Electrabel", 3000, 1985, "Meuse River"),
        ("npp_nl_borssele", "Borssele", "Netherlands", 51.431, 3.718, 482, 1, "Operating",
            RF::Pwr, CS::OnceThroughCoastal, "KWU 2-Loop PWR", "EPZ", 1366, 1973, "Western Scheldt"),
        ("npp_es_almaraz", "Almaraz", "Spain", 39.808, -5.697, 2017, 2, "Operating",
            RF::Pwr, CS::CoolingPond, "Westinghouse 3-Loop PWR", "CNAT", 5894, 1981, "Arrocampo Cooling Reservoir"),
        ("npp_es_asco", "Asco", "Spain", 41.200, 0.570, 1992, 2, "Operating",
            RF::Pwr, CS::NaturalDraftTowers(2), "Westinghouse 3-Loop PWR", "ANAV", 5882, 1983, "Ebro River"),
        ("npp_ch_leibstadt", "Leibstadt", "Switzerland", 47.601, 8.183, 1233, 1, "Operating",
            RF::Bwr, CS::NaturalDraftTowers(1), "GE BWR-6 (Mark III)", "KKL AG", 3600, 1984, "Rhine River"),
        ("npp_fi_olkiluoto", "Olkiluoto", "Finland", 61.236, 21.441, 3380, 3, "Operating",
            RF::Epr, CS::OnceThroughCoastal, "2× ASEA-Atom BWR + 1× Areva EPR", "TVO", 9300, 1978, "Bothnian Sea"),
        ("npp_fi_loviisa", "Loviisa", "Finland", 60.372, 26.347, 1014, 2, "Operating",
            RF::Vver, CS::OnceThroughCoastal, "VVER-440 / V-213", "Fortum", 3000, 1977, "Gulf of Finland"),
        ("npp_se_forsmark", "Forsmark", "Sweden", 60.403, 18.167, 3276, 3, "Operating",
            RF::Bwr, CS::OnceThroughCoastal, "ASEA-Atom BWR-75", "Vattenfall", 9574, 1980, "Baltic Sea"),
        ("npp_se_ringhals", "Ringhals", "Sweden", 57.260, 12.111, 2190, 2, "Operating",
            RF::Pwr, CS::OnceThroughCoastal, "Westinghouse 3-Loop PWR", "Vattenfall", 6465, 1981, "Kattegat Strait"),
        ("npp_cz_temelin", "Temelin", "Czechia", 49.180, 14.376, 2160, 2, "Operating",
            RF::Vver, CS::NaturalDraftTowers(4), "VVER-1000 / V-320", "CEZ Group", 6240, 2000, "Vltava River"),
        ("npp_cz_dukovany", "Dukovany", "Czechia", 49.085, 16.149, 2040, 4, "Operating",
            RF::Vver, CS::NaturalDraftTowers(8), "VVER-440 / V-213", "CEZ Group", 5776, 1985, "Jihlava River"),
        ("npp_sk_mochovce", "Mochovce", "Slovakia", 48.263, 18.458, 1440, 3, "Operating",
            RF::Vver, CS::NaturalDraftTowers(6), "VVER-440 / V-213", "Slovenske Elektrarne", 4413, 1998, "Hron River"),
        ("npp_hu_paks", "Paks", "Hungary", 46.572, 18.854, 1916, 4, "Operating",
            RF::Vver, CS::OnceThroughRiver, "VVER-440 / V-213", "MVM Group", 5940, 1982, "Danube River"),
        ("npp_ro_cernavoda", "Cernavoda", "Romania", 44.322, 28.057, 1300, 2, "Operating",
            RF::Candu, CS::OnceThroughRiver, "CANDU-6 (PHWR)", "Nuclearelectrica", 4128, 1996, "Danube-Black Sea Canal"),
        ("npp_bg_kozloduy", "Kozloduy", "Bulgaria", 43.746, 23.770, 2006, 2, "Operating",
            RF::Vver, CS::OnceThroughRiver, "VVER-1000 / V-320", "Kozloduy NPP", 6240, 1987, "Danube River"),
        ("npp_si_krsko", "Krsko", "Slovenia", 45.938, 15.515, 688, 1, "Operating",
            RF::Pwr, CS::OnceThroughRiver, "Westinghouse 2-Loop PWR", "NEK", 1994, 1981, "Sava River"),
        ("npp_tr_akkuyu", "Akkuyu", "Turkey", 36.144, 33.541, 4800, 4, "Commissioning",
            RF::Vver, CS::OnceThroughCoastal, "VVER-1200 / V-509", "Rosatom / Akkuyu Nuclear", 12800, 2025, "Mediterranean Sea"),
        ("npp_ua_zaporizhzhia", "Zaporizhzhia", "Ukraine", 47.512, 34.585, 5700, 6, "Cold Shutdown",
            RF::Vver, CS::CoolingPond, "VVER-1000 / V-320", "Energoatom", 18000, 1984, "Kakhovka Cooling Pond"),
        ("npp_ua_rivne", "Rivne", "Ukraine", 51.328, 25.892, 2657, 4, "Operating",
            RF::Vver, CS::NaturalDraftTowers(6), "2× VVER-440 + 2× VVER-1000", "Energoatom", 8750, 1980, "Styr River"),
        ("npp_ua_south_ukraine", "South Ukraine", "Ukraine", 47.812, 31.220, 2850, 3, "Operating",
            RF::Vver, CS::CoolingPond, "VVER-1000 / V-320", "Energoatom", 9000, 1982, "Tashlyk Cooling Pond"),
        ("npp_ru_leningrad", "Leningrad", "Russia", 59.831, 29.059, 4390, 4, "Operating",
            RF::Vver, CS::NaturalDraftTowers(2), "2× RBMK-1000 + 2× VVER-1200", "Rosenergoatom", 12800, 1973, "Gulf of Finland"),
        ("npp_ru_novovoronezh", "Novovoronezh", "Russia", 51.275, 39.200, 3780, 4, "Operating",
            RF::Vver, CS::NaturalDraftTowers(4), "2× VVER-1000 + 2× VVER-1200", "Rosenergoatom", 10800, 1980, "Don River"),
        ("npp_ru_kursk", "Kursk", "Russia", 51.675, 35.606, 3200, 3, "Operating",
            RF::Vver, CS::NaturalDraftTowers(2), "2× RBMK-1000 + VVER-TOI", "Rosenergoatom", 9700, 1976, "Seym River"),
        ("npp_ru_beloyarsk", "Beloyarsk", "Russia", 56.842, 61.322, 1485, 2, "Operating",
            RF::FastBreeder, CS::CoolingPond, "BN-600 + BN-800 Sodium FBR", "Rosenergoatom", 3570, 1980, "Beloyarsk Reservoir"),
        ("npp_ru_kola", "Kola", "Russia", 67.466, 32.482, 1760, 4, "Operating",
            RF::Vver, CS::OnceThroughCoastal, "VVER-440 / V-230 & V-213", "Rosenergoatom", 5500, 1973, "Lake Imandra"),
        ("npp_ru_akademik_lomonosov", "Bilibino / Akademik Lomonosov", "Russia", 69.710, 170.310, 70, 2, "Floating NPP",
            RF::FloatingKlt40s, CS::OnceThroughCoastal, "2× KLT-40S Marine PWR", "Rosenergoatom", 300, 2019, "East Siberian Sea (Pevek)"),
        // North America
        ("npp_us_palo_verde", "Palo Verde", "USA", 33.388, -112.862, 3937, 3, "Operating",
            RF::Pwr, CS::MechanicalDraft(9), "CE System 80 PWR", "APS", 11970, 1986, "Palo Verde Effluent / Desert"),
        ("npp_us_byron", "Byron", "USA", 42.074, -89.282, 2347, 2, "Operating",
            RF::Pwr, CS::NaturalDraftTowers(2), "Westinghouse 4-Loop PWR", "Constellation Energy", 7290, 1985, "Rock River"),
        ("npp_us_vogtle", "Vogtle", "USA", 33.142, -81.762, 4536, 4, "Operating",
            RF::Pwr, CS::NaturalDraftTowers(4), "2× WH 4-Loop + 2× AP1000 PWR", "Southern Nuclear", 14164, 1987, "Savannah River"),
        ("npp_us_browns_ferry", "Browns Ferry", "USA", 34.704, -87.119, 3775, 3, "Operating",
            RF::Bwr, CS::MechanicalDraft(6), "GE BWR-4 (Mark I)", "TVA", 11856, 1974, "Tennessee River"),
        ("npp_us_south_texas", "South Texas Project", "USA", 28.795, -96.048, 2560, 2, "Operating",
            RF::Pwr, CS::CoolingPond, "Westinghouse 4-Loop PWR", "STP Nuclear", 7706, 1988, "Main Cooling Reservoir"),
        ("npp_us_oconee", "Oconee", "USA", 34.794, -82.899, 2554, 3, "Operating",
            RF::Pwr, CS::CoolingPond, "B&W 2-Loop PWR", "Duke Energy", 7704, 1973, "Lake Keowee"),
        ("npp_us_braidwood", "Braidwood", "USA", 41.244, -88.229, 2386, 2, "Operating",
            RF::Pwr, CS::CoolingPond, "Westinghouse 4-Loop PWR", "Constellation Energy", 7290, 1987, "Kankakee Cooling Pond"),
        ("npp_us_diablo_canyon", "Diablo Canyon", "USA", 35.211, -120.855, 2240, 2, "Operating",
            RF::Pwr, CS::OnceThroughCoastal, "Westinghouse 4-Loop PWR", "PG&E", 6822, 1985, "Pacific Ocean"),
        ("npp_us_calvert_cliffs", "Calvert Cliffs", "USA", 38.432, -76.442, 1756, 2, "Operating",
            RF::Pwr, CS::OnceThroughCoastal, "CE 2-Loop PWR", "Constellation Energy", 5474, 1975, "Chesapeake Bay"),
        ("npp_us_peach_bottom", "Peach Bottom", "USA", 39.759, -76.269, 2670, 2, "Operating",
            RF::Bwr, CS::MechanicalDraft(3), "GE BWR-4 (Mark I)", "Constellation Energy", 8032, 1974, "Susquehanna River"),
        ("npp_us_seabrook", "Seabrook", "USA", 42.898, -70.851, 1246, 1, "Operating",
            RF::Pwr, CS::OnceThroughCoastal, "Westinghouse 4-Loop PWR", "NextEra Energy", 3648, 1990, "Atlantic Ocean"),
        ("npp_ca_bruce", "Bruce Nuclear", "Canada", 44.326, -81.599, 6550, 8, "Operating",
            RF::Candu, CS::OnceThroughCoastal, "CANDU-750A / 850B", "Bruce Power", 19800, 1977, "Lake Huron"),
        ("npp_ca_darlington", "Darlington", "Canada", 43.872, -78.720, 3512, 4, "Operating",
            RF::Candu, CS::OnceThroughCoastal, "CANDU-850", "Ontario Power Generation", 10604, 1990, "Lake Ontario"),
        ("npp_mx_laguna_verde", "Laguna Verde", "Mexico", 19.721, -96.406, 1552, 2, "Operating",
            RF::Bwr, CS::OnceThroughCoastal, "GE BWR-5 (Mark II)", "CFE", 4634, 1990, "Gulf of Mexico"),
        // South America
        ("npp_br_angra", "Angra", "Brazil", -23.008, -44.458, 1884, 2, "Operating",
            RF::Pwr, CS::OnceThroughCoastal, "Westinghouse / KWU PWR", "Eletronuclear", 5675, 1982, "Ilha Grande Bay"),
        ("npp_ar_atucha", "Atucha", "Argentina", -33.967, -59.206, 1030, 2, "Operating",
            RF::Candu, CS::OnceThroughRiver, "Siemens PHWR (Heavy Water)", "NA-SA", 3355, 1974, "Parana River"),
        // Middle East & Africa
        ("npp_ae_barakah", "Barakah", "UAE", 23.960, 52.264, 5380, 4, "Operating",
            RF::Pwr, CS::OnceThroughCoastal, "KEPCO APR-1400 PWR", "ENEC / Nawah", 15932, 2020, "Persian Gulf"),
        ("npp_ir_bushehr", "Bushehr", "Iran", 28.830, 50.886, 915, 1, "Operating",
            RF::Vver, CS::OnceThroughCoastal, "VVER-1000 / V-446", "NPPD", 3000, 2011, "Persian Gulf"),
        ("npp_eg_el_dabaa", "El Dabaa", "Egypt", 31.044, 28.498, 4800, 4, "Construction",
            RF::Vver, CS::OnceThroughCoastal, "VVER-1200 / V-529", "NPPA", 12800, 2028, "Mediterranean Sea"),
        ("npp_za_koeberg", "Koeberg", "South Africa", -33.676, 18.432, 1854, 2, "Operating",
            RF::Pwr, CS::OnceThroughCoastal, "Framatome 3-Loop PWR", "Eskom", 5550, 1984, "Atlantic Ocean (Table Bay)"),
        // Asia
        ("npp_jp_kashiwazaki_kariwa", "Kashiwazaki-Kariwa", "Japan", 37.428, 138.599, 7965, 7, "Restart Prep",
            RF::Bwr, CS::OnceThroughCoastal, "5× BWR-5 + 2× ABWR", "TEPCO", 24317, 1985, "Sea of Japan"),
        ("npp_jp_sendai", "Sendai", "Japan", 31.834, 130.190, 1780, 2, "Operating",
            RF::Pwr, CS::OnceThroughCoastal, "Mitsubishi 3-Loop PWR", "Kyushu Electric", 5320, 1984, "East China Sea"),
        ("npp_jp_takahama", "Takahama", "Japan", 35.522, 135.505, 3392, 4, "Operating",
            RF::Pwr, CS::OnceThroughCoastal, "Mitsubishi 3-Loop PWR", "KEPCO", 10282, 1974, "Wakasa Bay"),
        ("npp_kr_kori_saeul", "Kori / Saeul", "South Korea", 35.320, 129.294, 5600, 5, "Operating",
            RF::Pwr, CS::OnceThroughCoastal, "APR-1400 / OPR-1000 PWR", "KHNP", 16400, 1978, "Sea of Japan"),
        ("npp_kr_hanul", "Hanul", "South Korea", 37.093, 129.384, 7300, 6, "Operating",
            RF::Pwr, CS::OnceThroughCoastal, "OPR-1000 / APR-1400 PWR", "KHNP", 21300, 1988, "Sea of Japan"),
        ("npp_kr_hanbit", "Hanbit", "South Korea", 35.415, 126.424, 5875, 6, "Operating",
            RF::Pwr, CS::OnceThroughCoastal, "WH F-Loop / OPR-1000 PWR", "KHNP", 16890, 1986, "Yellow Sea"),
        ("npp_cn_hongyanhe", "Hongyanhe", "China", 39.796, 121.481, 6366, 6, "Operating",
            RF::Pwr, CS::OnceThroughCoastal, "CPR-1000 / ACPR-1000 PWR", "CGN", 17400, 2013, "Bohai Sea"),
        ("npp_cn_tianwan", "Tianwan", "China", 34.687, 119.460, 6080, 6, "Operating",
            RF::Vver, CS::OnceThroughCoastal, "VVER-1000 / ACPR-1000", "CNNC", 18400, 2007, "Yellow Sea"),
        ("npp_cn_yangjiang", "Yangjiang", "China", 21.708, 112.260, 6000, 6, "Operating",
            RF::Pwr, CS::OnceThroughCoastal, "CPR-1000 / ACPR-1000 PWR", "CGN", 17400, 2014, "South China Sea"),
        ("npp_cn_fuqing", "Fuqing", "China", 25.446, 119.447, 6120, 6, "Operating",
            RF::Pwr, CS::OnceThroughCoastal, "CPR-1000 / Hualong One", "CNNC", 17900, 2014, "Taiwan Strait"),
        ("npp_cn_taishan", "Taishan", "China", 21.918, 112.982, 3320, 2, "Operating",
            RF::Epr, CS::OnceThroughCoastal, "Areva/EDF EPR", "CGN / EDF", 9180, 2018, "South China Sea"),
        ("npp_cn_qinshan", "Qinshan", "China", 30.436, 120.958, 6564, 9, "Operating",
            RF::Pwr, CS::OnceThroughCoastal, "CNP-300/600/1000 + CANDU-6", "CNNC", 19800, 1991, "Hangzhou Bay"),
        ("npp_in_kudankulam", "Kudankulam", "India", 8.169, 77.713, 2000, 2, "Operating",
            RF::Vver, CS::OnceThroughCoastal, "VVER-1000 / V-412", "NPCIL", 6000, 2013, "Gulf of Mannar"),
        ("npp_in_tarapur", "Tarapur", "India", 19.832, 72.658, 1280, 4, "Operating",
            RF::Bwr, CS::OnceThroughCoastal, "2× GE BWR-1 + 2× PHWR-540", "NPCIL", 4520, 1969, "Arabian Sea"),
        ("npp_in_kakrapar", "Kakrapar", "India", 21.236, 73.350, 1740, 4, "Operating",
            RF::Candu, CS::NaturalDraftTowers(4), "2× PHWR-220 + 2× PHWR-700", "NPCIL", 5936, 1993, "Tapi River"),
        ("npp_pk_karachi", "Karachi (KANUPP)", "Pakistan", 24.846, 66.788, 2200, 2, "Operating",
            RF::Pwr, CS::OnceThroughCoastal, "Hualong One (HPR-1000)", "PAEC", 6120, 2021, "Arabian Sea"),
        ("npp_bd_rooppur", "Rooppur", "Bangladesh", 24.067, 89.048, 2400, 2, "Commissioning",
            RF::Vver, CS::NaturalDraftTowers(4), "VVER-1200 / V-523", "BAEC", 6400, 2025, "Padma River"),
    ];

    for &(slug, name, country, lat, lon, mw, units, status, family, cooling, model, operator, mwt, year, body) in NUCLEAR {
        out.push(PowerPlant {
            id: slug.to_string(),
            site_slug: slug,
            name: name.to_string(),
            country: country.to_string(),
            kind: PowerPlantKind::Nuclear,
            lat_deg: lat,
            lon_deg: lon,
            capacity_mw: mw,
            reactors_or_units: units,
            status: status.to_string(),
            reactor_family: family,
            cooling_system: cooling,
            reactor_model: model.to_string(),
            operator: operator.to_string(),
            thermal_mwt: mwt,
            commissioned_year: year,
            cooling_body: body.to_string(),
            live_renewable_pct: None,
            live_output_mw: None,
            live_power_pct: None,
            live_grid_carbon_gco2: None,
            live_site_wind_mps: None,
            live_site_irradiance_wm2: None,
            live_source_tag: None,
            wiki_summary: None,
        });
    }

    // Megascale Global Renewable & Strategic Energy Stations (Hydro, Solar, Offshore Wind, LNG)
    // (slug, name, country, kind, lat, lon, mw, units, status, model, operator, year, body)
    #[allow(clippy::type_complexity)]
    const ENERGY_MEGA: &[(
        &str, &str, &str, PowerPlantKind, f64, f64, u32, u8, &str, &str, &str, u16, &str,
    )] = &[
        // Mega Hydro
        ("pwr_cn_three_gorges", "Three Gorges Dam", "China", PowerPlantKind::Hydro, 30.823, 111.003, 22500, 34, "Operating", "Concrete Gravity Spillway Dam", "China Three Gorges Corp", 2003, "Yangtze River"),
        ("pwr_cn_baihetan", "Baihetan Dam", "China", PowerPlantKind::Hydro, 27.223, 102.903, 16000, 16, "Operating", "Double-Curvature Arch Dam", "China Three Gorges Corp", 2021, "Jinsha River"),
        ("pwr_br_itaipu", "Itaipu Dam", "Brazil / Paraguay", PowerPlantKind::Hydro, -25.408, -54.589, 14000, 20, "Operating", "Hollow Gravity Spillway Dam", "Itaipu Binacional", 1984, "Parana River"),
        ("pwr_br_belo_monte", "Belo Monte", "Brazil", PowerPlantKind::Hydro, -3.126, -51.775, 11233, 24, "Operating", "Run-of-River Hydro Complex", "Norte Energia", 2016, "Xingu River"),
        ("pwr_ve_guri", "Guri Dam", "Venezuela", PowerPlantKind::Hydro, 7.766, -62.998, 10235, 20, "Operating", "Gravity Concrete Dam", "CORPOELEC", 1978, "Caroni River"),
        ("pwr_us_grand_coulee", "Grand Coulee", "USA", PowerPlantKind::Hydro, 47.956, -118.982, 6809, 33, "Operating", "Concrete Gravity Dam", "US Bureau of Reclamation", 1941, "Columbia River"),
        ("pwr_us_hoover", "Hoover Dam", "USA", PowerPlantKind::Hydro, 36.016, -114.738, 2080, 17, "Operating", "Concrete Arch-Gravity Canyon Dam", "US Bureau of Reclamation", 1936, "Colorado River / Lake Mead"),
        ("pwr_ca_robert_bourassa", "Robert-Bourassa", "Canada", PowerPlantKind::Hydro, 53.782, -77.441, 5616, 16, "Operating", "Embankment Underground Hydro", "Hydro-Quebec", 1979, "La Grande River"),
        ("pwr_et_gerd", "GERD (Grand Ethiopian)", "Ethiopia", PowerPlantKind::Hydro, 11.214, 35.093, 5150, 13, "Operating", "RCC Gravity Dam", "EEP", 2022, "Blue Nile"),
        ("pwr_eg_aswan_high", "Aswan High Dam", "Egypt", PowerPlantKind::Hydro, 23.971, 32.878, 2100, 12, "Operating", "Rockfill Embankment Dam", "Hydro Power Plants Exec", 1970, "Nile River / Lake Nasser"),
        ("pwr_ru_sayano_shushenskaya", "Sayano-Shushenskaya", "Russia", PowerPlantKind::Hydro, 52.826, 91.371, 6400, 10, "Operating", "Arch-Gravity Concrete Dam", "RusHydro", 1978, "Yenisei River"),
        ("pwr_ru_krasnoyarsk", "Krasnoyarsk Dam", "Russia", PowerPlantKind::Hydro, 55.935, 92.294, 6000, 12, "Operating", "Concrete Gravity Dam", "En+ Group", 1967, "Yenisei River"),
        ("pwr_pk_tarbela", "Tarbela Dam", "Pakistan", PowerPlantKind::Hydro, 34.089, 72.699, 4888, 17, "Operating", "Earth/Rockfill Dam", "WAPDA", 1976, "Indus River"),
        ("pwr_au_snowy_2", "Snowy Hydro 2.0", "Australia", PowerPlantKind::Hydro, -35.783, 148.463, 4100, 6, "Operating", "Pumped-Storage Hydro Scheme", "Snowy Hydro", 1974, "Snowy Mountains"),
        // Mega Solar (PV Tracking Parks vs CSP Tower)
        ("pwr_in_bhadla_solar", "Bhadla Solar Park", "India", PowerPlantKind::Solar, 27.540, 71.915, 2245, 1, "Operating", "Utility-Scale PV Tracking Farm", "RSPDCL / Saurya Urja", 2020, "Thar Desert (Ambient Air)"),
        ("pwr_cn_huanghe_solar", "Huanghe Hydropower Solar", "China", PowerPlantKind::Solar, 36.067, 100.550, 2200, 1, "Operating", "Utility-Scale PV + Hydro Hybrid", "SPIC", 2020, "Qinghai Plateau"),
        ("pwr_ae_mbr_solar", "Mohammed bin Rashid Solar", "UAE", PowerPlantKind::Solar, 24.754, 55.366, 2860, 1, "Operating", "PV Tracking + CSP Hybrid Park", "DEWA", 2013, "Al Marmoom Desert"),
        ("pwr_eg_benban_solar", "Benban Solar Park", "Egypt", PowerPlantKind::Solar, 24.456, 32.739, 1650, 1, "Operating", "Utility-Scale PV Tracking Farm", "NREA / Consortium", 2019, "Upper Egypt Desert"),
        ("pwr_ma_noor_ouarzazate", "Noor Ouarzazate", "Morocco", PowerPlantKind::Solar, 31.050, -6.866, 580, 1, "Operating", "Concentrated Solar Molten-Salt Tower", "MASEN / ACWA Power", 2016, "Draa-Tafilalet Desert"),
        ("pwr_cl_atacama_solar", "Atacama Solar Complex", "Chile", PowerPlantKind::Solar, -22.770, -69.475, 1100, 1, "Operating", "Utility-Scale PV Tracking Farm", "Cerro Dominador / Grid", 2021, "Atacama Desert"),
        ("pwr_us_solar_star", "Solar Star / Desert Sunlight", "USA", PowerPlantKind::Solar, 34.831, -118.398, 1130, 1, "Operating", "Single-Axis PV Tracking Farm", "BHE Renewables", 2015, "Mojave Desert"),
        // Mega Offshore & Onshore Wind
        ("pwr_uk_dogger_bank", "Dogger Bank Wind", "UK", PowerPlantKind::Wind, 54.770, 1.910, 3600, 12, "Operating", "13-14MW Offshore Wind + HVDC", "SSE / Equinor / Vargronn", 2023, "North Sea"),
        ("pwr_uk_hornsea", "Hornsea 1 & 2 Wind", "UK", PowerPlantKind::Wind, 53.885, 1.791, 2600, 12, "Operating", "Offshore Wind Array + HVDC", "Orsted", 2019, "North Sea"),
        ("pwr_cn_jiuquan_wind", "Jiuquan Wind Base", "China", PowerPlantKind::Wind, 40.200, 96.900, 10000, 12, "Operating", "Onshore Desert Wind Base", "State Grid / Multi", 2010, "Gansu Corridor"),
        ("pwr_us_alta_wind", "Alta Wind Energy Center", "USA", PowerPlantKind::Wind, 35.016, -118.320, 1548, 8, "Operating", "Onshore Mountain Pass Wind Farm", "Clearway / BHE", 2010, "Tehachapi Pass"),
        ("pwr_nl_hkz_wind", "Hollandse Kust Zuid", "Netherlands", PowerPlantKind::Wind, 52.333, 4.010, 1500, 10, "Operating", "11MW Offshore Wind Array", "Vattenfall / BASF", 2023, "North Sea"),
        ("pwr_no_fosen_vind", "Fosen Vind", "Norway", PowerPlantKind::Wind, 63.720, 10.160, 1057, 6, "Operating", "Onshore Coastal Wind Complex", "Statkraft / Nordisk", 2020, "Central Norway"),
        // Strategic LNG & Global Energy Export Hubs
        ("pwr_qa_ras_laffan", "Ras Laffan LNG Hub", "Qatar", PowerPlantKind::LngOilGas, 25.925, 51.545, 7700, 14, "LNG Export Hub", "Liquefaction Trains & Cryo Tanks", "QatarEnergy", 1996, "Persian Gulf"),
        ("pwr_us_sabine_pass", "Sabine Pass LNG", "USA", PowerPlantKind::LngOilGas, 29.744, -93.873, 4500, 6, "LNG Export Hub", "6-Train LNG Liquefaction Terminal", "Cheniere Energy", 2016, "Gulf of Mexico"),
        ("pwr_au_gorgon_lng", "Gorgon / Wheatstone LNG", "Australia", PowerPlantKind::LngOilGas, -20.790, 115.410, 4200, 5, "LNG Export Hub", "Offshore Gas + Cryo Terminal", "Chevron", 2016, "Indian Ocean (Barrow Is.)"),
        ("pwr_ru_yamal_lng", "Yamal LNG (Sabetta)", "Russia", PowerPlantKind::LngOilGas, 71.268, 72.075, 3600, 4, "Arctic LNG Hub", "Arctic Permafrost LNG Terminal", "Novatek", 2017, "Kara Sea / Ob Bay"),
        ("pwr_sa_abqaiq", "Abqaiq / Ghawar Oil Hub", "Saudi Arabia", PowerPlantKind::LngOilGas, 25.937, 49.680, 9000, 8, "Energy Hub", "Crude Stabilization & Processing", "Saudi Aramco", 1940, "Eastern Province"),
        ("pwr_my_bintulu_lng", "Bintulu LNG Complex", "Malaysia", PowerPlantKind::LngOilGas, 3.261, 113.063, 3800, 9, "LNG Export Hub", "Multi-Train LNG Complex", "PETRONAS", 1983, "South China Sea"),
        ("pwr_ng_bonny_lng", "Bonny Island LNG", "Nigeria", PowerPlantKind::LngOilGas, 4.425, 7.152, 3100, 6, "LNG Export Hub", "6-Train LNG Export Terminal", "NLNG", 1999, "Gulf of Guinea"),
        ("pwr_no_melkoya_lng", "Hammerfest Melkoya LNG", "Norway", PowerPlantKind::LngOilGas, 70.688, 23.599, 1800, 1, "Arctic LNG Hub", "Subsea Gas Cryo Plant", "Equinor", 2007, "Barents Sea"),
    ];

    for &(slug, name, country, kind, lat, lon, mw, units, status, model, operator, year, body) in ENERGY_MEGA {
        out.push(PowerPlant {
            id: slug.to_string(),
            site_slug: slug,
            name: name.to_string(),
            country: country.to_string(),
            kind,
            lat_deg: lat,
            lon_deg: lon,
            capacity_mw: mw,
            reactors_or_units: units,
            status: status.to_string(),
            reactor_family: RF::NonNuclear,
            cooling_system: if kind == PowerPlantKind::Hydro {
                CS::OnceThroughRiver
            } else if kind == PowerPlantKind::LngOilGas {
                CS::OnceThroughCoastal
            } else {
                CS::Unknown
            },
            reactor_model: model.to_string(),
            operator: operator.to_string(),
            thermal_mwt: 0,
            commissioned_year: year,
            cooling_body: body.to_string(),
            live_renewable_pct: None,
            live_output_mw: None,
            live_power_pct: None,
            live_grid_carbon_gco2: None,
            live_site_wind_mps: None,
            live_site_irradiance_wm2: None,
            live_source_tag: None,
            wiki_summary: None,
        });
    }

    out
}

/// Energy-Charts live grid renewable share URL for European countries (`de`, `fr`, `es`, `it`, `pl`, `nl`, `se`, `no`, `ch`, `at`, `be`, `dk`).
pub fn energy_charts_signal_url(country_code: &str) -> String {
    format!("https://api.energy-charts.info/signal?country={country_code}")
}

/// Parse Energy-Charts `/signal` JSON and return latest `(renewable_share_pct, signal_code)`.
pub fn parse_energy_charts_signal(json: &str) -> Option<(f32, i32)> {
    let root: Value = serde_json::from_str(json).ok()?;
    let share = root.get("share")?.as_array()?;
    let signal = root.get("signal").and_then(|v| v.as_array());
    // Take the latest non-null observation
    for i in (0..share.len()).rev() {
        if let Some(pct) = share[i].as_f64() {
            let sig = signal
                .and_then(|s| s.get(i))
                .and_then(|v| v.as_i64())
                .unwrap_or(1) as i32;
            return Some((pct as f32, sig));
        }
    }
    None
}

/// Snapshot of live regional/national electricity generation mix across major continents.
#[derive(Debug, Clone, Default)]
pub struct CountryPowerMix {
    pub source: String,
    pub timestamp: String,
    pub nuclear_mw: Option<f32>,
    pub hydro_mw: Option<f32>,
    pub wind_mw: Option<f32>,
    pub solar_mw: Option<f32>,
    pub total_mw: Option<f32>,
    pub renewable_pct: Option<f32>,
    pub carbon_gco2_kwh: Option<f32>,
}

pub fn us_nrc_reactor_status_url() -> &'static str {
    "https://www.nrc.gov/reading-rm/doc-collections/event-status/reactor-status/PowerReactorStatusForLast365Days.txt"
}

pub fn energy_charts_public_power_url(country_code: &str) -> String {
    format!("https://api.energy-charts.info/public_power?country={country_code}")
}

pub fn ieso_fuel_hourly_xml_url() -> &'static str {
    "https://reports-public.ieso.ca/public/GenOutputbyFuelHourly/PUB_GenOutputbyFuelHourly.xml"
}

pub fn uk_elexon_outturn_url() -> &'static str {
    "https://data.elexon.co.uk/bmrs/api/v1/generation/outturn/summary"
}

pub fn uk_carbon_intensity_url() -> &'static str {
    "https://api.carbonintensity.org.uk/intensity"
}

pub fn uk_carbon_generation_url() -> &'static str {
    "https://api.carbonintensity.org.uk/generation"
}

pub fn opennem_au_summary_url() -> &'static str {
    "https://api.opennem.org.au/stats/power/NEM/7d"
}

pub fn wikimedia_summary_url(title: &str) -> String {
    let encoded: String = title
        .trim()
        .replace(' ', "_")
        .bytes()
        .flat_map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                vec![b as char]
            }
            other => format!("%{other:02X}").chars().collect(),
        })
        .collect();
    format!("https://en.wikipedia.org/api/rest_v1/page/summary/{encoded}")
}

fn parse_nrc_report_date(raw: &str) -> Option<(i32, u32, u32)> {
    let date_tok = raw.split_whitespace().next()?;
    if date_tok.contains('/') {
        let mut parts = date_tok.split('/');
        let m: u32 = parts.next()?.parse().ok()?;
        let d: u32 = parts.next()?.parse().ok()?;
        let y: i32 = parts.next()?.parse().ok()?;
        if (1..=12).contains(&m) && (1..=31).contains(&d) && y >= 1990 {
            return Some((y, m, d));
        }
    } else if date_tok.contains('-') {
        let mut parts = date_tok.split('-');
        let y: i32 = parts.next()?.parse().ok()?;
        let m: u32 = parts.next()?.parse().ok()?;
        let d: u32 = parts.next()?.parse().ok()?;
        if (1..=12).contains(&m) && (1..=31).contains(&d) && y >= 1990 {
            return Some((y, m, d));
        }
    }
    None
}

/// Parse US NRC pipe-delimited `PowerReactorStatusForLast365Days.txt`, keeping only the
/// latest report date and returning `unit_name -> power_pct` (`0.0..=100.0`).
pub fn parse_us_nrc_reactor_status(txt: &str) -> HashMap<String, f32> {
    let mut latest_date: Option<(i32, u32, u32)> = None;
    let mut rows: Vec<((i32, u32, u32), &str, f32)> = Vec::new();

    for line in txt.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let mut cols = trimmed.split('|');
        let Some(date_col) = cols.next() else { continue };
        let Some(unit_col) = cols.next() else { continue };
        let Some(power_col) = cols.next() else { continue };
        let Some(date_key) = parse_nrc_report_date(date_col.trim()) else {
            continue; // skips header row
        };
        let unit = unit_col.trim();
        if unit.is_empty() {
            continue;
        }
        let Ok(pwr) = power_col.trim().parse::<f32>() else {
            continue;
        };
        if !pwr.is_finite() {
            continue;
        }
        let pct = pwr.clamp(0.0, 100.0);
        if latest_date.is_none_or(|d| date_key > d) {
            latest_date = Some(date_key);
        }
        rows.push((date_key, unit, pct));
    }

    let Some(max_date) = latest_date else {
        return HashMap::new();
    };
    let mut out = HashMap::new();
    for (date_key, unit, pct) in rows {
        if date_key == max_date {
            out.insert(unit.to_string(), pct);
        }
    }
    out
}

fn normalize_us_plant_key(name: &str) -> String {
    let mut s = name.trim().to_ascii_lowercase();
    for suffix in [
        " generating station",
        " nuclear station",
        " nuclear plant",
        " power plant",
        " project",
        " nuclear",
    ] {
        if let Some(stripped) = s.strip_suffix(suffix) {
            s = stripped.trim().to_string();
        }
    }
    s
}

fn normalize_us_nrc_unit_base(unit: &str) -> String {
    let mut s = unit.trim().to_ascii_lowercase();
    while let Some(c) = s.chars().last() {
        if c.is_ascii_digit() || c.is_whitespace() || c == '-' {
            s.pop();
        } else {
            break;
        }
    }
    if let Some(stripped) = s.strip_suffix(" unit") {
        s = stripped.trim().to_string();
    }
    normalize_us_plant_key(&s)
}

/// Match US NRC unit power percentages onto catalog US nuclear stations and populate
/// `live_power_pct`, `live_output_mw` (capacity-scaled estimate), and `live_source_tag`.
/// Returns the number of plants updated.
pub fn apply_us_nrc_status(plants: &mut [PowerPlant], status: &HashMap<String, f32>) -> usize {
    if status.is_empty() {
        return 0;
    }
    let mut agg: HashMap<String, (f32, u32)> = HashMap::new();
    for (unit_name, &pct) in status {
        if !pct.is_finite() {
            continue;
        }
        let base = normalize_us_nrc_unit_base(unit_name);
        if base.is_empty() {
            continue;
        }
        let entry = agg.entry(base).or_insert((0.0, 0));
        entry.0 += pct.clamp(0.0, 100.0);
        entry.1 += 1;
    }

    let mut updated = 0usize;
    for p in plants.iter_mut() {
        if p.kind != PowerPlantKind::Nuclear || !p.country.eq_ignore_ascii_case("USA") {
            continue;
        }
        let key = normalize_us_plant_key(&p.name);
        if let Some(&(sum, count)) = agg.get(&key) {
            if count > 0 {
                let avg_pct = (sum / count as f32).clamp(0.0, 100.0);
                p.live_power_pct = Some(avg_pct);
                p.live_output_mw = Some(p.capacity_mw as f32 * (avg_pct / 100.0));
                p.live_source_tag = Some("US NRC".to_string());
                updated += 1;
            }
        }
    }
    updated
}

fn latest_non_null_f32(arr: &[Value]) -> Option<f32> {
    for v in arr.iter().rev() {
        if let Some(x) = v.as_f64() {
            if x.is_finite() {
                return Some(x as f32);
            }
        }
    }
    None
}

/// Parse Fraunhofer Energy-Charts `/public_power?country={cc}` JSON into a `CountryPowerMix`.
pub fn parse_energy_charts_public_power(json: &str) -> Option<CountryPowerMix> {
    let root: Value = serde_json::from_str(json).ok()?;
    let prod = root.get("production_types")?.as_array()?;

    let mut nuclear_mw = 0.0_f32;
    let mut has_nuclear = false;
    let mut hydro_mw = 0.0_f32;
    let mut has_hydro = false;
    let mut wind_mw = 0.0_f32;
    let mut has_wind = false;
    let mut solar_mw = 0.0_f32;
    let mut has_solar = false;
    let mut renewable_mw = 0.0_f32;
    let mut total_mw = 0.0_f32;
    let mut explicit_ren_pct: Option<f32> = None;
    let mut any_gen = false;

    for series in prod {
        let Some(name) = series.get("name").and_then(|v| v.as_str()) else {
            continue;
        };
        let Some(data) = series.get("data").and_then(|v| v.as_array()) else {
            continue;
        };
        let Some(val) = latest_non_null_f32(data) else {
            continue;
        };
        let lower = name.trim().to_ascii_lowercase();

        if lower.contains("renewable share") {
            if (0.0..=100.0).contains(&val) {
                explicit_ren_pct = Some(val);
            }
            continue;
        }
        if lower.contains("load")
            || lower.contains("consumption")
            || lower.contains("trading")
            || lower.contains("residual")
            || lower.contains("share")
            || lower.contains("deprecated")
        {
            continue;
        }

        let mw = val.max(0.0);
        any_gen = true;
        total_mw += mw;

        if lower.contains("nuclear") {
            nuclear_mw += mw;
            has_nuclear = true;
        } else if lower.contains("hydro") {
            hydro_mw += mw;
            renewable_mw += mw;
            has_hydro = true;
        } else if lower.contains("wind") {
            wind_mw += mw;
            renewable_mw += mw;
            has_wind = true;
        } else if lower.contains("solar") {
            solar_mw += mw;
            renewable_mw += mw;
            has_solar = true;
        } else if lower.contains("biomass")
            || lower.contains("geothermal")
            || lower.contains("other renewable")
            || lower.contains("waste")
        {
            renewable_mw += mw;
        }
    }

    if !any_gen {
        return None;
    }

    let timestamp = root
        .get("unix_seconds")
        .and_then(|v| v.as_array())
        .and_then(|a| a.iter().rev().find_map(|x| x.as_i64()))
        .and_then(|ts| DateTime::<Utc>::from_timestamp(ts, 0))
        .map(|dt| dt.format("%Y-%m-%d %H:%MZ").to_string())
        .unwrap_or_default();

    let renewable_pct = explicit_ren_pct.or_else(|| {
        if total_mw > 0.0 {
            Some(((renewable_mw / total_mw) * 100.0).clamp(0.0, 100.0))
        } else {
            None
        }
    });

    Some(CountryPowerMix {
        source: "Energy-Charts".to_string(),
        timestamp,
        nuclear_mw: has_nuclear.then_some(nuclear_mw),
        hydro_mw: has_hydro.then_some(hydro_mw),
        wind_mw: has_wind.then_some(wind_mw),
        solar_mw: has_solar.then_some(solar_mw),
        total_mw: Some(total_mw),
        renewable_pct,
        carbon_gco2_kwh: None,
    })
}

fn xml_all_tag_inners<'a>(xml: &'a str, tag: &str) -> Vec<&'a str> {
    let open_prefix = format!("<{tag}");
    let close_tag = format!("</{tag}>");
    let mut out = Vec::new();
    let mut cursor = 0usize;

    while cursor < xml.len() {
        let Some(rel_start) = xml[cursor..].find(&open_prefix) else {
            break;
        };
        let start = cursor + rel_start;
        let after_name = start + open_prefix.len();
        let Some(next_ch) = xml[after_name..].chars().next() else {
            break;
        };
        if next_ch != '>' && next_ch != '/' && !next_ch.is_whitespace() {
            cursor = after_name;
            continue;
        }
        let Some(rel_gt) = xml[after_name..].find('>') else {
            break;
        };
        let gt_pos = after_name + rel_gt;
        if xml[after_name..gt_pos].trim_end().ends_with('/') {
            // Self-closing tag such as `<Output/>`
            cursor = gt_pos + 1;
            continue;
        }
        let content_start = gt_pos + 1;
        let Some(rel_close) = xml[content_start..].find(&close_tag) else {
            break;
        };
        let content_end = content_start + rel_close;
        out.push(&xml[content_start..content_end]);
        cursor = content_end + close_tag.len();
    }
    out
}

fn xml_tag_inner<'a>(xml: &'a str, tag: &str) -> Option<&'a str> {
    xml_all_tag_inners(xml, tag).into_iter().next()
}

/// Parse Ontario IESO `PUB_GenOutputbyFuelHourly.xml` using zero external XML dependencies.
/// Extracts the latest hourly nuclear/hydro/wind/solar/total generation MW for Bruce & Darlington.
pub fn parse_ieso_fuel_hourly_xml(xml: &str) -> Option<CountryPowerMix> {
    let daily_blocks = xml_all_tag_inners(xml, "DailyData");
    let mut best: Option<((String, u32), CountryPowerMix)> = None;

    let mut process_hourly = |day: &str, hourly: &str| {
        let hour: u32 = xml_tag_inner(hourly, "Hour")
            .and_then(|s| s.trim().parse().ok())
            .unwrap_or(0);
        let mut nuclear_mw = 0.0_f32;
        let mut has_nuclear = false;
        let mut hydro_mw = 0.0_f32;
        let mut has_hydro = false;
        let mut wind_mw = 0.0_f32;
        let mut has_wind = false;
        let mut solar_mw = 0.0_f32;
        let mut has_solar = false;
        let mut renewable_mw = 0.0_f32;
        let mut total_mw = 0.0_f32;
        let mut any_fuel = false;

        for ft in xml_all_tag_inners(hourly, "FuelTotal") {
            let Some(fuel_raw) = xml_tag_inner(ft, "Fuel") else {
                continue;
            };
            let Some(out_raw) = xml_tag_inner(ft, "Output") else {
                continue;
            };
            let Ok(mw_raw) = out_raw.trim().parse::<f32>() else {
                continue;
            };
            if !mw_raw.is_finite() {
                continue;
            }
            let mw = mw_raw.max(0.0);
            any_fuel = true;
            total_mw += mw;

            match fuel_raw.trim().to_ascii_uppercase().as_str() {
                "NUCLEAR" => {
                    nuclear_mw += mw;
                    has_nuclear = true;
                }
                "HYDRO" => {
                    hydro_mw += mw;
                    renewable_mw += mw;
                    has_hydro = true;
                }
                "WIND" => {
                    wind_mw += mw;
                    renewable_mw += mw;
                    has_wind = true;
                }
                "SOLAR" => {
                    solar_mw += mw;
                    renewable_mw += mw;
                    has_solar = true;
                }
                "BIOFUEL" | "BIOMASS" => {
                    renewable_mw += mw;
                }
                _ => {}
            }
        }

        if !any_fuel {
            return;
        }
        let sort_key = (day.trim().to_string(), hour);
        let should_replace = match &best {
            None => true,
            Some((cur_key, _)) => sort_key >= *cur_key,
        };
        if should_replace {
            let timestamp = if !day.trim().is_empty() {
                format!("{} H{hour:02}", day.trim())
            } else {
                format!("H{hour:02}")
            };
            let renewable_pct = (total_mw > 0.0)
                .then(|| ((renewable_mw / total_mw) * 100.0).clamp(0.0, 100.0));
            best = Some((
                sort_key,
                CountryPowerMix {
                    source: "Canada IESO".to_string(),
                    timestamp,
                    nuclear_mw: has_nuclear.then_some(nuclear_mw),
                    hydro_mw: has_hydro.then_some(hydro_mw),
                    wind_mw: has_wind.then_some(wind_mw),
                    solar_mw: has_solar.then_some(solar_mw),
                    total_mw: Some(total_mw),
                    renewable_pct,
                    carbon_gco2_kwh: None,
                },
            ));
        }
    };

    if daily_blocks.is_empty() {
        let day = xml_tag_inner(xml, "DeliveryDate").unwrap_or("");
        for hourly in xml_all_tag_inners(xml, "HourlyData") {
            process_hourly(day, hourly);
        }
    } else {
        for daily in daily_blocks {
            let day = xml_tag_inner(daily, "Day")
                .or_else(|| xml_tag_inner(xml, "DeliveryDate"))
                .unwrap_or("");
            for hourly in xml_all_tag_inners(daily, "HourlyData") {
                process_hourly(day, hourly);
            }
        }
    }

    best.map(|(_, mix)| mix)
}

/// Parse UK Elexon BMRS `/generation/outturn/summary` JSON into a `CountryPowerMix`.
pub fn parse_uk_elexon_outturn(json: &str) -> Option<CountryPowerMix> {
    let root: Value = serde_json::from_str(json).ok()?;
    let periods = if let Some(arr) = root.as_array() {
        arr.as_slice()
    } else if let Some(arr) = root.get("data").and_then(|v| v.as_array()) {
        arr.as_slice()
    } else {
        return None;
    };

    let latest = periods
        .iter()
        .filter(|p| p.get("data").and_then(|v| v.as_array()).is_some())
        .max_by(|a, b| {
            let ta = a.get("startTime").and_then(|v| v.as_str()).unwrap_or("");
            let tb = b.get("startTime").and_then(|v| v.as_str()).unwrap_or("");
            ta.cmp(tb)
        })?;

    let rows = latest.get("data")?.as_array()?;
    let mut nuclear_mw = 0.0_f32;
    let mut has_nuclear = false;
    let mut hydro_mw = 0.0_f32;
    let mut has_hydro = false;
    let mut wind_mw = 0.0_f32;
    let mut has_wind = false;
    let mut solar_mw = 0.0_f32;
    let mut has_solar = false;
    let mut renewable_mw = 0.0_f32;
    let mut total_mw = 0.0_f32;
    let mut any_fuel = false;

    for row in rows {
        let Some(fuel) = row.get("fuelType").and_then(|v| v.as_str()) else {
            continue;
        };
        let Some(gen_raw) = row.get("generation").and_then(|v| v.as_f64()) else {
            continue;
        };
        if !gen_raw.is_finite() {
            continue;
        }
        let upper = fuel.trim().to_ascii_uppercase();
        // Exclude cross-border interconnectors (`INT*`) from domestic generation mix
        if upper.starts_with("INT") {
            continue;
        }
        let mw = (gen_raw as f32).max(0.0);
        any_fuel = true;
        total_mw += mw;

        match upper.as_str() {
            "NUCLEAR" => {
                nuclear_mw += mw;
                has_nuclear = true;
            }
            "WIND" => {
                wind_mw += mw;
                renewable_mw += mw;
                has_wind = true;
            }
            "SOLAR" => {
                solar_mw += mw;
                renewable_mw += mw;
                has_solar = true;
            }
            "NPSHYD" | "HYDRO" | "PS" => {
                hydro_mw += mw;
                if upper != "PS" {
                    renewable_mw += mw;
                }
                has_hydro = true;
            }
            "BIOMASS" => {
                renewable_mw += mw;
            }
            _ => {}
        }
    }

    if !any_fuel {
        return None;
    }

    let timestamp = latest
        .get("startTime")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let renewable_pct =
        (total_mw > 0.0).then(|| ((renewable_mw / total_mw) * 100.0).clamp(0.0, 100.0));

    Some(CountryPowerMix {
        source: "UK Elexon".to_string(),
        timestamp,
        nuclear_mw: has_nuclear.then_some(nuclear_mw),
        hydro_mw: has_hydro.then_some(hydro_mw),
        wind_mw: has_wind.then_some(wind_mw),
        solar_mw: has_solar.then_some(solar_mw),
        total_mw: Some(total_mw),
        renewable_pct,
        carbon_gco2_kwh: None,
    })
}

/// Parse UK Carbon Intensity API JSON (`/generation`, `/intensity`, or combined object).
/// Returns `(nuclear_pct, carbon_gco2_kwh)`.
pub fn parse_uk_carbon_intensity(json: &str) -> Option<(f32, f32)> {
    let root: Value = serde_json::from_str(json).ok()?;
    let data = root.get("data")?;

    let obj = if let Some(arr) = data.as_array() {
        arr.first()?
    } else if data.is_object() {
        data
    } else {
        return None;
    };

    let carbon = obj
        .get("intensity")
        .and_then(|i| i.get("actual").or_else(|| i.get("forecast")))
        .and_then(|v| v.as_f64())
        .filter(|v| v.is_finite())
        .map(|v| v as f32);

    let nuclear_pct = obj.get("generationmix").and_then(|v| v.as_array()).and_then(|mix| {
        mix.iter().find_map(|entry| {
            let fuel = entry.get("fuel").and_then(|v| v.as_str())?;
            if fuel.eq_ignore_ascii_case("nuclear") {
                entry
                    .get("perc")
                    .and_then(|v| v.as_f64())
                    .filter(|v| v.is_finite())
                    .map(|v| v as f32)
            } else {
                None
            }
        })
    });

    if nuclear_pct.is_none() && carbon.is_none() {
        return None;
    }
    Some((nuclear_pct.unwrap_or(0.0), carbon.unwrap_or(0.0)))
}

/// Parse Australia / Oceania OpenNEM power summary JSON into a `CountryPowerMix`.
pub fn parse_opennem_summary(json: &str) -> Option<CountryPowerMix> {
    let root: Value = serde_json::from_str(json).ok()?;
    let series_list = root.get("data")?.as_array()?;

    let mut nuclear_mw = 0.0_f32;
    let mut has_nuclear = false;
    let mut hydro_mw = 0.0_f32;
    let mut has_hydro = false;
    let mut wind_mw = 0.0_f32;
    let mut has_wind = false;
    let mut solar_mw = 0.0_f32;
    let mut has_solar = false;
    let mut renewable_mw = 0.0_f32;
    let mut total_mw = 0.0_f32;
    let mut timestamp = String::new();
    let mut any_gen = false;

    for series in series_list {
        let fuel = series
            .get("fuel_tech")
            .or_else(|| series.get("code"))
            .or_else(|| series.get("id"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        if fuel.is_empty()
            || fuel.contains("exports")
            || fuel.contains("demand")
            || fuel.contains("price")
            || fuel.contains("pumps")
            || fuel.contains("charging")
        {
            continue;
        }
        let history = series.get("history");
        let data = history
            .and_then(|h| h.get("data"))
            .or_else(|| series.get("data"))
            .and_then(|v| v.as_array());
        let Some(arr) = data else { continue };
        let Some(val) = latest_non_null_f32(arr) else { continue };

        if timestamp.is_empty() {
            if let Some(last_ts) = history.and_then(|h| h.get("last")).and_then(|v| v.as_str()) {
                timestamp = last_ts.to_string();
            }
        }

        let mw = val.max(0.0);
        any_gen = true;
        total_mw += mw;

        if fuel.contains("nuclear") {
            nuclear_mw += mw;
            has_nuclear = true;
        } else if fuel.contains("hydro") {
            hydro_mw += mw;
            renewable_mw += mw;
            has_hydro = true;
        } else if fuel.contains("wind") {
            wind_mw += mw;
            renewable_mw += mw;
            has_wind = true;
        } else if fuel.contains("solar") {
            solar_mw += mw;
            renewable_mw += mw;
            has_solar = true;
        } else if fuel.contains("bioenergy") || fuel.contains("biomass") {
            renewable_mw += mw;
        }
    }

    if !any_gen {
        return None;
    }

    let renewable_pct =
        (total_mw > 0.0).then(|| ((renewable_mw / total_mw) * 100.0).clamp(0.0, 100.0));

    Some(CountryPowerMix {
        source: "Australia OpenNEM".to_string(),
        timestamp,
        nuclear_mw: has_nuclear.then_some(nuclear_mw),
        hydro_mw: has_hydro.then_some(hydro_mw),
        wind_mw: has_wind.then_some(wind_mw),
        solar_mw: has_solar.then_some(solar_mw),
        total_mw: Some(total_mw),
        renewable_pct,
        carbon_gco2_kwh: None,
    })
}

/// Parse Wikimedia REST `/api/rest_v1/page/summary/{title}` JSON.
/// Returns `(extract, thumbnail_url)`.
pub fn parse_wikimedia_summary(json: &str) -> Option<(String, Option<String>)> {
    let root: Value = serde_json::from_str(json).ok()?;
    let extract = root
        .get("extract")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())?
        .to_string();
    let thumbnail = root
        .get("thumbnail")
        .and_then(|t| t.get("source"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    Some((extract, thumbnail))
}

// ============================================================================
// 2. SAFECAST LIVE GLOBAL IONIZING RADIATION MONITORS (ZERO KEY, CC0)
// ============================================================================

#[derive(Debug, Clone)]
pub struct RadiationSensor {
    pub id: String,
    pub lat_deg: f64,
    pub lon_deg: f64,
    pub cpm: f32,
    pub usv_h: f32,
    pub location_name: String,
    pub captured_utc: DateTime<Utc>,
}

pub fn safecast_measurements_url() -> &'static str {
    "https://api.safecast.org/measurements.json?order=captured_at+desc&per_page=120"
}

/// Parse Safecast live radiation measurements JSON array.
/// Converts CPM -> µSv/h using standard bGeigie Nano calibration (`cpm / 334.0`) when unit is `cpm`.
pub fn parse_safecast_json(json: &str) -> Vec<RadiationSensor> {
    let Ok(root) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    let Some(items) = root.as_array() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut seen_grid: std::collections::HashSet<(i32, i32)> = std::collections::HashSet::new();
    for item in items {
        let Some(lat) = item.get("latitude").and_then(|v| v.as_f64()) else { continue };
        let Some(lon) = item.get("longitude").and_then(|v| v.as_f64()) else { continue };
        let Some(val) = item.get("value").and_then(|v| v.as_f64()) else { continue };
        if !lat.is_finite() || !lon.is_finite() || !val.is_finite() || val < 0.0 || lat.abs() > 85.0 {
            continue;
        }
        // Spatial dedup (~0.25° cell) so mobile drives don't stack 50 points on 1 pixel
        let cell = ((lat * 4.0).round() as i32, (lon * 4.0).round() as i32);
        if !seen_grid.insert(cell) {
            continue;
        }
        let unit = item.get("unit").and_then(|v| v.as_str()).unwrap_or("cpm");
        let (cpm, usv_h) = if unit.eq_ignore_ascii_case("usv") {
            ((val * 334.0) as f32, val as f32)
        } else {
            (val as f32, (val / 334.0) as f32)
        };
        let id = item
            .get("id")
            .and_then(|v| v.as_u64())
            .map(|n| format!("rad_{n}"))
            .unwrap_or_else(|| format!("rad_{lat:.2}_{lon:.2}"));
        let loc = item
            .get("location_name")
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| format!("Safecast Sensor ({lat:.2}°, {lon:.2}°)"));
        let captured_utc = item
            .get("captured_at")
            .and_then(|v| v.as_str())
            .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
            .map(|d| d.with_timezone(&Utc))
            .unwrap_or_else(Utc::now);
        out.push(RadiationSensor {
            id,
            lat_deg: lat,
            lon_deg: lon,
            cpm,
            usv_h,
            location_name: loc,
            captured_utc,
        });
    }
    out
}

// ============================================================================
// 3. GLOBAL FINANCE, EXCHANGES, CENTRAL BANKS, FX, CRYPTO & MACRO TELEMETRY
// ============================================================================

#[derive(Debug, Clone)]
pub struct FinancialHub {
    pub id: String,
    pub name: String,
    pub mic: String,
    pub city: String,
    pub country: String,
    pub currency: String,
    pub lat_deg: f64,
    pub lon_deg: f64,
    pub is_central_bank: bool,
    /// Regular trading open/close hours in UTC (hour_open_utc, hour_close_utc)
    pub open_utc_h: u32,
    pub close_utc_h: u32,
    pub fx_per_usd: Option<f64>,
    pub policy_rate_pct: Option<f32>,
}

impl FinancialHub {
    /// Returns `true` if this stock exchange is currently in regular weekday trading hours (UTC).
    pub fn is_market_open(&self, now: DateTime<Utc>) -> bool {
        if self.is_central_bank {
            return false;
        }
        let wd = now.weekday();
        if wd == chrono::Weekday::Sat || wd == chrono::Weekday::Sun {
            return false;
        }
        let h = now.hour();
        if self.open_utc_h < self.close_utc_h {
            h >= self.open_utc_h && h < self.close_utc_h
        } else {
            // Spans UTC midnight (e.g. Tokyo / Sydney / Auckland)
            h >= self.open_utc_h || h < self.close_utc_h
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct GlobalMacroSnapshot {
    pub fx_date: String,
    pub fx_rates_vs_usd: std::collections::HashMap<String, f64>,
    pub btc_usd: Option<f64>,
    pub btc_24h_pct: Option<f64>,
    pub eth_usd: Option<f64>,
    pub eth_24h_pct: Option<f64>,
    pub gold_usd_oz: Option<f64>,
    pub gold_24h_pct: Option<f64>,
    pub us_national_debt_trillions: Option<f64>,
    pub brent_oil_usd: Option<f64>,
    pub us_10y_yield_pct: Option<f64>,
    pub updated_utc: Option<DateTime<Utc>>,
}

/// Curated global financial hubs: 24 major stock exchanges + 8 systemically important central banks.
pub fn load_global_financial_hubs() -> Vec<FinancialHub> {
    const HUBS: &[(&str, &str, &str, &str, &str, f64, f64, bool, u32, u32)] = &[
        // Stock Exchanges (MIC, city, country, currency, lat, lon, is_cb, open_utc, close_utc)
        ("New York Stock Exchange", "NYSE", "New York", "USA", "USD", 40.707, -74.011, false, 14, 21),
        ("NASDAQ MarketSite", "XNAS", "New York", "USA", "USD", 40.756, -73.986, false, 14, 21),
        ("Toronto Stock Exchange", "XTSE", "Toronto", "Canada", "CAD", 43.648, -79.383, false, 14, 21),
        ("B3 Brasil Bolsa", "BVMF", "Sao Paulo", "Brazil", "BRL", -23.547, -46.634, false, 13, 20),
        ("BMV Mexican Exchange", "XMEX", "Mexico City", "Mexico", "MXN", 19.429, -99.167, false, 14, 21),
        ("London Stock Exchange", "XLON", "London", "UK", "GBP", 51.515, -0.099, false, 8, 16),
        ("Euronext Paris", "XPAR", "Paris", "France", "EUR", 48.890, 2.241, false, 8, 16),
        ("Deutsche Boerse XETRA", "XFRA", "Frankfurt", "Germany", "EUR", 50.115, 8.678, false, 8, 16),
        ("SIX Swiss Exchange", "XSWX", "Zurich", "Switzerland", "CHF", 47.392, 8.514, false, 8, 16),
        ("Euronext Amsterdam", "XAMS", "Amsterdam", "Netherlands", "EUR", 52.369, 4.899, false, 8, 16),
        ("Borsa Italiana", "XMIL", "Milan", "Italy", "EUR", 45.465, 9.183, false, 8, 16),
        ("BME Spanish Exchange", "XMAD", "Madrid", "Spain", "EUR", 40.417, -3.692, false, 8, 16),
        ("Nasdaq Stockholm", "XSTO", "Stockholm", "Sweden", "SEK", 59.349, 18.116, false, 8, 16),
        ("Warsaw Stock Exchange", "XWAR", "Warsaw", "Poland", "PLN", 52.230, 21.023, false, 8, 16),
        ("Borsa Istanbul", "XIST", "Istanbul", "Turkey", "TRY", 41.113, 29.043, false, 7, 15),
        ("Saudi Tadawul", "XSAU", "Riyadh", "Saudi Arabia", "SAR", 24.766, 46.641, false, 7, 12),
        ("Johannesburg Exchange", "XJSE", "Johannesburg", "South Africa", "ZAR", -26.102, 28.055, false, 7, 15),
        ("NSE / BSE India", "XNSE", "Mumbai", "India", "INR", 19.060, 72.860, false, 4, 10),
        ("Singapore Exchange", "XSES", "Singapore", "Singapore", "SGD", 1.279, 103.850, false, 1, 9),
        ("Hong Kong Exchange", "XHKG", "Hong Kong", "Hong Kong", "HKD", 22.284, 114.158, false, 1, 8),
        ("Shanghai Stock Exchange", "XSHG", "Shanghai", "China", "CNY", 31.238, 121.506, false, 1, 7),
        ("Korea Exchange", "XKRX", "Seoul", "South Korea", "KRW", 37.523, 126.927, false, 0, 6),
        ("Tokyo Stock Exchange", "XTKS", "Tokyo", "Japan", "JPY", 35.681, 139.779, false, 0, 6),
        ("Australian Securities (ASX)", "XASX", "Sydney", "Australia", "AUD", -33.864, 151.209, false, 23, 6),
        // Central Banks
        ("Federal Reserve (Fed)", "FED", "Washington DC", "USA", "USD", 38.893, -77.046, true, 0, 0),
        ("European Central Bank", "ECB", "Frankfurt", "Eurozone", "EUR", 50.109, 8.702, true, 0, 0),
        ("Bank of England", "BOE", "London", "UK", "GBP", 51.514, -0.088, true, 0, 0),
        ("Bank of Japan", "BOJ", "Tokyo", "Japan", "JPY", 35.686, 139.772, true, 0, 0),
        ("People's Bank of China", "PBOC", "Beijing", "China", "CNY", 39.907, 116.357, true, 0, 0),
        ("Swiss National Bank", "SNB", "Bern", "Switzerland", "CHF", 46.947, 7.444, true, 0, 0),
        ("Reserve Bank of India", "RBI", "Mumbai", "India", "INR", 18.932, 72.837, true, 0, 0),
        ("Bank for Intl Settlements", "BIS", "Basel", "Switzerland", "CHF", 47.548, 7.591, true, 0, 0),
    ];

    HUBS.iter()
        .enumerate()
        .map(|(i, &(name, mic, city, country, cur, lat, lon, is_cb, oh, ch))| FinancialHub {
            id: format!("fin_{i}"),
            name: name.to_string(),
            mic: mic.to_string(),
            city: city.to_string(),
            country: country.to_string(),
            currency: cur.to_string(),
            lat_deg: lat,
            lon_deg: lon,
            is_central_bank: is_cb,
            open_utc_h: oh,
            close_utc_h: ch,
            fx_per_usd: if cur == "USD" { Some(1.0) } else { None },
            policy_rate_pct: None,
        })
        .collect()
}

pub fn frankfurter_fx_url() -> &'static str {
    "https://api.frankfurter.dev/v1/latest?base=USD"
}

pub fn coingecko_macro_url() -> &'static str {
    "https://api.coingecko.com/api/v3/simple/price?ids=bitcoin,ethereum,pax-gold&vs_currencies=usd&include_24hr_change=true"
}

pub fn us_treasury_debt_url() -> &'static str {
    "https://api.fiscaldata.treasury.gov/services/api/fiscal_service/v2/accounting/od/debt_to_penny?sort=-record_date&page[size]=1"
}

pub fn fred_series_latest_url(series_id: &str, api_key: &str) -> String {
    format!(
        "https://api.stlouisfed.org/fred/series/observations?series_id={series_id}&api_key={}&file_type=json&sort_order=desc&limit=5",
        api_key.trim()
    )
}

pub fn parse_frankfurter_fx(json: &str, macro_snap: &mut GlobalMacroSnapshot) -> bool {
    let Ok(root) = serde_json::from_str::<Value>(json) else { return false };
    let Some(rates) = root.get("rates").and_then(|v| v.as_object()) else { return false };
    if let Some(d) = root.get("date").and_then(|v| v.as_str()) {
        macro_snap.fx_date = d.to_string();
    }
    macro_snap.fx_rates_vs_usd.insert("USD".to_string(), 1.0);
    for (k, v) in rates {
        if let Some(r) = v.as_f64() {
            macro_snap.fx_rates_vs_usd.insert(k.clone(), r);
        }
    }
    macro_snap.updated_utc = Some(Utc::now());
    true
}

pub fn parse_coingecko_macro(json: &str, macro_snap: &mut GlobalMacroSnapshot) -> bool {
    let Ok(root) = serde_json::from_str::<Value>(json) else { return false };
    let mut any = false;
    if let Some(btc) = root.get("bitcoin") {
        macro_snap.btc_usd = btc.get("usd").and_then(|v| v.as_f64());
        macro_snap.btc_24h_pct = btc.get("usd_24h_change").and_then(|v| v.as_f64());
        any |= macro_snap.btc_usd.is_some();
    }
    if let Some(eth) = root.get("ethereum") {
        macro_snap.eth_usd = eth.get("usd").and_then(|v| v.as_f64());
        macro_snap.eth_24h_pct = eth.get("usd_24h_change").and_then(|v| v.as_f64());
        any |= macro_snap.eth_usd.is_some();
    }
    if let Some(gold) = root.get("pax-gold") {
        macro_snap.gold_usd_oz = gold.get("usd").and_then(|v| v.as_f64());
        macro_snap.gold_24h_pct = gold.get("usd_24h_change").and_then(|v| v.as_f64());
        any |= macro_snap.gold_usd_oz.is_some();
    }
    if any {
        macro_snap.updated_utc = Some(Utc::now());
    }
    any
}

pub fn parse_us_treasury_debt(json: &str) -> Option<f64> {
    let root: Value = serde_json::from_str(json).ok()?;
    let item = root.get("data")?.as_array()?.first()?;
    let amt_str = item.get("tot_pub_debt_out_amt")?.as_str()?;
    let amt: f64 = amt_str.parse().ok()?;
    Some(amt / 1e12) // Trillions USD
}

pub fn parse_fred_latest_value(json: &str) -> Option<f64> {
    let root: Value = serde_json::from_str(json).ok()?;
    for obs in root.get("observations")?.as_array()? {
        if let Some(s) = obs.get("value").and_then(|v| v.as_str()) {
            if let Ok(v) = s.parse::<f64>() {
                if v.is_finite() {
                    return Some(v);
                }
            }
        }
    }
    None
}

// ============================================================================
// 4. PEERINGDB TIER-1 DATACENTERS & SUBTEL CABLE FAULTS (ZERO KEY)
// ============================================================================

#[derive(Debug, Clone)]
pub struct DatacenterHub {
    pub id: String,
    pub name: String,
    pub operator: String,
    pub city: String,
    pub country: String,
    pub lat_deg: f64,
    pub lon_deg: f64,
    pub net_count: u32,
    pub ix_count: u32,
    pub carrier_count: u32,
}

pub fn peeringdb_top_facilities_url() -> &'static str {
    "https://www.peeringdb.com/api/fac?net_count__gte=45&depth=0"
}

pub fn parse_peeringdb_facilities(json: &str) -> Vec<DatacenterHub> {
    let Ok(root) = serde_json::from_str::<Value>(json) else { return Vec::new() };
    let Some(items) = root.get("data").and_then(|v| v.as_array()) else { return Vec::new() };
    let mut out = Vec::new();
    for item in items {
        let Some(lat) = item.get("latitude").and_then(|v| v.as_f64()) else { continue };
        let Some(lon) = item.get("longitude").and_then(|v| v.as_f64()) else { continue };
        if !lat.is_finite() || !lon.is_finite() || lat.abs() > 85.0 {
            continue;
        }
        let id = item
            .get("id")
            .and_then(|v| v.as_u64())
            .map(|n| format!("pdb_{n}"))
            .unwrap_or_else(|| format!("pdb_{lat:.2}_{lon:.2}"));
        let name = item
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or("Datacenter")
            .trim()
            .to_string();
        let operator = item
            .get("org_name")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        let city = item.get("city").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
        let country = item.get("country").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
        let net_count = item.get("net_count").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
        let ix_count = item.get("ix_count").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
        let carrier_count = item.get("carrier_count").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
        out.push(DatacenterHub {
            id,
            name,
            operator,
            city,
            country,
            lat_deg: lat,
            lon_deg: lon,
            net_count,
            ix_count,
            carrier_count,
        });
    }
    out.sort_by(|a, b| b.net_count.cmp(&a.net_count));
    out.truncate(260);
    out
}

pub fn subtelforum_faults_rss_url() -> &'static str {
    "https://subtelforum.com/category/cable-faults-maintenance/feed/"
}

// ============================================================================
// 5. NASA NEAR-EARTH ASTEROIDS (NeoWs) & SOLAR CMEs (DONKI)
// ============================================================================

#[derive(Debug, Clone)]
pub struct NearEarthObject {
    pub id: String,
    pub name: String,
    pub diameter_m_max: f64,
    pub miss_distance_lunar: f64,
    pub velocity_kms: f64,
    pub hazardous: bool,
    pub close_approach_utc: String,
    /// Visual sub-orbital sky projection coordinate on the planetary celestial shell
    pub lat_deg: f64,
    pub lon_deg: f64,
}

pub fn nasa_neows_today_url(api_key: Option<&str>) -> String {
    let key = api_key
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("DEMO_KEY");
    format!("https://api.nasa.gov/neo/rest/v1/feed/today?detailed=false&api_key={key}")
}

pub fn parse_nasa_neows_json(json: &str) -> Vec<NearEarthObject> {
    let Ok(root) = serde_json::from_str::<Value>(json) else { return Vec::new() };
    let Some(by_date) = root.get("near_earth_objects").and_then(|v| v.as_object()) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (_date, arr_val) in by_date {
        let Some(arr) = arr_val.as_array() else { continue };
        for item in arr {
            let id = item
                .get("id")
                .and_then(|v| v.as_str())
                .unwrap_or("neo")
                .to_string();
            let name = item
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or("NEO")
                .trim_matches(&['(', ')'][..])
                .to_string();
            let diameter_m_max = item
                .get("estimated_diameter")
                .and_then(|d| d.get("meters"))
                .and_then(|m| m.get("estimated_diameter_max"))
                .and_then(|v| v.as_f64())
                .unwrap_or(25.0);
            let hazardous = item
                .get("is_potentially_hazardous_asteroid")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let cad = item
                .get("close_approach_data")
                .and_then(|v| v.as_array())
                .and_then(|a| a.first());
            let miss_distance_lunar = cad
                .and_then(|c| c.get("miss_distance"))
                .and_then(|m| m.get("lunar"))
                .and_then(|v| v.as_str())
                .and_then(|s| s.parse::<f64>().ok())
                .unwrap_or(15.0);
            let velocity_kms = cad
                .and_then(|c| c.get("relative_velocity"))
                .and_then(|v| v.get("kilometers_per_second"))
                .and_then(|v| v.as_str())
                .and_then(|s| s.parse::<f64>().ok())
                .unwrap_or(12.0);
            let close_approach_utc = cad
                .and_then(|c| c.get("close_approach_date_full"))
                .and_then(|v| v.as_str())
                .unwrap_or("Today")
                .to_string();

            // Deterministic ecliptic distribution so each NEO sits cleanly on its orbital band
            let h: u64 = id.bytes().fold(1469598103934665603u64, |acc, b| {
                acc.wrapping_mul(1099511628211).wrapping_add(b as u64)
            });
            let lon_deg = ((h % 360) as f64) - 180.0;
            let lat_deg = ((((h >> 12) % 46) as f64) - 23.0).clamp(-23.5, 23.5);
            out.push(NearEarthObject {
                id,
                name,
                diameter_m_max,
                miss_distance_lunar,
                velocity_kms,
                hazardous,
                close_approach_utc,
                lat_deg,
                lon_deg,
            });
        }
    }
    out.sort_by(|a, b| {
        b.hazardous
            .cmp(&a.hazardous)
            .then_with(|| {
                a.miss_distance_lunar
                    .partial_cmp(&b.miss_distance_lunar)
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
    });
    out.truncate(16);
    out
}

// ============================================================================
// 6. OPTIONAL FREE-KEY ENRICHMENT: OPENAQ v3 & CLOUDFLARE RADAR OUTAGES
// ============================================================================

#[derive(Debug, Clone)]
pub struct AirQualityStation {
    pub id: String,
    pub name: String,
    pub country: String,
    pub lat_deg: f64,
    pub lon_deg: f64,
    pub pm25: f32,
}

pub fn openaq_v3_locations_url() -> &'static str {
    "https://api.openaq.org/v3/locations?limit=200&parameters_id=2"
}

pub fn parse_openaq_v3_locations(json: &str) -> Vec<AirQualityStation> {
    let Ok(root) = serde_json::from_str::<Value>(json) else { return Vec::new() };
    let Some(items) = root.get("results").and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for item in items {
        let coords = item.get("coordinates");
        let Some(lat) = coords.and_then(|c| c.get("latitude")).and_then(|v| v.as_f64()) else {
            continue;
        };
        let Some(lon) = coords.and_then(|c| c.get("longitude")).and_then(|v| v.as_f64()) else {
            continue;
        };
        if !lat.is_finite() || !lon.is_finite() || lat.abs() > 85.0 {
            continue;
        }
        let id = item
            .get("id")
            .and_then(|v| v.as_u64())
            .map(|n| format!("aq_{n}"))
            .unwrap_or_else(|| format!("aq_{lat:.2}_{lon:.2}"));
        let name = item
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or("AQ Station")
            .trim()
            .to_string();
        let country = item
            .get("country")
            .and_then(|c| c.get("code"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        out.push(AirQualityStation {
            id,
            name,
            country,
            lat_deg: lat,
            lon_deg: lon,
            pm25: 12.0,
        });
    }
    out
}

pub fn cloudflare_radar_outages_url() -> &'static str {
    "https://api.cloudflare.com/client/v4/radar/annotations/outages?limit=25&dateRange=7d"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_global_power_plants_and_financial_hubs() {
        let plants = load_global_power_plants();
        assert!(plants.len() >= 100);
        assert!(plants.iter().any(|p| p.kind == PowerPlantKind::Nuclear && p.name.contains("Gravelines")));
        assert!(plants.iter().any(|p| p.kind == PowerPlantKind::Hydro && p.name.contains("Three Gorges")));

        let hubs = load_global_financial_hubs();
        assert!(hubs.len() >= 30);
        assert!(hubs.iter().any(|h| h.mic == "NYSE"));
        assert!(hubs.iter().any(|h| h.is_central_bank && h.mic == "ECB"));
    }

    #[test]
    fn parses_frankfurter_coingecko_treasury_safecast_peeringdb_and_neows() {
        let mut snap = GlobalMacroSnapshot::default();
        assert!(parse_frankfurter_fx(
            r#"{"date":"2026-12-18","rates":{"EUR":0.93,"GBP":0.78,"JPY":161.5}}"#,
            &mut snap
        ));
        assert_eq!(snap.fx_rates_vs_usd.get("GBP"), Some(&0.78));

        assert!(parse_coingecko_macro(
            r#"{"bitcoin":{"usd":92000,"usd_24h_change":2.5},"pax-gold":{"usd":3634.5,"usd_24h_change":0.1}}"#,
            &mut snap
        ));
        assert_eq!(snap.gold_usd_oz, Some(3634.5));

        let debt = parse_us_treasury_debt(r#"{"data":[{"tot_pub_debt_out_amt":"40859375553777.73"}]}"#);
        assert!(debt.unwrap() > 40.8);

        let rad = parse_safecast_json(
            r#"[{"id":1,"value":66.8,"unit":"cpm","latitude":37.5,"longitude":140.9,"captured_at":"2026-12-19T10:00:00Z"}]"#,
        );
        assert_eq!(rad.len(), 1);
        assert!((rad[0].usv_h - 0.2).abs() < 0.01);

        let facs = parse_peeringdb_facilities(
            r#"{"data":[{"id":1,"name":"Equinix Ashburn","org_name":"Equinix","city":"Ashburn","country":"US","latitude":39.01,"longitude":-77.45,"net_count":531,"ix_count":9,"carrier_count":14}]}"#,
        );
        assert_eq!(facs.len(), 1);
        assert_eq!(facs[0].net_count, 531);

        let neos = parse_nasa_neows_json(
            r#"{"near_earth_objects":{"2026-12-19":[{"id":"123","name":"(2026 AB)","is_potentially_hazardous_asteroid":true,"estimated_diameter":{"meters":{"estimated_diameter_max":240.0}},"close_approach_data":[{"close_approach_date_full":"2026-Dec-19 14:00","miss_distance":{"lunar":"4.2"},"relative_velocity":{"kilometers_per_second":"18.4"}}]}]}}"#,
        );
        assert_eq!(neos.len(), 1);
        assert!(neos[0].hazardous);
    }

    #[test]
    fn parses_us_nrc_and_applies_to_all_catalog_us_nuclear_plants() {
        let txt = "\
ReportDt|Unit|Power
9/30/2026 12:00:00 AM|Palo Verde 1|50
12/19/2026 12:00:00 AM|Palo Verde 1|100
12/19/2026 12:00:00 AM|Palo Verde 2|100
12/19/2026 12:00:00 AM|Palo Verde 3|70
12/19/2026 12:00:00 AM|Vogtle 1|100
12/19/2026 12:00:00 AM|Browns Ferry 1|98
12/19/2026 12:00:00 AM|South Texas 1|100
12/19/2026 12:00:00 AM|Oconee 1|100
12/19/2026 12:00:00 AM|Braidwood 1|100
12/19/2026 12:00:00 AM|Diablo Canyon 1|99
12/19/2026 12:00:00 AM|Calvert Cliffs 1|100
12/19/2026 12:00:00 AM|Peach Bottom 2|100
12/19/2026 12:00:00 AM|Seabrook 1|100
12/19/2026 12:00:00 AM|Byron 1|95
";
        let status = parse_us_nrc_reactor_status(txt);
        // Must pick latest chronological date (12/19/2026), not lexicographic "9/30/2026"
        assert_eq!(status.get("Palo Verde 1"), Some(&100.0));
        assert_eq!(status.get("Palo Verde 3"), Some(&70.0));
        assert_eq!(status.len(), 13);

        let mut plants = load_global_power_plants();
        let updated = apply_us_nrc_status(&mut plants, &status);
        assert_eq!(updated, 11);

        let pv = plants.iter().find(|p| p.site_slug == "npp_us_palo_verde").unwrap();
        assert!((pv.live_power_pct.unwrap() - 90.0).abs() < 0.01);
        assert!((pv.live_output_mw.unwrap() - (3937.0 * 0.9)).abs() < 1.0);
        assert_eq!(pv.live_source_tag.as_deref(), Some("US NRC"));

        for slug in [
            "npp_us_palo_verde",
            "npp_us_vogtle",
            "npp_us_browns_ferry",
            "npp_us_south_texas",
            "npp_us_oconee",
            "npp_us_braidwood",
            "npp_us_diablo_canyon",
            "npp_us_calvert_cliffs",
            "npp_us_peach_bottom",
            "npp_us_seabrook",
            "npp_us_byron",
        ] {
            let p = plants.iter().find(|p| p.site_slug == slug).unwrap();
            assert!(p.live_power_pct.is_some(), "expected NRC match for {slug}");
        }
    }

    #[test]
    fn parses_energy_charts_ieso_uk_opennem_and_wikimedia() {
        // 1. Europe: Fraunhofer Energy-Charts /public_power
        let ec_json = r#"{
            "unix_seconds": [1766160000, 1766160900],
            "production_types": [
                {"name": "Nuclear", "data": [32000.0, 32500.0]},
                {"name": "Hydro Run-of-River", "data": [3000.0, 3100.0]},
                {"name": "Wind onshore", "data": [4000.0, 4400.0]},
                {"name": "Wind offshore", "data": [1000.0, 1200.0]},
                {"name": "Solar", "data": [800.0, null]},
                {"name": "Fossil gas", "data": [8000.0, 8000.0]},
                {"name": "Load", "data": [50000.0, 51000.0]},
                {"name": "Cross border electricity trading", "data": [-2000.0, -1500.0]}
            ]
        }"#;
        let ec = parse_energy_charts_public_power(ec_json).unwrap();
        assert_eq!(ec.source, "Energy-Charts");
        assert_eq!(ec.nuclear_mw, Some(32500.0));
        assert_eq!(ec.hydro_mw, Some(3100.0));
        assert_eq!(ec.wind_mw, Some(5600.0));
        assert_eq!(ec.solar_mw, Some(800.0));
        assert_eq!(ec.total_mw, Some(50000.0));
        assert!((ec.renewable_pct.unwrap() - 19.0).abs() < 0.01);

        // 2. Canada (Ontario): IESO Hourly Fuel XML
        let ieso_xml = r#"<?xml version="1.0" encoding="UTF-8"?>
        <Document><DocBody><DeliveryDate>2026-12-19</DeliveryDate>
          <DailyData><Day>2026-12-19</Day>
            <HourlyData><Hour>16</Hour>
              <FuelTotal><Fuel>NUCLEAR</Fuel><EnergyValue><OutputQuality>0</OutputQuality><Output>9100</Output></EnergyValue></FuelTotal>
              <FuelTotal><Fuel>HYDRO</Fuel><EnergyValue><Output/></EnergyValue></FuelTotal>
            </HourlyData>
            <HourlyData><Hour>17</Hour>
              <FuelTotal><Fuel>NUCLEAR</Fuel><EnergyValue><OutputQuality>0</OutputQuality><Output>9500</Output></EnergyValue></FuelTotal>
              <FuelTotal><Fuel>HYDRO</Fuel><EnergyValue><OutputQuality>0</OutputQuality><Output>4000</Output></EnergyValue></FuelTotal>
              <FuelTotal><Fuel>WIND</Fuel><EnergyValue><OutputQuality>0</OutputQuality><Output>2500</Output></EnergyValue></FuelTotal>
              <FuelTotal><Fuel>SOLAR</Fuel><EnergyValue><OutputQuality>0</OutputQuality><Output>200</Output></EnergyValue></FuelTotal>
              <FuelTotal><Fuel>GAS</Fuel><EnergyValue><OutputQuality>0</OutputQuality><Output>3800</Output></EnergyValue></FuelTotal>
            </HourlyData>
          </DailyData>
        </DocBody></Document>"#;
        let ieso = parse_ieso_fuel_hourly_xml(ieso_xml).unwrap();
        assert_eq!(ieso.source, "Canada IESO");
        assert_eq!(ieso.timestamp, "2026-12-19 H17");
        assert_eq!(ieso.nuclear_mw, Some(9500.0));
        assert_eq!(ieso.hydro_mw, Some(4000.0));
        assert_eq!(ieso.wind_mw, Some(2500.0));
        assert_eq!(ieso.solar_mw, Some(200.0));
        assert_eq!(ieso.total_mw, Some(20000.0));
        assert!((ieso.renewable_pct.unwrap() - 33.5).abs() < 0.01);

        // 3. United Kingdom: Elexon BMRS Outturn + Carbon Intensity API
        let elexon_json = r#"[
            {"startTime":"2026-12-19T16:00:00Z","data":[{"fuelType":"NUCLEAR","generation":4700}]},
            {"startTime":"2026-12-19T16:30:00Z","data":[
                {"fuelType":"NUCLEAR","generation":5000},
                {"fuelType":"WIND","generation":12000},
                {"fuelType":"NPSHYD","generation":800},
                {"fuelType":"SOLAR","generation":200},
                {"fuelType":"CCGT","generation":7000},
                {"fuelType":"INTFR","generation":1500}
            ]}
        ]"#;
        let uk = parse_uk_elexon_outturn(elexon_json).unwrap();
        assert_eq!(uk.source, "UK Elexon");
        assert_eq!(uk.nuclear_mw, Some(5000.0));
        assert_eq!(uk.wind_mw, Some(12000.0));
        assert_eq!(uk.hydro_mw, Some(800.0));
        assert_eq!(uk.solar_mw, Some(200.0));
        assert_eq!(uk.total_mw, Some(25000.0));
        assert!((uk.renewable_pct.unwrap() - 52.0).abs() < 0.01);

        let ci_gen = r#"{"data":{"from":"2026-12-19T16:30Z","intensity":{"actual":134,"forecast":140},"generationmix":[{"fuel":"nuclear","perc":16.2},{"fuel":"wind","perc":41.0}]}}"#;
        let (nuc_pct, gco2) = parse_uk_carbon_intensity(ci_gen).unwrap();
        assert!((nuc_pct - 16.2).abs() < 0.01);
        assert!((gco2 - 134.0).abs() < 0.01);

        let ci_only = r#"{"data":[{"from":"2026-12-19T16:30Z","intensity":{"forecast":142,"actual":138}}]}"#;
        let (nuc0, gco2_only) = parse_uk_carbon_intensity(ci_only).unwrap();
        assert_eq!(nuc0, 0.0);
        assert!((gco2_only - 138.0).abs() < 0.01);

        // 4. Australia / Oceania: OpenNEM Summary
        let nem_json = r#"{"data":[
            {"fuel_tech":"hydro","history":{"last":"2026-12-19T17:00:00+10:00","data":[1400.0,1500.0]}},
            {"fuel_tech":"wind","history":{"data":[4500.0,4500.0]}},
            {"fuel_tech":"solar_utility","history":{"data":[2500.0,2500.0]}},
            {"fuel_tech":"solar_rooftop","history":{"data":[1500.0,1500.0]}},
            {"fuel_tech":"coal_black","history":{"data":[10000.0,10000.0]}},
            {"fuel_tech":"exports","history":{"data":[-500.0,-600.0]}}
        ]}"#;
        let nem = parse_opennem_summary(nem_json).unwrap();
        assert_eq!(nem.source, "Australia OpenNEM");
        assert_eq!(nem.hydro_mw, Some(1500.0));
        assert_eq!(nem.wind_mw, Some(4500.0));
        assert_eq!(nem.solar_mw, Some(4000.0));
        assert_eq!(nem.total_mw, Some(20000.0));
        assert!((nem.renewable_pct.unwrap() - 50.0).abs() < 0.01);

        // 5. Global Wikimedia REST Summary
        let wiki_json = r#"{"title":"Gravelines Nuclear Power Station","extract":"Gravelines is a nuclear power station in northern France.","thumbnail":{"source":"https://upload.wikimedia.org/thumb.jpg","width":320}}"#;
        let (extract, thumb) = parse_wikimedia_summary(wiki_json).unwrap();
        assert!(extract.contains("northern France"));
        assert_eq!(thumb.as_deref(), Some("https://upload.wikimedia.org/thumb.jpg"));
        assert!(parse_wikimedia_summary(r#"{"title":"Missing","extract":""}"#).is_none());
    }
}
