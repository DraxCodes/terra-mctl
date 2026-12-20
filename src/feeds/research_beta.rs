//! Phases 5–8 live telemetry parsers (pure, WASM-safe, resilient to partial/missing fields).
//!
//! - **Phase 5**: Regional Energy Grids, Gas Transmission & BGP Routing
//!   (`EnerginetDk`, `UkpnFault`, `EntsogGas`, `RipeRisBgp`)
//! - **Phase 6**: Deep Space, Bolides & Multi-Messenger Astronomy
//!   (`JplFireball`, `JplSentry`, `GravitationalWave`, `FinkTransient`)
//! - **Phase 7**: Climate Baselines, Humanitarian Operations & Country Reference
//!   (`ClimateBaseline`, `HumanitarianAlert`, `CountryReference`)
//! - **Phase 8**: Border Waits, Shared Mobility, EV/Fuel, City Activity & Biosphere
//!   (`GroundActivityPoint`, `BioSighting`)

use std::collections::{BTreeMap, HashMap};

use chrono::{DateTime, NaiveDate, NaiveDateTime, TimeZone, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;

// ============================================================================
// PHASE 5 — REGIONAL ENERGY GRIDS, GAS TRANSMISSION & BGP ROUTING
// ============================================================================

/// Kind of regional energy, gas, or BGP routing monitor node.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum GridNodeKind {
    EnerginetDk,
    UkpnFault,
    EntsogGas,
    RipeRisBgp,
}

impl GridNodeKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::EnerginetDk => "ENERGINET DK",
            Self::UkpnFault => "UKPN FAULT",
            Self::EntsogGas => "ENTSOG GAS",
            Self::RipeRisBgp => "RIPE RIS BGP",
        }
    }

    pub fn shader_sub(self) -> f32 {
        match self {
            Self::EnerginetDk => 0.0,
            Self::UkpnFault => 1.0,
            Self::EntsogGas => 2.0,
            Self::RipeRisBgp => 3.0,
        }
    }
}

/// Regional energy grid, gas interconnection, or BGP routing monitor node.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GridMonitorNode {
    pub id: String,
    pub kind: GridNodeKind,
    pub title: String,
    pub region: String,
    pub lat_deg: f64,
    pub lon_deg: f64,
    pub metric_primary: String,
    pub metric_secondary: String,
    pub severity_norm: f32,
    pub observed_at: DateTime<Utc>,
    pub caveat: String,
    pub attribution: String,
}

/// Parses Energinet Energi Data Service `PowerSystemRightNow` JSON into Denmark West/East nodes.
pub fn parse_energinet_json(json: &str, now: DateTime<Utc>) -> Vec<GridMonitorNode> {
    let Ok(root) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    let Some(records) = root.get("records").and_then(Value::as_array) else {
        return Vec::new();
    };
    if records.is_empty() {
        return Vec::new();
    }

    // Group by optional PriceArea ("DK1" / "DK2") keeping the newest record by Minutes1UTC.
    let mut by_area: BTreeMap<String, (DateTime<Utc>, &Value)> = BTreeMap::new();
    let mut has_price_area = false;

    for rec in records {
        if !rec.is_object() {
            continue;
        }
        let ts = rec
            .get("Minutes1UTC")
            .or_else(|| rec.get("Minutes5UTC"))
            .or_else(|| rec.get("HourUTC"))
            .and_then(val_as_str)
            .and_then(|s| parse_datetime_any(&s))
            .unwrap_or(now);

        let key = if let Some(area) = rec.get("PriceArea").and_then(val_as_str) {
            has_price_area = true;
            area.to_ascii_uppercase()
        } else {
            "DK".to_string()
        };

        let replace = match by_area.get(&key) {
            None => true,
            Some((prev_ts, _)) => ts >= *prev_ts,
        };
        if replace {
            by_area.insert(key, (ts, rec));
        }
    }

    let build_node = |id: &str,
                      title: &str,
                      region: &str,
                      lat_deg: f64,
                      lon_deg: f64,
                      ts: DateTime<Utc>,
                      rec: &Value,
                      area_exchange_mw: Option<f64>,
                      caveat: &str| {
        let co2 = rec.get("CO2Emission").and_then(val_as_f64);
        let prod_ge100 = rec
            .get("ProductionGe100MW")
            .and_then(val_as_f64)
            .unwrap_or(0.0)
            .max(0.0);
        let prod_lt100 = rec
            .get("ProductionLt100MW")
            .and_then(val_as_f64)
            .unwrap_or(0.0)
            .max(0.0);
        let solar = rec
            .get("SolarPower")
            .and_then(val_as_f64)
            .unwrap_or(0.0)
            .max(0.0);
        let offshore_wind = rec
            .get("OffshoreWindPower")
            .and_then(val_as_f64)
            .unwrap_or(0.0)
            .max(0.0);
        let onshore_wind = rec
            .get("OnshoreWindPower")
            .and_then(val_as_f64)
            .unwrap_or(0.0)
            .max(0.0);
        let wind = offshore_wind + onshore_wind;
        let total_prod = prod_ge100 + prod_lt100 + solar + wind;
        let wind_pct = if total_prod > 0.0 {
            Some((wind / total_prod * 100.0).clamp(0.0, 100.0))
        } else {
            None
        };

        let metric_primary = match (co2, wind_pct) {
            (Some(c), Some(w)) => format!("{c:.0} gCO2/kWh · {w:.0}% Wind"),
            (Some(c), None) => format!("{c:.0} gCO2/kWh"),
            (None, Some(w)) => format!("{w:.0}% Wind"),
            (None, None) => "Live Denmark telemetry".to_string(),
        };

        let exchange = area_exchange_mw.or_else(|| rec.get("Exchange_Sum").and_then(val_as_f64));
        let mut secondary_parts = Vec::new();
        if wind > 0.0 || rec.get("OffshoreWindPower").is_some() || rec.get("OnshoreWindPower").is_some() {
            secondary_parts.push(format!("Wind {wind:.0} MW"));
        }
        if solar > 0.0 || rec.get("SolarPower").is_some() {
            secondary_parts.push(format!("Solar {solar:.0} MW"));
        }
        if let Some(ex) = exchange {
            secondary_parts.push(format!("Exchange {ex:+.0} MW"));
        }
        let metric_secondary = if secondary_parts.is_empty() {
            format!("Total Gen {total_prod:.0} MW")
        } else {
            secondary_parts.join(" · ")
        };

        let severity_norm = co2
            .map(|c| (c as f32 / 400.0).clamp(0.0, 1.0))
            .unwrap_or(0.2);

        GridMonitorNode {
            id: id.to_string(),
            kind: GridNodeKind::EnerginetDk,
            title: title.to_string(),
            region: region.to_string(),
            lat_deg,
            lon_deg,
            metric_primary,
            metric_secondary,
            severity_norm,
            observed_at: ts,
            caveat: caveat.to_string(),
            attribution: "Energinet Energi Data Service (DK)".to_string(),
        }
    };

    let mut out = Vec::new();
    if has_price_area {
        for (area, (ts, rec)) in by_area {
            let (id, title, region, lat, lon) = match area.as_str() {
                "DK1" => (
                    "energinet-dk1",
                    "Denmark West Grid (DK1)",
                    "Denmark West",
                    56.15,
                    10.20,
                ),
                "DK2" => (
                    "energinet-dk2",
                    "Denmark East Grid (DK2)",
                    "Denmark East",
                    55.68,
                    12.57,
                ),
                _ => continue,
            };
            out.push(build_node(
                id,
                title,
                region,
                lat,
                lon,
                ts,
                rec,
                None,
                "Regional Denmark grid",
            ));
        }
    } else if let Some((ts, rec)) = by_area.get("DK") {
        let dk1_ex = sum_optional_fields(
            rec,
            &[
                "Exchange_DK1_DE",
                "Exchange_DK1_NL",
                "Exchange_DK1_GB",
                "Exchange_DK1_NO",
                "Exchange_DK1_SE",
            ],
        );
        let dk2_ex = sum_optional_fields(rec, &["Exchange_DK2_DE", "Exchange_DK2_SE"]);
        out.push(build_node(
            "energinet-dk1",
            "Denmark West Grid (DK1)",
            "Denmark West",
            56.15,
            10.20,
            *ts,
            rec,
            dk1_ex,
            "Regional Denmark grid (national PowerSystemRightNow)",
        ));
        out.push(build_node(
            "energinet-dk2",
            "Denmark East Grid (DK2)",
            "Denmark East",
            55.68,
            12.57,
            *ts,
            rec,
            dk2_ex,
            "Regional Denmark grid (national PowerSystemRightNow)",
        ));
    }

    out
}

/// Parses UK Power Networks OpenDataSoft v2.1 live faults JSON (capped at 60 highest-impact nodes).
pub fn parse_ukpn_faults_json(json: &str, now: DateTime<Utc>) -> Vec<GridMonitorNode> {
    let Ok(root) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    let rows: Vec<&Value> = if let Some(arr) = root.get("results").and_then(Value::as_array) {
        arr.iter().collect()
    } else if let Some(arr) = root.get("records").and_then(Value::as_array) {
        arr.iter()
            .map(|r| r.get("fields").unwrap_or(r))
            .collect()
    } else if let Some(arr) = root.as_array() {
        arr.iter().collect()
    } else {
        return Vec::new();
    };

    let mut nodes: Vec<(u64, GridMonitorNode)> = Vec::new();

    for (idx, item) in rows.iter().enumerate() {
        if !item.is_object() {
            continue;
        }
        let coords = item
            .get("geopoint")
            .and_then(parse_lat_lon_value)
            .or_else(|| item.get("geo_point_2d").and_then(parse_lat_lon_value))
            .or_else(|| {
                let lat = item.get("lat").or_else(|| item.get("latitude")).and_then(val_as_f64)?;
                let lon = item.get("lon").or_else(|| item.get("longitude")).and_then(val_as_f64)?;
                valid_lat_lon(lat, lon).then_some((lat, lon))
            });
        let Some((lat_deg, lon_deg)) = coords else {
            continue;
        };

        let inc_ref = item
            .get("incidentreference")
            .or_else(|| item.get("incident_reference"))
            .and_then(val_as_str)
            .unwrap_or_else(|| format!("idx-{idx}"));
        let inc_type = item
            .get("incidenttypename")
            .or_else(|| item.get("incident_type_name"))
            .and_then(val_as_str)
            .unwrap_or_else(|| "Power Fault".to_string());
        let postcode = item
            .get("postcode")
            .or_else(|| item.get("postcodesaffected"))
            .and_then(val_as_str);
        let customers = item
            .get("noofcustomersaffected")
            .or_else(|| item.get("customers_affected"))
            .and_then(val_as_u64);
        let observed_at = item
            .get("creationdatetime")
            .or_else(|| item.get("creation_datetime"))
            .and_then(val_as_str)
            .and_then(|s| parse_datetime_any(&s))
            .unwrap_or(now);
        let etr = item
            .get("estimatedrestorationdate")
            .or_else(|| item.get("estimated_restoration_date"))
            .and_then(val_as_str);

        let title = match &postcode {
            Some(pc) => format!("{inc_type} ({pc})"),
            None => format!("{inc_type} {inc_ref}"),
        };
        let metric_primary = match customers {
            Some(c) => format!("{} customers affected", format_with_commas(c)),
            None => "Customers affected: pending".to_string(),
        };
        let mut sec_parts = vec![format!("Ref {inc_ref}")];
        if let Some(e) = etr {
            sec_parts.push(format!("ETR {e}"));
        }
        let metric_secondary = sec_parts.join(" · ");
        let cust_score = customers.unwrap_or(0);
        let severity_norm = customers
            .map(|c| (c as f32 / 500.0).clamp(0.1, 1.0))
            .unwrap_or(0.2);

        nodes.push((
            cust_score,
            GridMonitorNode {
                id: format!("ukpn-{inc_ref}"),
                kind: GridNodeKind::UkpnFault,
                title,
                region: "E/SE England & London".to_string(),
                lat_deg,
                lon_deg,
                metric_primary,
                metric_secondary,
                severity_norm,
                observed_at,
                caveat: "Regional E/SE England".to_string(),
                attribution: "UK Power Networks Open Data".to_string(),
            },
        ));
    }

    nodes.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.id.cmp(&b.1.id)));
    nodes.truncate(60);
    nodes.into_iter().map(|(_, n)| n).collect()
}

/// Lookup table for major European gas interconnection points (case-insensitive substring key).
const ENTSOG_POINTS: &[(&str, &str, f64, f64)] = &[
    ("mallnow", "Mallnow (DE/PL)", 52.466, 14.483),
    ("dornum", "Dornum (DE/NO)", 53.671, 7.427),
    ("bacton", "Bacton (UK/NL/BE)", 52.851, 1.482),
    ("zeebrugge", "Zeebrugge (BE)", 51.331, 3.208),
    ("greifswald", "Greifswald / Lubmin (DE)", 54.142, 13.643),
    ("lubmin", "Lubmin (DE)", 54.142, 13.643),
    ("baumgarten", "Baumgarten (AT/SK)", 48.308, 16.849),
    ("tarvisio", "Tarvisio (IT/AT)", 46.505, 13.577),
    ("oberkappel", "Oberkappel (AT/DE)", 48.554, 13.771),
    ("obergailbach", "Obergailbach (FR/DE)", 49.116, 7.224),
    ("dunkerque", "Dunkerque (FR/NO)", 51.038, 2.357),
    ("montoir", "Montoir-de-Bretagne (FR)", 47.309, -2.142),
    ("rotterdam gate", "Rotterdam Gate LNG (NL)", 51.964, 4.084),
    ("gate terminal", "Rotterdam Gate LNG (NL)", 51.964, 4.084),
    ("emden", "Emden (DE/NO)", 53.356, 7.206),
    ("vip pirineos", "VIP Pirineos (FR/ES)", 42.933, 0.083),
    ("pirineos", "VIP Pirineos (FR/ES)", 42.933, 0.083),
    ("larrau", "Larrau (FR/ES)", 43.019, -0.955),
    ("irun", "Irun / Biriatou (FR/ES)", 43.338, -1.789),
    ("waidhaus", "Waidhaus (DE/CZ)", 49.641, 12.495),
    ("brandov", "Brandov (CZ/DE)", 50.635, 13.389),
    ("lanzhot", "Lanzhot (CZ/SK)", 48.724, 16.968),
    ("velke kapusany", "Velke Kapusany (SK/UA)", 48.554, 22.075),
    ("arnoldstein", "Arnoldstein (AT/IT)", 46.550, 13.704),
    ("wallbach", "Wallbach (CH/DE)", 47.556, 7.904),
    ("oltingue", "Oltingue (FR/CH)", 47.493, 7.386),
    ("passo gries", "Passo Gries (IT/CH)", 46.447, 8.374),
    ("mazara", "Mazara del Vallo (IT/TN)", 37.651, 12.591),
    ("gela", "Gela (IT/LY)", 37.068, 14.248),
    ("melendugno", "Melendugno / TAP (IT/AL)", 40.273, 18.338),
    ("almeria", "Almeria (ES/DZ)", 36.834, -2.463),
    ("moffat", "Moffat (UK/IE)", 55.382, -3.442),
    ("balgzand", "Balgzand (NL/UK)", 52.911, 4.828),
    ("bocholtz", "Bocholtz (NL/DE)", 50.818, 6.006),
    ("oude statenzijl", "Oude Statenzijl (NL/DE)", 53.184, 7.207),
    ("ellund", "Ellund (DE/DK)", 54.812, 9.338),
    ("nybro", "Nybro (DK)", 55.667, 8.211),
    ("dragor", "Dragor (DK/SE)", 55.595, 12.671),
    ("strandzha", "Strandzha (BG/TR)", 42.025, 27.256),
    ("mosonmagyarovar", "Mosonmagyarovar (HU/AT)", 47.868, 17.270),
    ("csanadpalota", "Csanadpalota (HU/RO)", 46.250, 20.733),
    ("melnik", "Melnik (CZ)", 50.351, 14.474),
    ("eynatten", "Eynatten (BE/DE)", 50.692, 6.085),
    ("titz", "Titz / Bocholtz (DE/NL)", 51.003, 6.425),
    ("loenhout", "Loenhout (BE)", 51.396, 4.642),
    ("taisnieres", "Taisnieres (FR/BE)", 50.258, 3.816),
    ("fos", "Fos-sur-Mer LNG (FR)", 43.428, 4.948),
    ("bilbao", "Bilbao LNG (ES)", 43.362, -3.095),
    ("barcelona", "Barcelona LNG (ES)", 41.331, 2.161),
    ("sines", "Sines LNG (PT)", 37.949, -8.873),
    ("swinoujscie", "Swinoujscie LNG (PL)", 53.916, 14.274),
];

fn lookup_entsog_point(point_label: &str) -> Option<(&'static str, f64, f64)> {
    let lower = point_label.to_ascii_lowercase();
    for &(needle, canonical, lat, lon) in ENTSOG_POINTS {
        if lower.contains(needle) {
            return Some((canonical, lat, lon));
        }
    }
    None
}

/// Parses ENTSOG Transparency Platform `operationaldata` JSON (capped at 40 matched points).
pub fn parse_entsog_json(json: &str, now: DateTime<Utc>) -> Vec<GridMonitorNode> {
    let Ok(root) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    let rows: &[Value] = if let Some(arr) = root.get("operationaldata").and_then(Value::as_array) {
        arr
    } else if let Some(arr) = root.get("results").and_then(Value::as_array) {
        arr
    } else if let Some(arr) = root.as_array() {
        arr
    } else {
        return Vec::new();
    };

    let mut dedup: HashMap<String, (f64, GridMonitorNode)> = HashMap::new();

    for item in rows {
        if !item.is_object() {
            continue;
        }
        let Some(point_label) = item.get("pointLabel").and_then(val_as_str) else {
            continue;
        };
        let Some((canonical, lat_deg, lon_deg)) = lookup_entsog_point(&point_label) else {
            continue;
        };
        let operator = item
            .get("operatorLabel")
            .and_then(val_as_str)
            .unwrap_or_else(|| "ENTSOG TSO".to_string());
        let Some(raw_val) = item.get("value").and_then(val_as_f64) else {
            continue;
        };
        let unit = item
            .get("unit")
            .and_then(val_as_str)
            .unwrap_or_else(|| "kWh/d".to_string());
        let unit_lower = unit.to_ascii_lowercase();
        let (metric_primary, gwh_equiv) = if unit_lower.contains("gwh/d") {
            (format!("{raw_val:.1} GWh/d Physical Flow"), raw_val.abs())
        } else if unit_lower.contains("mwh/d") {
            let gwh = raw_val / 1_000.0;
            (format!("{gwh:.1} GWh/d Physical Flow"), gwh.abs())
        } else if unit_lower.contains("kwh/d") {
            let gwh = raw_val / 1_000_000.0;
            (format!("{gwh:.1} GWh/d Physical Flow"), gwh.abs())
        } else {
            (format!("{raw_val:.1} {unit} Physical Flow"), (raw_val / 1_000_000.0).abs())
        };

        let direction = item
            .get("directionKey")
            .and_then(val_as_str)
            .unwrap_or_else(|| "flow".to_string());
        let observed_at = item
            .get("periodFrom")
            .or_else(|| item.get("periodTo"))
            .and_then(val_as_str)
            .and_then(|s| parse_datetime_any(&s))
            .unwrap_or(now);

        let severity_norm = (gwh_equiv as f32 / 1_000.0).clamp(0.05, 1.0);
        let slug = canonical.to_ascii_lowercase().replace(|c: char| !c.is_ascii_alphanumeric(), "-");
        let node = GridMonitorNode {
            id: format!("entsog-{slug}"),
            kind: GridNodeKind::EntsogGas,
            title: canonical.to_string(),
            region: operator.clone(),
            lat_deg,
            lon_deg,
            metric_primary,
            metric_secondary: format!("{point_label} · {direction} · {operator}"),
            severity_norm,
            observed_at,
            caveat: "Scheduled/physical interconnection gas flow".to_string(),
            attribution: "ENTSOG Transparency Platform".to_string(),
        };

        let key = format!("{canonical}|{direction}");
        let replace = match dedup.get(&key) {
            None => true,
            Some((prev_gwh, prev_node)) => {
                observed_at > prev_node.observed_at
                    || (observed_at == prev_node.observed_at && gwh_equiv > *prev_gwh)
            }
        };
        if replace {
            dedup.insert(key, (gwh_equiv, node));
        }
    }

    let mut out: Vec<(f64, GridMonitorNode)> = dedup.into_values().collect();
    out.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    out.truncate(40);
    out.into_iter().map(|(_, n)| n).collect()
}

/// Parses relay `/api/intel/ripe-ris` aggregated BGP churn summary JSON.
pub fn parse_ripe_ris_summary_json(json: &str, now: DateTime<Utc>) -> Vec<GridMonitorNode> {
    let Ok(root) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    let observed_at = root
        .get("updated_unix")
        .and_then(val_as_f64)
        .and_then(|u| {
            if u.is_finite() && u > 0.0 {
                Utc.timestamp_opt(u as i64, 0).single()
            } else {
                None
            }
        })
        .unwrap_or(now);
    let global_rate = root.get("msg_rate_per_min").and_then(val_as_u64);

    let Some(spikes) = root.get("spikes").and_then(Value::as_array) else {
        return Vec::new();
    };

    let mut out = Vec::new();
    for (idx, sp) in spikes.iter().enumerate() {
        if !sp.is_object() {
            continue;
        }
        let Some(lat_deg) = sp.get("lat").and_then(val_as_f64) else {
            continue;
        };
        let Some(lon_deg) = sp.get("lon").and_then(val_as_f64) else {
            continue;
        };
        if !valid_lat_lon(lat_deg, lon_deg) {
            continue;
        }
        let rrc = sp
            .get("rrc")
            .and_then(val_as_str)
            .unwrap_or_else(|| format!("RRC{idx:02}"));
        let city = sp
            .get("city")
            .and_then(val_as_str)
            .unwrap_or_else(|| "Unknown collector".to_string());
        let withdrawals = sp.get("withdrawals_min").and_then(val_as_u64).unwrap_or(0);
        let announcements = sp.get("announcements_min").and_then(val_as_u64).unwrap_or(0);
        let top_asn = sp.get("top_asn").and_then(val_as_str);
        let sample_prefix = sp.get("sample_prefix").and_then(val_as_str);

        let metric_primary = format!("{} BGP withdrawals/min", format_with_commas(withdrawals));
        let mut sec = vec![format!("{} ann/min", format_with_commas(announcements))];
        if let Some(asn) = top_asn {
            sec.push(format!("AS{asn}", asn = asn.trim_start_matches("AS").trim_start_matches("as")));
        }
        if let Some(pfx) = sample_prefix {
            sec.push(pfx);
        }
        if let Some(rate) = global_rate {
            sec.push(format!("RIS {} msg/min", format_with_commas(rate)));
        }

        let severity_norm = (withdrawals as f32 / 5_000.0).clamp(0.05, 1.0);
        out.push(GridMonitorNode {
            id: format!("ripe-{rrc}-{idx}"),
            kind: GridNodeKind::RipeRisBgp,
            title: format!("RIPE {rrc} · {city}"),
            region: city,
            lat_deg,
            lon_deg,
            metric_primary,
            metric_secondary: sec.join(" · "),
            severity_norm,
            observed_at,
            caveat: "BGP routing churn — does not alone establish an outage".to_string(),
            attribution: "RIPE NCC RIS Live (https://www.ripe.net/ris)".to_string(),
        });
    }

    out
}

// ============================================================================
// PHASE 6 — DEEP SPACE, BOLIDES & MULTI-MESSENGER ASTRONOMY
// ============================================================================

/// Kind of deep-space, bolide, or multi-messenger astronomy event.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DeepSpaceKind {
    JplFireball,
    JplSentry,
    GravitationalWave,
    FinkTransient,
}

impl DeepSpaceKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::JplFireball => "JPL FIREBALL",
            Self::JplSentry => "JPL SENTRY",
            Self::GravitationalWave => "GRAVITATIONAL WAVE",
            Self::FinkTransient => "FINK TRANSIENT",
        }
    }

    pub fn shader_sub(self) -> f32 {
        match self {
            Self::JplFireball => 0.0,
            Self::JplSentry => 0.0,
            Self::GravitationalWave => 1.0,
            Self::FinkTransient => 2.0,
        }
    }
}

/// Deep-space fireball, Sentry risk object, gravitational-wave event, or transient alert.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeepSpaceEvent {
    pub id: String,
    pub kind: DeepSpaceKind,
    pub name: String,
    pub lat_deg: f64,
    pub lon_deg: f64,
    pub summary: String,
    pub detail: String,
    pub energy_or_metric: String,
    pub catalogue_date: String,
    pub status_badge: String,
    pub attribution: String,
}

/// Parses NASA/JPL CNEOS Fireballs JSON (`{fields:[...], data:[[...], ...]}`) with N/S & E/W signs.
pub fn parse_jpl_fireballs_json(json: &str) -> Vec<DeepSpaceEvent> {
    let Ok(root) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    let Some(data) = root.get("data").and_then(Value::as_array) else {
        return Vec::new();
    };

    let mut idx_map: HashMap<String, usize> = HashMap::new();
    if let Some(fields) = root.get("fields").and_then(Value::as_array) {
        for (i, f) in fields.iter().enumerate() {
            if let Some(name) = f.as_str() {
                idx_map.insert(name.to_ascii_lowercase(), i);
            }
        }
    }
    let get_idx = |name: &str, fallback_idx: usize| -> usize {
        idx_map.get(name).copied().unwrap_or(fallback_idx)
    };

    let mut out = Vec::new();
    for (row_idx, row_val) in data.iter().enumerate() {
        let Some(row) = row_val.as_array() else {
            continue;
        };
        let Some(raw_lat) = row.get(get_idx("lat", 3)).and_then(val_as_f64) else {
            continue;
        };
        let Some(raw_lon) = row.get(get_idx("lon", 5)).and_then(val_as_f64) else {
            continue;
        };
        let lat_dir = row
            .get(get_idx("lat-dir", 4))
            .and_then(val_as_str)
            .unwrap_or_default()
            .to_ascii_uppercase();
        let lon_dir = row
            .get(get_idx("lon-dir", 6))
            .and_then(val_as_str)
            .unwrap_or_default()
            .to_ascii_uppercase();

        let lat_deg = if lat_dir == "S" {
            -raw_lat.abs()
        } else if lat_dir == "N" {
            raw_lat.abs()
        } else {
            raw_lat
        };
        let lon_deg = if lon_dir == "W" {
            -raw_lon.abs()
        } else if lon_dir == "E" {
            raw_lon.abs()
        } else {
            raw_lon
        };
        if !valid_lat_lon(lat_deg, lon_deg) {
            continue;
        }

        let date = row
            .get(get_idx("date", 0))
            .and_then(val_as_str)
            .unwrap_or_default();
        let energy = row.get(get_idx("energy", 1)).and_then(val_as_f64);
        let impact_e = row.get(get_idx("impact-e", 2)).and_then(val_as_f64);
        let alt_km = row.get(get_idx("alt", 7)).and_then(val_as_f64);
        let vel_kms = row.get(get_idx("vel", 8)).and_then(val_as_f64);

        let energy_or_metric = match (impact_e, energy) {
            (Some(kt), _) => format!("{kt:.2} kt TNT"),
            (None, Some(e)) => format!("{e:.2} ×10¹⁰ J"),
            (None, None) => "Bolide detection".to_string(),
        };

        let mut detail_parts = Vec::new();
        if let Some(e) = energy {
            detail_parts.push(format!("Radiated energy {e:.2}×10¹⁰ J"));
        }
        if let Some(a) = alt_km {
            detail_parts.push(format!("Alt {a:.1} km"));
        }
        if let Some(v) = vel_kms {
            detail_parts.push(format!("Vel {v:.1} km/s"));
        }
        detail_parts.push(format!("{lat_deg:.2}°, {lon_deg:.2}°"));

        let id_date = if date.is_empty() {
            format!("{row_idx}")
        } else {
            date.replace([' ', ':'], "-")
        };
        out.push(DeepSpaceEvent {
            id: format!("jpl-fireball-{id_date}-{row_idx}"),
            kind: DeepSpaceKind::JplFireball,
            name: format!("Fireball {date}"),
            lat_deg,
            lon_deg,
            summary: format!("Atmospheric bolide · {energy_or_metric}"),
            detail: detail_parts.join(" · "),
            energy_or_metric,
            catalogue_date: date,
            status_badge: "CONFIRMED".to_string(),
            attribution: "NASA/JPL CNEOS Fireballs (Public Domain)".to_string(),
        });
    }

    out
}

/// Parses NASA/JPL CNEOS Sentry JSON keeping top 20 objects by cumulative Palermo scale (`ps_cum`).
pub fn parse_jpl_sentry_json(json: &str) -> Vec<DeepSpaceEvent> {
    const JPL_LAT: f64 = 34.2011;
    const JPL_LON: f64 = -118.1714;

    let Ok(root) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    let Some(data) = root.get("data").and_then(Value::as_array) else {
        return Vec::new();
    };

    let mut items: Vec<(f64, DeepSpaceEvent)> = Vec::new();
    for obj in data {
        if !obj.is_object() {
            continue;
        }
        let des = obj
            .get("des")
            .and_then(val_as_str)
            .unwrap_or_else(|| "NEO".to_string());
        let name = obj
            .get("fullname")
            .and_then(val_as_str)
            .unwrap_or_else(|| des.clone());
        let ps_cum = obj.get("ps_cum").and_then(val_as_f64);
        let ts_max = obj.get("ts_max").and_then(val_as_str);
        let ip = obj.get("ip").and_then(val_as_f64);
        let diameter_km = obj.get("diameter").and_then(val_as_f64);
        let v_inf = obj.get("v_inf").and_then(val_as_f64);
        let last_obs = obj.get("last_obs").and_then(val_as_str).unwrap_or_default();
        let range = obj.get("range").and_then(val_as_str).unwrap_or_default();

        let sort_key = ps_cum.unwrap_or(f64::NEG_INFINITY);
        let energy_or_metric = match ps_cum {
            Some(ps) => format!("PS {ps:.2}"),
            None => "PS N/A".to_string(),
        };

        let mut details = Vec::new();
        if let Some(prob) = ip {
            details.push(format!("Impact prob {prob:.2e}"));
        }
        if let Some(ts) = ts_max {
            details.push(format!("Torino max {ts}"));
        }
        if let Some(d) = diameter_km {
            details.push(format!("Ø {:.0} m", d * 1_000.0));
        }
        if let Some(v) = v_inf {
            details.push(format!("v∞ {v:.1} km/s"));
        }
        if !range.is_empty() {
            details.push(format!("Window {range}"));
        }
        details.push("Plotted at JPL CNEOS catalog reference".to_string());

        let catalogue_date = if !last_obs.is_empty() { last_obs } else { range };

        items.push((
            sort_key,
            DeepSpaceEvent {
                id: format!("jpl-sentry-{des}", des = des.replace(' ', "_")),
                kind: DeepSpaceKind::JplSentry,
                name: name.clone(),
                lat_deg: JPL_LAT,
                lon_deg: JPL_LON,
                summary: format!("Sentry impact risk catalog · {energy_or_metric}"),
                detail: details.join(" · "),
                energy_or_metric,
                catalogue_date,
                status_badge: "RISK CATALOG".to_string(),
                attribution: "NASA/JPL CNEOS Sentry".to_string(),
            },
        ));
    }

    items.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    items.truncate(20);
    items.into_iter().map(|(_, ev)| ev).collect()
}

fn gw_detector_anchor(hint: &str) -> (&'static str, f64, f64) {
    let upper = hint.to_ascii_uppercase();
    if upper.contains("H1") || upper.contains("HANFORD") {
        ("LIGO Hanford", 46.45, -119.41)
    } else if upper.contains("L1") || upper.contains("LIVINGSTON") {
        ("LIGO Livingston", 30.56, -90.77)
    } else if upper.contains("V1") || upper.contains("VIRGO") {
        ("Virgo", 43.63, 10.50)
    } else if upper.contains("K1") || upper.contains("KAGRA") {
        ("KAGRA", 36.41, 137.31)
    } else {
        ("LIGO Hanford", 46.45, -119.41)
    }
}

/// Parses GraceDB `superevents` JSON, marking `ADVNO`/`RETRACTION` alerts as `RETRACTED`.
pub fn parse_gracedb_json(json: &str) -> Vec<DeepSpaceEvent> {
    let Ok(root) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    let rows: &[Value] = if let Some(arr) = root.get("superevents").and_then(Value::as_array) {
        arr
    } else if let Some(arr) = root.get("results").and_then(Value::as_array) {
        arr
    } else if let Some(arr) = root.as_array() {
        arr
    } else {
        return Vec::new();
    };

    let mut out = Vec::new();
    for item in rows {
        if !item.is_object() {
            continue;
        }
        let Some(sup_id) = item
            .get("superevent_id")
            .or_else(|| item.get("id"))
            .and_then(val_as_str)
        else {
            continue;
        };
        let t_0 = item.get("t_0").and_then(val_as_f64);
        let far = item.get("far").and_then(val_as_f64);
        let labels: Vec<String> = item
            .get("labels")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(val_as_str)
                    .map(|s| s.to_ascii_uppercase())
                    .collect()
            })
            .unwrap_or_default();

        let retracted = labels
            .iter()
            .any(|l| l == "ADVNO" || l.contains("RETRACTION"));
        let status_badge = if retracted { "RETRACTED" } else { "CANDIDATE" };

        let instruments = item
            .get("instruments")
            .and_then(val_as_str)
            .or_else(|| {
                item.get("preferred_event_data")
                    .and_then(|p| p.get("instruments"))
                    .and_then(val_as_str)
            })
            .unwrap_or_else(|| "H1,L1".to_string());
        let (det_name, lat_deg, lon_deg) = gw_detector_anchor(&instruments);

        let energy_or_metric = match far {
            Some(f) => format!("FAR {f:.2e} Hz"),
            None => "FAR pending".to_string(),
        };
        let catalogue_date = item
            .get("created")
            .or_else(|| item.get("utc"))
            .and_then(val_as_str)
            .unwrap_or_else(|| {
                t_0.map(|g| format!("GPS {g:.2}")).unwrap_or_default()
            });

        let mut detail = format!("Detectors: {instruments} (anchor: {det_name})");
        if let Some(g) = t_0 {
            detail.push_str(&format!(" · t₀={g:.2}"));
        }
        if !labels.is_empty() {
            detail.push_str(&format!(" · Labels: {}", labels.join(", ")));
        }

        out.push(DeepSpaceEvent {
            id: format!("gracedb-{sup_id}"),
            kind: DeepSpaceKind::GravitationalWave,
            name: sup_id.clone(),
            lat_deg,
            lon_deg,
            summary: format!("GraceDB {status_badge} superevent · {energy_or_metric}"),
            detail,
            energy_or_metric,
            catalogue_date,
            status_badge: status_badge.to_string(),
            attribution: "LIGO/Virgo/KAGRA GraceDB & GWOSC".to_string(),
        });
    }

    out
}

/// Parses GWOSC confirmed gravitational-wave event catalog JSON (object map or array).
pub fn parse_gwosc_json(json: &str) -> Vec<DeepSpaceEvent> {
    let Ok(root) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };

    let mut entries: Vec<(String, &Value)> = Vec::new();
    if let Some(obj) = root.get("events").and_then(Value::as_object) {
        for (k, v) in obj {
            entries.push((k.clone(), v));
        }
    } else if let Some(arr) = root.get("events").and_then(Value::as_array) {
        for (i, v) in arr.iter().enumerate() {
            let name = v
                .get("commonName")
                .or_else(|| v.get("name"))
                .and_then(val_as_str)
                .unwrap_or_else(|| format!("GW-{i}"));
            entries.push((name, v));
        }
    } else if let Some(arr) = root.get("results").and_then(Value::as_array) {
        for (i, v) in arr.iter().enumerate() {
            let name = v
                .get("commonName")
                .or_else(|| v.get("name"))
                .and_then(val_as_str)
                .unwrap_or_else(|| format!("GW-{i}"));
            entries.push((name, v));
        }
    } else if let Some(arr) = root.as_array() {
        for (i, v) in arr.iter().enumerate() {
            let name = v
                .get("commonName")
                .or_else(|| v.get("name"))
                .and_then(val_as_str)
                .unwrap_or_else(|| format!("GW-{i}"));
            entries.push((name, v));
        }
    }

    let mut out = Vec::new();
    for (key, ev) in entries {
        if !ev.is_object() {
            continue;
        }
        let name = ev
            .get("commonName")
            .or_else(|| ev.get("name"))
            .and_then(val_as_str)
            .unwrap_or_else(|| key.clone());
        let catalog = ev
            .get("catalog.shortName")
            .or_else(|| ev.get("catalog"))
            .and_then(val_as_str)
            .unwrap_or_else(|| "GWTC".to_string());
        let snr = ev
            .get("network_matched_filter_snr")
            .or_else(|| ev.get("snr"))
            .and_then(val_as_f64);
        let m1 = ev.get("mass_1_source").and_then(val_as_f64);
        let m2 = ev.get("mass_2_source").and_then(val_as_f64);
        let dist = ev.get("luminosity_distance").and_then(val_as_f64);
        let gps = ev.get("GPS").or_else(|| ev.get("gps")).and_then(val_as_f64);

        let det_hint = ev
            .get("detectors")
            .or_else(|| ev.get("instruments"))
            .map(|v| {
                if let Some(arr) = v.as_array() {
                    arr.iter()
                        .filter_map(val_as_str)
                        .collect::<Vec<_>>()
                        .join(",")
                } else {
                    val_as_str(v).unwrap_or_default()
                }
            })
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "H1,L1".to_string());
        let (det_name, lat_deg, lon_deg) = gw_detector_anchor(&det_hint);

        let energy_or_metric = match (snr, dist) {
            (Some(s), Some(d)) => format!("SNR {s:.1} · {d:.0} Mpc"),
            (Some(s), None) => format!("SNR {s:.1}"),
            (None, Some(d)) => format!("{d:.0} Mpc"),
            (None, None) => catalog.clone(),
        };

        let mut detail_parts = vec![format!("Catalog {catalog}"), format!("Anchor {det_name} ({det_hint})")];
        if let (Some(a), Some(b)) = (m1, m2) {
            detail_parts.push(format!("{a:.1} + {b:.1} M☉"));
        }
        if let Some(g) = gps {
            detail_parts.push(format!("GPS {g:.1}"));
        }

        let catalogue_date = ev
            .get("utc")
            .or_else(|| ev.get("event_time"))
            .and_then(val_as_str)
            .unwrap_or_else(|| gps.map(|g| format!("GPS {g:.1}")).unwrap_or_default());

        out.push(DeepSpaceEvent {
            id: format!("gwosc-{key}"),
            kind: DeepSpaceKind::GravitationalWave,
            name: name.clone(),
            lat_deg,
            lon_deg,
            summary: format!("Confirmed gravitational-wave event · {catalog}"),
            detail: detail_parts.join(" · "),
            energy_or_metric,
            catalogue_date,
            status_badge: "CONFIRMED".to_string(),
            attribution: "LIGO/Virgo/KAGRA GraceDB & GWOSC".to_string(),
        });
    }

    out
}

/// Parses Fink Astronomical Broker `latests` JSON array onto ZTF Palomar or Rubin Cerro Pachón anchors.
pub fn parse_fink_json(json: &str) -> Vec<DeepSpaceEvent> {
    const PALOMAR_LAT: f64 = 33.36;
    const PALOMAR_LON: f64 = -116.86;
    const RUBIN_LAT: f64 = -30.24;
    const RUBIN_LON: f64 = -70.75;

    let Ok(root) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    let rows: &[Value] = if let Some(arr) = root.as_array() {
        arr
    } else if let Some(arr) = root.get("latests").and_then(Value::as_array) {
        arr
    } else if let Some(arr) = root.get("data").and_then(Value::as_array) {
        arr
    } else if let Some(arr) = root.get("results").and_then(Value::as_array) {
        arr
    } else {
        return Vec::new();
    };

    let mut out = Vec::new();
    for (idx, item) in rows.iter().enumerate() {
        if !item.is_object() {
            continue;
        }
        let object_id = item
            .get("i:objectId")
            .or_else(|| item.get("objectId"))
            .and_then(val_as_str)
            .unwrap_or_else(|| format!("fink-{idx}"));
        let ra = item
            .get("i:ra")
            .or_else(|| item.get("ra"))
            .and_then(val_as_f64);
        let dec = item
            .get("i:dec")
            .or_else(|| item.get("dec"))
            .and_then(val_as_f64);
        let jd = item
            .get("i:jd")
            .or_else(|| item.get("jd"))
            .and_then(val_as_f64);
        let mag = item
            .get("i:magpsf")
            .or_else(|| item.get("magpsf"))
            .and_then(val_as_f64);
        let classification = item
            .get("d:classification")
            .or_else(|| item.get("v:classification"))
            .or_else(|| item.get("classification"))
            .and_then(val_as_str)
            .unwrap_or_else(|| "Unclassified".to_string());
        let publisher = item
            .get("i:publisher")
            .or_else(|| item.get("source"))
            .and_then(val_as_str)
            .unwrap_or_default()
            .to_ascii_lowercase();

        let is_rubin = publisher.contains("rubin")
            || publisher.contains("lsst")
            || dec.map(|d| d < -30.0).unwrap_or(false);
        let (obs_name, lat_deg, lon_deg) = if is_rubin {
            ("Rubin Cerro Pachón", RUBIN_LAT, RUBIN_LON)
        } else {
            ("Palomar (ZTF)", PALOMAR_LAT, PALOMAR_LON)
        };

        let energy_or_metric = match mag {
            Some(m) => format!("mag {m:.2}"),
            None => classification.clone(),
        };
        let catalogue_date = jd.map(jd_to_iso_date).unwrap_or_default();

        let mut detail_parts = vec![format!("Class {classification}"), format!("Anchor {obs_name}")];
        if let (Some(r), Some(d)) = (ra, dec) {
            detail_parts.push(format!("RA {r:.3}° Dec {d:+.3}°"));
        }
        if let Some(j) = jd {
            detail_parts.push(format!("JD {j:.3}"));
        }

        out.push(DeepSpaceEvent {
            id: format!("fink-{object_id}"),
            kind: DeepSpaceKind::FinkTransient,
            name: object_id,
            lat_deg,
            lon_deg,
            summary: format!("{classification} · {energy_or_metric}"),
            detail: detail_parts.join(" · "),
            energy_or_metric,
            catalogue_date,
            status_badge: "TRANSIENT".to_string(),
            attribution: "Fink Astronomical Broker (ZTF/Rubin)".to_string(),
        });
    }

    out
}

// ============================================================================
// PHASE 7 — CLIMATE BASELINES, HUMANITARIAN OPERATIONS & COUNTRY REFERENCE
// ============================================================================

/// Global climate baseline metrics and 30-point trend histories.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ClimateBaseline {
    pub arctic_ice_mkm2: Option<f32>,
    pub arctic_date: String,
    pub arctic_history: Vec<f32>,
    pub antarctic_ice_mkm2: Option<f32>,
    pub antarctic_date: String,
    pub antarctic_history: Vec<f32>,
    pub co2_ppm: Option<f32>,
    pub co2_date: String,
    pub co2_history: Vec<f32>,
    pub ch4_ppb: Option<f32>,
    pub ch4_date: String,
    pub ch4_history: Vec<f32>,
}

/// Parses NSIDC Sea Ice Index daily CSV (skips 2 header lines; reads `Year,Month,Day,Extent,...`).
pub fn parse_nsidc_sea_ice_csv(csv: &str) -> (Option<f32>, String, Vec<f32>) {
    let mut values: Vec<f32> = Vec::new();
    let mut latest_date = String::new();
    let mut skipped_headers = 0usize;

    for raw_line in csv.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if skipped_headers < 2 {
            skipped_headers += 1;
            continue;
        }
        let cols: Vec<&str> = line.split(',').map(str::trim).collect();
        if cols.len() < 4 {
            continue;
        }
        let Ok(year) = cols[0].parse::<i32>() else {
            continue;
        };
        let Ok(month) = cols[1].parse::<u32>() else {
            continue;
        };
        let Ok(day) = cols[2].parse::<u32>() else {
            continue;
        };
        let Ok(extent) = cols[3].parse::<f32>() else {
            continue;
        };
        if !extent.is_finite() || extent < 0.0 {
            continue;
        }
        values.push(extent);
        latest_date = format!("{year:04}-{month:02}-{day:02}");
    }

    let latest = values.last().copied();
    let start = values.len().saturating_sub(30);
    let history = values[start..].to_vec();
    (latest, latest_date, history)
}

/// Parses NOAA GML CO2/CH4 CSV (skips `#` comments and header; returns latest valid value + 30-point trend).
pub fn parse_noaa_gml_csv(csv: &str) -> (Option<f32>, String, Vec<f32>) {
    let mut values: Vec<f32> = Vec::new();
    let mut latest_date = String::new();
    let mut header_seen = false;
    let mut avg_col: Option<usize> = None;
    let mut day_col: Option<usize> = None;

    for raw_line in csv.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let cols: Vec<&str> = line.split(',').map(str::trim).collect();
        if !header_seen && cols.iter().any(|c| c.chars().any(|ch| ch.is_ascii_alphabetic())) {
            header_seen = true;
            for (i, c) in cols.iter().enumerate() {
                let lc = c.to_ascii_lowercase();
                if lc == "average" || lc == "mean" || lc == "value" {
                    avg_col = Some(i);
                } else if lc == "day" {
                    day_col = Some(i);
                }
            }
            continue;
        }
        header_seen = true;

        if cols.len() < 3 {
            continue;
        }
        let Ok(year) = cols[0].parse::<i32>() else {
            continue;
        };
        let month = cols[1].parse::<u32>().ok().filter(|m| (1..=12).contains(m));
        let has_day = match day_col {
            Some(dc) => dc == 2,
            None => {
                cols.len() >= 5
                    && !cols[2].contains('.')
                    && cols[2].parse::<u32>().map(|d| (1..=31).contains(&d)).unwrap_or(false)
            }
        };
        let val_idx = avg_col.unwrap_or_else(|| if has_day { 4 } else { 3 });
        let Some(raw_val) = cols.get(val_idx).and_then(|s| s.parse::<f32>().ok()) else {
            continue;
        };
        if !raw_val.is_finite() || raw_val < 0.0 {
            continue;
        }
        values.push(raw_val);
        latest_date = match (month, has_day.then(|| cols[2].parse::<u32>().ok()).flatten()) {
            (Some(m), Some(d)) => format!("{year:04}-{m:02}-{d:02}"),
            (Some(m), None) => format!("{year:04}-{m:02}"),
            _ => format!("{year:04}"),
        };
    }

    let latest = values.last().copied();
    let start = values.len().saturating_sub(30);
    let history = values[start..].to_vec();
    (latest, latest_date, history)
}

/// Humanitarian emergency or disease outbreak alert.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HumanitarianAlert {
    pub id: String,
    pub source_kind: String,
    pub title: String,
    pub country: String,
    pub lat_deg: f64,
    pub lon_deg: f64,
    pub is_country_centroid: bool,
    pub summary: String,
    pub published_date: String,
    pub url: String,
    pub attribution: String,
}

/// Built-in country centroid table (~80 countries), ordered longest-first to avoid false substring hits.
const COUNTRY_CENTROIDS: &[(&str, f64, f64)] = &[
    ("democratic republic of the congo", -4.038, 21.759),
    ("central african republic", 6.611, 20.939),
    ("united states of america", 39.828, -98.579),
    ("saint vincent and the grenadines", 12.984, -61.287),
    ("bosnia and herzegovina", 43.916, 17.679),
    ("papua new guinea", -6.315, 143.956),
    ("united kingdom", 54.0, -2.5),
    ("united states", 39.828, -98.579),
    ("dominican republic", 18.736, -70.163),
    ("equatorial guinea", 1.651, 10.268),
    ("south sudan", 6.877, 31.307),
    ("south africa", -30.559, 22.938),
    ("saudi arabia", 23.886, 45.079),
    ("burkina faso", 12.238, -1.562),
    ("sierra leone", 8.461, -11.779),
    ("guinea-bissau", 11.804, -15.180),
    ("ivory coast", 7.540, -5.547),
    ("cote d'ivoire", 7.540, -5.547),
    ("côte d'ivoire", 7.540, -5.547),
    ("timor-leste", -8.874, 125.728),
    ("north korea", 40.339, 127.510),
    ("south korea", 35.908, 127.767),
    ("new zealand", -40.901, 174.886),
    ("costa rica", 9.749, -83.753),
    ("el salvador", 13.794, -88.897),
    ("madagascar", -18.767, 46.869),
    ("mozambique", -18.666, 35.530),
    ("bangladesh", 23.685, 90.356),
    ("afghanistan", 33.939, 67.710),
    ("philippines", 12.879, 121.774),
    ("indonesia", -0.789, 113.921),
    ("venezuela", 6.424, -66.590),
    ("guatemala", 15.783, -90.231),
    ("nicaragua", 12.865, -85.207),
    ("argentina", -38.416, -63.617),
    ("australia", -25.274, 133.775),
    ("kazakhstan", 48.020, 66.924),
    ("uzbekistan", 41.377, 64.585),
    ("pakistan", 30.375, 69.345),
    ("ethiopia", 9.145, 40.489),
    ("tanzania", -6.369, 34.889),
    ("cameroon", 7.369, 12.354),
    ("zimbabwe", -19.015, 29.155),
    ("colombia", 4.571, -74.297),
    ("honduras", 15.200, -86.242),
    ("thailand", 15.870, 100.993),
    ("cambodia", 12.566, 104.991),
    ("malaysia", 4.210, 101.976),
    ("mongolia", 46.862, 103.847),
    ("palestine", 31.952, 35.233),
    ("ukraine", 48.379, 31.166),
    ("nigeria", 9.082, 8.675),
    ("somalia", 5.152, 46.199),
    ("senegal", 14.497, -14.452),
    ("morocco", 31.792, -7.093),
    ("algeria", 28.034, 1.660),
    ("tunisia", 33.887, 9.537),
    ("burundi", -3.373, 29.919),
    ("ecuador", -1.831, -78.183),
    ("bolivia", -16.290, -63.589),
    ("myanmar", 21.916, 95.956),
    ("vietnam", 14.058, 108.277),
    ("lebanon", 33.855, 35.862),
    ("romania", 45.943, 24.967),
    ("germany", 51.166, 10.452),
    ("turkiye", 38.964, 35.243),
    ("turkey", 38.964, 35.243),
    ("russia", 61.524, 105.319),
    ("brazil", -14.235, -51.925),
    ("mexico", 23.635, -102.553),
    ("canada", 56.130, -106.347),
    ("france", 46.228, 2.214),
    ("greece", 39.074, 21.824),
    ("israel", 31.046, 34.852),
    ("jordan", 30.585, 36.238),
    ("angola", -11.203, 17.874),
    ("zambia", -13.134, 27.849),
    ("malawi", -13.254, 34.302),
    ("rwanda", -1.940, 29.874),
    ("uganda", 1.373, 32.290),
    ("guinea", 9.946, -9.697),
    ("liberia", 6.428, -9.429),
    ("niger", 17.608, 8.082),
    ("sudan", 12.863, 30.218),
    ("kenya", -0.024, 37.906),
    ("ghana", 7.946, -1.023),
    ("egypt", 26.821, 30.802),
    ("libya", 26.335, 17.228),
    ("syria", 34.802, 38.997),
    ("yemen", 15.553, 48.516),
    ("nepal", 28.395, 84.124),
    ("india", 20.594, 78.963),
    ("china", 35.862, 104.195),
    ("japan", 36.205, 138.253),
    ("spain", 40.464, -3.749),
    ("italy", 41.872, 12.567),
    ("haiti", 18.971, -72.285),
    ("chile", -35.675, -71.543),
    ("congo", -0.228, 15.828),
    ("benin", 9.308, 2.316),
    ("gabon", -0.804, 11.609),
    ("mali", 17.571, -3.996),
    ("chad", 15.454, 18.732),
    ("iraq", 33.223, 43.679),
    ("iran", 32.428, 53.688),
    ("oman", 21.474, 55.975),
    ("cuba", 21.522, -77.781),
    ("peru", -9.190, -75.015),
    ("togo", 8.620, 0.825),
    ("laos", 19.856, 102.495),
    ("fiji", -17.713, 178.065),
    ("dr congo", -4.038, 21.759),
    ("drc", -4.038, 21.759),
    ("usa", 39.828, -98.579),
    ("uk", 54.0, -2.5),
];

/// Looks up an approximate country centroid from free text using word-boundary matching.
pub fn lookup_country_centroid(text: &str) -> Option<(&'static str, f64, f64)> {
    let lower = text.to_lowercase();
    for &(name, lat, lon) in COUNTRY_CENTROIDS {
        if contains_word_ci(&lower, name) {
            let display = match name {
                "dr congo" | "drc" | "democratic republic of the congo" => {
                    "Democratic Republic of the Congo"
                }
                "usa" | "united states" | "united states of america" => "United States",
                "uk" | "united kingdom" => "United Kingdom",
                "turkiye" | "turkey" => "Türkiye",
                "ivory coast" | "cote d'ivoire" | "côte d'ivoire" => "Côte d'Ivoire",
                "south sudan" => "South Sudan",
                "south africa" => "South Africa",
                "saudi arabia" => "Saudi Arabia",
                "central african republic" => "Central African Republic",
                "papua new guinea" => "Papua New Guinea",
                "dominican republic" => "Dominican Republic",
                "equatorial guinea" => "Equatorial Guinea",
                "burkina faso" => "Burkina Faso",
                "sierra leone" => "Sierra Leone",
                "guinea-bissau" => "Guinea-Bissau",
                "timor-leste" => "Timor-Leste",
                "north korea" => "North Korea",
                "south korea" => "South Korea",
                "new zealand" => "New Zealand",
                "costa rica" => "Costa Rica",
                "el salvador" => "El Salvador",
                "bosnia and herzegovina" => "Bosnia and Herzegovina",
                _ => name,
            };
            return Some((display, lat, lon));
        }
    }
    None
}

/// Parses IFRC GO `/api/v2/event/` JSON, distinguishing country centroids from exact points.
pub fn parse_ifrc_go_json(json: &str) -> Vec<HumanitarianAlert> {
    let Ok(root) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    let Some(results) = root.get("results").and_then(Value::as_array) else {
        return Vec::new();
    };

    let mut out = Vec::new();
    for item in results {
        if !item.is_object() {
            continue;
        }
        let id = item
            .get("id")
            .and_then(val_as_str)
            .unwrap_or_else(|| "unknown".to_string());
        let title = item
            .get("name")
            .and_then(val_as_str)
            .unwrap_or_else(|| "IFRC Emergency".to_string());
        let dtype = item
            .get("dtype")
            .and_then(|d| d.get("name"))
            .and_then(val_as_str);
        let num_affected = item.get("num_affected").and_then(val_as_u64);
        let published_date = item
            .get("disaster_start_date")
            .or_else(|| item.get("created_at"))
            .and_then(val_as_str)
            .unwrap_or_default();
        let raw_summary = item
            .get("summary")
            .and_then(val_as_str)
            .map(|s| strip_html_tags(&s))
            .unwrap_or_default();

        let first_country = item
            .get("countries")
            .and_then(Value::as_array)
            .and_then(|arr| arr.first());
        let country_name = first_country
            .and_then(|c| c.get("name"))
            .and_then(val_as_str)
            .unwrap_or_default();

        // Prefer an explicit event point when present (is_country_centroid = false).
        let explicit_point = item
            .get("point")
            .and_then(parse_lat_lon_value)
            .or_else(|| item.get("location").and_then(parse_lat_lon_value));

        let (lat_deg, lon_deg, is_country_centroid, resolved_country) =
            if let Some((lat, lon)) = explicit_point {
                (lat, lon, false, country_name)
            } else if let Some((lat, lon)) = first_country
                .and_then(|c| c.get("centroid"))
                .and_then(parse_lat_lon_value)
            {
                (lat, lon, true, country_name)
            } else if let Some((c, lat, lon)) = lookup_country_centroid(&country_name)
                .or_else(|| lookup_country_centroid(&title))
            {
                let disp = if country_name.is_empty() {
                    title_case_country(c)
                } else {
                    country_name
                };
                (lat, lon, true, disp)
            } else {
                continue;
            };

        let mut summary_parts = Vec::new();
        if let Some(d) = dtype {
            summary_parts.push(d);
        }
        if let Some(n) = num_affected {
            summary_parts.push(format!("{} affected", format_with_commas(n)));
        }
        if !raw_summary.is_empty() {
            summary_parts.push(raw_summary);
        }
        let summary = if summary_parts.is_empty() {
            title.clone()
        } else {
            summary_parts.join(" · ")
        };

        out.push(HumanitarianAlert {
            id: format!("ifrc-{id}"),
            source_kind: "IFRC GO".to_string(),
            title,
            country: resolved_country,
            lat_deg,
            lon_deg,
            is_country_centroid,
            summary,
            published_date,
            url: format!("https://go.ifrc.org/emergencies/{id}"),
            attribution: "IFRC GO".to_string(),
        });
    }

    out
}

/// Parses WHO Disease Outbreak News OData JSON, matching countries against built-in centroids.
pub fn parse_who_don_json(json: &str) -> Vec<HumanitarianAlert> {
    let Ok(root) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    let Some(values) = root.get("value").and_then(Value::as_array) else {
        return Vec::new();
    };

    let mut out = Vec::new();
    for item in values {
        if !item.is_object() {
            continue;
        }
        let id = item
            .get("Id")
            .and_then(val_as_str)
            .unwrap_or_else(|| "don".to_string());
        let title = item
            .get("Title")
            .and_then(val_as_str)
            .unwrap_or_else(|| "WHO Disease Outbreak News".to_string());
        let published_date = item
            .get("PublicationDate")
            .and_then(val_as_str)
            .unwrap_or_default();
        let url_name = item.get("UrlName").and_then(val_as_str).unwrap_or_default();
        let raw_overview = item
            .get("Overview")
            .or_else(|| item.get("Summary"))
            .and_then(val_as_str)
            .unwrap_or_default();
        let summary = strip_html_tags(&raw_overview);

        let Some((country_raw, lat_deg, lon_deg)) =
            lookup_country_centroid(&title).or_else(|| lookup_country_centroid(&summary))
        else {
            continue;
        };
        let url = if url_name.is_empty() {
            "https://www.who.int/emergencies/disease-outbreak-news".to_string()
        } else {
            format!("https://www.who.int/emergencies/disease-outbreak-news/item/{url_name}")
        };

        out.push(HumanitarianAlert {
            id: format!("who-don-{id}"),
            source_kind: "WHO DON".to_string(),
            title,
            country: title_case_country(country_raw),
            lat_deg,
            lon_deg,
            is_country_centroid: true,
            summary,
            published_date,
            url,
            attribution: "World Health Organization (DON)".to_string(),
        });
    }

    out
}

/// Reference demographic and macroeconomic metrics per country.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CountryReference {
    pub iso3: String,
    pub name: String,
    pub refugees_displaced: Option<u64>,
    pub unhcr_year: Option<u32>,
    pub gdp_usd_bn: Option<f64>,
    pub wb_year: Option<u32>,
    pub attribution: String,
}

/// Parses UNHCR population API JSON into per-country displaced population summaries.
pub fn parse_unhcr_population_json(json: &str) -> Vec<CountryReference> {
    let Ok(root) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    let rows: &[Value] = if let Some(arr) = root.get("items").and_then(Value::as_array) {
        arr
    } else if let Some(arr) = root.get("data").and_then(Value::as_array) {
        arr
    } else if let Some(arr) = root.get("results").and_then(Value::as_array) {
        arr
    } else if let Some(arr) = root.as_array() {
        arr
    } else {
        return Vec::new();
    };

    // Keep latest year per country ISO3 and sum entries within that same year.
    let mut by_iso: BTreeMap<String, (u32, String, u64)> = BTreeMap::new();
    for item in rows {
        if !item.is_object() {
            continue;
        }
        let iso3 = item
            .get("coa_iso")
            .or_else(|| item.get("coo_iso"))
            .or_else(|| item.get("iso3"))
            .and_then(val_as_str)
            .map(|s| s.to_ascii_uppercase())
            .filter(|s| !s.is_empty() && s != "-");
        let Some(iso3) = iso3 else {
            continue;
        };
        let name = item
            .get("coa_name")
            .or_else(|| item.get("coo_name"))
            .or_else(|| item.get("country"))
            .and_then(val_as_str)
            .unwrap_or_else(|| iso3.clone());
        let year = item
            .get("year")
            .and_then(val_as_u64)
            .map(|y| y as u32)
            .unwrap_or(0);

        let refugees = item.get("refugees").and_then(val_as_u64).unwrap_or(0);
        let asylum_seekers = item.get("asylum_seekers").and_then(val_as_u64).unwrap_or(0);
        let idps = item.get("idps").and_then(val_as_u64).unwrap_or(0);
        let total = refugees.saturating_add(asylum_seekers).saturating_add(idps);

        match by_iso.get_mut(&iso3) {
            None => {
                by_iso.insert(iso3, (year, name, total));
            }
            Some((prev_year, prev_name, prev_total)) => {
                if year > *prev_year {
                    *prev_year = year;
                    *prev_name = name;
                    *prev_total = total;
                } else if year == *prev_year {
                    *prev_total = prev_total.saturating_add(total);
                }
            }
        }
    }

    by_iso
        .into_iter()
        .map(|(iso3, (year, name, total))| CountryReference {
            iso3,
            name,
            refugees_displaced: Some(total),
            unhcr_year: (year > 0).then_some(year),
            gdp_usd_bn: None,
            wb_year: None,
            attribution: "UNHCR Refugee Data Finder".to_string(),
        })
        .collect()
}

/// Parses all countries from a World Bank v2 indicator JSON (`[meta, [entries...]]`),
/// returning the latest `(iso3, country_name, value_usd_bn, year)` per country.
pub fn parse_worldbank_indicator_all(json: &str) -> Vec<(String, String, f64, u32)> {
    let Some(root) = serde_json::from_str::<Value>(json).ok() else {
        return Vec::new();
    };
    let Some(entries) = root
        .as_array()
        .and_then(|a| a.get(1))
        .and_then(|v| v.as_array())
    else {
        return Vec::new();
    };

    let mut by_iso: HashMap<String, (String, f64, u32)> = HashMap::new();
    for entry in entries {
        if !entry.is_object() {
            continue;
        }
        let Some(value) = entry.get("value").and_then(val_as_f64) else {
            continue;
        };
        let Some(year) = entry
            .get("date")
            .and_then(val_as_str)
            .and_then(|d| d.get(0..4).and_then(|y| y.parse::<u32>().ok()))
        else {
            continue;
        };
        let iso3 = entry
            .get("countryiso3code")
            .and_then(val_as_str)
            .or_else(|| {
                entry
                    .get("country")
                    .and_then(|c| c.get("id"))
                    .and_then(val_as_str)
            })
            .unwrap_or_default()
            .to_ascii_uppercase();
        if iso3.is_empty() {
            continue;
        }
        let name = entry
            .get("country")
            .and_then(|c| c.get("value"))
            .and_then(val_as_str)
            .unwrap_or_else(|| iso3.clone());
        let value_bn = if value > 1e6 { value / 1e9 } else { value };
        match by_iso.get(&iso3) {
            Some((_, _, prev_yr)) if *prev_yr >= year => {}
            _ => {
                by_iso.insert(iso3, (name, value_bn, year));
            }
        }
    }
    let mut out: Vec<(String, String, f64, u32)> = by_iso
        .into_iter()
        .map(|(iso3, (name, v, yr))| (iso3, name, v, yr))
        .collect();
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

/// Parses World Bank v2 indicator JSON (`[meta, [entries...]]`), returning latest `(iso3, value, year)`.
pub fn parse_worldbank_indicator_json(json: &str) -> Option<(String, f64, u32)> {
    let root = serde_json::from_str::<Value>(json).ok()?;
    let entries = root.as_array()?.get(1)?.as_array()?;

    let mut best: Option<(String, f64, u32)> = None;
    for entry in entries {
        if !entry.is_object() {
            continue;
        }
        let Some(value) = entry.get("value").and_then(val_as_f64) else {
            continue;
        };
        let Some(year) = entry
            .get("date")
            .and_then(val_as_str)
            .and_then(|d| d.get(0..4).and_then(|y| y.parse::<u32>().ok()))
        else {
            continue;
        };
        let iso3 = entry
            .get("countryiso3code")
            .and_then(val_as_str)
            .or_else(|| {
                entry
                    .get("country")
                    .and_then(|c| c.get("id"))
                    .and_then(val_as_str)
            })
            .unwrap_or_default()
            .to_ascii_uppercase();

        let replace = match &best {
            None => true,
            Some((_, _, prev_year)) => year > *prev_year,
        };
        if replace {
            best = Some((iso3, value, year));
        }
    }

    best
}

// ============================================================================
// PHASE 8 — BORDER WAITS, SHARED MOBILITY, EV/FUEL, CITY ACTIVITY & BIOSPHERE
// ============================================================================

/// Kind of ground activity / urban mobility / border / fuel / emergency point.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum GroundActivityKind {
    CbpBorder,
    GbfsHub,
    NdwEv,
    FrenchFuel,
    MelbournePed,
    SeattleFire,
}

impl GroundActivityKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::CbpBorder => "CBP BORDER WAIT",
            Self::GbfsHub => "GBFS MOBILITY",
            Self::NdwEv => "NDW EV CHARGING",
            Self::FrenchFuel => "FRANCE FUEL",
            Self::MelbournePed => "MELBOURNE PED",
            Self::SeattleFire => "SEATTLE FIRE",
        }
    }

    pub fn shader_sub(self) -> f32 {
        match self {
            Self::CbpBorder => 0.0,
            Self::GbfsHub => 1.0,
            Self::NdwEv => 1.0,
            Self::FrenchFuel => 1.0,
            Self::MelbournePed => 2.0,
            Self::SeattleFire => 2.0,
        }
    }
}

/// Ground activity point (border crossing, shared mobility hub, EV, fuel, pedestrian, fire call).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GroundActivityPoint {
    pub id: String,
    pub kind: GroundActivityKind,
    pub title: String,
    pub subtitle: String,
    pub lat_deg: f64,
    pub lon_deg: f64,
    pub metric: String,
    pub observed_at: String,
    pub is_delayed: bool,
    pub attribution: String,
}

/// Embedded ~48-port US-Canada and US-Mexico border crossing coordinate table.
const CBP_PORTS: &[(&str, f64, f64)] = &[
    ("san ysidro", 32.5422, -117.0297),
    ("otay mesa", 32.5504, -116.9388),
    ("tecate", 32.5762, -116.6274),
    ("calexico east", 32.6730, -115.3881),
    ("calexico west", 32.6648, -115.4959),
    ("calexico", 32.6648, -115.4959),
    ("andrade", 32.7176, -114.7286),
    ("san luis", 32.4852, -114.7824),
    ("lukeville", 31.8802, -112.8173),
    ("nogales", 31.3324, -110.9426),
    ("douglas", 31.3340, -109.5603),
    ("naco", 31.3341, -109.9482),
    ("santa teresa", 31.7839, -106.6795),
    ("paso del norte", 31.7495, -106.4869),
    ("bridge of the americas", 31.7644, -106.4514),
    ("ysleta", 31.6731, -106.3345),
    ("el paso", 31.7587, -106.4869),
    ("tornillo", 31.4307, -106.1436),
    ("presidio", 29.5612, -104.3958),
    ("del rio", 29.3270, -100.9277),
    ("eagle pass", 28.7049, -100.5112),
    ("colombia solidarity", 27.6997, -99.7449),
    ("world trade bridge", 27.5966, -99.5370),
    ("laredo", 27.5008, -99.5028),
    ("roma", 26.4041, -99.0186),
    ("rio grande city", 26.3658, -98.8027),
    ("hidalgo", 26.0954, -98.2712),
    ("pharr", 26.0663, -98.2054),
    ("anzalduas", 26.1157, -98.3177),
    ("progreso", 26.0621, -97.9498),
    ("brownsville", 25.8938, -97.4974),
    ("peace arch", 49.0022, -122.7565),
    ("pacific highway", 49.0022, -122.7351),
    ("blaine", 49.0022, -122.7565),
    ("lynden", 49.0022, -122.4852),
    ("sumas", 49.0022, -122.2654),
    ("port angeles", 48.1211, -123.4307),
    ("sweetgrass", 48.9990, -111.9600),
    ("pembina", 48.9994, -97.2372),
    ("international falls", 48.6075, -93.4013),
    ("sault ste. marie", 46.5072, -84.3610),
    ("blue water bridge", 42.9986, -82.4234),
    ("port huron", 42.9986, -82.4234),
    ("ambassador bridge", 42.3119, -83.0742),
    ("detroit-windsor tunnel", 42.3238, -83.0389),
    ("detroit", 42.3119, -83.0742),
    ("peace bridge", 42.9069, -78.9059),
    ("rainbow bridge", 43.0902, -79.0677),
    ("lewiston-queenston", 43.1536, -79.0445),
    ("buffalo", 42.9069, -78.9059),
    ("thousand islands", 44.3469, -75.9840),
    ("alexandria bay", 44.3469, -75.9840),
    ("ogdensburg", 44.7327, -75.4576),
    ("massena", 44.9896, -74.7399),
    ("champlain", 45.0085, -73.4526),
    ("highgate springs", 45.0132, -73.0815),
    ("derby line", 45.0056, -72.0994),
    ("calais", 45.1890, -67.2775),
    ("houlton", 46.1361, -67.7811),
];

fn lookup_cbp_port(port_name: &str, crossing_name: &str) -> Option<(f64, f64)> {
    let crossing_lc = crossing_name.to_ascii_lowercase();
    let port_lc = port_name.to_ascii_lowercase();
    for &(key, lat, lon) in CBP_PORTS {
        if !crossing_lc.is_empty() && crossing_lc.contains(key) {
            return Some((lat, lon));
        }
    }
    for &(key, lat, lon) in CBP_PORTS {
        if port_lc.contains(key) {
            return Some((lat, lon));
        }
    }
    None
}

/// Parses U.S. CBP Border Wait Times XML (`<border_wait_time><port>...</port>...</border_wait_time>`).
pub fn parse_cbp_bwt_xml(xml: &str) -> Vec<GroundActivityPoint> {
    let mut out = Vec::new();
    let mut cursor = xml;
    let mut idx = 0usize;

    while let Some(start) = cursor.find("<port>") {
        let rest = &cursor[start + "<port>".len()..];
        let Some(end) = rest.find("</port>") else {
            break;
        };
        let block = &rest[..end];
        cursor = &rest[end + "</port>".len()..];
        idx += 1;

        let port_name = xml_tag_text(block, "port_name")
            .map(decode_xml_entities)
            .unwrap_or_default();
        let crossing_name = xml_tag_text(block, "crossing_name")
            .map(decode_xml_entities)
            .unwrap_or_default();
        let Some((lat_deg, lon_deg)) = lookup_cbp_port(&port_name, &crossing_name) else {
            continue;
        };

        let port_number = xml_tag_text(block, "port_number")
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| idx.to_string());
        let border = xml_tag_text(block, "border")
            .map(decode_xml_entities)
            .unwrap_or_else(|| "US Border".to_string());
        let date = xml_tag_text(block, "date").map(str::trim).unwrap_or("");
        let time = xml_tag_text(block, "time").map(str::trim).unwrap_or("");
        let observed_at = format!("{date} {time}").trim().to_string();

        let pax_delay = xml_tag_text(block, "passenger_vehicle_lanes")
            .and_then(|sec| xml_tag_text(sec, "standard_lanes"))
            .and_then(|std_l| xml_tag_text(std_l, "delay_minutes"))
            .and_then(|s| s.trim().parse::<u32>().ok());
        let comm_delay = xml_tag_text(block, "commercial_vehicle_lanes")
            .and_then(|sec| xml_tag_text(sec, "standard_lanes"))
            .and_then(|std_l| xml_tag_text(std_l, "delay_minutes"))
            .and_then(|s| s.trim().parse::<u32>().ok());

        let is_delayed = pax_delay.unwrap_or(0) > 0 || comm_delay.unwrap_or(0) > 0;
        let metric = match (pax_delay, comm_delay) {
            (Some(p), Some(c)) => format!("Pax {p}m · Comm {c}m"),
            (Some(p), None) => format!("Pax {p}m wait"),
            (None, Some(c)) => format!("Comm {c}m wait"),
            (None, None) => "Wait time N/A".to_string(),
        };

        let title = if crossing_name.is_empty() {
            port_name.clone()
        } else {
            format!("{port_name} · {crossing_name}")
        };

        out.push(GroundActivityPoint {
            id: format!("cbp-{port_number}-{idx}"),
            kind: GroundActivityKind::CbpBorder,
            title,
            subtitle: border,
            lat_deg,
            lon_deg,
            metric,
            observed_at,
            is_delayed,
            attribution: "U.S. CBP Border Wait Times".to_string(),
        });
    }

    out
}

/// Global city coordinate lookup for MobilityData GBFS `systems.csv` (capped ~120 hubs).
const GBFS_CITIES: &[(&str, f64, f64)] = &[
    ("new york", 40.7128, -74.0060),
    ("chicago", 41.8781, -87.6298),
    ("washington", 38.9072, -77.0369),
    ("san francisco", 37.7749, -122.4194),
    ("los angeles", 34.0522, -118.2437),
    ("boston", 42.3601, -71.0589),
    ("seattle", 47.6062, -122.3321),
    ("portland", 45.5152, -122.6784),
    ("denver", 39.7392, -104.9903),
    ("miami", 25.7617, -80.1918),
    ("austin", 30.2672, -97.7431),
    ("philadelphia", 39.9526, -75.1652),
    ("minneapolis", 44.9778, -93.2650),
    ("atlanta", 33.7490, -84.3880),
    ("honolulu", 21.3069, -157.8583),
    ("toronto", 43.6532, -79.3832),
    ("montreal", 45.5017, -73.5673),
    ("montréal", 45.5017, -73.5673),
    ("vancouver", 49.2827, -123.1207),
    ("mexico city", 19.4326, -99.1332),
    ("guadalajara", 20.6597, -103.3496),
    ("bogota", 4.7110, -74.0721),
    ("bogotá", 4.7110, -74.0721),
    ("sao paulo", -23.5505, -46.6333),
    ("são paulo", -23.5505, -46.6333),
    ("rio de janeiro", -22.9068, -43.1729),
    ("buenos aires", -34.6037, -58.3816),
    ("santiago", -33.4489, -70.6693),
    ("london", 51.5072, -0.1276),
    ("paris", 48.8566, 2.3522),
    ("lyon", 45.7640, 4.8357),
    ("marseille", 43.2965, 5.3698),
    ("bordeaux", 44.8378, -0.5792),
    ("toulouse", 43.6047, 1.4442),
    ("amsterdam", 52.3676, 4.9041),
    ("rotterdam", 51.9244, 4.4777),
    ("brussels", 50.8503, 4.3517),
    ("berlin", 52.5200, 13.4050),
    ("munich", 48.1351, 11.5820),
    ("hamburg", 53.5511, 9.9937),
    ("frankfurt", 50.1109, 8.6821),
    ("cologne", 50.9375, 6.9603),
    ("madrid", 40.4168, -3.7038),
    ("barcelona", 41.3874, 2.1686),
    ("seville", 37.3891, -5.9845),
    ("valencia", 39.4699, -0.3763),
    ("lisbon", 38.7223, -9.1393),
    ("porto", 41.1579, -8.6291),
    ("milan", 45.4642, 9.1900),
    ("rome", 41.9028, 12.4964),
    ("turin", 45.0703, 7.6869),
    ("vienna", 48.2082, 16.3738),
    ("zurich", 47.3769, 8.5417),
    ("zürich", 47.3769, 8.5417),
    ("geneva", 46.2044, 6.1432),
    ("copenhagen", 55.6761, 12.5683),
    ("stockholm", 59.3293, 18.0686),
    ("oslo", 59.9139, 10.7522),
    ("bergen", 60.3913, 5.3221),
    ("helsinki", 60.1699, 24.9384),
    ("dublin", 53.3498, -6.2603),
    ("edinburgh", 55.9533, -3.1883),
    ("manchester", 53.4808, -2.2426),
    ("warsaw", 52.2297, 21.0122),
    ("krakow", 50.0647, 19.9450),
    ("prague", 50.0755, 14.4378),
    ("budapest", 47.4979, 19.0402),
    ("athens", 37.9838, 23.7275),
    ("istanbul", 41.0082, 28.9784),
    ("tel aviv", 32.0853, 34.7818),
    ("dubai", 25.2048, 55.2708),
    ("tokyo", 35.6762, 139.6503),
    ("osaka", 34.6937, 135.5023),
    ("seoul", 37.5665, 126.9780),
    ("taipei", 25.0330, 121.5654),
    ("singapore", 1.3521, 103.8198),
    ("sydney", -33.8688, 151.2093),
    ("melbourne", -37.8136, 144.9631),
    ("brisbane", -27.4705, 153.0260),
    ("auckland", -36.8485, 174.7633),
];

fn lookup_gbfs_city(location: &str) -> Option<(f64, f64)> {
    let lower = location.to_lowercase();
    for &(city, lat, lon) in GBFS_CITIES {
        if lower.contains(city) {
            return Some((lat, lon));
        }
    }
    None
}

/// Parses MobilityData GBFS `systems.csv` (`Country Code,Name,Location,System ID,URL,Auto-Discovery URL`).
pub fn parse_gbfs_systems_csv(csv: &str) -> Vec<GroundActivityPoint> {
    let mut out = Vec::new();
    let mut header_skipped = false;

    for raw_line in csv.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        let cols = parse_csv_line(line);
        if !header_skipped {
            header_skipped = true;
            if cols
                .first()
                .map(|c| c.to_ascii_lowercase().contains("country"))
                .unwrap_or(false)
            {
                continue;
            }
        }
        if cols.len() < 4 {
            continue;
        }
        let country = cols[0].trim();
        let name = cols[1].trim();
        let location = cols[2].trim();
        let system_id = cols[3].trim();
        if system_id.is_empty() {
            continue;
        }
        let Some((lat_deg, lon_deg)) = lookup_gbfs_city(location) else {
            continue;
        };

        out.push(GroundActivityPoint {
            id: format!("gbfs-{system_id}"),
            kind: GroundActivityKind::GbfsHub,
            title: if name.is_empty() {
                system_id.to_string()
            } else {
                name.to_string()
            },
            subtitle: format!("{location} ({country})"),
            lat_deg,
            lon_deg,
            metric: "GBFS Live Catalog".to_string(),
            observed_at: String::new(),
            is_delayed: false,
            attribution: "MobilityData GBFS Systems Catalog".to_string(),
        });
        if out.len() >= 120 {
            break;
        }
    }

    out
}

/// Parses French Ministry of Economy fuel price JSON (`data.economie.gouv.fr` v2.1).
pub fn parse_french_fuel_json(json: &str) -> Vec<GroundActivityPoint> {
    let Ok(root) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    let rows: &[Value] = if let Some(arr) = root.get("results").and_then(Value::as_array) {
        arr
    } else if let Some(arr) = root.as_array() {
        arr
    } else {
        return Vec::new();
    };

    let mut out = Vec::new();
    for (idx, item) in rows.iter().enumerate() {
        if !item.is_object() {
            continue;
        }
        let Some((lat_deg, lon_deg)) = item
            .get("geom")
            .and_then(parse_lat_lon_value)
            .or_else(|| item.get("geo_point_2d").and_then(parse_lat_lon_value))
        else {
            continue;
        };
        let id = item
            .get("id")
            .and_then(val_as_str)
            .unwrap_or_else(|| idx.to_string());
        let ville = item
            .get("ville")
            .and_then(val_as_str)
            .unwrap_or_else(|| "France".to_string());
        let adresse = item.get("adresse").and_then(val_as_str).unwrap_or_default();
        let gazole = item.get("gazole_prix").and_then(val_as_f64);
        let sp95 = item.get("sp95_prix").and_then(val_as_f64);
        let e10 = item.get("e10_prix").and_then(val_as_f64);
        let ruptures = item.get("ruptures_temporaires").and_then(val_as_str);
        let observed_at = item
            .get("gazole_maj")
            .or_else(|| item.get("e10_maj"))
            .or_else(|| item.get("sp95_maj"))
            .and_then(val_as_str)
            .unwrap_or_default();

        let mut prices = Vec::new();
        if let Some(p) = gazole {
            prices.push(format!("Gazole €{p:.3}"));
        }
        if let Some(p) = e10 {
            prices.push(format!("E10 €{p:.3}"));
        }
        if let Some(p) = sp95 {
            prices.push(format!("SP95 €{p:.3}"));
        }
        let is_delayed = ruptures.as_deref().map(|r| !r.is_empty()).unwrap_or(false);
        let metric = if prices.is_empty() {
            if is_delayed {
                "Fuel shortage reported".to_string()
            } else {
                "Station active".to_string()
            }
        } else {
            prices.join(" · ")
        };

        let subtitle = match (adresse.is_empty(), ruptures) {
            (false, Some(r)) => format!("{adresse} · Outage: {r}"),
            (false, None) => adresse,
            (true, Some(r)) => format!("Outage: {r}"),
            (true, None) => "Fuel station".to_string(),
        };

        out.push(GroundActivityPoint {
            id: format!("fr-fuel-{id}"),
            kind: GroundActivityKind::FrenchFuel,
            title: ville,
            subtitle,
            lat_deg,
            lon_deg,
            metric,
            observed_at,
            is_delayed,
            attribution: "data.economie.gouv.fr (Licence Ouverte v2.0)".to_string(),
        });
    }

    out
}

/// Parses Dutch NDW EV charging stations/summary JSON (supports array, `stations`, `results`, `features`).
pub fn parse_ndw_ev_summary_json(json: &str) -> Vec<GroundActivityPoint> {
    let Ok(root) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    let rows: &[Value] = if let Some(arr) = root.get("stations").and_then(Value::as_array) {
        arr
    } else if let Some(arr) = root.get("locations").and_then(Value::as_array) {
        arr
    } else if let Some(arr) = root.get("results").and_then(Value::as_array) {
        arr
    } else if let Some(arr) = root.get("features").and_then(Value::as_array) {
        arr
    } else if let Some(arr) = root.as_array() {
        arr
    } else {
        return Vec::new();
    };

    let mut out = Vec::new();
    for (idx, raw_item) in rows.iter().enumerate() {
        let props = raw_item.get("properties").unwrap_or(raw_item);
        let coords = raw_item
            .get("geometry")
            .and_then(parse_lat_lon_value)
            .or_else(|| props.get("coordinates").and_then(parse_lat_lon_value))
            .or_else(|| props.get("location").and_then(parse_lat_lon_value))
            .or_else(|| {
                let lat = props.get("lat").or_else(|| props.get("latitude")).and_then(val_as_f64)?;
                let lon = props.get("lon").or_else(|| props.get("longitude")).and_then(val_as_f64)?;
                valid_lat_lon(lat, lon).then_some((lat, lon))
            });
        let Some((lat_deg, lon_deg)) = coords else {
            continue;
        };

        let id = props
            .get("id")
            .or_else(|| raw_item.get("id"))
            .and_then(val_as_str)
            .unwrap_or_else(|| idx.to_string());
        let title = props
            .get("name")
            .or_else(|| props.get("title"))
            .or_else(|| props.get("city"))
            .and_then(val_as_str)
            .unwrap_or_else(|| format!("NDW EV Hub {id}"));
        let subtitle = props
            .get("city")
            .or_else(|| props.get("operator"))
            .or_else(|| props.get("address"))
            .and_then(val_as_str)
            .unwrap_or_else(|| "Netherlands".to_string());

        let available = props
            .get("available")
            .or_else(|| props.get("free"))
            .or_else(|| props.get("available_evses"))
            .and_then(val_as_u64);
        let total = props
            .get("total")
            .or_else(|| props.get("capacity"))
            .or_else(|| props.get("total_evses"))
            .and_then(val_as_u64);
        let status = props.get("status").and_then(val_as_str);

        let metric = match (available, total) {
            (Some(a), Some(t)) => format!("{a}/{t} connectors free"),
            (Some(a), None) => format!("{a} connectors free"),
            (None, Some(t)) => format!("{t} connectors"),
            (None, None) => status.clone().unwrap_or_else(|| "Active EV hub".to_string()),
        };

        let observed_at = props
            .get("last_updated")
            .or_else(|| props.get("updated"))
            .or_else(|| props.get("timestamp"))
            .and_then(val_as_str)
            .unwrap_or_default();
        let is_delayed = props
            .get("is_delayed")
            .and_then(val_as_bool)
            .unwrap_or(false)
            || status
                .as_deref()
                .map(|s| s.eq_ignore_ascii_case("unknown") || s.eq_ignore_ascii_case("stale"))
                .unwrap_or(false);

        out.push(GroundActivityPoint {
            id: format!("ndw-ev-{id}"),
            kind: GroundActivityKind::NdwEv,
            title,
            subtitle,
            lat_deg,
            lon_deg,
            metric,
            observed_at,
            is_delayed,
            attribution: "NDW Netherlands EV Open Data (CC0)".to_string(),
        });
    }

    out
}

/// Parses City of Melbourne pedestrian sensor JSON, preserving exact observation timestamps.
pub fn parse_melbourne_ped_json(json: &str) -> Vec<GroundActivityPoint> {
    let Ok(root) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    let rows: &[Value] = if let Some(arr) = root.get("results").and_then(Value::as_array) {
        arr
    } else if let Some(arr) = root.as_array() {
        arr
    } else {
        return Vec::new();
    };

    let mut out = Vec::new();
    for (idx, item) in rows.iter().enumerate() {
        if !item.is_object() {
            continue;
        }
        let coords = item
            .get("location")
            .and_then(parse_lat_lon_value)
            .or_else(|| item.get("geo_point_2d").and_then(parse_lat_lon_value))
            .or_else(|| {
                let lat = item.get("latitude").or_else(|| item.get("lat")).and_then(val_as_f64)?;
                let lon = item.get("longitude").or_else(|| item.get("lon")).and_then(val_as_f64)?;
                valid_lat_lon(lat, lon).then_some((lat, lon))
            });
        let Some((lat_deg, lon_deg)) = coords else {
            continue;
        };

        let id = item
            .get("location_id")
            .or_else(|| item.get("sensor_id"))
            .and_then(val_as_str)
            .unwrap_or_else(|| idx.to_string());
        let title = item
            .get("sensor_description")
            .or_else(|| item.get("sensor_name"))
            .and_then(val_as_str)
            .unwrap_or_else(|| format!("Melbourne Sensor {id}"));
        let count = item
            .get("total_of_directions")
            .or_else(|| item.get("hourly_counts"))
            .or_else(|| item.get("count"))
            .and_then(val_as_u64);
        let metric = match count {
            Some(c) => format!("{} ped/hr", format_with_commas(c)),
            None => "Count unavailable".to_string(),
        };
        let observed_at = item
            .get("timestamp")
            .or_else(|| item.get("sensing_date"))
            .or_else(|| item.get("date_time"))
            .and_then(val_as_str)
            .unwrap_or_default();
        // Melbourne pedestrian feeds are published as delayed hourly/daily aggregates unless flagged realtime.
        let is_delayed = !item
            .get("realtime")
            .and_then(val_as_bool)
            .unwrap_or(false);

        out.push(GroundActivityPoint {
            id: format!("mel-ped-{id}-{idx}"),
            kind: GroundActivityKind::MelbournePed,
            title,
            subtitle: if is_delayed {
                "Melbourne CBD · Delayed aggregate".to_string()
            } else {
                "Melbourne CBD".to_string()
            },
            lat_deg,
            lon_deg,
            metric,
            observed_at,
            is_delayed,
            attribution: "City of Melbourne Open Data".to_string(),
        });
    }

    out
}

/// Parses Seattle Real Time Fire 911 Calls JSON (Socrata), preserving exact dispatch timestamps.
pub fn parse_seattle_fire_json(json: &str) -> Vec<GroundActivityPoint> {
    let Ok(root) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    let rows: &[Value] = if let Some(arr) = root.as_array() {
        arr
    } else if let Some(arr) = root.get("results").and_then(Value::as_array) {
        arr
    } else if let Some(arr) = root.get("data").and_then(Value::as_array) {
        arr
    } else {
        return Vec::new();
    };

    let mut out = Vec::new();
    for (idx, item) in rows.iter().enumerate() {
        if !item.is_object() {
            continue;
        }
        let coords = item
            .get("report_location")
            .and_then(parse_lat_lon_value)
            .or_else(|| {
                let lat = item.get("latitude").or_else(|| item.get("lat")).and_then(val_as_f64)?;
                let lon = item.get("longitude").or_else(|| item.get("lon")).and_then(val_as_f64)?;
                valid_lat_lon(lat, lon).then_some((lat, lon))
            });
        let Some((lat_deg, lon_deg)) = coords else {
            continue;
        };

        let inc_no = item
            .get("incident_number")
            .and_then(val_as_str)
            .unwrap_or_else(|| idx.to_string());
        let call_type = item
            .get("type")
            .and_then(val_as_str)
            .unwrap_or_else(|| "Fire 911 Dispatch".to_string());
        let address = item
            .get("address")
            .and_then(val_as_str)
            .unwrap_or_else(|| "Seattle, WA".to_string());
        let observed_at = item
            .get("datetime")
            .and_then(val_as_str)
            .unwrap_or_default();

        // Seattle Fire 911 public feed is intentionally delayed for operational safety.
        out.push(GroundActivityPoint {
            id: format!("seattle-fire-{inc_no}"),
            kind: GroundActivityKind::SeattleFire,
            title: call_type,
            subtitle: format!("{address} · Public feed delayed"),
            lat_deg,
            lon_deg,
            metric: format!("Incident {inc_no}"),
            observed_at,
            is_delayed: true,
            attribution: "City of Seattle Real Time Fire 911 Calls".to_string(),
        });
    }

    out
}

/// Biodiversity or acoustic bird sighting record with explicit coordinate-obscuration preservation.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BioSighting {
    pub id: String,
    pub source: String,
    pub species_name: String,
    pub common_name: String,
    pub lat_deg: f64,
    pub lon_deg: f64,
    pub obscured: bool,
    pub observed_on: String,
    pub licence: String,
    pub attribution: String,
}

/// Parses iNaturalist `/v1/observations` JSON, preserving `obscured` / `geoprivacy` masks.
pub fn parse_inaturalist_json(json: &str) -> Vec<BioSighting> {
    let Ok(root) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    let Some(results) = root.get("results").and_then(Value::as_array) else {
        return Vec::new();
    };

    let mut out = Vec::new();
    for item in results {
        if !item.is_object() {
            continue;
        }
        let coords = item
            .get("geojson")
            .and_then(parse_lat_lon_value)
            .or_else(|| item.get("location").and_then(parse_lat_lon_value));
        let Some((lat_deg, lon_deg)) = coords else {
            continue;
        };

        let id = item
            .get("id")
            .and_then(val_as_str)
            .unwrap_or_else(|| "inat".to_string());
        let taxon = item.get("taxon");
        let species_name = taxon
            .and_then(|t| t.get("name"))
            .and_then(val_as_str)
            .or_else(|| item.get("species_guess").and_then(val_as_str))
            .unwrap_or_else(|| "Unknown species".to_string());
        let common_name = taxon
            .and_then(|t| t.get("preferred_common_name"))
            .and_then(val_as_str)
            .or_else(|| item.get("species_guess").and_then(val_as_str))
            .unwrap_or_default();

        let geoprivacy_masked = item
            .get("geoprivacy")
            .and_then(val_as_str)
            .as_deref()
            .map(is_masked_geoprivacy)
            .unwrap_or(false)
            || item
                .get("taxon_geoprivacy")
                .and_then(val_as_str)
                .as_deref()
                .map(is_masked_geoprivacy)
                .unwrap_or(false);
        let obscured = item.get("obscured").and_then(val_as_bool).unwrap_or(false) || geoprivacy_masked;

        let observed_on = item
            .get("observed_on")
            .or_else(|| item.get("time_observed_at"))
            .and_then(val_as_str)
            .unwrap_or_default();
        let licence = item
            .get("license_code")
            .and_then(val_as_str)
            .unwrap_or_else(|| "all-rights-reserved".to_string());

        out.push(BioSighting {
            id: format!("inat-{id}"),
            source: "iNaturalist".to_string(),
            species_name,
            common_name,
            lat_deg,
            lon_deg,
            obscured,
            observed_on,
            licence,
            attribution: "iNaturalist".to_string(),
        });
    }

    out
}

/// Parses GBIF `/v1/occurrence/search` JSON, preserving withheld/generalized coordinate flags.
pub fn parse_gbif_json(json: &str) -> Vec<BioSighting> {
    let Ok(root) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    let Some(results) = root.get("results").and_then(Value::as_array) else {
        return Vec::new();
    };

    let mut out = Vec::new();
    for (idx, item) in results.iter().enumerate() {
        if !item.is_object() {
            continue;
        }
        let Some(lat_deg) = item.get("decimalLatitude").and_then(val_as_f64) else {
            continue;
        };
        let Some(lon_deg) = item.get("decimalLongitude").and_then(val_as_f64) else {
            continue;
        };
        if !valid_lat_lon(lat_deg, lon_deg) {
            continue;
        }

        let key = item
            .get("key")
            .and_then(val_as_str)
            .unwrap_or_else(|| idx.to_string());
        let species_name = item
            .get("species")
            .or_else(|| item.get("scientificName"))
            .and_then(val_as_str)
            .unwrap_or_else(|| "Unknown species".to_string());
        let common_name = item
            .get("vernacularName")
            .and_then(val_as_str)
            .unwrap_or_default();
        let observed_on = item
            .get("eventDate")
            .and_then(val_as_str)
            .unwrap_or_default();
        let licence = item
            .get("license")
            .and_then(val_as_str)
            .unwrap_or_default();

        let obscured = has_generalization_flags(item);

        out.push(BioSighting {
            id: format!("gbif-{key}"),
            source: "GBIF".to_string(),
            species_name,
            common_name,
            lat_deg,
            lon_deg,
            obscured,
            observed_on,
            licence,
            attribution: "GBIF (Global Biodiversity Information Facility)".to_string(),
        });
    }

    out
}

/// Parses OBIS `/v3/occurrence` JSON, preserving withheld/generalized coordinate flags.
pub fn parse_obis_json(json: &str) -> Vec<BioSighting> {
    let Ok(root) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    let Some(results) = root.get("results").and_then(Value::as_array) else {
        return Vec::new();
    };

    let mut out = Vec::new();
    for (idx, item) in results.iter().enumerate() {
        if !item.is_object() {
            continue;
        }
        let Some(lat_deg) = item.get("decimalLatitude").and_then(val_as_f64) else {
            continue;
        };
        let Some(lon_deg) = item.get("decimalLongitude").and_then(val_as_f64) else {
            continue;
        };
        if !valid_lat_lon(lat_deg, lon_deg) {
            continue;
        }

        let id = item
            .get("id")
            .and_then(val_as_str)
            .unwrap_or_else(|| idx.to_string());
        let species_name = item
            .get("scientificName")
            .or_else(|| item.get("species"))
            .and_then(val_as_str)
            .unwrap_or_else(|| "Unknown marine species".to_string());
        let common_name = item
            .get("vernacularName")
            .and_then(val_as_str)
            .unwrap_or_default();
        let observed_on = item
            .get("eventDate")
            .and_then(val_as_str)
            .unwrap_or_default();
        let licence = item
            .get("license")
            .or_else(|| item.get("rightsHolder"))
            .and_then(val_as_str)
            .unwrap_or_default();

        let obscured = item.get("obscured").and_then(val_as_bool).unwrap_or(false)
            || has_generalization_flags(item);

        out.push(BioSighting {
            id: format!("obis-{id}"),
            source: "OBIS".to_string(),
            species_name,
            common_name,
            lat_deg,
            lon_deg,
            obscured,
            observed_on,
            licence,
            attribution: "OBIS (Ocean Biodiversity Information System)".to_string(),
        });
    }

    out
}

/// Parses BirdWeather GraphQL detections JSON (`nodes`, `edges[].node`, or direct array).
pub fn parse_birdweather_graphql_json(json: &str) -> Vec<BioSighting> {
    let Ok(root) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    let detections = root
        .get("data")
        .and_then(|d| d.get("detections"))
        .or_else(|| root.get("detections"));
    let Some(detections) = detections else {
        return Vec::new();
    };

    let nodes: Vec<&Value> = if let Some(arr) = detections.get("nodes").and_then(Value::as_array) {
        arr.iter().collect()
    } else if let Some(arr) = detections.get("edges").and_then(Value::as_array) {
        arr.iter().filter_map(|e| e.get("node")).collect()
    } else if let Some(arr) = detections.as_array() {
        arr.iter().collect()
    } else {
        return Vec::new();
    };

    let mut out = Vec::new();
    for (idx, node) in nodes.iter().enumerate() {
        if !node.is_object() {
            continue;
        }
        let station = node.get("station");
        let coords = node
            .get("coords")
            .and_then(parse_lat_lon_value)
            .or_else(|| {
                station
                    .and_then(|s| s.get("coords"))
                    .and_then(parse_lat_lon_value)
            });
        let Some((lat_deg, lon_deg)) = coords else {
            continue;
        };

        let id = node
            .get("id")
            .and_then(val_as_str)
            .unwrap_or_else(|| idx.to_string());
        let species = node.get("species");
        let species_name = species
            .and_then(|s| s.get("scientificName"))
            .and_then(val_as_str)
            .unwrap_or_else(|| "Unknown bird".to_string());
        let common_name = species
            .and_then(|s| s.get("commonName"))
            .and_then(val_as_str)
            .unwrap_or_default();
        let observed_on = node
            .get("timestamp")
            .and_then(val_as_str)
            .unwrap_or_default();
        let obscured = node.get("obscured").and_then(val_as_bool).unwrap_or(false)
            || station
                .and_then(|s| s.get("obscured"))
                .and_then(val_as_bool)
                .unwrap_or(false)
            || node
                .get("geoprivacy")
                .and_then(val_as_str)
                .as_deref()
                .map(is_masked_geoprivacy)
                .unwrap_or(false);

        out.push(BioSighting {
            id: format!("birdweather-{id}"),
            source: "BirdWeather".to_string(),
            species_name,
            common_name,
            lat_deg,
            lon_deg,
            obscured,
            observed_on,
            licence: "BirdWeather Open Data".to_string(),
            attribution: "BirdWeather".to_string(),
        });
    }

    out
}

// ============================================================================
// INTERNAL HELPERS (PURE, WASM-SAFE, PANIC-FREE)
// ============================================================================

fn valid_lat_lon(lat: f64, lon: f64) -> bool {
    lat.is_finite() && lon.is_finite() && (-90.0..=90.0).contains(&lat) && (-180.0..=180.0).contains(&lon)
}

fn val_as_f64(v: &Value) -> Option<f64> {
    let n = match v {
        Value::Number(num) => num.as_f64()?,
        Value::String(s) => s.trim().parse::<f64>().ok()?,
        _ => return None,
    };
    n.is_finite().then_some(n)
}

fn val_as_u64(v: &Value) -> Option<u64> {
    match v {
        Value::Number(num) => {
            if let Some(u) = num.as_u64() {
                Some(u)
            } else {
                let f = num.as_f64()?;
                (f.is_finite() && f >= 0.0).then_some(f as u64)
            }
        }
        Value::String(s) => {
            let t = s.trim();
            t.parse::<u64>()
                .ok()
                .or_else(|| t.parse::<f64>().ok().filter(|f| f.is_finite() && *f >= 0.0).map(|f| f as u64))
        }
        _ => None,
    }
}

fn val_as_str(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => {
            let t = s.trim();
            (!t.is_empty()).then(|| t.to_string())
        }
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

fn val_as_bool(v: &Value) -> Option<bool> {
    match v {
        Value::Bool(b) => Some(*b),
        Value::String(s) => match s.trim().to_ascii_lowercase().as_str() {
            "true" | "1" | "yes" => Some(true),
            "false" | "0" | "no" => Some(false),
            _ => None,
        },
        _ => None,
    }
}

fn parse_lat_lon_value(v: &Value) -> Option<(f64, f64)> {
    match v {
        Value::Object(map) => {
            if let Some(arr) = map.get("coordinates").and_then(Value::as_array) {
                if arr.len() >= 2 {
                    let lon = val_as_f64(&arr[0])?;
                    let lat = val_as_f64(&arr[1])?;
                    return valid_lat_lon(lat, lon).then_some((lat, lon));
                }
            }
            let lat = map
                .get("lat")
                .or_else(|| map.get("latitude"))
                .and_then(val_as_f64)?;
            let lon = map
                .get("lon")
                .or_else(|| map.get("lng"))
                .or_else(|| map.get("longitude"))
                .and_then(val_as_f64)?;
            valid_lat_lon(lat, lon).then_some((lat, lon))
        }
        Value::String(s) => {
            let mut parts = s.split(',').map(str::trim);
            let lat = parts.next()?.parse::<f64>().ok()?;
            let lon = parts.next()?.parse::<f64>().ok()?;
            valid_lat_lon(lat, lon).then_some((lat, lon))
        }
        _ => None,
    }
}

fn sum_optional_fields(obj: &Value, fields: &[&str]) -> Option<f64> {
    let mut sum = 0.0;
    let mut seen = false;
    for field in fields {
        if let Some(v) = obj.get(*field).and_then(val_as_f64) {
            sum += v;
            seen = true;
        }
    }
    seen.then_some(sum)
}

fn parse_datetime_any(s: &str) -> Option<DateTime<Utc>> {
    let t = s.trim();
    if let Ok(dt) = DateTime::parse_from_rfc3339(t) {
        return Some(dt.with_timezone(&Utc));
    }
    for fmt in [
        "%Y-%m-%dT%H:%M:%S%.f",
        "%Y-%m-%d %H:%M:%S%.f",
        "%Y-%m-%dT%H:%M:%S",
        "%Y-%m-%d %H:%M:%S",
    ] {
        if let Ok(ndt) = NaiveDateTime::parse_from_str(t, fmt) {
            return Some(Utc.from_utc_datetime(&ndt));
        }
    }
    if let Ok(nd) = NaiveDate::parse_from_str(t, "%Y-%m-%d") {
        let ndt = nd.and_hms_opt(0, 0, 0)?;
        return Some(Utc.from_utc_datetime(&ndt));
    }
    None
}

fn format_with_commas(n: u64) -> String {
    let s = n.to_string();
    let bytes = s.as_bytes();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, &b) in bytes.iter().enumerate() {
        if i > 0 && (bytes.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(b as char);
    }
    out
}

/// Fliegel–Van Flandern Julian Date to ISO-8601 UTC date (`YYYY-MM-DD`).
fn jd_to_iso_date(jd: f64) -> String {
    if !jd.is_finite() || jd < 0.0 {
        return String::new();
    }
    let j = (jd + 0.5).floor() as i64;
    let f = j + 1401 + (((4 * j + 274277) / 146097) * 3) / 4 - 38;
    let e = 4 * f + 3;
    let g = (e % 1461) / 4;
    let h = 5 * g + 2;
    let day = (h % 153) / 5 + 1;
    let month = ((h / 153 + 2) % 12) + 1;
    let year = e / 1461 - 4716 + (14 - month) / 12;
    format!("{year:04}-{month:02}-{day:02}")
}

fn strip_html_tags(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut in_tag = false;
    for ch in input.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => {
                in_tag = false;
                if !out.ends_with(' ') && !out.is_empty() {
                    out.push(' ');
                }
            }
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    let decoded = decode_xml_entities(&out).replace("&nbsp;", " ");
    decoded.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn decode_xml_entities(input: &str) -> String {
    input
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
}

fn xml_tag_text<'a>(xml: &'a str, tag: &str) -> Option<&'a str> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let start = xml.find(&open)? + open.len();
    let rest = &xml[start..];
    let end = rest.find(&close)?;
    Some(rest[..end].trim())
}

fn parse_csv_line(line: &str) -> Vec<String> {
    let mut fields = Vec::new();
    let mut cur = String::new();
    let mut chars = line.chars().peekable();
    let mut in_quotes = false;

    while let Some(ch) = chars.next() {
        match ch {
            '"' => {
                if in_quotes && chars.peek() == Some(&'"') {
                    chars.next();
                    cur.push('"');
                } else {
                    in_quotes = !in_quotes;
                }
            }
            ',' if !in_quotes => {
                fields.push(std::mem::take(&mut cur));
            }
            _ => cur.push(ch),
        }
    }
    fields.push(cur);
    fields
}

fn contains_word_ci(haystack_lower: &str, needle_lower: &str) -> bool {
    let mut search_from = 0;
    while let Some(pos) = haystack_lower[search_from..].find(needle_lower) {
        let abs = search_from + pos;
        let end = abs + needle_lower.len();
        let before_ok = haystack_lower[..abs]
            .chars()
            .next_back()
            .map(|c| !c.is_alphanumeric())
            .unwrap_or(true);
        let after_ok = haystack_lower[end..]
            .chars()
            .next()
            .map(|c| !c.is_alphanumeric())
            .unwrap_or(true);
        if before_ok && after_ok {
            return true;
        }
        search_from = abs + needle_lower.len();
    }
    false
}

fn title_case_country(s: &str) -> String {
    if s.chars().any(|c| c.is_uppercase()) {
        return s.to_string();
    }
    s.split(' ')
        .map(|w| {
            let mut chars = w.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn is_masked_geoprivacy(s: &str) -> bool {
    matches!(
        s.trim().to_ascii_lowercase().as_str(),
        "obscured" | "private" | "masked" | "generalized"
    )
}

fn has_generalization_flags(item: &Value) -> bool {
    if item.get("informationWithheld").and_then(val_as_str).is_some() {
        return true;
    }
    if item.get("dataGeneralizations").and_then(val_as_str).is_some() {
        return true;
    }
    if let Some(issues) = item.get("issues").and_then(Value::as_array) {
        for iss in issues {
            if let Some(s) = iss.as_str() {
                let u = s.to_ascii_uppercase();
                if u.contains("OBSCUR") || u.contains("GENERALIZ") || u.contains("WITHHELD") {
                    return true;
                }
            }
        }
    }
    false
}

// ============================================================================
// UNIT TESTS
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_now() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 20, 12, 0, 0).unwrap()
    }

    #[test]
    fn test_enum_labels_and_shader_subs() {
        assert_eq!(GridNodeKind::EnerginetDk.shader_sub(), 0.0);
        assert_eq!(GridNodeKind::UkpnFault.shader_sub(), 1.0);
        assert_eq!(GridNodeKind::EntsogGas.shader_sub(), 2.0);
        assert_eq!(GridNodeKind::RipeRisBgp.shader_sub(), 3.0);
        assert_eq!(GridNodeKind::RipeRisBgp.label(), "RIPE RIS BGP");

        assert_eq!(DeepSpaceKind::JplFireball.shader_sub(), 0.0);
        assert_eq!(DeepSpaceKind::JplSentry.shader_sub(), 0.0);
        assert_eq!(DeepSpaceKind::GravitationalWave.shader_sub(), 1.0);
        assert_eq!(DeepSpaceKind::FinkTransient.shader_sub(), 2.0);

        assert_eq!(GroundActivityKind::CbpBorder.shader_sub(), 0.0);
        assert_eq!(GroundActivityKind::GbfsHub.shader_sub(), 1.0);
        assert_eq!(GroundActivityKind::NdwEv.shader_sub(), 1.0);
        assert_eq!(GroundActivityKind::FrenchFuel.shader_sub(), 1.0);
        assert_eq!(GroundActivityKind::MelbournePed.shader_sub(), 2.0);
        assert_eq!(GroundActivityKind::SeattleFire.shader_sub(), 2.0);
    }

    #[test]
    fn test_parse_energinet_json() {
        let json = r#"{
            "records": [{
                "Minutes1UTC": "2026-12-20T11:55:00",
                "CO2Emission": 48,
                "ProductionGe100MW": 900,
                "ProductionLt100MW": 300,
                "SolarPower": 100,
                "OffshoreWindPower": 1800,
                "OnshoreWindPower": 1000,
                "Exchange_Sum": -450
            }]
        }"#;
        let nodes = parse_energinet_json(json, sample_now());
        assert_eq!(nodes.len(), 2);
        assert_eq!(nodes[0].kind, GridNodeKind::EnerginetDk);
        assert!(nodes[0].metric_primary.contains("48 gCO2/kWh"));
        assert!(nodes[0].metric_primary.contains("68% Wind"));
        assert_eq!(nodes[0].lat_deg, 56.15);
        assert_eq!(nodes[1].lat_deg, 55.68);
        assert_eq!(nodes[0].attribution, "Energinet Energi Data Service (DK)");
        assert!(parse_energinet_json("not json", sample_now()).is_empty());
    }

    #[test]
    fn test_parse_ukpn_faults_json() {
        let json = r#"{
            "results": [{
                "incidentreference": "INCD-1234",
                "incidenttypename": "High Voltage Incident",
                "creationdatetime": "2026-12-20T10:15:00Z",
                "estimatedrestorationdate": "2026-12-20T14:00:00Z",
                "noofcustomersaffected": 142,
                "geo_point_2d": {"lat": 51.5074, "lon": -0.1278},
                "postcode": "EC1A"
            }]
        }"#;
        let nodes = parse_ukpn_faults_json(json, sample_now());
        assert_eq!(nodes.len(), 1);
        assert_eq!(nodes[0].kind, GridNodeKind::UkpnFault);
        assert_eq!(nodes[0].metric_primary, "142 customers affected");
        assert_eq!(nodes[0].caveat, "Regional E/SE England");
        assert_eq!(nodes[0].attribution, "UK Power Networks Open Data");
    }

    #[test]
    fn test_parse_entsog_json() {
        let json = r#"{
            "operationaldata": [
                {
                    "pointLabel": "Mallnow (DE)",
                    "operatorLabel": "GASCADE",
                    "value": 34200000,
                    "unit": "kWh/d",
                    "periodFrom": "2026-12-20T06:00:00Z",
                    "directionKey": "exit"
                },
                {
                    "pointLabel": "Unknown Fictional Pipe",
                    "operatorLabel": "X",
                    "value": 1000,
                    "unit": "kWh/d"
                }
            ]
        }"#;
        let nodes = parse_entsog_json(json, sample_now());
        assert_eq!(nodes.len(), 1);
        assert_eq!(nodes[0].kind, GridNodeKind::EntsogGas);
        assert!(nodes[0].metric_primary.contains("34.2 GWh/d Physical Flow"));
        assert!((nodes[0].lat_deg - 52.466).abs() < 0.01);
        assert_eq!(nodes[0].attribution, "ENTSOG Transparency Platform");
    }

    #[test]
    fn test_parse_ripe_ris_summary_json() {
        let json = r#"{
            "updated_unix": 1797768000,
            "msg_rate_per_min": 42000,
            "spikes": [{
                "rrc": "RRC00",
                "city": "Amsterdam",
                "lat": 52.37,
                "lon": 4.90,
                "withdrawals_min": 1240,
                "announcements_min": 890,
                "top_asn": "AS3356",
                "sample_prefix": "192.0.2.0/24"
            }]
        }"#;
        let nodes = parse_ripe_ris_summary_json(json, sample_now());
        assert_eq!(nodes.len(), 1);
        assert_eq!(nodes[0].metric_primary, "1,240 BGP withdrawals/min");
        assert!(nodes[0].caveat.contains("does not alone establish an outage"));
        assert_eq!(
            nodes[0].attribution,
            "RIPE NCC RIS Live (https://www.ripe.net/ris)"
        );
    }

    #[test]
    fn test_parse_jpl_fireballs_json() {
        let json = r#"{
            "fields": ["date","energy","impact-e","lat","lat-dir","lon","lon-dir","alt","vel"],
            "data": [
                ["2026-12-01 05:12:30", "12.4", "0.35", "34.5", "S", "120.2", "W", "28.4", "18.9"]
            ]
        }"#;
        let evs = parse_jpl_fireballs_json(json);
        assert_eq!(evs.len(), 1);
        assert!((evs[0].lat_deg - (-34.5)).abs() < 1e-6);
        assert!((evs[0].lon_deg - (-120.2)).abs() < 1e-6);
        assert_eq!(evs[0].status_badge, "CONFIRMED");
        assert_eq!(evs[0].attribution, "NASA/JPL CNEOS Fireballs (Public Domain)");
    }

    #[test]
    fn test_parse_jpl_sentry_json() {
        let json = r#"{
            "data": [
                {"des": "2024 YR4", "fullname": "(2024 YR4)", "ip": "1.2e-5", "ps_cum": "-2.10", "ts_max": "1", "diameter": "0.05", "v_inf": "17.3", "last_obs": "2026-11-10", "range": "2032-2032"},
                {"des": "101955", "fullname": "101955 Bennu", "ip": "5.7e-4", "ps_cum": "-1.41", "ts_max": "0", "diameter": "0.49", "v_inf": "5.99", "last_obs": "2026-10-01", "range": "2178-2290"}
            ]
        }"#;
        let evs = parse_jpl_sentry_json(json);
        assert_eq!(evs.len(), 2);
        // Sorted descending by ps_cum: Bennu (-1.41) comes before 2024 YR4 (-2.10).
        assert!(evs[0].name.contains("Bennu"));
        assert_eq!(evs[0].status_badge, "RISK CATALOG");
        assert_eq!(evs[0].catalogue_date, "2026-10-01");
    }

    #[test]
    fn test_parse_gracedb_and_gwosc_json() {
        let gracedb = r#"{
            "superevents": [
                {"superevent_id": "S261201a", "t_0": 1480000000.5, "far": 1.2e-10, "labels": ["SIGNIF_LOCKED"], "instruments": "H1,L1"},
                {"superevent_id": "S261202b", "t_0": 1480100000.0, "far": 2.0e-7, "labels": ["ADVNO", "RETRACTION"], "instruments": "V1"}
            ]
        }"#;
        let gev = parse_gracedb_json(gracedb);
        assert_eq!(gev.len(), 2);
        assert_eq!(gev[0].status_badge, "CANDIDATE");
        assert!((gev[0].lat_deg - 46.45).abs() < 1e-6);
        assert_eq!(gev[1].status_badge, "RETRACTED");
        assert!((gev[1].lat_deg - 43.63).abs() < 1e-6);

        let gwosc = r#"{
            "events": {
                "GW150914-v3": {
                    "commonName": "GW150914",
                    "catalog.shortName": "GWTC-1-confident",
                    "GPS": 1126259462.4,
                    "network_matched_filter_snr": 24.4,
                    "mass_1_source": 35.6,
                    "mass_2_source": 30.6,
                    "luminosity_distance": 440.0
                }
            }
        }"#;
        let wev = parse_gwosc_json(gwosc);
        assert_eq!(wev.len(), 1);
        assert_eq!(wev[0].name, "GW150914");
        assert_eq!(wev[0].status_badge, "CONFIRMED");
        assert!(wev[0].energy_or_metric.contains("24.4"));
    }

    #[test]
    fn test_parse_fink_json() {
        let json = r#"[{
            "i:objectId": "ZTF26abcde",
            "i:ra": 182.345,
            "i:dec": 14.567,
            "i:jd": 2461395.5,
            "i:magpsf": 18.42,
            "d:classification": "SN Ia"
        }]"#;
        let evs = parse_fink_json(json);
        assert_eq!(evs.len(), 1);
        assert_eq!(evs[0].kind, DeepSpaceKind::FinkTransient);
        assert_eq!(evs[0].status_badge, "TRANSIENT");
        assert!((evs[0].lat_deg - 33.36).abs() < 1e-6);
        assert!(!evs[0].catalogue_date.is_empty());
        assert_eq!(evs[0].attribution, "Fink Astronomical Broker (ZTF/Rubin)");
    }

    #[test]
    fn test_parse_nsidc_and_noaa_csv() {
        let nsidc = "Year, Month, Day, Extent, Missing, Source Data\n\
                     YYYY, MM, DD, 10^6 sq km, 10^6 sq km, source\n\
                     2026, 12, 18, 12.10, 0.0, nrt\n\
                     2026, 12, 19, -9999, 0.0, nrt\n\
                     2026, 12, 20, 12.35, 0.0, nrt\n";
        let (latest, date, hist) = parse_nsidc_sea_ice_csv(nsidc);
        assert!((latest.unwrap() - 12.35).abs() < 1e-3);
        assert_eq!(date, "2026-12-20");
        assert_eq!(hist.len(), 2);

        let noaa = "# NOAA GML CO2\n\
                    year,month,day,decimal,average,ndays\n\
                    2026,12,06,2026.93,425.10,7\n\
                    2026,12,13,2026.95,-99.99,0\n\
                    2026,12,20,2026.97,426.40,7\n";
        let (c_latest, c_date, c_hist) = parse_noaa_gml_csv(noaa);
        assert!((c_latest.unwrap() - 426.40).abs() < 1e-2);
        assert_eq!(c_date, "2026-12-20");
        assert_eq!(c_hist.len(), 2);
    }

    #[test]
    fn test_parse_ifrc_and_who_don() {
        let ifrc = r#"{
            "results": [{
                "id": 6812,
                "name": "Kenya Floods 2026",
                "disaster_start_date": "2026-11-28T00:00:00Z",
                "countries": [{"name": "Kenya", "iso": "KE", "centroid": {"coordinates": [37.906, -0.024]}}],
                "dtype": {"name": "Flood"},
                "num_affected": 54000,
                "summary": "<p>Heavy rainfall.</p>"
            }]
        }"#;
        let alerts = parse_ifrc_go_json(ifrc);
        assert_eq!(alerts.len(), 1);
        assert!(alerts[0].is_country_centroid);
        assert_eq!(alerts[0].source_kind, "IFRC GO");
        assert!(!alerts[0].summary.contains("<p>"));

        let who = r#"{
            "value": [{
                "Id": "abc-1",
                "Title": "Cholera - Nigeria",
                "PublicationDate": "2026-12-10T00:00:00Z",
                "UrlName": "2026-DON999",
                "Overview": "<p>Outbreak reported in northern Nigeria.</p>"
            }]
        }"#;
        let don = parse_who_don_json(who);
        assert_eq!(don.len(), 1);
        assert!(don[0].is_country_centroid);
        assert_eq!(don[0].country, "Nigeria");
        assert!((don[0].lat_deg - 9.082).abs() < 0.01);
        assert_eq!(lookup_country_centroid("South Sudan flood").unwrap().0, "South Sudan");
    }

    #[test]
    fn test_parse_unhcr_and_worldbank() {
        let unhcr = r#"{
            "items": [
                {"year": 2024, "coa_iso": "DEU", "coa_name": "Germany", "refugees": 2600000, "asylum_seekers": 300000, "idps": 0},
                {"year": 2023, "coa_iso": "DEU", "coa_name": "Germany", "refugees": 2000000, "asylum_seekers": 250000, "idps": 0}
            ]
        }"#;
        let refs = parse_unhcr_population_json(unhcr);
        assert_eq!(refs.len(), 1);
        assert_eq!(refs[0].iso3, "DEU");
        assert_eq!(refs[0].refugees_displaced, Some(2_900_000));
        assert_eq!(refs[0].unhcr_year, Some(2024));

        let wb = r#"[
            {"page": 1},
            [
                {"countryiso3code": "USA", "date": "2023", "value": 27360.9},
                {"countryiso3code": "USA", "date": "2024", "value": 28781.1}
            ]
        ]"#;
        let parsed = parse_worldbank_indicator_json(wb).unwrap();
        assert_eq!(parsed.0, "USA");
        assert!((parsed.1 - 28781.1).abs() < 0.1);
        assert_eq!(parsed.2, 2024);
    }

    #[test]
    fn test_parse_cbp_bwt_xml_and_gbfs_csv() {
        let xml = r#"<border_wait_time>
            <port>
                <port_number>250401</port_number>
                <port_name>San Ysidro</port_name>
                <crossing_name>San Ysidro</crossing_name>
                <border>Mexican Border</border>
                <date>12/20/2026</date>
                <time>11:00:00</time>
                <passenger_vehicle_lanes>
                    <standard_lanes><delay_minutes>45</delay_minutes></standard_lanes>
                </passenger_vehicle_lanes>
                <commercial_vehicle_lanes>
                    <standard_lanes><delay_minutes>0</delay_minutes></standard_lanes>
                </commercial_vehicle_lanes>
            </port>
        </border_wait_time>"#;
        let pts = parse_cbp_bwt_xml(xml);
        assert_eq!(pts.len(), 1);
        assert!(pts[0].is_delayed);
        assert_eq!(pts[0].metric, "Pax 45m · Comm 0m");
        assert!((pts[0].lat_deg - 32.5422).abs() < 0.01);

        let csv = "Country Code,Name,Location,System ID,URL,Auto-Discovery URL\n\
                   US,Citi Bike,\"New York, NY\",citibike_nyc,https://citibikenyc.com,https://gbfs.citibikenyc.com/gbfs/gbfs.json\n";
        let gbfs = parse_gbfs_systems_csv(csv);
        assert_eq!(gbfs.len(), 1);
        assert_eq!(gbfs[0].kind, GroundActivityKind::GbfsHub);
        assert_eq!(gbfs[0].title, "Citi Bike");
    }

    #[test]
    fn test_parse_french_fuel_ndw_melbourne_seattle() {
        let fuel = r#"{
            "results": [{
                "id": "75001001",
                "geom": {"lat": 48.8566, "lon": 2.3522},
                "ville": "PARIS",
                "gazole_prix": 1.729,
                "e10_prix": 1.819,
                "sp95_prix": 1.859,
                "ruptures_temporaires": "SP98",
                "gazole_maj": "2026-12-20T08:00:00Z"
            }]
        }"#;
        let fpts = parse_french_fuel_json(fuel);
        assert_eq!(fpts.len(), 1);
        assert!(fpts[0].is_delayed);
        assert!(fpts[0].metric.contains("Gazole €1.729"));

        let ndw = r#"{"stations":[{"id":"NL1","name":"Schiphol Fast","city":"Haarlemmermeer","lat":52.31,"lon":4.76,"available":6,"total":8,"last_updated":"2026-12-20T11:50:00Z"}]}"#;
        let epts = parse_ndw_ev_summary_json(ndw);
        assert_eq!(epts.len(), 1);
        assert_eq!(epts[0].metric, "6/8 connectors free");

        let mel = r#"{"results":[{"sensor_id":"1","sensor_description":"Flinders St","total_of_directions":1520,"timestamp":"2026-12-20T10:00:00+11:00","location":{"lat":-37.818,"lon":144.967}}]}"#;
        let mpts = parse_melbourne_ped_json(mel);
        assert_eq!(mpts.len(), 1);
        assert!(mpts[0].is_delayed);
        assert_eq!(mpts[0].observed_at, "2026-12-20T10:00:00+11:00");

        let sea = r#"[{"incident_number":"F26012345","type":"Aid Response","address":"1200 3rd Ave","datetime":"2026-12-20T11:42:00.000","latitude":"47.607","longitude":"-122.336"}]"#;
        let spts = parse_seattle_fire_json(sea);
        assert_eq!(spts.len(), 1);
        assert!(spts[0].is_delayed);
        assert_eq!(spts[0].observed_at, "2026-12-20T11:42:00.000");
    }

    #[test]
    fn test_parse_bio_sightings() {
        let inat = r#"{
            "results": [{
                "id": 999,
                "taxon": {"name": "Falco peregrinus", "preferred_common_name": "Peregrine Falcon"},
                "geojson": {"coordinates": [-122.4, 37.8]},
                "obscured": false,
                "geoprivacy": "obscured",
                "observed_on": "2026-12-19",
                "license_code": "cc-by"
            }]
        }"#;
        let is = parse_inaturalist_json(inat);
        assert_eq!(is.len(), 1);
        assert!(is[0].obscured);

        let gbif = r#"{
            "results": [{
                "key": 42,
                "species": "Ursus arctos",
                "decimalLatitude": 61.2,
                "decimalLongitude": -149.9,
                "eventDate": "2026-12-01",
                "license": "CC_BY_4_0",
                "dataGeneralizations": "Coordinates rounded to 0.1 deg"
            }]
        }"#;
        let gs = parse_gbif_json(gbif);
        assert_eq!(gs.len(), 1);
        assert!(gs[0].obscured);

        let obis = r#"{
            "results": [{
                "id": "o-1",
                "scientificName": "Megaptera novaeangliae",
                "decimalLatitude": 20.8,
                "decimalLongitude": -156.7,
                "eventDate": "2026-12-15"
            }]
        }"#;
        let os = parse_obis_json(obis);
        assert_eq!(os.len(), 1);
        assert!(!os[0].obscured);

        let bw = r#"{
            "data": {
                "detections": {
                    "nodes": [{
                        "id": "bw-7",
                        "timestamp": "2026-12-20T07:12:00Z",
                        "coords": {"lat": 47.61, "lon": -122.33},
                        "species": {"scientificName": "Corvus brachyrhynchos", "commonName": "American Crow"},
                        "station": {"obscured": true}
                    }]
                }
            }
        }"#;
        let bs = parse_birdweather_graphql_json(bw);
        assert_eq!(bs.len(), 1);
        assert!(bs[0].obscured);
        assert_eq!(bs[0].source, "BirdWeather");
    }
}
