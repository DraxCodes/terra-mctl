//! TERRA-MCTL Active Telemetry Collector, Smart Shared Cache & Native PMTiles v3 Vector Tile Server.
//!
//! Designed for self-hosting on dedicated hardware (e.g. Hetzner Ryzen 7 3700X `antax` over Tailscale
//! or behind Nginx Proxy Manager):
//! - **Native PMTiles v3 Server** (`/api/tiles/{z}/{x}/{y}.pbf`): serves sub-millisecond vector tiles
//!   directly from local 130+ GiB `planet.pmtiles` (hot-reloads automatically when download completes!)
//!   with automatic OpenFreeMap + NVMe disk-cache fallback and `?source=pmtiles|openfreemap` A/B switch.
//! - **Active Global ADS-B Collector** (`/api/aircraft/global`): continuously sweeps 20 global hubs
//!   (including UK/Scotland/Norway/Sweden/Europe/US/Asia/Australia/South America/Africa) + military +
//!   OpenSky politely from a single server IP so clients NEVER hit upstream 429 limits.
//! - **Active Global SGP4 Satellite Collector** (`/api/satellites/all`): merges IvanStanojevic TLE +
//!   SatNOGS DB + CelesTrak GP/OMM every 2 hours with persistent NVMe disk cache.
//! - **Blitzortung Live Lightning Relay** (`/api/lightning/recent`) + **CORS Caching Proxy** for
//!   all global intel, maritime AIS, NOAA buoys, tsunami, NHC, GDACS, IODA, GPSJam, and news feeds.
//! - Transparent gzip compression (`Accept-Encoding: gzip`) on payloads > 1 KiB.

use std::collections::{HashMap, VecDeque};
use std::fs::{self, File};
use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
#[cfg(not(unix))]
use std::io::{Seek, SeekFrom};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use chrono::Utc;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use flate2::Compression;
use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::RwLock;
use tokio_tungstenite::tungstenite::Message;

#[path = "../cam_agencies.rs"]
mod cam_agencies;
#[path = "../cam_extra.rs"]
mod cam_extra;
#[path = "../cam_pacific.rs"]
mod cam_pacific;
#[path = "../geodesy.rs"]
#[allow(dead_code)]
mod geodesy;
#[path = "../relay_cams.rs"]
mod relay_cams;
#[path = "../relay_db.rs"]
mod relay_db;
#[path = "../feeds/trains.rs"]
#[allow(dead_code)]
mod trains;
#[path = "../feeds/weather.rs"]
#[allow(dead_code)]
mod weather;
#[path = "../feeds/gfs_grib.rs"]
#[allow(dead_code)]
mod gfs_grib;
mod feeds {
    pub(crate) use super::trains;
    pub(crate) use super::weather;
}
#[path = "../feeds/wave2_osint_transit.rs"]
#[allow(dead_code)]
mod wave2_osint_transit;
#[path = "../worldcam.rs"]
mod worldcam;

const DEFAULT_HOST: &str = "127.0.0.1";
const DEFAULT_PORT: u16 = 8787;
const DEFAULT_PMTILES_PATH: &str = "/data/tiles/planet.pmtiles";
const DEFAULT_CACHE_DIR: &str = "/data/cache";
const DEFAULT_STATIC_DIR: &str = "/data/static";
const MAX_DISK_CACHE_BYTES: u64 = 2 * 1024 * 1024 * 1024; // 2.0 GiB hard cap on /data/cache
const MAX_RAM_CACHE_BYTES: u64 = 256 * 1024 * 1024; // 256 MiB RAM cache hard cap
const MAX_RAM_CACHE_ENTRIES: usize = 2_000;
const MAX_POST_BODY_BYTES: usize = 64 * 1024;
const ROUTE_CACHE_TTL_SECS: i64 = 12 * 3600;
const MAX_REQUEST_BYTES: usize = 16 * 1024;
const REQUEST_READ_TIMEOUT: Duration = Duration::from_secs(5);
const UPSTREAM_TIMEOUT: Duration = Duration::from_secs(20);

const TTL_SATELLITES: Duration = Duration::from_secs(120 * 60);
const TTL_OPENSKY: Duration = Duration::from_secs(45);
const TTL_ADSBLOL: Duration = Duration::from_secs(20);
const TTL_DIGITRAFFIC: Duration = Duration::from_secs(60);
const TTL_NDBC_OBS: Duration = Duration::from_secs(180);
const TTL_NDBC_STATIONS: Duration = Duration::from_secs(1800);
const TTL_TSUNAMI: Duration = Duration::from_secs(180);
const TTL_GPSJAM: Duration = Duration::from_secs(3600);
const TTL_NHC: Duration = Duration::from_secs(300);
const TTL_EVENTS: Duration = Duration::from_secs(300);
const TTL_LAUNCHES: Duration = Duration::from_secs(1800);
const TTL_KEYED_EVENTS: Duration = Duration::from_secs(600);
const TTL_INTEL_FAST: Duration = Duration::from_secs(300);
const TTL_INTEL_MEDIUM: Duration = Duration::from_secs(900);
const TTL_INTEL_SLOW: Duration = Duration::from_secs(3 * 3600);
const TTL_INTEL_DAILY: Duration = Duration::from_secs(24 * 3600);
const TTL_NEWS_BUNDLE: Duration = Duration::from_secs(360);
const TTL_ROUTESET: Duration = Duration::from_secs(6 * 3600);
const TTL_PHOTO: Duration = Duration::from_secs(7 * 24 * 3600);
const TTL_NRC_US: Duration = Duration::from_secs(6 * 3600);
const TTL_IESO_CA: Duration = Duration::from_secs(30 * 60);
const TTL_ENERGY_15M: Duration = Duration::from_secs(15 * 60);
const TTL_WIKI: Duration = Duration::from_secs(7 * 24 * 3600);

const LIGHTNING_RETENTION: Duration = Duration::from_secs(90);
const LIGHTNING_MAX_STRIKES: usize = 250;
const BLITZORTUNG_WS_URLS: &[&str] = &[
    "wss://ws1.blitzortung.org/",
    "wss://ws8.blitzortung.org/",
];

// 20 globally balanced ADS-B hubs covering EVERY continent + Scotland, Norway, Sweden & major corridors
const GLOBAL_ADSB_HUBS: &[(f64, f64)] = &[
    (50.85, 2.80),    // Western Europe (London/Paris/AMS/FRA)
    (56.40, -4.10),   // Scotland & Northern UK (EDI/GLA/ABZ/INV/BFS)
    (60.45, 5.80),    // Western Norway & North Sea (BGO/SVG/OSL/TRD)
    (59.65, 17.92),   // Sweden / Finland / Baltic (ARN/HEL/GOT)
    (55.80, 10.50),   // Denmark / Skagerrak / N. Germany (CPH/HAM/BLL)
    (67.30, 15.50),   // Northern Norway / Lapland (BOO/TOS/KRN/RVN)
    (47.80, 12.20),   // Central Europe (Munich/Zurich/Milan/Vienna)
    (40.47, -3.57),   // Iberia / W. Med (MAD/BCN/LIS)
    (40.64, -73.78),  // US East Coast (NYC/BOS/DC)
    (33.94, -118.40), // US West Coast (LAX/SFO/LAS)
    (41.98, -87.90),  // US Midwest / Canada (ORD/YYZ)
    (35.55, 139.78),  // Japan / Korea (HND/NRT/ICN)
    (25.25, 55.36),   // Middle East (DXB/DOH/AUH)
    (1.36, 103.99),   // SE Asia (SIN/KUL/BKK)
    (-33.95, 151.18), // Australia (SYD/MEL)
    (-23.43, -46.47), // South America East (GRU/GIG)
    (-34.82, -58.54), // South America South (EZE/SCL)
    (-26.14, 28.25),  // Southern Africa (JNB)
    (30.12, 31.41),   // North Africa / East Med (CAI/TLV/IST)
    (19.09, 72.87),   // India / South Asia (BOM/DEL)
];

#[derive(Clone, Serialize)]
struct LightningStrike {
    id: u64,
    lat: f64,
    lon: f64,
    time: i64,
    #[serde(skip)]
    received_at: Instant,
}

#[derive(Serialize)]
struct LightningResponse<'a> {
    strikes: &'a [LightningStrike],
}

/// Compact wire format matching `terra_mctl::feeds::aircraft::RelayAircraftWire`.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct RelayAircraftWire {
    h: String,
    #[serde(default)]
    c: String,
    #[serde(default)]
    r: String,
    #[serde(default)]
    t: String,
    #[serde(default)]
    o: String,
    #[serde(default)]
    cat: String,
    #[serde(default)]
    em: String,
    #[serde(default)]
    m: bool,
    la: f64,
    lo: f64,
    al: f64,
    v: f64,
    hd: f64,
    #[serde(default)]
    vr: f64,
    #[serde(default)]
    sq: String,
    #[serde(default)]
    g: bool,
    ts: i64,
    #[serde(default)]
    tr: f64,
    #[serde(default)]
    rl: f64,
    #[serde(default)]
    th: Option<f64>,
    #[serde(default)]
    nh: Option<f64>,
    #[serde(default)]
    na: Option<f64>,
    #[serde(default)]
    qt: u8,
    #[serde(default)]
    np: u8,
}

#[derive(Debug, Clone, Deserialize)]
struct DiskGlobalAircraftSnapshot {
    updated_unix: i64,
    source: String,
    aircraft: Vec<RelayAircraftWire>,
}

#[derive(Debug, Clone, Serialize)]
struct RelayGlobalAircraftResponse<'a> {
    updated_unix: i64,
    source: &'a str,
    aircraft: Vec<&'a RelayAircraftWire>,
}

struct GlobalAircraftSnapshot {
    json_bytes: Arc<Vec<u8>>,
    count: usize,
    source: String,
    updated_unix: i64,
}

struct GlobalSatellitesSnapshot {
    json_bytes: Arc<Vec<u8>>,
    count: usize,
    source: String,
    updated_unix: i64,
}

/// Compact wire format matching `terra_mctl::feeds::ships::RelayShipWire`.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct RelayShipWire {
    m: u64,
    #[serde(default)]
    n: String,
    #[serde(default)]
    cs: String,
    #[serde(default)]
    imo: Option<u64>,
    #[serde(default)]
    d: String,
    #[serde(default)]
    st: u8,
    #[serde(default)]
    dr: Option<f32>,
    #[serde(default)]
    ln: Option<u16>,
    #[serde(default)]
    bm: Option<u16>,
    la: f64,
    lo: f64,
    #[serde(default)]
    sog: f64,
    #[serde(default)]
    cog: f64,
    #[serde(default)]
    nav: u8,
    ts: i64,
}

#[derive(Debug, Clone, Default)]
struct ShipMetaRecord {
    name: String,
    callsign: String,
    imo: Option<u64>,
    destination: String,
    ship_type: u8,
    draught_m: Option<f32>,
    length_m: Option<u16>,
    beam_m: Option<u16>,
}

#[derive(Serialize)]
struct RelayGlobalShipsResponse<'a> {
    updated_unix: i64,
    source: &'a str,
    ships: Vec<&'a RelayShipWire>,
}

struct GlobalShipsState {
    ships: HashMap<u64, RelayShipWire>,
    meta: HashMap<u64, ShipMetaRecord>,
    source: String,
    json_bytes: Arc<Vec<u8>>,
    updated_unix: i64,
}

struct GlobalWeatherSnapshot {
    gfs_wire_bytes: Option<Arc<Vec<u8>>>,
    gfs_tag: String,
    wx_bytes: Option<Arc<Vec<u8>>>,
    aq_bytes: Option<Arc<Vec<u8>>>,
    updated_unix: i64,
}

struct GlobalTrainsSnapshot {
    json_bytes: Arc<Vec<u8>>,
    count: usize,
    status_count: usize,
    source: String,
    updated_unix: i64,
}

struct RipeRisSnapshot {
    json_bytes: Arc<Vec<u8>>,
    msg_rate_per_min: u64,
    spike_count: usize,
    updated_unix: i64,
}

const RIPE_RIS_WS_URL: &str = "wss://ris-live.ripe.net/v1/ws/?client=terra-mctl-relay";
const RIPE_RIS_RRCS: &[(&str, &str, f64, f64)] = &[
    ("rrc01", "London LINX", 51.51, -0.09),
    ("rrc03", "Amsterdam AMS-IX", 52.37, 4.90),
    ("rrc11", "New York NYIIX", 40.71, -74.01),
    ("rrc12", "Frankfurt DE-CIX", 50.11, 8.68),
];

const OPEN_METEO_FLOOD_BATCH_URL: &str = "https://flood-api.open-meteo.com/v1/flood?latitude=-1.94,-4.32,30.82,25.18,24.07,32.31,30.18,11.56,44.82,51.84,51.41,48.86,44.91,53.54,48.71,34.91,25.40,7.80,-16.52,-31.73,8.15,45.64,32.73,45.50,-34.11,33.31,31.04,48.48,62.03,67.45,62.78,52.19&longitude=-55.52,15.32,111.00,89.66,89.03,-90.90,31.14,104.93,20.46,6.12,-0.31,2.35,11.61,9.99,44.51,113.62,68.36,6.74,28.76,-60.52,-63.55,-121.18,-114.62,-73.55,142.16,44.36,46.26,135.07,129.74,-133.74,-164.48,-2.22&daily=river_discharge&past_days=1&forecast_days=1";

const BIRDWEATHER_GQL_URL: &str = "https://app.birdweather.com/graphql";
const BIRDWEATHER_DEFAULT_QUERY: &str = r#"{"query":"{ detections(first: 25) { nodes { id timestamp coords { lat lon } species { commonName scientificName } } } }"}"#;

const OPENWATERS_CHOKEPOINTS: &[[f64; 4]] = &[
    [48.5, -5.5, 52.5, 4.5],     // English Channel & Dover Strait
    [35.2, -6.5, 37.0, 2.5],     // Strait of Gibraltar & Alboran
    [0.5, 100.5, 5.5, 105.5],    // Singapore & Malacca Strait
    [26.5, 31.5, 32.0, 35.5],    // Suez Canal & Northern Red Sea
    [7.5, -81.5, 10.5, -78.5],   // Panama Canal Approaches
    [37.0, -76.5, 41.5, -70.0],  // US East Coast (NYC / Delaware / Chesapeake)
    [33.0, 134.5, 36.5, 141.0],  // Japan Pacific Corridor (Tokyo / Osaka Bay)
    [39.5, 25.5, 42.5, 30.5],    // Bosporus, Dardanelles & Aegean
];

#[derive(Clone)]
struct CacheEntry {
    body: Arc<Vec<u8>>,
    content_type: Arc<String>,
    fetched_at: Instant,
    ttl: Duration,
}

impl CacheEntry {
    fn is_fresh(&self) -> bool {
        self.fetched_at.elapsed() < self.ttl
    }
}

// ============================================================================
// Self-contained Native PMTiles v3 Reader (Hilbert index + root dir cached in RAM)
// ============================================================================

#[derive(Debug, Clone)]
struct PmtilesHeader {
    root_dir_offset: u64,
    root_dir_length: u64,
    leaf_dirs_offset: u64,
    tile_data_offset: u64,
    internal_compression: u8,
    tile_compression: u8,
    min_zoom: u8,
    max_zoom: u8,
}

#[derive(Debug, Clone, Copy)]
struct PmtilesDirEntry {
    tile_id: u64,
    offset: u64,
    length: u32,
    run_length: u32,
}

struct LeafDirLru {
    entries: HashMap<(u64, u32), (u64, Arc<Vec<PmtilesDirEntry>>)>,
    tick: u64,
    max_entries: usize,
}

impl LeafDirLru {
    fn new(max_entries: usize) -> Self {
        Self {
            entries: HashMap::with_capacity(max_entries.min(512)),
            tick: 0,
            max_entries: max_entries.max(32),
        }
    }

    fn get(&mut self, key: (u64, u32)) -> Option<Arc<Vec<PmtilesDirEntry>>> {
        if let Some((t, arc)) = self.entries.get_mut(&key) {
            self.tick = self.tick.wrapping_add(1);
            *t = self.tick;
            Some(Arc::clone(arc))
        } else {
            None
        }
    }

    fn insert(&mut self, key: (u64, u32), val: Arc<Vec<PmtilesDirEntry>>) {
        self.tick = self.tick.wrapping_add(1);
        self.entries.insert(key, (self.tick, val));
        if self.entries.len() > self.max_entries {
            let target = (self.max_entries * 80) / 100;
            let drop_n = self.entries.len().saturating_sub(target);
            if drop_n > 0 {
                let mut ages: Vec<((u64, u32), u64)> =
                    self.entries.iter().map(|(&k, &(t, _))| (k, t)).collect();
                ages.select_nth_unstable_by_key(drop_n, |&(_, t)| t);
                for (k, _) in ages.into_iter().take(drop_n) {
                    self.entries.remove(&k);
                }
            }
        }
    }

    fn len(&self) -> usize {
        self.entries.len()
    }
}

struct LoadedPmtiles {
    path: PathBuf,
    file: File,
    file_size: u64,
    header: PmtilesHeader,
    root_entries: Vec<PmtilesDirEntry>,
    leaf_cache: std::sync::Mutex<LeafDirLru>,
}

impl LoadedPmtiles {
    fn open(path: &Path) -> Option<Self> {
        let meta = fs::metadata(path).ok()?;
        let file_size = meta.len();
        if file_size < 127 {
            return None;
        }
        let f = File::open(path).ok()?;
        let hdr = read_file_range_at(&f, path, 0, 127)?;
        if &hdr[0..7] != b"PMTiles" || hdr[7] != 3 {
            return None;
        }
        let u64_le = |off: usize| -> u64 {
            u64::from_le_bytes(hdr[off..off + 8].try_into().unwrap_or([0; 8]))
        };
        let header = PmtilesHeader {
            root_dir_offset: u64_le(8),
            root_dir_length: u64_le(16),
            leaf_dirs_offset: u64_le(40),
            tile_data_offset: u64_le(56),
            internal_compression: hdr[97],
            tile_compression: hdr[98],
            min_zoom: hdr[100],
            max_zoom: hdr[101],
        };
        let root_raw = read_file_range_at(
            &f,
            path,
            header.root_dir_offset,
            header.root_dir_length as usize,
        )?;
        let root_bytes = pmtiles_decompress(&root_raw, header.internal_compression)?;
        let root_entries = parse_pmtiles_directory(&root_bytes)?;
        Some(Self {
            path: path.to_path_buf(),
            file: f,
            file_size,
            header,
            root_entries,
            leaf_cache: std::sync::Mutex::new(LeafDirLru::new(256)),
        })
    }

    fn leaf_cache_len(&self) -> usize {
        self.leaf_cache.lock().map(|g| g.len()).unwrap_or(0)
    }

    /// Look up and read MVT `.pbf` bytes for `(z, x, y)` from the local PMTiles v3 archive.
    /// Returns `Ok(Some((bytes, is_precompressed_gzip)))` if tile exists, `Ok(None)` if empty ocean/absent tile.
    /// Uses cached Hilbert leaf directories (~12 MiB RAM LRU), lock-free `pread64` on Unix, and
    /// zero-recompression gzip passthrough when `accept_gzip && tile_compression == 2`!
    fn get_tile_for_wire(
        &self,
        z: u8,
        x: u32,
        y: u32,
        accept_gzip: bool,
    ) -> Result<Option<(Vec<u8>, bool)>, String> {
        if z < self.header.min_zoom || z > self.header.max_zoom {
            return Ok(None);
        }
        let tile_id = pmtiles_zxy_to_id(z, x, y);
        let Some(entry) = find_dir_entry(&self.root_entries, tile_id) else {
            return Ok(None);
        };

        let mut current = entry;
        let mut depth = 0u8;
        while current.run_length == 0 {
            depth += 1;
            if depth > 4 {
                return Ok(None);
            }
            let leaf_key = (current.offset, current.length);
            let leaf_entries = if let Some(cached) = self
                .leaf_cache
                .lock()
                .ok()
                .and_then(|mut g| g.get(leaf_key))
            {
                cached
            } else {
                let leaf_raw = read_file_range_at(
                    &self.file,
                    &self.path,
                    self.header.leaf_dirs_offset + current.offset,
                    current.length as usize,
                )
                .ok_or_else(|| "pmtiles leaf range read failed".to_string())?;
                let leaf_bytes = pmtiles_decompress(&leaf_raw, self.header.internal_compression)
                    .ok_or_else(|| "pmtiles leaf decompress failed".to_string())?;
                let parsed = Arc::new(
                    parse_pmtiles_directory(&leaf_bytes)
                        .ok_or_else(|| "pmtiles leaf directory parse failed".to_string())?,
                );
                if let Ok(mut g) = self.leaf_cache.lock() {
                    g.insert(leaf_key, Arc::clone(&parsed));
                }
                parsed
            };

            match find_dir_entry(&leaf_entries, tile_id) {
                Some(next) => current = next,
                None => return Ok(None),
            }
        }

        let raw = read_file_range_at(
            &self.file,
            &self.path,
            self.header.tile_data_offset + current.offset,
            current.length as usize,
        )
        .ok_or_else(|| "pmtiles tile range read failed".to_string())?;

        // Zero-CPU passthrough when tile is already gzipped in planet.pmtiles AND client accepts gzip!
        if self.header.tile_compression == 2 && accept_gzip {
            return Ok(Some((raw, true)));
        }

        let data = pmtiles_decompress(&raw, self.header.tile_compression)
            .ok_or_else(|| "pmtiles tile decompress failed".to_string())?;
        Ok(Some((data, false)))
    }
}

/// Lock-free stateless positional read (`pread64` on Linux/Unix -> zero `open()`/`close()` syscalls
/// and 100% parallel reads across all CPU cores!). Falls back cleanly on non-Unix platforms.
fn read_file_range_at(file: &File, path: &Path, offset: u64, len: usize) -> Option<Vec<u8>> {
    if len == 0 || len > 32 * 1024 * 1024 {
        return None;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::FileExt;
        let _ = path;
        let mut buf = vec![0u8; len];
        let mut done = 0usize;
        while done < len {
            let n = file.read_at(&mut buf[done..], offset + done as u64).ok()?;
            if n == 0 {
                return None;
            }
            done += n;
        }
        Some(buf)
    }
    #[cfg(not(unix))]
    {
        let _ = file;
        let mut f = File::open(path).ok()?;
        f.seek(SeekFrom::Start(offset)).ok()?;
        let mut buf = vec![0u8; len];
        f.read_exact(&mut buf).ok()?;
        Some(buf)
    }
}

fn pmtiles_decompress(data: &[u8], compression: u8) -> Option<Vec<u8>> {
    match compression {
        0 | 1 => Some(data.to_vec()), // unknown / none
        2 => {
            let mut dec = GzDecoder::new(data);
            let mut out = Vec::with_capacity(data.len().saturating_mul(2));
            dec.read_to_end(&mut out).ok()?;
            Some(out)
        }
        _ => None,
    }
}

fn read_varint(buf: &[u8], pos: &mut usize) -> Option<u64> {
    let mut val = 0u64;
    let mut shift = 0u32;
    while *pos < buf.len() && shift < 64 {
        let b = buf[*pos];
        *pos += 1;
        val |= ((b & 0x7F) as u64) << shift;
        if (b & 0x80) == 0 {
            return Some(val);
        }
        shift += 7;
    }
    None
}

fn parse_pmtiles_directory(data: &[u8]) -> Option<Vec<PmtilesDirEntry>> {
    let mut pos = 0usize;
    let n = read_varint(data, &mut pos)? as usize;
    if n > 2_000_000 {
        return None;
    }
    let mut tile_ids = Vec::with_capacity(n);
    let mut last_id = 0u64;
    for _ in 0..n {
        last_id = last_id.wrapping_add(read_varint(data, &mut pos)?);
        tile_ids.push(last_id);
    }
    let mut run_lengths = Vec::with_capacity(n);
    for _ in 0..n {
        run_lengths.push(read_varint(data, &mut pos)? as u32);
    }
    let mut lengths = Vec::with_capacity(n);
    for _ in 0..n {
        lengths.push(read_varint(data, &mut pos)? as u32);
    }
    let mut offsets = Vec::with_capacity(n);
    for i in 0..n {
        let tmp = read_varint(data, &mut pos)?;
        if i > 0 && tmp == 0 {
            offsets.push(offsets[i - 1] + lengths[i - 1] as u64);
        } else {
            offsets.push(tmp.saturating_sub(1));
        }
    }
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        out.push(PmtilesDirEntry {
            tile_id: tile_ids[i],
            offset: offsets[i],
            length: lengths[i],
            run_length: run_lengths[i],
        });
    }
    Some(out)
}

fn find_dir_entry(entries: &[PmtilesDirEntry], tile_id: u64) -> Option<PmtilesDirEntry> {
    if entries.is_empty() {
        return None;
    }
    let idx = match entries.binary_search_by_key(&tile_id, |e| e.tile_id) {
        Ok(i) => i,
        Err(0) => return None,
        Err(i) => i - 1,
    };
    let e = entries[idx];
    if e.run_length == 0 {
        // Leaf directory covers [e.tile_id, next.tile_id)
        Some(e)
    } else if tile_id < e.tile_id + e.run_length as u64 {
        Some(e)
    } else {
        None
    }
}

/// Exact PMTiles v3 Hilbert curve `zxy -> tile_id` mapping.
fn pmtiles_zxy_to_id(z: u8, x: u32, y: u32) -> u64 {
    if z == 0 {
        return 0;
    }
    let mut acc = 0u64;
    for tz in 0..z {
        acc += 1u64 << (2 * tz);
    }
    let n = 1u64 << z;
    let mut rx: u64;
    let mut ry: u64;
    let mut d = 0u64;
    let mut tx = x as u64;
    let mut ty = y as u64;
    let mut s = n / 2;
    while s > 0 {
        rx = u64::from((tx & s) > 0);
        ry = u64::from((ty & s) > 0);
        d += s * s * ((3 * rx) ^ ry);
        if ry == 0 {
            if rx == 1 {
                tx = n - 1 - tx;
                ty = n - 1 - ty;
            }
            std::mem::swap(&mut tx, &mut ty);
        }
        s /= 2;
    }
    acc + d
}

// ============================================================================
// Static Local Aviation Databases (OpenSky + tar1090-db + OurAirports)
// ============================================================================

#[derive(Debug, Clone, Default)]
struct StaticAirframe {
    registration: String,
    manufacturer: String,
    model: String,
    icao_type: String,
    owner_operator: String,
}

#[derive(Debug, Clone)]
struct StaticAirport {
    label: String,
    lat_deg: f64,
    lon_deg: f64,
}

#[derive(Default)]
struct StaticAviationDb {
    airframes: HashMap<String, StaticAirframe>,
    airports: HashMap<String, StaticAirport>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CachedRoute {
    origin_icao: String,
    dest_icao: String,
    route_str: String,
    fetched_unix: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct AircraftEnrichPayload {
    icao24: String,
    registration: String,
    manufacturer: String,
    model: String,
    icao_type: String,
    owner_operator: String,
    route_str: String,
    origin_icao: String,
    origin_name: String,
    origin_lat_lon: Option<(f64, f64)>,
    dest_icao: String,
    dest_name: String,
    dest_lat_lon: Option<(f64, f64)>,
    airframe_fetched_unix: i64,
    route_callsign: String,
    route_fetched_unix: i64,
}

/// RFC-4180 quote-aware single-line CSV parser (handles commas inside quoted fields).
fn parse_csv_line(line: &str) -> Vec<String> {
    let mut cols = Vec::with_capacity(20);
    let mut cur = String::new();
    let mut in_quotes = false;
    let mut chars = line.trim_end_matches(&['\r', '\n'][..]).chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                if in_quotes && chars.peek() == Some(&'"') {
                    chars.next();
                    cur.push('"');
                } else {
                    in_quotes = !in_quotes;
                }
            }
            ',' if !in_quotes => {
                cols.push(std::mem::take(&mut cur));
            }
            other => cur.push(other),
        }
    }
    cols.push(cur);
    cols
}

fn load_ourairports_from_reader<R: BufRead>(reader: R, out: &mut HashMap<String, StaticAirport>) -> usize {
    let mut lines = reader.lines();
    let Some(Ok(header_line)) = lines.next() else {
        return 0;
    };
    let headers: Vec<String> = parse_csv_line(&header_line)
        .into_iter()
        .map(|s| s.trim().to_ascii_lowercase())
        .collect();
    let idx = |name: &str| headers.iter().position(|h| h == name);
    let (Some(i_ident), Some(i_name), Some(i_lat), Some(i_lon)) = (
        idx("ident"),
        idx("name"),
        idx("latitude_deg"),
        idx("longitude_deg"),
    ) else {
        return 0;
    };
    let i_cc = idx("iso_country");
    let i_icao = idx("icao_code");
    let i_iata = idx("iata_code");
    let i_gps = idx("gps_code");

    let mut count = 0usize;
    for line in lines.map_while(Result::ok) {
        if line.is_empty() {
            continue;
        }
        let cols = parse_csv_line(&line);
        let get = |i: Option<usize>| -> &str {
            i.and_then(|k| cols.get(k)).map(|s| s.trim()).unwrap_or("")
        };
        let lat: f64 = match cols.get(i_lat).and_then(|s| s.trim().parse().ok()) {
            Some(v) => v,
            None => continue,
        };
        let lon: f64 = match cols.get(i_lon).and_then(|s| s.trim().parse().ok()) {
            Some(v) => v,
            None => continue,
        };
        if !lat.is_finite() || !lon.is_finite() {
            continue;
        }
        let name = cols.get(i_name).map(|s| s.trim()).unwrap_or("");
        let cc = get(i_cc);
        let iata = get(i_iata).to_ascii_uppercase();
        let icao = get(i_icao).to_ascii_uppercase();
        let ident = cols.get(i_ident).map(|s| s.trim().to_ascii_uppercase()).unwrap_or_default();
        let gps = get(i_gps).to_ascii_uppercase();

        let label = if !iata.is_empty() && !name.is_empty() {
            format!("{iata} · {name} ({cc})")
        } else if !name.is_empty() {
            format!("{name} ({cc})")
        } else {
            ident.clone()
        };
        let ap = StaticAirport {
            label,
            lat_deg: lat,
            lon_deg: lon,
        };
        if !icao.is_empty() {
            out.insert(icao, ap.clone());
        }
        if !ident.is_empty() {
            out.entry(ident).or_insert_with(|| ap.clone());
        }
        if gps.len() == 4 {
            out.entry(gps).or_insert_with(|| ap.clone());
        }
        if iata.len() == 3 {
            out.entry(iata).or_insert(ap);
        }
        count += 1;
    }
    count
}

fn load_opensky_from_reader<R: BufRead>(reader: R, out: &mut HashMap<String, StaticAirframe>) -> usize {
    let mut lines = reader.lines();
    let Some(Ok(header_line)) = lines.next() else {
        return 0;
    };
    let headers: Vec<String> = parse_csv_line(&header_line)
        .into_iter()
        .map(|s| s.trim().to_ascii_lowercase())
        .collect();
    let idx = |name: &str| headers.iter().position(|h| h == name);
    let Some(i_icao) = idx("icao24") else {
        return 0;
    };
    let i_reg = idx("registration");
    let i_mfr = idx("manufacturername").or_else(|| idx("manufacturericao"));
    let i_model = idx("model");
    let i_type = idx("typecode");
    let i_op = idx("operator");
    let i_owner = idx("owner");

    let mut count = 0usize;
    for line in lines.map_while(Result::ok) {
        if line.is_empty() {
            continue;
        }
        let cols = parse_csv_line(&line);
        let icao = cols
            .get(i_icao)
            .map(|s| s.trim().to_ascii_uppercase())
            .unwrap_or_default();
        if icao.len() != 6 {
            continue;
        }
        let get = |i: Option<usize>| -> String {
            i.and_then(|k| cols.get(k))
                .map(|s| s.trim().to_string())
                .unwrap_or_default()
        };
        let reg = get(i_reg);
        let mfr = get(i_mfr);
        let model = get(i_model);
        let icao_type = get(i_type).to_ascii_uppercase();
        let op = get(i_op);
        let owner = get(i_owner);
        let owner_operator = if !op.is_empty() { op } else { owner };
        if reg.is_empty() && model.is_empty() && icao_type.is_empty() && owner_operator.is_empty() {
            continue;
        }
        out.insert(
            icao,
            StaticAirframe {
                registration: reg,
                manufacturer: mfr,
                model,
                icao_type,
                owner_operator,
            },
        );
        count += 1;
    }
    count
}

fn load_tar1090_from_reader<R: BufRead>(reader: R, out: &mut HashMap<String, StaticAirframe>) -> usize {
    let mut count = 0usize;
    for line in reader.lines().map_while(Result::ok) {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        // Format: icao;reg;typecode;dbflags;desc;year;owner;...
        let mut parts = trimmed.split(';');
        let icao = parts.next().unwrap_or("").trim().to_ascii_uppercase();
        if icao.len() != 6 {
            continue;
        }
        let reg = parts.next().unwrap_or("").trim().to_string();
        let icao_type = parts.next().unwrap_or("").trim().to_ascii_uppercase();
        let _flags = parts.next();
        let desc = parts.next().unwrap_or("").trim().to_string();
        let _year = parts.next();
        let owner = parts.next().unwrap_or("").trim().to_string();
        if reg.is_empty() && icao_type.is_empty() && desc.is_empty() && owner.is_empty() {
            continue;
        }
        let entry = out.entry(icao).or_default();
        if entry.registration.is_empty() && !reg.is_empty() {
            entry.registration = reg;
        }
        if entry.icao_type.is_empty() && !icao_type.is_empty() {
            entry.icao_type = icao_type;
        }
        if entry.model.is_empty() && !desc.is_empty() {
            entry.model = desc;
        }
        if entry.owner_operator.is_empty() && !owner.is_empty() {
            entry.owner_operator = owner;
        }
        count += 1;
    }
    count
}

fn load_static_aviation_db_sync(static_dir: &Path) -> StaticAviationDb {
    let mut db = StaticAviationDb::default();
    let airports_path = static_dir.join("airports.csv");
    if let Ok(f) = File::open(&airports_path) {
        let n = load_ourairports_from_reader(BufReader::new(f), &mut db.airports);
        println!(
            "[terra-relay] Loaded OurAirports DB: {n} rows ({} lookup keys) from {}",
            db.airports.len(),
            airports_path.display()
        );
    }
    let opensky_path = static_dir.join("aircraftDatabase.csv");
    if let Ok(f) = File::open(&opensky_path) {
        let n = load_opensky_from_reader(BufReader::new(f), &mut db.airframes);
        println!(
            "[terra-relay] Loaded OpenSky Aircraft DB: {n} airframes from {}",
            opensky_path.display()
        );
    }
    let tar_path = static_dir.join("tar1090_aircraft.csv.gz");
    if let Ok(f) = File::open(&tar_path) {
        let dec = GzDecoder::new(BufReader::new(f));
        let n = load_tar1090_from_reader(BufReader::new(dec), &mut db.airframes);
        println!(
            "[terra-relay] Merged tar1090-db: {n} rows -> {} total unique airframes in RAM",
            db.airframes.len()
        );
    }
    db
}

fn load_routes_disk_cache(cache_dir: &Path) -> HashMap<String, CachedRoute> {
    let p = cache_dir.join("routes_cache.json");
    fs::read(&p)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

const MAX_SAT_CACHE_BYTES: u64 = 32 * 1024 * 1024 * 1024; // 32 GiB open satellite tile NVMe LRU budget

/// Computes total disk bytes under `dir` and evicts oldest files if over `max_bytes`.
fn enforce_disk_cache_budget(dir: &Path, max_bytes: u64, skip_dir_name: Option<&str>) -> u64 {
    let mut files: Vec<(PathBuf, u64, std::time::SystemTime)> = Vec::new();
    fn walk(d: &Path, skip: Option<&str>, out: &mut Vec<(PathBuf, u64, std::time::SystemTime)>) {
        if let Ok(rd) = fs::read_dir(d) {
            for ent in rd.flatten() {
                let p = ent.path();
                if let Ok(meta) = ent.metadata() {
                    if meta.is_dir() {
                        if let Some(sk) = skip {
                            if p.file_name().and_then(|n| n.to_str()) == Some(sk) {
                                continue;
                            }
                        }
                        walk(&p, skip, out);
                    } else if meta.is_file() {
                        let mtime = meta.modified().unwrap_or(std::time::UNIX_EPOCH);
                        out.push((p, meta.len(), mtime));
                    }
                }
            }
        }
    }
    walk(dir, skip_dir_name, &mut files);
    let mut total: u64 = files.iter().map(|(_, sz, _)| *sz).sum();
    if total > max_bytes {
        // Evict oldest files until down to 85% of budget
        let target = (max_bytes * 85) / 100;
        files.sort_by_key(|(_, _, mt)| *mt);
        let mut removed = 0usize;
        for (p, sz, _) in files {
            if total <= target {
                break;
            }
            if fs::remove_file(&p).is_ok() {
                total = total.saturating_sub(sz);
                removed += 1;
            }
        }
        println!(
            "[terra-relay] Cache budget sweeper evicted {removed} oldest files -> {:.1} MiB used",
            total as f64 / (1024.0 * 1024.0)
        );
    }
    total
}

// ============================================================================
// App State & CLI Config
// ============================================================================

#[derive(Debug, Clone, Default)]
struct RouteStat {
    hits: u64,
    stale_served: u64,
    last_ok_unix: i64,
    ttl_s: u64,
}

#[derive(Clone)]
struct AppState {
    started_at: Instant,
    client: reqwest::Client,
    cache: Arc<RwLock<HashMap<String, CacheEntry>>>,
    cache_dir: PathBuf,
    static_dir: PathBuf,
    pmtiles_path: PathBuf,
    pmtiles: Arc<RwLock<Option<Arc<LoadedPmtiles>>>>,
    ofm_template: Arc<RwLock<Option<(Instant, String)>>>,
    aviation_db: Arc<RwLock<Arc<StaticAviationDb>>>,
    routes_cache: Arc<RwLock<HashMap<String, CachedRoute>>>,
    disk_cache_bytes: Arc<std::sync::atomic::AtomicU64>,
    cache_ram_bytes: Arc<std::sync::atomic::AtomicU64>,
    cache_hits: Arc<std::sync::atomic::AtomicU64>,
    cache_misses: Arc<std::sync::atomic::AtomicU64>,
    cache_stale_served: Arc<std::sync::atomic::AtomicU64>,
    warm_done: Arc<std::sync::atomic::AtomicU32>,
    warm_total: Arc<std::sync::atomic::AtomicU32>,
    warm_complete: Arc<std::sync::atomic::AtomicBool>,
    route_stats: Arc<RwLock<HashMap<String, RouteStat>>>,
    news_bundle: Arc<RwLock<Option<(Instant, i64, Arc<Vec<u8>>)>>>,
    global_aircraft: Arc<RwLock<GlobalAircraftSnapshot>>,
    global_satellites: Arc<RwLock<GlobalSatellitesSnapshot>>,
    global_ships: Arc<RwLock<GlobalShipsState>>,
    global_weather: Arc<RwLock<GlobalWeatherSnapshot>>,
    global_trains: Arc<RwLock<GlobalTrainsSnapshot>>,
    ripe_ris: Arc<RwLock<RipeRisSnapshot>>,
    lightning: Arc<Mutex<VecDeque<LightningStrike>>>,
    lightning_last_ok_unix: Arc<std::sync::atomic::AtomicI64>,
    history_db: relay_db::HistoryDb,
}

struct UpstreamSpec {
    cache_key: String,
    url: String,
    ttl: Duration,
    content_type: &'static str,
    extra_headers: Vec<(&'static str, &'static str)>,
    persist_disk: bool,
}

#[derive(Debug)]
struct RelayConfig {
    host: String,
    port: u16,
    pmtiles_path: PathBuf,
    cache_dir: PathBuf,
    static_dir: PathBuf,
}

fn parse_args() -> Result<RelayConfig, String> {
    let mut host = std::env::var("TERRA_RELAY_HOST")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| DEFAULT_HOST.to_string());
    let mut port = std::env::var("TERRA_RELAY_PORT")
        .ok()
        .and_then(|s| s.trim().parse::<u16>().ok())
        .unwrap_or(DEFAULT_PORT);
    let mut pmtiles_path = std::env::var("TERRA_PMTILES_PATH")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(DEFAULT_PMTILES_PATH));
    let mut cache_dir = std::env::var("TERRA_CACHE_DIR")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(DEFAULT_CACHE_DIR));
    let mut static_dir = std::env::var("TERRA_STATIC_DIR")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(DEFAULT_STATIC_DIR));

    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--port" | "-p" => {
                let raw = args
                    .next()
                    .ok_or_else(|| "Missing value after --port".to_string())?;
                port = raw
                    .parse::<u16>()
                    .map_err(|_| format!("Invalid port number: {raw}"))?;
            }
            "--host" => {
                host = args
                    .next()
                    .ok_or_else(|| "Missing value after --host".to_string())?;
            }
            "--pmtiles" => {
                pmtiles_path = PathBuf::from(
                    args.next()
                        .ok_or_else(|| "Missing value after --pmtiles".to_string())?,
                );
            }
            "--cache-dir" => {
                cache_dir = PathBuf::from(
                    args.next()
                        .ok_or_else(|| "Missing value after --cache-dir".to_string())?,
                );
            }
            "--static-dir" => {
                static_dir = PathBuf::from(
                    args.next()
                        .ok_or_else(|| "Missing value after --static-dir".to_string())?,
                );
            }
            "--help" | "-h" => {
                println!(
                    "terra-relay - Active Telemetry Collector, Smart Cache & PMTiles v3 Server for TERRA-MCTL\n\n\
                     USAGE:\n  terra-relay [--host 0.0.0.0] [--port 8787] [--pmtiles /data/tiles/planet.pmtiles] [--cache-dir /data/cache]\n\n\
                     ENDPOINTS:\n  \
                       GET /health\n  \
                       GET /api/tiles/{{z}}/{{x}}/{{y}}.pbf[?source=pmtiles|openfreemap]\n  \
                       GET /api/aircraft/global\n  \
                       GET /api/aircraft/point?lat=..&lon=..&dist=..\n  \
                       GET /api/satellites/all\n  \
                       GET /api/satellites?group=<g>\n  \
                       GET /api/ships/digitraffic\n  \
                       GET /api/ships/digitraffic-meta\n  \
                       GET /api/trains/global\n  \
                       GET /api/intel/ripe-ris\n  \
                       GET /api/lightning/recent\n  \
                       GET /api/ocean/*, /api/ew/*, /api/weather/*, /api/events/*, /api/intel/*, /api/news/*"
                );
                std::process::exit(0);
            }
            other if other.starts_with("--port=") => {
                let raw = &other["--port=".len()..];
                port = raw
                    .parse::<u16>()
                    .map_err(|_| format!("Invalid port number: {raw}"))?;
            }
            other if other.starts_with("--host=") => {
                host = other["--host=".len()..].to_string();
            }
            other => {
                return Err(format!("Unknown argument: {other} (try --help)"));
            }
        }
    }

    Ok(RelayConfig {
        host,
        port,
        pmtiles_path,
        cache_dir,
        static_dir,
    })
}

#[tokio::main]
async fn main() {
    let config = match parse_args() {
        Ok(cfg) => cfg,
        Err(err) => {
            eprintln!("[terra-relay] Argument error: {err}");
            std::process::exit(2);
        }
    };

    let addr: SocketAddr = match format!("{}:{}", config.host, config.port).parse() {
        Ok(addr) => addr,
        Err(err) => {
            eprintln!(
                "[terra-relay] Invalid bind address '{}:{}': {err}",
                config.host, config.port
            );
            std::process::exit(2);
        }
    };

    let _ = fs::create_dir_all(&config.cache_dir);
    let _ = fs::create_dir_all(config.cache_dir.join("vcache"));
    let _ = fs::create_dir_all(config.cache_dir.join("vcache_ofm"));
    let _ = fs::create_dir_all(config.cache_dir.join("radar"));
    let _ = fs::create_dir_all(config.cache_dir.join("gibs"));
    let _ = fs::create_dir_all(config.cache_dir.join("sat_tiles"));

    let client = match reqwest::Client::builder()
        .user_agent("TERRA-MCTL-Relay/0.2 (+https://github.com/DraxCodes/terra-mctl)")
        .timeout(UPSTREAM_TIMEOUT)
        .gzip(true)
        .build()
    {
        Ok(c) => c,
        Err(err) => {
            eprintln!("[terra-relay] Failed to build HTTP client: {err}");
            std::process::exit(1);
        }
    };

    let listener = match TcpListener::bind(addr).await {
        Ok(l) => l,
        Err(err) => {
            eprintln!("[terra-relay] Failed to bind {addr}: {err}");
            std::process::exit(1);
        }
    };

    // Load initial PMTiles archive if already present on NVMe
    let initial_pmtiles = LoadedPmtiles::open(&config.pmtiles_path).map(Arc::new);
    if let Some(ref pm) = initial_pmtiles {
        println!(
            "[terra-relay] Loaded local PMTiles v3 archive: {} ({:.2} GiB, z={}..{}, {} root entries)",
            pm.path.display(),
            pm.file_size as f64 / (1024.0 * 1024.0 * 1024.0),
            pm.header.min_zoom,
            pm.header.max_zoom,
            pm.root_entries.len()
        );
    } else {
        println!(
            "[terra-relay] PMTiles archive not ready yet at {} (will auto-load as soon as download finishes; serving OpenFreeMap+NVMe cache meanwhile)",
            config.pmtiles_path.display()
        );
    }

    // Warm satellite snapshot from disk if available
    let init_sats = load_disk_satellites(&config.cache_dir).unwrap_or_else(|| GlobalSatellitesSnapshot {
        json_bytes: Arc::new(b"[]".to_vec()),
        count: 0,
        source: "BOOTING".to_string(),
        updated_unix: 0,
    });

    let init_routes = load_routes_disk_cache(&config.cache_dir);
    let init_wx = load_disk_global_weather(&config.cache_dir);
    let init_trains = load_disk_global_trains(&config.cache_dir).unwrap_or_else(|| {
        GlobalTrainsSnapshot {
            json_bytes: Arc::new(
                br#"{"updated_unix":0,"source":"BOOTING","trains":[],"line_statuses":[],"provider_counts":[]}"#.to_vec(),
            ),
            count: 0,
            status_count: 0,
            source: "BOOTING".to_string(),
            updated_unix: 0,
        }
    });
    let init_ripe = RipeRisSnapshot {
        json_bytes: Arc::new(
            br#"{"updated_unix":0,"msg_rate_per_min":0,"spikes":[]}"#.to_vec(),
        ),
        msg_rate_per_min: 0,
        spike_count: 0,
        updated_unix: 0,
    };
    let init_air = load_disk_global_aircraft(&config.cache_dir).unwrap_or_else(|| GlobalAircraftSnapshot {
        json_bytes: Arc::new(
            br#"{"updated_unix":0,"source":"BOOTING","aircraft":[]}"#.to_vec(),
        ),
        count: 0,
        source: "BOOTING".to_string(),
        updated_unix: 0,
    });
    let lightning = Arc::new(Mutex::new(VecDeque::with_capacity(LIGHTNING_MAX_STRIKES)));
    let state = AppState {
        started_at: Instant::now(),
        client,
        cache: Arc::new(RwLock::new(HashMap::new())),
        cache_dir: config.cache_dir,
        static_dir: config.static_dir,
        pmtiles_path: config.pmtiles_path,
        pmtiles: Arc::new(RwLock::new(initial_pmtiles)),
        ofm_template: Arc::new(RwLock::new(None)),
        aviation_db: Arc::new(RwLock::new(Arc::new(StaticAviationDb::default()))),
        routes_cache: Arc::new(RwLock::new(init_routes)),
        disk_cache_bytes: Arc::new(std::sync::atomic::AtomicU64::new(0)),
        cache_ram_bytes: Arc::new(std::sync::atomic::AtomicU64::new(0)),
        cache_hits: Arc::new(std::sync::atomic::AtomicU64::new(0)),
        cache_misses: Arc::new(std::sync::atomic::AtomicU64::new(0)),
        cache_stale_served: Arc::new(std::sync::atomic::AtomicU64::new(0)),
        warm_done: Arc::new(std::sync::atomic::AtomicU32::new(0)),
        warm_total: Arc::new(std::sync::atomic::AtomicU32::new(WARMER_ROUTES.len() as u32)),
        warm_complete: Arc::new(std::sync::atomic::AtomicBool::new(false)),
        route_stats: Arc::new(RwLock::new(HashMap::new())),
        news_bundle: Arc::new(RwLock::new(None)),
        global_aircraft: Arc::new(RwLock::new(init_air)),
        global_satellites: Arc::new(RwLock::new(init_sats)),
        global_ships: Arc::new(RwLock::new(GlobalShipsState {
            ships: HashMap::with_capacity(4_000),
            meta: HashMap::with_capacity(4_000),
            source: "BOOTING".to_string(),
            json_bytes: Arc::new(
                br#"{"updated_unix":0,"source":"BOOTING","ships":[]}"#.to_vec(),
            ),
            updated_unix: 0,
        })),
        global_weather: Arc::new(RwLock::new(init_wx)),
        global_trains: Arc::new(RwLock::new(init_trains)),
        ripe_ris: Arc::new(RwLock::new(init_ripe)),
        lightning: Arc::clone(&lightning),
        lightning_last_ok_unix: Arc::new(std::sync::atomic::AtomicI64::new(0)),
        history_db: relay_db::HistoryDb::from_env(),
    };

    // Load local OpenSky + tar1090-db + OurAirports databases on a blocking thread so HTTP binds immediately!
    {
        let st = state.clone();
        tokio::spawn(async move {
            let dir = st.static_dir.clone();
            if let Ok(loaded) = tokio::task::spawn_blocking(move || load_static_aviation_db_sync(&dir)).await {
                *st.aviation_db.write().await = Arc::new(loaded);
            }
        });
    }
    // Enforce hard 2.0 GiB cap on feed cache + 32.0 GiB cap on open satellite tiles (total well below 250 GiB!)
    {
        let st = state.clone();
        tokio::spawn(async move {
            loop {
                let dir = st.cache_dir.clone();
                let sat_dir = dir.join("sat_tiles");
                if let Ok((feed_b, sat_b)) = tokio::task::spawn_blocking(move || {
                    let fb = enforce_disk_cache_budget(&dir, MAX_DISK_CACHE_BYTES, Some("sat_tiles"));
                    let sb = enforce_disk_cache_budget(&sat_dir, MAX_SAT_CACHE_BYTES, None);
                    (fb, sb)
                })
                .await
                {
                    st.disk_cache_bytes
                        .store(feed_b + sat_b, std::sync::atomic::Ordering::Relaxed);
                }
                tokio::time::sleep(Duration::from_secs(3600)).await;
            }
        });
    }

    // Spawn active background collectors
    tokio::spawn(run_blitzortung_ws(
        lightning,
        Arc::clone(&state.lightning_last_ok_unix),
    ));
    tokio::spawn(run_pmtiles_hot_watcher(state.clone()));
    tokio::spawn(run_global_aircraft_collector(state.clone()));
    tokio::spawn(run_global_satellites_collector(state.clone()));
    tokio::spawn(run_global_ships_digitraffic_collector(state.clone()));
    tokio::spawn(run_global_ships_openwaters_collector(state.clone()));
    tokio::spawn(run_global_weather_collector(state.clone()));
    tokio::spawn(run_global_trains_collector(state.clone()));
    tokio::spawn(run_ripe_ris_collector(state.clone()));
    tokio::spawn(run_startup_warmer(state.clone()));
    state.history_db.spawn_supervisor();
    tokio::spawn(run_history_archiver(state.clone()));

    println!("[terra-relay] Listening on http://{addr}");
    println!("[terra-relay] CORS enabled (*), gzip compression active, NVMe cache at {}", state.cache_dir.display());

    loop {
        match listener.accept().await {
            Ok((stream, _peer)) => {
                let state = state.clone();
                tokio::spawn(async move {
                    if let Err(err) = handle_connection(stream, state).await {
                        eprintln!("[terra-relay] Connection error: {err}");
                    }
                });
            }
            Err(err) => {
                eprintln!("[terra-relay] Accept error: {err}");
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        }
    }
}

// ============================================================================
// Background Watchers & Active Global Collectors
// ============================================================================

/// Watches `TERRA_PMTILES_PATH` every 30s so as soon as `planet.pmtiles.part` finishes and is
/// atomically moved to `planet.pmtiles`, `terra-relay` switches to local NVMe PMTiles with ZERO downtime!
async fn run_pmtiles_hot_watcher(state: AppState) {
    loop {
        tokio::time::sleep(Duration::from_secs(30)).await;
        let current_size = state
            .pmtiles
            .read()
            .await
            .as_ref()
            .map(|p| p.file_size);
        let disk_size = fs::metadata(&state.pmtiles_path).ok().map(|m| m.len());
        if disk_size.is_some() && disk_size != current_size {
            let path = state.pmtiles_path.clone();
            if let Ok(Some(loaded)) = tokio::task::spawn_blocking(move || LoadedPmtiles::open(&path)).await {
                println!(
                    "[terra-relay] Hot-loaded local PMTiles v3 archive: {} ({:.2} GiB, z={}..{})",
                    loaded.path.display(),
                    loaded.file_size as f64 / (1024.0 * 1024.0 * 1024.0),
                    loaded.header.min_zoom,
                    loaded.header.max_zoom
                );
                *state.pmtiles.write().await = Some(Arc::new(loaded));
            }
        }
    }
}

fn load_disk_global_aircraft(cache_dir: &Path) -> Option<GlobalAircraftSnapshot> {
    let p = cache_dir.join("aircraft_global.json");
    let bytes = fs::read(&p).ok()?;
    let parsed: DiskGlobalAircraftSnapshot = serde_json::from_slice(&bytes).ok()?;
    if parsed.aircraft.is_empty() {
        return None;
    }
    Some(GlobalAircraftSnapshot {
        count: parsed.aircraft.len(),
        source: format!("DISK/{}", parsed.source),
        updated_unix: parsed.updated_unix,
        json_bytes: Arc::new(bytes),
    })
}

async fn fetch_opensky_oauth_token(
    client: &reqwest::Client,
    client_id: &str,
    client_secret: &str,
) -> Option<(String, Instant)> {
    let resp = client
        .post("https://auth.opensky-network.org/auth/realms/opensky-network/protocol/openid-connect/token")
        .form(&[
            ("grant_type", "client_credentials"),
            ("client_id", client_id),
            ("client_secret", client_secret),
        ])
        .timeout(Duration::from_secs(10))
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let v: Value = resp.json().await.ok()?;
    let tok = v.get("access_token")?.as_str()?.to_string();
    let exp = v.get("expires_in").and_then(|x| x.as_u64()).unwrap_or(1800);
    Some((tok, Instant::now() + Duration::from_secs(exp.saturating_sub(120).max(60))))
}

/// Continuously collects live global ADS-B aircraft from OpenSky (optional OAuth2 4k credits/day + `?extended=1`),
/// global military/LADD/PIA slices (`adsb.lol` w/ optional `ADSBLOL_API_KEY` + `airplanes.live`/`adsb.fi` fallback),
/// and 20 rotating global hubs pooled across `airplanes.live`, `opendata.adsb.fi` v3, `adsb.one`, and `adsb.lol`,
/// maintaining a quality-fused, NVMe-backed global snapshot served at `/api/aircraft/global`.
async fn run_global_aircraft_collector(state: AppState) {
    let mut store: HashMap<String, RelayAircraftWire> = HashMap::with_capacity(14_000);
    if let Ok(bytes) = fs::read(state.cache_dir.join("aircraft_global.json")) {
        if let Ok(disk) = serde_json::from_slice::<DiskGlobalAircraftSnapshot>(&bytes) {
            for ac in disk.aircraft {
                store.insert(ac.h.clone(), ac);
            }
        }
    }
    let mut hub_idx: usize = 0;
    let mut opensky_cooldown_until = Instant::now();
    let mut last_opensky: Option<Instant> = None;
    let opensky_cid = std::env::var("OPENSKY_CLIENT_ID")
        .ok()
        .filter(|s| !s.trim().is_empty());
    let opensky_secret = std::env::var("OPENSKY_CLIENT_SECRET")
        .ok()
        .filter(|s| !s.trim().is_empty());
    let mut opensky_token: Option<(String, Instant)> = None;
    let adsblol_key = std::env::var("ADSBLOL_API_KEY")
        .ok()
        .filter(|s| !s.trim().is_empty());

    loop {
        let now_inst = Instant::now();
        let now_unix = Utc::now().timestamp();
        let mut active_sources: Vec<&'static str> = Vec::new();

        // 1. OpenSky global snapshot (60s cadence with OAuth2, 90s anonymous, 5m backoff on 429)
        let os_cadence = if opensky_cid.is_some() && opensky_secret.is_some() {
            Duration::from_secs(60)
        } else {
            Duration::from_secs(90)
        };
        let poll_opensky = now_inst >= opensky_cooldown_until
            && last_opensky.map_or(true, |t| t.elapsed() >= os_cadence);
        if poll_opensky {
            last_opensky = Some(now_inst);
            if let (Some(ref cid), Some(ref csec)) = (&opensky_cid, &opensky_secret) {
                let needs_tok = opensky_token
                    .as_ref()
                    .map_or(true, |(_, exp)| Instant::now() >= *exp);
                if needs_tok {
                    opensky_token = fetch_opensky_oauth_token(&state.client, cid, csec).await;
                }
            }
            let mut req = state
                .client
                .get("https://opensky-network.org/api/states/all?extended=1")
                .timeout(Duration::from_secs(12));
            if let Some((ref tok, _)) = opensky_token {
                req = req.bearer_auth(tok);
            }
            match req.send().await {
                Ok(resp) if resp.status().is_success() => {
                    if let Ok(body) = resp.text().await {
                        let parsed = parse_opensky_wire(&body, now_unix);
                        if !parsed.is_empty() {
                            active_sources.push("OPENSKY");
                            for ac in parsed {
                                merge_wire_aircraft(&mut store, ac);
                            }
                        }
                    }
                }
                Ok(resp) if resp.status().as_u16() == 429 => {
                    opensky_cooldown_until = Instant::now() + Duration::from_secs(300);
                    eprintln!("[terra-relay] OpenSky 429; cooling down 5m (multi-network hubs active)");
                }
                _ => {}
            }
        }

        // 2. Global Military + LADD + PIA slices (with optional adsblol key + airplanes.live/adsb.fi fallback)
        let mut mil_req = state
            .client
            .get("https://api.adsb.lol/v2/mil")
            .timeout(Duration::from_secs(8));
        let mut ladd_req = state
            .client
            .get("https://api.adsb.lol/v2/ladd")
            .timeout(Duration::from_secs(8));
        let mut pia_req = state
            .client
            .get("https://api.adsb.lol/v2/pia")
            .timeout(Duration::from_secs(8));
        if let Some(ref key) = adsblol_key {
            mil_req = mil_req.header("x-api-key", key);
            ladd_req = ladd_req.header("x-api-key", key);
            pia_req = pia_req.header("x-api-key", key);
        }
        let (mil_r, ladd_r, pia_r) = tokio::join!(mil_req.send(), ladd_req.send(), pia_req.send());
        let mut got_mil = false;
        if let Ok(resp) = mil_r {
            if resp.status().is_success() {
                if let Ok(body) = resp.text().await {
                    let parsed = parse_adsbv2_wire(&body, true, now_unix);
                    if !parsed.is_empty() {
                        got_mil = true;
                        active_sources.push("ADSB.LOL-MIL");
                        for ac in parsed {
                            merge_wire_aircraft(&mut store, ac);
                        }
                    }
                }
            }
        }
        if !got_mil {
            let (al_mil, fi_mil) = tokio::join!(
                state
                    .client
                    .get("https://api.airplanes.live/v2/mil")
                    .timeout(Duration::from_secs(8))
                    .send(),
                state
                    .client
                    .get("https://opendata.adsb.fi/api/v2/mil")
                    .timeout(Duration::from_secs(8))
                    .send(),
            );
            for (res, tag) in [(al_mil, "AIRPLANES.LIVE-MIL"), (fi_mil, "ADSB.FI-MIL")] {
                if let Ok(resp) = res {
                    if resp.status().is_success() {
                        if let Ok(body) = resp.text().await {
                            let parsed = parse_adsbv2_wire(&body, true, now_unix);
                            if !parsed.is_empty() {
                                if !active_sources.contains(&tag) {
                                    active_sources.push(tag);
                                }
                                for ac in parsed {
                                    merge_wire_aircraft(&mut store, ac);
                                }
                            }
                        }
                    }
                }
            }
        }
        for opt_r in [ladd_r, pia_r] {
            if let Ok(resp) = opt_r {
                if resp.status().is_success() {
                    if let Ok(body) = resp.text().await {
                        for ac in parse_adsbv2_wire(&body, false, now_unix) {
                            merge_wire_aircraft(&mut store, ac);
                        }
                    }
                }
            }
        }

        // 3. Sweep 5 global hubs per cycle across airplanes.live, opendata.adsb.fi v3, and adsb.one
        // in parallel pairs per step (stays strictly <= 1 req/s per provider while fusing all meshes!)
        let mut any_al = false;
        let mut any_fi = false;
        let mut any_one = false;
        for step in 0..5 {
            let idx = (hub_idx + step) % GLOBAL_ADSB_HUBS.len();
            let (hlat, hlon) = GLOBAL_ADSB_HUBS[idx];
            let al_url = format!("https://api.airplanes.live/v2/point/{hlat:.2}/{hlon:.2}/250");
            let fi_url = format!("https://opendata.adsb.fi/api/v3/lat/{hlat:.2}/lon/{hlon:.2}/dist/250");
            let one_url = format!("https://api.adsb.one/v2/point/{hlat:.2}/{hlon:.2}/250");

            // Query 2 complementary networks in parallel per hub, falling back to the 3rd if needed
            let (r_a, r_b, tag_a, tag_b, fb_url, fb_tag) = match idx % 3 {
                0 => (
                    state.client.get(&al_url).timeout(Duration::from_secs(7)).send(),
                    state.client.get(&fi_url).timeout(Duration::from_secs(7)).send(),
                    "AIRPLANES.LIVE",
                    "ADSB.FI",
                    one_url,
                    "ADSB.ONE",
                ),
                1 => (
                    state.client.get(&fi_url).timeout(Duration::from_secs(7)).send(),
                    state.client.get(&one_url).timeout(Duration::from_secs(7)).send(),
                    "ADSB.FI",
                    "ADSB.ONE",
                    al_url,
                    "AIRPLANES.LIVE",
                ),
                _ => (
                    state.client.get(&al_url).timeout(Duration::from_secs(7)).send(),
                    state.client.get(&one_url).timeout(Duration::from_secs(7)).send(),
                    "AIRPLANES.LIVE",
                    "ADSB.ONE",
                    fi_url,
                    "ADSB.FI",
                ),
            };

            let (res_a, res_b) = tokio::join!(r_a, r_b);
            let mut got_any = false;
            for (res, tag) in [(res_a, tag_a), (res_b, tag_b)] {
                if let Ok(resp) = res {
                    if resp.status().is_success() {
                        if let Ok(body) = resp.text().await {
                            let parsed = parse_adsbv2_wire(&body, false, now_unix);
                            if !parsed.is_empty() {
                                got_any = true;
                                match tag {
                                    "AIRPLANES.LIVE" => any_al = true,
                                    "ADSB.FI" => any_fi = true,
                                    _ => any_one = true,
                                }
                                for ac in parsed {
                                    merge_wire_aircraft(&mut store, ac);
                                }
                            }
                        }
                    }
                }
            }
            if !got_any {
                if let Ok(resp) = state
                    .client
                    .get(&fb_url)
                    .timeout(Duration::from_secs(7))
                    .send()
                    .await
                {
                    if resp.status().is_success() {
                        if let Ok(body) = resp.text().await {
                            let parsed = parse_adsbv2_wire(&body, false, now_unix);
                            if !parsed.is_empty() {
                                match fb_tag {
                                    "AIRPLANES.LIVE" => any_al = true,
                                    "ADSB.FI" => any_fi = true,
                                    _ => any_one = true,
                                }
                                for ac in parsed {
                                    merge_wire_aircraft(&mut store, ac);
                                }
                            }
                        }
                    }
                }
            }
            tokio::time::sleep(Duration::from_millis(1150)).await;
        }
        hub_idx = hub_idx.wrapping_add(5);

        if any_al && !active_sources.contains(&"AIRPLANES.LIVE") {
            active_sources.push("AIRPLANES.LIVE");
        }
        if any_fi && !active_sources.contains(&"ADSB.FI") {
            active_sources.push("ADSB.FI");
        }
        if any_one && !active_sources.contains(&"ADSB.ONE") {
            active_sources.push("ADSB.ONE");
        }

        // Retain cruise tracks up to 240s; expire grounded/low-altitude tracks after 75s
        let cutoff = now_unix - 240;
        let gnd_cutoff = now_unix - 75;
        store.retain(|_, ac| {
            let min_ts = if ac.g || ac.al < 600.0 { gnd_cutoff } else { cutoff };
            ac.ts >= min_ts
        });

        let source_str = if active_sources.is_empty() {
            "CACHED".to_string()
        } else {
            active_sources.join("+")
        };
        let list: Vec<&RelayAircraftWire> = store.values().collect();
        let any_live = !active_sources.is_empty();
        let resp_ts = if any_live {
            now_unix
        } else {
            state.global_aircraft.read().await.updated_unix
        };
        let resp_obj = RelayGlobalAircraftResponse {
            updated_unix: resp_ts,
            source: &source_str,
            aircraft: list,
        };
        if let Ok(json_bytes) = serde_json::to_vec(&resp_obj) {
            if any_live {
                let _ = fs::write(state.cache_dir.join("aircraft_global.json"), &json_bytes);
            }
            let mut snap = state.global_aircraft.write().await;
            snap.count = store.len();
            snap.source = source_str;
            if any_live {
                snap.updated_unix = now_unix;
            }
            snap.json_bytes = Arc::new(json_bytes);
        }

        tokio::time::sleep(Duration::from_secs(4)).await;
    }
}

#[inline]
fn wire_surface_distance_m(lat1: f64, lon1: f64, lat2: f64, lon2: f64) -> f64 {
    let mean_lat = ((lat1 + lat2) * 0.5).to_radians();
    let dlat_m = (lat2 - lat1) * 111_132.0;
    let mut dlon = lon2 - lon1;
    if dlon > 180.0 {
        dlon -= 360.0;
    } else if dlon < -180.0 {
        dlon += 360.0;
    }
    let dlon_m = dlon * 111_320.0 * mean_lat.cos().abs().max(0.05);
    dlat_m.hypot(dlon_m)
}

fn backfill_wire_metadata(dst: &mut RelayAircraftWire, src: &RelayAircraftWire) {
    if src.m {
        dst.m = true;
    }
    if dst.c.is_empty() && !src.c.is_empty() {
        dst.c = src.c.clone();
    }
    if dst.r.is_empty() && !src.r.is_empty() {
        dst.r = src.r.clone();
    }
    if dst.t.is_empty() && !src.t.is_empty() {
        dst.t = src.t.clone();
    }
    if dst.o.is_empty() && !src.o.is_empty() {
        dst.o = src.o.clone();
    }
    if dst.cat.is_empty() && !src.cat.is_empty() {
        dst.cat = src.cat.clone();
    }
    if dst.sq.is_empty() && !src.sq.is_empty() {
        dst.sq = src.sq.clone();
    }
    if dst.th.is_none() {
        dst.th = src.th;
    }
    if dst.nh.is_none() {
        dst.nh = src.nh;
    }
    if dst.na.is_none() {
        dst.na = src.na;
    }
}

fn merge_wire_aircraft(store: &mut HashMap<String, RelayAircraftWire>, mut incoming: RelayAircraftWire) {
    if incoming.h.is_empty() {
        return;
    }
    let Some(prev) = store.get_mut(&incoming.h) else {
        store.insert(incoming.h.clone(), incoming);
        return;
    };

    let dt = (incoming.ts - prev.ts) as f64;
    // Reject MLAT / lower-tier kinematic teleport spikes against high-tier ADS-B fixes
    if dt > 0.5 && incoming.qt <= 2 && prev.qt >= 3 {
        let jump_m = wire_surface_distance_m(prev.la, prev.lo, incoming.la, incoming.lo);
        let max_v = prev.v.max(incoming.v).max(120.0);
        if (jump_m / dt) > (max_v * 1.7 + 85.0).max(380.0) {
            backfill_wire_metadata(prev, &incoming);
            return;
        }
    }

    let accept = if incoming.qt > prev.qt {
        dt >= -2.0
    } else if incoming.qt == prev.qt {
        dt > 0.0 || (dt >= -1.0 && incoming.np >= prev.np.saturating_add(2))
    } else {
        dt > 6.0
    };

    if accept {
        backfill_wire_metadata(&mut incoming, prev);
        *prev = incoming;
    } else {
        backfill_wire_metadata(prev, &incoming);
    }
}

fn is_non_aircraft_emitter_wire(
    adsb_type: &str,
    aircraft_type: &str,
    registration: &str,
    emitter_category: &str,
) -> bool {
    if adsb_type.eq_ignore_ascii_case("adsb_icao_nt") {
        return true;
    }
    let t = aircraft_type.trim().to_ascii_uppercase();
    if matches!(t.as_str(), "TWR" | "GND" | "GRND" | "SERV" | "VEH") {
        return true;
    }
    let r = registration.trim().to_ascii_uppercase();
    if matches!(r.as_str(), "TWR" | "GND") {
        return true;
    }
    let cat = emitter_category.trim().to_ascii_uppercase();
    cat.starts_with('C') || cat == "B7"
}

fn parse_opensky_wire(json: &str, now_unix: i64) -> Vec<RelayAircraftWire> {
    let Ok(root) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    let Some(states) = root.get("states").and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(states.len());
    for st in states {
        let Some(arr) = st.as_array() else { continue };
        if arr.len() < 14 {
            continue;
        }
        if let Some(cat) = arr.get(17).and_then(|v| v.as_u64()) {
            if cat >= 16 {
                continue;
            }
        }
        let Some(lon) = arr[5].as_f64() else { continue };
        let Some(lat) = arr[6].as_f64() else { continue };
        if !lat.is_finite() || !lon.is_finite() || lat.abs() > 90.0 || lon.abs() > 180.0 {
            continue;
        }
        let pos_unix = arr[3]
            .as_i64()
            .or_else(|| arr[4].as_i64())
            .unwrap_or(now_unix);
        if now_unix - pos_unix > 90 {
            continue;
        }
        let on_ground = arr[8].as_bool().unwrap_or(false);
        let alt_m = if on_ground {
            0.0
        } else {
            arr[13]
                .as_f64()
                .or_else(|| arr[7].as_f64())
                .unwrap_or(9500.0)
                .max(0.0)
        };
        let icao24 = arr[0].as_str().unwrap_or("").trim().to_ascii_uppercase();
        if icao24.is_empty() {
            continue;
        }
        out.push(RelayAircraftWire {
            h: icao24,
            c: arr[1].as_str().unwrap_or("").trim().to_string(),
            r: String::new(),
            t: String::new(),
            o: arr[2].as_str().unwrap_or("").to_string(),
            cat: String::new(),
            em: String::new(),
            m: false,
            la: lat,
            lo: lon,
            al: alt_m,
            v: arr[9].as_f64().unwrap_or(0.0),
            hd: arr[10].as_f64().unwrap_or(0.0),
            vr: arr[11].as_f64().unwrap_or(0.0),
            sq: arr.get(14).and_then(|v| v.as_str()).unwrap_or("").to_string(),
            g: on_ground,
            ts: pos_unix.clamp(now_unix - 90, now_unix),
            tr: 0.0,
            rl: 0.0,
            th: None,
            nh: None,
            na: None,
            qt: if arr.get(16).and_then(|v| v.as_u64()) == Some(2) { 2 } else { 3 },
            np: 8,
        });
    }
    out
}

fn parse_adsbv2_wire(json: &str, force_mil: bool, now_unix: i64) -> Vec<RelayAircraftWire> {
    let Ok(root) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    let Some(list) = root
        .get("ac")
        .or_else(|| root.get("aircraft"))
        .and_then(|v| v.as_array())
    else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(list.len());
    for ac in list {
        let Some(lat) = ac.get("lat").and_then(|v| v.as_f64()) else { continue };
        let Some(lon) = ac.get("lon").and_then(|v| v.as_f64()) else { continue };
        if !lat.is_finite() || !lon.is_finite() || lat.abs() > 90.0 || lon.abs() > 180.0 {
            continue;
        }
        let icao24 = ac
            .get("hex")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_ascii_uppercase();
        if icao24.is_empty() {
            continue;
        }
        let adsb_type = ac.get("type").and_then(|v| v.as_str()).unwrap_or("");
        let r = ac.get("r").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
        let t = ac
            .get("t")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_ascii_uppercase();
        let cat = ac.get("category").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
        if is_non_aircraft_emitter_wire(adsb_type, &t, &r, &cat) {
            continue;
        }
        let seen_pos = ac
            .get("seen_pos")
            .or_else(|| ac.get("seen"))
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0);
        if seen_pos > 90.0 {
            continue;
        }
        let alt_baro = ac.get("alt_baro");
        let alt_geom = ac.get("alt_geom");
        let on_ground = alt_baro
            .and_then(|v| v.as_str())
            .is_some_and(|s| s.eq_ignore_ascii_case("ground"))
            || alt_geom
                .and_then(|v| v.as_str())
                .is_some_and(|s| s.eq_ignore_ascii_case("ground"));
        let alt_ft = if let Some(g_ft) = alt_geom.and_then(|v| v.as_f64()) {
            g_ft
        } else if let Some(b_ft) = alt_baro.and_then(|v| v.as_f64()) {
            if b_ft < 18_000.0 {
                if let Some(qnh) = ac.get("nav_qnh").and_then(|v| v.as_f64()) {
                    if (900.0..=1080.0).contains(&qnh) {
                        b_ft + (qnh - 1013.25) * 27.3
                    } else {
                        b_ft
                    }
                } else {
                    b_ft
                }
            } else {
                b_ft
            }
        } else {
            0.0
        };
        let alt_m = if on_ground {
            0.0
        } else {
            (alt_ft * 0.3048).max(0.0)
        };
        let db_flags = ac.get("dbFlags").and_then(|v| v.as_u64()).unwrap_or(0);
        let o = ac
            .get("ownOp")
            .or_else(|| ac.get("desc"))
            .and_then(|v| v.as_str())
            .unwrap_or(&t)
            .to_string();
        let v_mps = ac.get("gs").and_then(|v| v.as_f64()).unwrap_or(0.0) * 0.514_444;
        let th = ac.get("true_heading").and_then(|v| v.as_f64());
        let hd = ac
            .get("track")
            .and_then(|v| v.as_f64())
            .or(th)
            .or_else(|| ac.get("mag_heading").and_then(|v| v.as_f64()))
            .unwrap_or(0.0);
        let rl = ac.get("roll").and_then(|v| v.as_f64()).unwrap_or(0.0);
        let tas_mps = ac
            .get("tas")
            .and_then(|v| v.as_f64())
            .map(|kt| kt * 0.514_444)
            .unwrap_or(v_mps);
        let tr = ac
            .get("track_rate")
            .and_then(|v| v.as_f64())
            .unwrap_or_else(|| {
                if rl.abs() > 1.0 && tas_mps > 25.0 {
                    (9.80665 * rl.to_radians().tan() / tas_mps).to_degrees()
                } else {
                    0.0
                }
            });
        let nh = ac.get("nav_heading").and_then(|v| v.as_f64());
        let na = ac
            .get("nav_altitude_mcp")
            .or_else(|| ac.get("nav_altitude_fms"))
            .and_then(|v| v.as_f64())
            .map(|ft| (ft * 0.3048).clamp(0.0, 22_000.0));
        let qt = match adsb_type.trim().to_ascii_lowercase().as_str() {
            "adsb_icao" | "adsb_other" => 4,
            "adsr_icao" | "tisb_icao" | "adsr_other" => 3,
            "mlat" => 2,
            _ => 1,
        };
        let np = ac.get("nac_p").and_then(|v| v.as_u64()).unwrap_or(8).min(11) as u8;
        out.push(RelayAircraftWire {
            h: icao24,
            c: ac.get("flight").and_then(|v| v.as_str()).unwrap_or("").trim().to_string(),
            r,
            t,
            o,
            cat,
            em: ac
                .get("emergency")
                .and_then(|v| v.as_str())
                .filter(|s| !s.eq_ignore_ascii_case("none"))
                .unwrap_or("")
                .to_string(),
            m: force_mil || (db_flags & 1) != 0,
            la: lat,
            lo: lon,
            al: alt_m,
            v: v_mps,
            hd,
            vr: ac
                .get("geom_rate")
                .or_else(|| ac.get("baro_rate"))
                .and_then(|v| v.as_f64())
                .unwrap_or(0.0)
                * 0.005_08,
            sq: ac.get("squawk").and_then(|v| v.as_str()).unwrap_or("").to_string(),
            g: on_ground,
            ts: now_unix - seen_pos.clamp(0.0, 90.0).round() as i64,
            tr,
            rl,
            th,
            nh,
            na,
            qt,
            np,
        });
    }
    out
}

fn load_disk_satellites(cache_dir: &Path) -> Option<GlobalSatellitesSnapshot> {
    let p = cache_dir.join("satellites_all.json");
    let bytes = fs::read(&p).ok()?;
    let els: Vec<sgp4::Elements> = serde_json::from_slice(&bytes).ok()?;
    if els.is_empty() {
        return None;
    }
    let count = els.len();
    Some(GlobalSatellitesSnapshot {
        json_bytes: Arc::new(bytes),
        count,
        source: "DISK-CACHE".to_string(),
        updated_unix: Utc::now().timestamp(),
    })
}

/// Refreshes global SGP4 orbital elements every 2 hours from IvanStanojevic + SatNOGS + CelesTrak,
/// deduplicated by NORAD ID and cached on NVMe so clients load 600+ satellites in ONE tiny request.
async fn run_global_satellites_collector(state: AppState) {
    loop {
        let mut by_norad: HashMap<u64, sgp4::Elements> = HashMap::new();
        let mut sources: Vec<&'static str> = Vec::new();

        // 1. Ivan Stanojevic TLE API (fast, reliable, zero key)
        for page in [1u32, 2u32] {
            let url = format!("https://tle.ivanstanojevic.me/api/tle/?page={page}&page-size=100");
            if let Ok(resp) = state.client.get(&url).timeout(Duration::from_secs(10)).send().await {
                if resp.status().is_success() {
                    if let Ok(body) = resp.text().await {
                        if let Ok(v) = serde_json::from_str::<Value>(&body) {
                            if let Some(arr) = v.get("member").and_then(|m| m.as_array()) {
                                for item in arr {
                                    let name = item.get("name").and_then(|s| s.as_str()).map(|s| s.trim().to_string());
                                    let l1 = item.get("line1").and_then(|s| s.as_str()).unwrap_or("");
                                    let l2 = item.get("line2").and_then(|s| s.as_str()).unwrap_or("");
                                    if let Ok(el) = sgp4::Elements::from_tle(name, l1.as_bytes(), l2.as_bytes()) {
                                        by_norad.insert(el.norad_id, el);
                                    }
                                }
                                if !sources.contains(&"IVANSTANOJEVIC") {
                                    sources.push("IVANSTANOJEVIC");
                                }
                            }
                        }
                    }
                }
            }
        }

        // 2. SatNOGS DB TLEs
        if let Ok(resp) = state
            .client
            .get("https://db.satnogs.org/api/tle/?format=json")
            .timeout(Duration::from_secs(12))
            .send()
            .await
        {
            if resp.status().is_success() {
                if let Ok(body) = resp.text().await {
                    if let Ok(arr) = serde_json::from_str::<Vec<Value>>(&body) {
                        let mut added = 0usize;
                        for item in arr {
                            if added >= 500 {
                                break;
                            }
                            let name = item.get("tle0").and_then(|s| s.as_str()).map(|s| s.trim_start_matches("0 ").trim().to_string());
                            let l1 = item.get("tle1").and_then(|s| s.as_str()).unwrap_or("");
                            let l2 = item.get("tle2").and_then(|s| s.as_str()).unwrap_or("");
                            if let Ok(el) = sgp4::Elements::from_tle(name, l1.as_bytes(), l2.as_bytes()) {
                                by_norad.entry(el.norad_id).or_insert(el);
                                added += 1;
                            }
                        }
                        if added > 0 {
                            sources.push("SATNOGS");
                        }
                    }
                }
            }
        }

        // 3. CelesTrak GP/OMM (polite 2h cadence, stops cleanly if rate-limited)
        for group in ["stations", "visual", "weather", "gps-ops", "galileo"] {
            let url = format!("https://celestrak.org/NORAD/elements/gp.php?GROUP={group}&FORMAT=json");
            match state
                .client
                .get(&url)
                .header("Accept", "application/json")
                .timeout(Duration::from_secs(8))
                .send()
                .await
            {
                Ok(resp) if resp.status().is_success() => {
                    if let Ok(body) = resp.text().await {
                        if let Ok(els) = serde_json::from_str::<Vec<sgp4::Elements>>(&body) {
                            for el in els {
                                by_norad.insert(el.norad_id, el);
                            }
                            if !sources.contains(&"CELESTRAK") {
                                sources.push("CELESTRAK");
                            }
                        }
                    }
                }
                Ok(resp) if matches!(resp.status().as_u16(), 403 | 429) => break,
                _ => break,
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }

        if by_norad.len() >= 25 {
            let els: Vec<sgp4::Elements> = by_norad.into_values().collect();
            let count = els.len();
            if let Ok(bytes) = serde_json::to_vec(&els) {
                let disk_path = state.cache_dir.join("satellites_all.json");
                let _ = fs::write(&disk_path, &bytes);
                let src = sources.join("+");
                println!("[terra-relay] Updated global satellite catalog: {count} objects ({src})");
                let mut snap = state.global_satellites.write().await;
                snap.count = count;
                snap.source = src;
                snap.updated_unix = Utc::now().timestamp();
                snap.json_bytes = Arc::new(bytes);
            }
        }

        tokio::time::sleep(TTL_SATELLITES).await;
    }
}

// ============================================================================
// HTTP Server, Compression & Tile Handler
// ============================================================================

fn find_http_head_end(buf: &[u8]) -> Option<usize> {
    if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
        return Some(pos + 4);
    }
    if let Some(pos) = buf.windows(2).position(|w| w == b"\n\n") {
        return Some(pos + 2);
    }
    None
}

async fn read_http_head_buffered(
    stream: &TcpStream,
    read_buf: &mut Vec<u8>,
    timeout: Duration,
) -> Result<Option<String>, String> {
    if let Some(end) = find_http_head_end(read_buf) {
        let head: Vec<u8> = read_buf.drain(..end).collect();
        return String::from_utf8(head)
            .map(Some)
            .map_err(|_| "Request head is not valid UTF-8".into());
    }

    let mut tmp = [0u8; 2048];
    let deadline = Instant::now() + timeout;

    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            if read_buf.is_empty() {
                // Clean keep-alive idle timeout between requests
                return Ok(None);
            }
            return Err("Timed out reading HTTP request".into());
        }

        let readable = tokio::time::timeout(remaining, stream.readable()).await;
        match readable {
            Err(_) => {
                if read_buf.is_empty() {
                    return Ok(None);
                }
                return Err("Timed out waiting for readable socket".into());
            }
            Ok(Err(e)) => return Err(format!("Socket readable error: {e}")),
            Ok(Ok(())) => {}
        }

        match stream.try_read(&mut tmp) {
            Ok(0) => {
                if read_buf.is_empty() {
                    return Ok(None);
                }
                let head = std::mem::take(read_buf);
                return String::from_utf8(head)
                    .map(Some)
                    .map_err(|_| "Request head is not valid UTF-8".into());
            }
            Ok(n) => {
                read_buf.extend_from_slice(&tmp[..n]);
                if let Some(end) = find_http_head_end(read_buf) {
                    let head: Vec<u8> = read_buf.drain(..end).collect();
                    return String::from_utf8(head)
                        .map(Some)
                        .map_err(|_| "Request head is not valid UTF-8".into());
                }
                if read_buf.len() >= MAX_REQUEST_BYTES {
                    return Err("Request headers exceed maximum allowed size".into());
                }
            }
            Err(ref e) if e.kind() == ErrorKind::WouldBlock => continue,
            Err(e) => return Err(format!("Socket read error: {e}")),
        }
    }
}

fn client_wants_keep_alive(raw_head: &str) -> bool {
    let request_line = raw_head.lines().next().unwrap_or_default();
    let is_http_10 = request_line.ends_with("HTTP/1.0");
    let mut conn_close = false;
    let mut conn_keep = false;
    for line in raw_head.lines().skip(1) {
        if let Some((k, v)) = line.split_once(':') {
            if k.trim().eq_ignore_ascii_case("connection") {
                let low = v.to_ascii_lowercase();
                if low.contains("close") {
                    conn_close = true;
                }
                if low.contains("keep-alive") {
                    conn_keep = true;
                }
            }
        }
    }
    if is_http_10 {
        conn_keep && !conn_close
    } else {
        !conn_close
    }
}

async fn write_all(stream: &TcpStream, data: &[u8]) -> Result<(), String> {
    let mut written = 0;
    while written < data.len() {
        stream
            .writable()
            .await
            .map_err(|e| format!("Socket writable error: {e}"))?;

        match stream.try_write(&data[written..]) {
            Ok(0) => return Err("Peer closed connection while writing response".into()),
            Ok(n) => written += n,
            Err(ref e) if e.kind() == ErrorKind::WouldBlock => continue,
            Err(e) => return Err(format!("Socket write error: {e}")),
        }
    }
    Ok(())
}

fn client_accepts_gzip(raw_head: &str) -> bool {
    raw_head.lines().skip(1).any(|line| {
        if let Some((k, v)) = line.split_once(':') {
            k.trim().eq_ignore_ascii_case("accept-encoding")
                && v.to_ascii_lowercase().contains("gzip")
        } else {
            false
        }
    })
}

fn gzip_bytes(data: &[u8]) -> Option<Vec<u8>> {
    let mut enc = GzEncoder::new(Vec::with_capacity(data.len() / 2), Compression::fast());
    enc.write_all(data).ok()?;
    enc.finish().ok()
}

async fn send_response(
    stream: &TcpStream,
    status: u16,
    reason: &str,
    content_type: &str,
    cache_status: Option<&str>,
    extra_headers: &[(&str, &str)],
    accept_gzip: bool,
    body: &[u8],
) -> Result<(), String> {
    let mut gzipped_buf: Option<Vec<u8>> = None;
    let already_gz = body.len() >= 2 && body[0] == 0x1F && body[1] == 0x8B;
    if accept_gzip && !already_gz && body.len() > 1024 {
        if let Some(gz) = gzip_bytes(body) {
            if gz.len() + 32 < body.len() {
                gzipped_buf = Some(gz);
            }
        }
    }
    let wire_body = gzipped_buf.as_deref().unwrap_or(body);

    let mut hdrs = String::with_capacity(512);
    hdrs.push_str(&format!("HTTP/1.1 {status} {reason}\r\n"));
    hdrs.push_str(&format!("Content-Type: {content_type}\r\n"));
    hdrs.push_str(&format!("Content-Length: {}\r\n", wire_body.len()));
    if gzipped_buf.is_some() {
        hdrs.push_str("Content-Encoding: gzip\r\n");
    }
    hdrs.push_str("Access-Control-Allow-Origin: *\r\n");
    hdrs.push_str("Access-Control-Allow-Methods: GET, POST, OPTIONS\r\n");
    hdrs.push_str("Access-Control-Allow-Headers: Content-Type, Accept\r\n");
    hdrs.push_str("Access-Control-Expose-Headers: X-Terra-Cache, X-Terra-Source, X-Terra-Attribution\r\n");
    if let Some(tag) = cache_status {
        hdrs.push_str(&format!("X-Terra-Cache: {tag}\r\n"));
    }
    for (k, v) in extra_headers {
        hdrs.push_str(&format!("{k}: {v}\r\n"));
    }
    if !extra_headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("cache-control")) {
        hdrs.push_str("Cache-Control: no-store\r\n");
    }
    hdrs.push_str("Connection: keep-alive\r\nKeep-Alive: timeout=15, max=256\r\n\r\n");

    write_all(stream, hdrs.as_bytes()).await?;
    if !wire_body.is_empty() {
        write_all(stream, wire_body).await?;
    }
    Ok(())
}

async fn send_json_error(
    stream: &TcpStream,
    status: u16,
    reason: &str,
    message: &str,
) -> Result<(), String> {
    let escaped = message
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', " ")
        .replace('\r', " ");
    let body = format!("{{\"error\":\"{escaped}\"}}");
    send_response(
        stream,
        status,
        reason,
        "application/json; charset=utf-8",
        None,
        &[],
        false,
        body.as_bytes(),
    )
    .await
}

fn parse_tile_path(path: &str) -> Option<(u8, u32, u32)> {
    let rest = path.strip_prefix("/api/tiles/")?;
    let trimmed = rest.strip_suffix(".pbf").or_else(|| rest.strip_suffix(".mvt"))?;
    let mut parts = trimmed.split('/');
    let z: u8 = parts.next()?.parse().ok()?;
    let x: u32 = parts.next()?.parse().ok()?;
    let y: u32 = parts.next()?.parse().ok()?;
    if parts.next().is_some() || z > 16 {
        return None;
    }
    let max_coord = 1u32 << z;
    if x >= max_coord || y >= max_coord {
        return None;
    }
    Some((z, x, y))
}

async fn resolve_ofm_template(state: &AppState) -> Option<String> {
    {
        let guard = state.ofm_template.read().await;
        if let Some((ts, ref tmpl)) = *guard {
            if ts.elapsed() < Duration::from_secs(6 * 3600) {
                return Some(tmpl.clone());
            }
        }
    }
    if let Ok(resp) = state
        .client
        .get("https://tiles.openfreemap.org/planet")
        .timeout(Duration::from_secs(6))
        .send()
        .await
    {
        if resp.status().is_success() {
            if let Ok(val) = resp.json::<Value>().await {
                if let Some(u) = val
                    .get("tiles")
                    .and_then(|v| v.as_array())
                    .and_then(|a| a.first())
                    .and_then(|v| v.as_str())
                {
                    let resolved = u.to_string();
                    *state.ofm_template.write().await = Some((Instant::now(), resolved.clone()));
                    return Some(resolved);
                }
            }
        }
    }
    // Fall back to last previously resolved template if discovery temporarily fails
    state.ofm_template.read().await.as_ref().map(|(_, t)| t.clone())
}

async fn handle_tile_request(
    stream: &TcpStream,
    state: &AppState,
    z: u8,
    x: u32,
    y: u32,
    query: &str,
    accept_gzip: bool,
) -> Result<(), String> {
    let params = parse_query_params(query);
    let source_pref = params
        .get("source")
        .map(|s| s.trim().to_ascii_lowercase())
        .unwrap_or_default();

    let use_pmtiles = source_pref != "openfreemap";
    if use_pmtiles {
        let pm_opt = state.pmtiles.read().await.clone();
        if let Some(pm) = pm_opt {
            let res =
                tokio::task::spawn_blocking(move || pm.get_tile_for_wire(z, x, y, accept_gzip))
                    .await;
            match res {
                Ok(Ok(Some((bytes, is_precompressed_gz)))) => {
                    if is_precompressed_gz {
                        return send_response(
                            stream,
                            200,
                            "OK",
                            "application/vnd.mapbox-vector-tile",
                            Some("HIT-NVME-ZERO-COPY"),
                            &[
                                ("Content-Encoding", "gzip"),
                                ("X-Terra-Tile-Source", "LOCAL-PMTILES"),
                                ("Cache-Control", "public, max-age=86400"),
                            ],
                            false,
                            &bytes,
                        )
                        .await;
                    }
                    return send_response(
                        stream,
                        200,
                        "OK",
                        "application/vnd.mapbox-vector-tile",
                        Some("HIT-NVME"),
                        &[
                            ("X-Terra-Tile-Source", "LOCAL-PMTILES"),
                            ("Cache-Control", "public, max-age=86400"),
                        ],
                        accept_gzip,
                        &bytes,
                    )
                    .await;
                }
                Ok(Ok(None)) => {
                    return send_response(
                        stream,
                        204,
                        "No Content",
                        "application/vnd.mapbox-vector-tile",
                        Some("EMPTY"),
                        &[("X-Terra-Tile-Source", "LOCAL-PMTILES")],
                        false,
                        b"",
                    )
                    .await;
                }
                Ok(Err(e)) => {
                    eprintln!("[terra-relay] PMTiles read error z={z} x={x} y={y}: {e}");
                }
                Err(e) => {
                    eprintln!("[terra-relay] PMTiles join error: {e}");
                }
            }
        } else if source_pref == "pmtiles" {
            return send_json_error(
                stream,
                503,
                "Service Unavailable",
                "Local planet.pmtiles archive is still downloading on server",
            )
            .await;
        }
    }

    // OpenFreeMap + persistent NVMe disk cache (`/data/cache/vcache_ofm/{z}_{x}_{y}.pbf`)
    let cache_file = state
        .cache_dir
        .join("vcache_ofm")
        .join(format!("{z}_{x}_{y}.pbf"));
    if let Ok(bytes) = fs::read(&cache_file) {
        if !bytes.is_empty() {
            return send_response(
                stream,
                200,
                "OK",
                "application/vnd.mapbox-vector-tile",
                Some("HIT-DISK"),
                &[
                    ("X-Terra-Tile-Source", "OPENFREEMAP-CACHE"),
                    ("Cache-Control", "public, max-age=86400"),
                ],
                accept_gzip,
                &bytes,
            )
            .await;
        }
    }

    let Some(tmpl) = resolve_ofm_template(state).await else {
        return send_json_error(
            stream,
            502,
            "Bad Gateway",
            "OpenFreeMap tile template discovery failed",
        )
        .await;
    };
    let url = tmpl
        .replace("{z}", &z.to_string())
        .replace("{x}", &x.to_string())
        .replace("{y}", &y.to_string());
    match state
        .client
        .get(&url)
        .timeout(Duration::from_secs(8))
        .send()
        .await
    {
        Ok(resp) if resp.status().as_u16() == 204 || resp.status().as_u16() == 404 => {
            send_response(
                stream,
                204,
                "No Content",
                "application/vnd.mapbox-vector-tile",
                Some("EMPTY"),
                &[("X-Terra-Tile-Source", "OPENFREEMAP")],
                false,
                b"",
            )
            .await
        }
        Ok(resp) if resp.status().is_success() => match resp.bytes().await {
            Ok(bytes) => {
                let raw = bytes.to_vec();
                let _ = fs::write(&cache_file, &raw);
                send_response(
                    stream,
                    200,
                    "OK",
                    "application/vnd.mapbox-vector-tile",
                    Some("MISS-CACHED"),
                    &[
                        ("X-Terra-Tile-Source", "OPENFREEMAP-CACHE"),
                        ("Cache-Control", "public, max-age=86400"),
                    ],
                    accept_gzip,
                    &raw,
                )
                .await
            }
            Err(e) => send_json_error(stream, 502, "Bad Gateway", &format!("Tile read err: {e}")).await,
        },
        Ok(resp) => {
            send_json_error(
                stream,
                502,
                "Bad Gateway",
                &format!("OpenFreeMap returned HTTP {}", resp.status()),
            )
            .await
        }
        Err(e) => send_json_error(stream, 502, "Bad Gateway", &format!("OpenFreeMap err: {e}")).await,
    }
}

async fn handle_connection(stream: TcpStream, state: AppState) -> Result<(), String> {
    let _ = stream.set_nodelay(true);
    let mut read_buf = Vec::with_capacity(2048);

    for req_idx in 0..256u32 {
        let timeout = if req_idx == 0 {
            REQUEST_READ_TIMEOUT
        } else {
            Duration::from_secs(15)
        };
        let Some(raw) = read_http_head_buffered(&stream, &mut read_buf, timeout).await? else {
            return Ok(());
        };
        if raw.is_empty() {
            return Ok(());
        }
        let keep_alive = client_wants_keep_alive(&raw);
        let content_len = parse_content_length(&raw);
        if content_len > MAX_POST_BODY_BYTES {
            send_json_error(&stream, 413, "Payload Too Large", "Request body exceeds 64 KiB").await?;
            return Ok(());
        }
        let body = if content_len > 0 {
            read_http_body_buffered(&stream, &mut read_buf, content_len, Duration::from_secs(5)).await?
        } else {
            Vec::new()
        };
        handle_single_request(&stream, &state, &raw, &body).await?;
        if !keep_alive {
            return Ok(());
        }
    }
    Ok(())
}

fn parse_content_length(raw_head: &str) -> usize {
    for line in raw_head.lines().skip(1) {
        if let Some((k, v)) = line.split_once(':') {
            if k.trim().eq_ignore_ascii_case("content-length") {
                return v.trim().parse::<usize>().unwrap_or(0);
            }
        }
    }
    0
}

async fn read_http_body_buffered(
    stream: &TcpStream,
    read_buf: &mut Vec<u8>,
    content_len: usize,
    timeout: Duration,
) -> Result<Vec<u8>, String> {
    let deadline = Instant::now() + timeout;
    let mut tmp = [0u8; 2048];
    while read_buf.len() < content_len {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err("Timed out reading request body".into());
        }
        tokio::time::timeout(remaining, stream.readable())
            .await
            .map_err(|_| "Timed out waiting for request body".to_string())?
            .map_err(|e| format!("Socket readable error: {e}"))?;
        match stream.try_read(&mut tmp) {
            Ok(0) => break,
            Ok(n) => read_buf.extend_from_slice(&tmp[..n]),
            Err(ref e) if e.kind() == ErrorKind::WouldBlock => continue,
            Err(e) => return Err(format!("Socket read error: {e}")),
        }
    }
    let take = content_len.min(read_buf.len());
    Ok(read_buf.drain(..take).collect())
}

async fn handle_single_request(
    stream: &TcpStream,
    state: &AppState,
    raw: &str,
    req_body: &[u8],
) -> Result<(), String> {
    let accept_gzip = client_accepts_gzip(raw);

    let request_line = raw.lines().next().unwrap_or_default();
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or_default();
    let target = parts.next().unwrap_or_default();

    if method == "OPTIONS" {
        return send_response(
            stream,
            204,
            "No Content",
            "text/plain; charset=utf-8",
            None,
            &[],
            false,
            b"",
        )
        .await;
    }

    let (path, query) = match target.split_once('?') {
        Some((p, q)) => (p, q),
        None => (target, ""),
    };

    if method == "POST" {
        if path == "/api/aviation/routeset" {
            return handle_aviation_routeset(stream, state, req_body, accept_gzip).await;
        }
        if path == "/api/bio/birdweather" {
            return handle_bio_birdweather(stream, state, req_body, accept_gzip).await;
        }
        return send_json_error(
            stream,
            405,
            "Method Not Allowed",
            "POST is only supported on /api/aviation/routeset and /api/bio/birdweather",
        )
        .await;
    }

    if method != "GET" {
        return send_json_error(
            stream,
            405,
            "Method Not Allowed",
            "Only GET, POST, and OPTIONS are supported",
        )
        .await;
    }

    if path == "/api/system/status" {
        return handle_system_status(stream, state, accept_gzip).await;
    }

    if path.starts_with("/api/history/") {
        return handle_history_api(stream, state, path, query, accept_gzip).await;
    }

    if path == "/api/osint/gdelt" {
        return handle_gdelt_latest(stream, state, accept_gzip).await;
    }

    if path == "/api/earth/geonames-cities" {
        return handle_geonames_cities(stream, state, accept_gzip).await;
    }

    if path == "/api/news/bundle" {
        return handle_news_bundle(stream, state, accept_gzip).await;
    }

    if path == "/api/cameras" || path == "/api/cameras/image" {
        return handle_cameras(stream, state, path, query, accept_gzip).await;
    }

    if path == "/health" {
        let pm = state.pmtiles.read().await;
        let pm_ready = pm.is_some();
        let pm_size = pm.as_ref().map(|p| p.file_size).unwrap_or(0);
        let pm_leaf_cache_entries = pm.as_ref().map(|p| p.leaf_cache_len()).unwrap_or(0);
        drop(pm);
        let air = state.global_aircraft.read().await;
        let air_count = air.count;
        let air_src = air.source.clone();
        drop(air);
        let sat = state.global_satellites.read().await;
        let sat_count = sat.count;
        drop(sat);
        let ships_count = state.global_ships.read().await.ships.len();
        let trains_snap = state.global_trains.read().await;
        let trains_count = trains_snap.count;
        let trains_status_count = trains_snap.status_count;
        let trains_src = trains_snap.source.clone();
        drop(trains_snap);
        let ripe_ris_msg_rate = state.ripe_ris.read().await.msg_rate_per_min;
        let global_weather_ready = {
            let gw = state.global_weather.read().await;
            gw.gfs_wire_bytes.is_some() || gw.wx_bytes.is_some()
        };
        let light_count = state.lightning.lock().map(|g| g.len()).unwrap_or(0);
        let cache_count = state.cache.read().await.len();
        let av_db = state.aviation_db.read().await.clone();
        let airframes_count = av_db.airframes.len();
        let airports_count = av_db.airports.len();
        let routes_cached = state.routes_cache.read().await.len();
        let disk_cache_mb = state
            .disk_cache_bytes
            .load(std::sync::atomic::Ordering::Relaxed)
            / (1024 * 1024);

        let health = serde_json::json!({
            "status": "ok",
            "version": env!("CARGO_PKG_VERSION"),
            "pmtiles_ready": pm_ready,
            "pmtiles_path": state.pmtiles_path.display().to_string(),
            "pmtiles_size_bytes": pm_size,
            "pmtiles_leaf_cache_entries": pm_leaf_cache_entries,
            "static_airframes_count": airframes_count,
            "static_airports_count": airports_count,
            "routes_cached": routes_cached,
            "aircraft_count": air_count,
            "aircraft_source": air_src,
            "ships_count": ships_count,
            "trains_count": trains_count,
            "trains_status_count": trains_status_count,
            "trains_source": trains_src,
            "ripe_ris_msg_rate_per_min": ripe_ris_msg_rate,
            "satellites_count": sat_count,
            "global_weather_ready": global_weather_ready,
            "lightning_count": light_count,
            "cache_entries": cache_count,
            "disk_cache_mb": disk_cache_mb,
            "uptime_secs": state.started_at.elapsed().as_secs(),
        });
        let body = serde_json::to_vec(&health).unwrap_or_else(|_| br#"{"status":"ok"}"#.to_vec());
        return send_response(
            stream,
            200,
            "OK",
            "application/json; charset=utf-8",
            None,
            &[],
            accept_gzip,
            &body,
        )
        .await;
    }

    // Native PMTiles v3 + OpenFreeMap NVMe-cached vector tiles
    if let Some((z, x, y)) = parse_tile_path(path) {
        return handle_tile_request(stream, state, z, x, y, query, accept_gzip).await;
    }

    // Unified Active Global ADS-B Snapshot (instant RAM hit!)
    if path == "/api/aircraft/global" {
        let snap = state.global_aircraft.read().await;
        let bytes = Arc::clone(&snap.json_bytes);
        let src = snap.source.clone();
        drop(snap);
        return send_response(
            stream,
            200,
            "OK",
            "application/json; charset=utf-8",
            Some("COLLECTOR"),
            &[("X-Terra-Source", src.as_str())],
            accept_gzip,
            bytes.as_slice(),
        )
        .await;
    }

    // Local OpenSky + tar1090-db + OurAirports + shared 12h flight-plan route enrichment (<1 ms!)
    if path == "/api/aircraft/enrich" {
        return handle_aircraft_enrich(stream, state, query, accept_gzip).await;
    }

    // Multi-source quality-fused viewport point query (airplanes.live + opendata.adsb.fi v3 + adsb.one fallback)
    if path == "/api/aircraft/point" {
        return handle_aircraft_point(stream, state, query, accept_gzip).await;
    }

    // Unified 24/7 Active Global AIS Ships Snapshot (instant RAM hit!)
    if path == "/api/ships/global" {
        let guard = state.global_ships.read().await;
        let bytes = Arc::clone(&guard.json_bytes);
        let src = guard.source.clone();
        drop(guard);
        return send_response(
            &stream,
            200,
            "OK",
            "application/json; charset=utf-8",
            Some("COLLECTOR"),
            &[("X-Terra-Source", src.as_str())],
            accept_gzip,
            bytes.as_slice(),
        )
        .await;
    }

    // Active Global NOAA GFS 0.25°->1.0° High-Res Atmospheric Grid (binary gzip TGF1, ~180 KB, zero Open-Meteo quota!)
    if path == "/api/weather/gfs-grid" {
        let opt = state.global_weather.read().await.gfs_wire_bytes.clone();
        return match opt {
            Some(bytes) => {
                send_response(
                    &stream,
                    200,
                    "OK",
                    "application/octet-stream",
                    Some("COLLECTOR-GFS"),
                    &[],
                    false,
                    bytes.as_slice(),
                )
                .await
            }
            None => {
                send_json_error(
                    &stream,
                    503,
                    "Service Unavailable",
                    "NOAA GFS 0.25° global grid is warming up",
                )
                .await
            }
        };
    }

    // Active Global 24x12 Open-Meteo Weather & Air Quality Grid Snapshots (instant RAM/NVMe hit!)
    if path == "/api/weather/global-wx" {
        let opt = state.global_weather.read().await.wx_bytes.clone();
        return match opt {
            Some(bytes) => {
                send_response(
                    &stream,
                    200,
                    "OK",
                    "application/json; charset=utf-8",
                    Some("COLLECTOR"),
                    &[],
                    accept_gzip,
                    bytes.as_slice(),
                )
                .await
            }
            None => {
                send_json_error(
                    &stream,
                    503,
                    "Service Unavailable",
                    "Global weather grid is warming up",
                )
                .await
            }
        };
    }
    if path == "/api/weather/global-aq" {
        let opt = state.global_weather.read().await.aq_bytes.clone();
        return match opt {
            Some(bytes) => {
                send_response(
                    &stream,
                    200,
                    "OK",
                    "application/json; charset=utf-8",
                    Some("COLLECTOR"),
                    &[],
                    accept_gzip,
                    bytes.as_slice(),
                )
                .await
            }
            None => {
                send_json_error(
                    &stream,
                    503,
                    "Service Unavailable",
                    "Global AQ grid is warming up",
                )
                .await
            }
        };
    }

    // NVMe-cached Open Satellite Imagery Tiles (`/api/sat/{layer}/{z}/{x}/{y}`, NASA GIBS + EOX Sentinel-2 + USGS/IGN/Swisstopo)
    if let Some(rest) = path.strip_prefix("/api/sat/") {
        return handle_sat_tile(&stream, &state, rest).await;
    }

    // NVMe-cached RainViewer Doppler Radar & NASA GIBS Satellite PNG tiles
    if path == "/api/weather/rainviewer-tile" {
        return handle_rainviewer_tile(&stream, &state, query).await;
    }
    if path == "/api/weather/gibs-tile" {
        return handle_gibs_tile(&stream, &state, query).await;
    }

    // Active Global Rail Snapshot (instant RAM hit!)
    if path == "/api/trains/global" {
        let snap = state.global_trains.read().await;
        let bytes = Arc::clone(&snap.json_bytes);
        let src = snap.source.clone();
        drop(snap);
        record_route_stat(state, path, 30, true, false, false).await;
        return send_response(
            &stream,
            200,
            "OK",
            "application/json; charset=utf-8",
            Some("COLLECTOR"),
            &[("X-Terra-Source", src.as_str())],
            accept_gzip,
            bytes.as_slice(),
        )
        .await;
    }

    // Active RIPE RIS Live Filtered BGP Churn Snapshot (instant RAM hit!)
    if path == "/api/intel/ripe-ris" {
        let snap = state.ripe_ris.read().await;
        let bytes = Arc::clone(&snap.json_bytes);
        drop(snap);
        record_route_stat(state, path, 30, true, false, false).await;
        return send_response(
            &stream,
            200,
            "OK",
            "application/json; charset=utf-8",
            Some("COLLECTOR"),
            &[],
            accept_gzip,
            bytes.as_slice(),
        )
        .await;
    }

    // BirdWeather GraphQL live detections (GET or POST share 900s RAM cache)
    if path == "/api/bio/birdweather" {
        return handle_bio_birdweather(stream, state, &[], accept_gzip).await;
    }

    // Unified Active Global SGP4 Satellite Catalog (instant RAM hit!)
    if path == "/api/satellites/all" {
        let snap = state.global_satellites.read().await;
        let bytes = Arc::clone(&snap.json_bytes);
        let src = snap.source.clone();
        drop(snap);
        return send_response(
            &stream,
            200,
            "OK",
            "application/json; charset=utf-8",
            Some("COLLECTOR"),
            &[("X-Terra-Source", src.as_str())],
            accept_gzip,
            bytes.as_slice(),
        )
        .await;
    }

    if path == "/api/lightning/recent" {
        let strikes: Vec<LightningStrike> = {
            let mut guard = match state.lightning.lock() {
                Ok(g) => g,
                Err(poisoned) => poisoned.into_inner(),
            };
            prune_old_strikes(&mut guard);
            guard.iter().cloned().collect()
        };
        let payload = serde_json::to_vec(&LightningResponse { strikes: &strikes })
            .unwrap_or_else(|_| br#"{"strikes":[]}"#.to_vec());
        return send_response(
            &stream,
            200,
            "OK",
            "application/json; charset=utf-8",
            Some("LIVE"),
            &[],
            accept_gzip,
            &payload,
        )
        .await;
    }

    let spec = match resolve_upstream(path, query) {
        Ok(spec) => spec,
        Err((status, reason, msg)) => {
            return send_json_error(&stream, status, reason, &msg).await;
        }
    };

    // Fast path: fresh RAM cache hit
    {
        let hit = {
            let cache = state.cache.read().await;
            cache
                .get(&spec.cache_key)
                .filter(|e| e.is_fresh())
                .map(|e| (Arc::clone(&e.body), Arc::clone(&e.content_type)))
        };
        if let Some((body, content_type)) = hit {
            state
                .cache_hits
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            record_route_stat(state, path, spec.ttl.as_secs(), true, false, false).await;
            return send_response(
                &stream,
                200,
                "OK",
                content_type.as_str(),
                Some("HIT"),
                &[],
                accept_gzip,
                body.as_slice(),
            )
            .await;
        }
    }

    state
        .cache_misses
        .fetch_add(1, std::sync::atomic::Ordering::Relaxed);

    // Cache miss or expired: fetch upstream (with adsb.fi fallback for `/api/aircraft/point`)
    let mut req = state.client.get(&spec.url);
    for (name, value) in &spec.extra_headers {
        req = req.header(*name, *value);
    }

    let mut redirect_blocked = false;
    let fetched = match req.send().await {
        Ok(resp) if resp.status().is_success() => {
            if path == "/api/news/article" && !is_allowed_news_url(resp.url().as_str()) {
                redirect_blocked = true;
                None
            } else {
                resp.bytes().await.ok().map(|b| b.to_vec())
            }
        }
        _ => None,
    };

    if redirect_blocked {
        return send_json_error(
            &stream,
            403,
            "Forbidden",
            "Article redirect target host not in trusted news allowlist",
        )
        .await;
    }

    // Fallback to `opendata.adsb.fi` if `adsb.lol` missed/429'd a point query
    let fetched = match fetched {
        Some(b) => Some(b),
        None if path == "/api/aircraft/point" => {
            let params = parse_query_params(query);
            if let (Some(la), Some(lo), Some(d)) = (
                params.get("lat").and_then(|s| s.parse::<f64>().ok()),
                params.get("lon").and_then(|s| s.parse::<f64>().ok()),
                params.get("dist").and_then(|s| s.parse::<f64>().ok()),
            ) {
                let fi_url = format!(
                    "https://opendata.adsb.fi/api/v2/lat/{la:.2}/lon/{lo:.2}/dist/{:.0}",
                    d.clamp(10.0, 250.0)
                );
                match state.client.get(&fi_url).timeout(Duration::from_secs(7)).send().await {
                    Ok(resp) if resp.status().is_success() => resp.bytes().await.ok().map(|b| b.to_vec()),
                    _ => None,
                }
            } else {
                None
            }
        }
        None => None,
    };

    if let Some(bytes) = fetched {
        let body_arc = Arc::new(bytes);
        let ct_arc = Arc::new(spec.content_type.to_string());
        if spec.persist_disk {
            let fname = sanitize_cache_filename(&spec.cache_key);
            let _ = fs::write(state.cache_dir.join(fname), body_arc.as_slice());
        }
        insert_cache_bounded(
            state,
            spec.cache_key,
            CacheEntry {
                body: Arc::clone(&body_arc),
                content_type: Arc::clone(&ct_arc),
                fetched_at: Instant::now(),
                ttl: spec.ttl,
            },
        )
        .await;
        record_route_stat(state, path, spec.ttl.as_secs(), false, false, true).await;
        send_response(
            &stream,
            200,
            "OK",
            ct_arc.as_str(),
            Some("MISS"),
            &[],
            accept_gzip,
            body_arc.as_slice(),
        )
        .await
    } else {
        serve_stale_or_error(
            &stream,
            &state,
            path,
            spec.ttl.as_secs(),
            &spec.cache_key,
            spec.content_type,
            spec.persist_disk,
            accept_gzip,
            "Upstream request failed or returned non-2xx",
        )
        .await
    }
}

fn sanitize_cache_filename(key: &str) -> String {
    let clean: String = key
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .collect();
    format!("feed_{clean}.cache")
}

async fn serve_stale_or_error(
    stream: &TcpStream,
    state: &AppState,
    route: &str,
    ttl_s: u64,
    cache_key: &str,
    default_ct: &str,
    persist_disk: bool,
    accept_gzip: bool,
    err_msg: &str,
) -> Result<(), String> {
    let stale = {
        let cache = state.cache.read().await;
        cache
            .get(cache_key)
            .map(|e| (Arc::clone(&e.body), Arc::clone(&e.content_type)))
    };

    if let Some((body, content_type)) = stale {
        state
            .cache_stale_served
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        record_route_stat(state, route, ttl_s, false, true, false).await;
        eprintln!("[terra-relay] Serving STALE RAM cache for {cache_key}: {err_msg}");
        return send_response(
            stream,
            200,
            "OK",
            content_type.as_str(),
            Some("STALE"),
            &[],
            accept_gzip,
            body.as_slice(),
        )
        .await;
    }

    if persist_disk {
        let p = state.cache_dir.join(sanitize_cache_filename(cache_key));
        if let Ok(bytes) = fs::read(&p) {
            if !bytes.is_empty() {
                state
                    .cache_stale_served
                    .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                record_route_stat(state, route, ttl_s, false, true, false).await;
                eprintln!("[terra-relay] Serving STALE DISK cache for {cache_key}: {err_msg}");
                return send_response(
                    stream,
                    200,
                    "OK",
                    default_ct,
                    Some("STALE-DISK"),
                    &[],
                    accept_gzip,
                    &bytes,
                )
                .await;
            }
        }
    }

    eprintln!("[terra-relay] Upstream failure for {cache_key}: {err_msg}");
    send_json_error(stream, 502, "Bad Gateway", err_msg).await
}

fn parse_query_params(query: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for pair in query.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (k, v) = match pair.split_once('=') {
            Some((k, v)) => (k, v),
            None => (pair, ""),
        };
        map.insert(percent_decode(k), percent_decode(v));
    }
    map
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < bytes.len() => {
                if let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                    out.push((hi << 4) | lo);
                    i += 3;
                } else {
                    out.push(bytes[i]);
                    i += 1;
                }
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn is_valid_celestrak_group(group: &str) -> bool {
    !group.is_empty()
        && group.len() <= 48
        && group
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn is_valid_iso_date(date: &str) -> bool {
    let b = date.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
        return false;
    }
    if !b[0..4].iter().all(u8::is_ascii_digit)
        || !b[5..7].iter().all(u8::is_ascii_digit)
        || !b[8..10].iter().all(u8::is_ascii_digit)
    {
        return false;
    }
    let year: u32 = match date[0..4].parse() {
        Ok(v) => v,
        Err(_) => return false,
    };
    let month: u32 = match date[5..7].parse() {
        Ok(v) => v,
        Err(_) => return false,
    };
    let day: u32 = match date[8..10].parse() {
        Ok(v) => v,
        Err(_) => return false,
    };
    if !(2000..=2100).contains(&year) || !(1..=12).contains(&month) {
        return false;
    }
    let is_leap = (year % 4 == 0 && year % 100 != 0) || (year % 400 == 0);
    let max_day = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if is_leap => 29,
        2 => 28,
        _ => return false,
    };
    (1..=max_day).contains(&day)
}

fn prune_old_strikes(deque: &mut VecDeque<LightningStrike>) {
    while let Some(front) = deque.front() {
        if front.received_at.elapsed() > LIGHTNING_RETENTION {
            deque.pop_front();
        } else {
            break;
        }
    }
}

fn blitzortung_lzw_decode(input: &str) -> String {
    let units: Vec<u16> = input.encode_utf16().collect();
    if units.is_empty() {
        return String::new();
    }

    let mut dict: HashMap<u32, Vec<u16>> = HashMap::new();
    let mut curr_char: u16 = units[0];
    let mut old_phrase: Vec<u16> = vec![curr_char];
    let mut out: Vec<u16> = Vec::with_capacity(units.len().saturating_mul(2));
    out.push(curr_char);
    let mut next_code: u32 = 256;

    for &code_u16 in &units[1..] {
        let code = code_u16 as u32;
        let phrase: Vec<u16> = if code < 256 {
            vec![code_u16]
        } else if let Some(entry) = dict.get(&code) {
            entry.clone()
        } else if code == next_code {
            let mut p = old_phrase.clone();
            p.push(curr_char);
            p
        } else {
            break;
        };

        out.extend_from_slice(&phrase);
        if out.len() > 65_536 || next_code > 65_535 {
            break;
        }

        curr_char = phrase[0];
        let mut new_entry = old_phrase;
        new_entry.push(curr_char);
        dict.insert(next_code, new_entry);
        next_code += 1;
        old_phrase = phrase;
    }

    String::from_utf16_lossy(&out)
}

fn parse_blitzortung_strike(raw_frame: &str, next_id: &mut u64) -> Option<LightningStrike> {
    let decoded = blitzortung_lzw_decode(raw_frame);
    let val: serde_json::Value = serde_json::from_str(&decoded)
        .or_else(|_| serde_json::from_str(raw_frame))
        .ok()?;

    let lat = val.get("lat")?.as_f64()?;
    let lon = val.get("lon")?.as_f64()?;
    if !lat.is_finite()
        || !lon.is_finite()
        || !(-90.0..=90.0).contains(&lat)
        || !(-180.0..=180.0).contains(&lon)
    {
        return None;
    }

    let now_ms = Utc::now().timestamp_millis();
    let raw_time = val.get("time").and_then(|v| v.as_i64()).unwrap_or(now_ms);
    let time_ms = if raw_time > 1_000_000_000_000_000 {
        raw_time / 1_000_000
    } else if raw_time > 1_000_000_000_000 {
        raw_time
    } else if raw_time > 1_000_000_000 {
        raw_time * 1_000
    } else {
        now_ms
    };

    *next_id = next_id.wrapping_add(1);
    Some(LightningStrike {
        id: *next_id,
        lat,
        lon,
        time: time_ms,
        received_at: Instant::now(),
    })
}

async fn run_blitzortung_ws(
    store: Arc<Mutex<VecDeque<LightningStrike>>>,
    last_ok_unix: Arc<std::sync::atomic::AtomicI64>,
) {
    let mut url_idx: usize = 0;
    let mut backoff_secs: u64 = 5;
    let mut next_id: u64 = 0;

    loop {
        let ws_url = BLITZORTUNG_WS_URLS[url_idx % BLITZORTUNG_WS_URLS.len()];
        let connected_at = Instant::now();

        match tokio_tungstenite::connect_async(ws_url).await {
            Ok((mut ws, _)) => {
                if let Err(err) = ws.send(Message::Text(r#"{"a":111}"#.into())).await {
                    eprintln!("[terra-relay] Blitzortung handshake send failed ({ws_url}): {err}");
                } else {
                    println!("[terra-relay] Connected to Blitzortung lightning stream ({ws_url})");
                    let mut received_any = false;

                    while let Some(frame_res) = ws.next().await {
                        match frame_res {
                            Ok(Message::Text(text)) => {
                                if let Some(strike) =
                                    parse_blitzortung_strike(text.as_str(), &mut next_id)
                                {
                                    received_any = true;
                                    last_ok_unix.store(
                                        Utc::now().timestamp(),
                                        std::sync::atomic::Ordering::Relaxed,
                                    );
                                    let mut guard = match store.lock() {
                                        Ok(g) => g,
                                        Err(poisoned) => poisoned.into_inner(),
                                    };
                                    prune_old_strikes(&mut guard);
                                    while guard.len() >= LIGHTNING_MAX_STRIKES {
                                        guard.pop_front();
                                    }
                                    guard.push_back(strike);
                                }
                            }
                            Ok(Message::Binary(bin)) => {
                                if let Ok(text) = String::from_utf8(bin.to_vec()) {
                                    if let Some(strike) =
                                        parse_blitzortung_strike(&text, &mut next_id)
                                    {
                                        received_any = true;
                                        let mut guard = match store.lock() {
                                            Ok(g) => g,
                                            Err(poisoned) => poisoned.into_inner(),
                                        };
                                        prune_old_strikes(&mut guard);
                                        while guard.len() >= LIGHTNING_MAX_STRIKES {
                                            guard.pop_front();
                                        }
                                        guard.push_back(strike);
                                    }
                                }
                            }
                            Ok(Message::Ping(payload)) => {
                                let _ = ws.send(Message::Pong(payload)).await;
                            }
                            Ok(Message::Close(_)) => break,
                            Ok(_) => {}
                            Err(err) => {
                                eprintln!("[terra-relay] Blitzortung read error ({ws_url}): {err}");
                                break;
                            }
                        }
                    }

                    if received_any || connected_at.elapsed() >= Duration::from_secs(15) {
                        backoff_secs = 5;
                    }
                }
            }
            Err(err) => {
                eprintln!("[terra-relay] Blitzortung connect error ({ws_url}): {err}");
            }
        }

        url_idx = url_idx.wrapping_add(1);
        tokio::time::sleep(Duration::from_secs(backoff_secs)).await;
        backoff_secs = (backoff_secs * 2).min(30);
    }
}

fn resolve_upstream(path: &str, query: &str) -> Result<UpstreamSpec, (u16, &'static str, String)> {
    match path {
        "/api/satellites" => {
            let params = parse_query_params(query);
            let group = params
                .get("group")
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
                .unwrap_or("stations");
            if !is_valid_celestrak_group(group) {
                return Err((
                    400,
                    "Bad Request",
                    "Invalid 'group' parameter; use alphanumeric characters, '-', or '_'".into(),
                ));
            }
            let norm = group.to_ascii_lowercase();
            Ok(UpstreamSpec {
                cache_key: format!("satellites:{norm}"),
                url: format!(
                    "https://celestrak.org/NORAD/elements/gp.php?GROUP={norm}&FORMAT=json"
                ),
                ttl: TTL_SATELLITES,
                content_type: "application/json; charset=utf-8",
                extra_headers: vec![("Accept", "application/json")],
                persist_disk: true,
            })
        }
        "/api/aircraft/opensky" => Ok(UpstreamSpec {
            cache_key: "aircraft:opensky".into(),
            url: "https://opensky-network.org/api/states/all".into(),
            ttl: TTL_OPENSKY,
            content_type: "application/json; charset=utf-8",
            extra_headers: vec![("Accept", "application/json")],
            persist_disk: false,
        }),
        "/api/aircraft/adsblol-mil" => Ok(UpstreamSpec {
            cache_key: "aircraft:adsblol-mil".into(),
            url: "https://api.adsb.lol/v2/mil".into(),
            ttl: TTL_ADSBLOL,
            content_type: "application/json; charset=utf-8",
            extra_headers: vec![("Accept", "application/json")],
            persist_disk: false,
        }),
        "/api/aircraft/adsblol-ladd" => Ok(UpstreamSpec {
            cache_key: "aircraft:adsblol-ladd".into(),
            url: "https://api.adsb.lol/v2/ladd".into(),
            ttl: TTL_ADSBLOL,
            content_type: "application/json; charset=utf-8",
            extra_headers: vec![("Accept", "application/json")],
            persist_disk: false,
        }),
        "/api/aircraft/adsblol-pia" => Ok(UpstreamSpec {
            cache_key: "aircraft:adsblol-pia".into(),
            url: "https://api.adsb.lol/v2/pia".into(),
            ttl: TTL_ADSBLOL,
            content_type: "application/json; charset=utf-8",
            extra_headers: vec![("Accept", "application/json")],
            persist_disk: false,
        }),
        "/api/aircraft/point" => {
            let params = parse_query_params(query);
            let lat: f64 = params
                .get("lat")
                .ok_or_else(|| (400, "Bad Request", "Missing 'lat' query parameter".into()))?
                .parse()
                .map_err(|_| (400, "Bad Request", "Invalid 'lat' query parameter".into()))?;
            let lon: f64 = params
                .get("lon")
                .ok_or_else(|| (400, "Bad Request", "Missing 'lon' query parameter".into()))?
                .parse()
                .map_err(|_| (400, "Bad Request", "Invalid 'lon' query parameter".into()))?;
            let dist: f64 = params
                .get("dist")
                .ok_or_else(|| (400, "Bad Request", "Missing 'dist' query parameter".into()))?
                .parse()
                .map_err(|_| (400, "Bad Request", "Invalid 'dist' query parameter".into()))?;

            if !lat.is_finite() || !(-90.0..=90.0).contains(&lat) {
                return Err((400, "Bad Request", "'lat' must be within [-90, 90]".into()));
            }
            if !lon.is_finite() || !(-180.0..=180.0).contains(&lon) {
                return Err((400, "Bad Request", "'lon' must be within [-180, 180]".into()));
            }
            if !dist.is_finite() || dist <= 0.0 || dist > 250.0 {
                return Err((400, "Bad Request", "'dist' must be within (0, 250] NM".into()));
            }

            // Snap to 0.5° grid cell so neighboring clients share one cache entry!
            let qlat = (lat * 2.0).round() * 0.5;
            let qlon = (lon * 2.0).round() * 0.5;
            let cache_key = format!("aircraft:point:{qlat:.1}:{qlon:.1}:{dist:.0}");
            Ok(UpstreamSpec {
                cache_key,
                url: format!("https://api.adsb.lol/v2/point/{qlat:.2}/{qlon:.2}/{dist:.0}"),
                ttl: Duration::from_secs(30),
                content_type: "application/json; charset=utf-8",
                extra_headers: vec![("Accept", "application/json")],
                persist_disk: false,
            })
        }
        "/api/ships/digitraffic" => Ok(UpstreamSpec {
            cache_key: "ships:digitraffic".into(),
            url: "https://meri.digitraffic.fi/api/ais/v1/locations".into(),
            ttl: TTL_DIGITRAFFIC,
            content_type: "application/json; charset=utf-8",
            extra_headers: vec![
                ("Digitraffic-User", "TERRA-MCTL/0.2"),
                ("Accept", "application/json"),
            ],
            persist_disk: false,
        }),
        "/api/ships/digitraffic-meta" => Ok(UpstreamSpec {
            cache_key: "ships:digitraffic-meta".into(),
            url: "https://meri.digitraffic.fi/api/ais/v1/vessels".into(),
            ttl: Duration::from_secs(600),
            content_type: "application/json; charset=utf-8",
            extra_headers: vec![
                ("Digitraffic-User", "TERRA-MCTL/0.2"),
                ("Accept", "application/json"),
            ],
            persist_disk: true,
        }),
        "/api/ocean/ndbc-obs" => Ok(UpstreamSpec {
            cache_key: "ocean:ndbc-obs".into(),
            url: "https://www.ndbc.noaa.gov/data/latest_obs/latest_obs.txt".into(),
            ttl: TTL_NDBC_OBS,
            content_type: "text/plain; charset=utf-8",
            extra_headers: vec![("Accept", "text/plain")],
            persist_disk: true,
        }),
        "/api/ocean/ndbc-stations" => Ok(UpstreamSpec {
            cache_key: "ocean:ndbc-stations".into(),
            url: "https://www.ndbc.noaa.gov/activestations.xml".into(),
            ttl: TTL_NDBC_STATIONS,
            content_type: "application/xml; charset=utf-8",
            extra_headers: vec![("Accept", "application/xml, text/xml")],
            persist_disk: true,
        }),
        "/api/ocean/tsunami-ntwc" => Ok(UpstreamSpec {
            cache_key: "ocean:tsunami-ntwc".into(),
            url: "https://www.tsunami.gov/events/xml/PAAQAtom.xml".into(),
            ttl: TTL_TSUNAMI,
            content_type: "application/xml; charset=utf-8",
            extra_headers: vec![("Accept", "application/atom+xml, application/xml, text/xml")],
            persist_disk: false,
        }),
        "/api/ocean/tsunami-ptwc" => Ok(UpstreamSpec {
            cache_key: "ocean:tsunami-ptwc".into(),
            url: "https://www.tsunami.gov/events/xml/PHEBAtom.xml".into(),
            ttl: TTL_TSUNAMI,
            content_type: "application/xml; charset=utf-8",
            extra_headers: vec![("Accept", "application/atom+xml, application/xml, text/xml")],
            persist_disk: false,
        }),
        "/api/ew/gpsjam-manifest" | "/api/events/gpsjam-manifest" => Ok(UpstreamSpec {
            cache_key: "ew:gpsjam-manifest".into(),
            url: "https://gpsjam.org/data/manifest.csv".into(),
            ttl: TTL_GPSJAM,
            content_type: "text/csv; charset=utf-8",
            extra_headers: vec![("Accept", "text/csv, text/plain")],
            persist_disk: true,
        }),
        "/api/ew/gpsjam" | "/api/events/gpsjam-day" => {
            let params = parse_query_params(query);
            let date = params
                .get("date")
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
                .ok_or_else(|| {
                    (
                        400,
                        "Bad Request",
                        "Missing 'date' query parameter (YYYY-MM-DD)".into(),
                    )
                })?;
            if !is_valid_iso_date(date) {
                return Err((
                    400,
                    "Bad Request",
                    "Invalid 'date' parameter; expected YYYY-MM-DD".into(),
                ));
            }
            Ok(UpstreamSpec {
                cache_key: format!("ew:gpsjam:{date}"),
                url: format!("https://gpsjam.org/data/{date}-h3_4.csv"),
                ttl: TTL_GPSJAM,
                content_type: "text/csv; charset=utf-8",
                extra_headers: vec![("Accept", "text/csv, text/plain")],
                persist_disk: true,
            })
        }
        "/api/weather/nhc" => Ok(UpstreamSpec {
            cache_key: "weather:nhc".into(),
            url: "https://www.nhc.noaa.gov/CurrentStorms.json".into(),
            ttl: TTL_NHC,
            content_type: "application/json; charset=utf-8",
            extra_headers: vec![("Accept", "application/json")],
            persist_disk: false,
        }),
        "/api/weather/metar" => Ok(UpstreamSpec {
            cache_key: "weather:metar".into(),
            url: format!(
                "https://aviationweather.gov/api/data/metar?ids={}&format=json",
                weather::GLOBAL_METAR_STATIONS
            ),
            ttl: TTL_NHC,
            content_type: "application/json; charset=utf-8",
            extra_headers: vec![("Accept", "application/json")],
            persist_disk: true,
        }),
        "/api/weather/metar-cache" => Ok(UpstreamSpec {
            cache_key: "weather:metar_cache_gz".into(),
            url: "https://aviationweather.gov/data/cache/metars.cache.csv.gz".into(),
            ttl: Duration::from_secs(300),
            content_type: "application/gzip",
            extra_headers: vec![("Accept", "*/*")],
            persist_disk: true,
        }),
        "/api/weather/iem-radar" => {
            let params = parse_query_params(query);
            let z: u32 = params.get("z").and_then(|s| s.parse().ok()).unwrap_or(5).clamp(2, 10);
            let max_tile = (1u32 << z).saturating_sub(1);
            let x: u32 = params.get("x").and_then(|s| s.parse().ok()).unwrap_or(0).min(max_tile);
            let y: u32 = params.get("y").and_then(|s| s.parse().ok()).unwrap_or(0).min(max_tile);
            Ok(UpstreamSpec {
                cache_key: format!("weather:iem_n0q:{z}:{x}:{y}"),
                url: format!("https://mesonet.agron.iastate.edu/cache/tile.py/1.0.0/nexrad-n0q-900913/{z}/{x}/{y}.png"),
                ttl: Duration::from_secs(300),
                content_type: "image/png",
                extra_headers: vec![("Accept", "image/png")],
                persist_disk: false,
            })
        }
        "/api/weather/metar-bbox" => {
            let params = parse_query_params(query);
            let min_lat: f64 = params.get("min_lat").and_then(|s| s.parse().ok()).ok_or_else(|| (400, "Bad Request", "Invalid min_lat".into()))?;
            let min_lon: f64 = params.get("min_lon").and_then(|s| s.parse().ok()).ok_or_else(|| (400, "Bad Request", "Invalid min_lon".into()))?;
            let max_lat: f64 = params.get("max_lat").and_then(|s| s.parse().ok()).ok_or_else(|| (400, "Bad Request", "Invalid max_lat".into()))?;
            let max_lon: f64 = params.get("max_lon").and_then(|s| s.parse().ok()).ok_or_else(|| (400, "Bad Request", "Invalid max_lon".into()))?;
            let q = |v: f64| v.round();
            let (la0, lo0, la1, lo1) = (
                q(min_lat).clamp(-85.0, 85.0),
                q(min_lon).clamp(-180.0, 180.0),
                q(max_lat).clamp(-85.0, 85.0),
                q(max_lon).clamp(-180.0, 180.0),
            );
            Ok(UpstreamSpec {
                cache_key: format!("weather:metar_bbox:{la0:.0}:{lo0:.0}:{la1:.0}:{lo1:.0}"),
                url: format!("https://aviationweather.gov/api/data/metar?bbox={la0:.2},{lo0:.2},{la1:.2},{lo1:.2}&format=json"),
                ttl: Duration::from_secs(300),
                content_type: "application/json; charset=utf-8",
                extra_headers: vec![("Accept", "application/json")],
                persist_disk: false,
            })
        }
        "/api/weather/point" => {
            let params = parse_query_params(query);
            let kind = params.get("kind").map(|s| s.trim().to_ascii_lowercase()).unwrap_or_else(|| "ensemble".to_string());
            let lat: f64 = params.get("lat").and_then(|s| s.parse().ok()).ok_or_else(|| (400, "Bad Request", "Invalid lat".into()))?;
            let lon: f64 = params.get("lon").and_then(|s| s.parse().ok()).ok_or_else(|| (400, "Bad Request", "Invalid lon".into()))?;
            if !lat.is_finite() || !lon.is_finite() || lat.abs() > 90.0 || lon.abs() > 180.0 {
                return Err((400, "Bad Request", "Coordinates out of bounds".into()));
            }
            // Snap to 0.1° (~11 km) cells so zooming/panning/multiple devices share one cached entry!
            let qlat = (lat * 10.0).round() * 0.1;
            let qlon = (lon * 10.0).round() * 0.1;
            let (url, ttl) = match kind.as_str() {
                "ensemble" => (
                    weather::open_meteo_ensemble_url(qlat, qlon),
                    Duration::from_secs(900),
                ),
                "aq" => (
                    weather::open_meteo_aq_url(qlat, qlon),
                    Duration::from_secs(1200),
                ),
                "marine" => (
                    format!("https://marine-api.open-meteo.com/v1/marine?latitude={qlat:.2}&longitude={qlon:.2}&current=wave_height,wave_period,sea_surface_temperature"),
                    Duration::from_secs(1200),
                ),
                "metno" => (
                    format!("https://api.met.no/weatherapi/locationforecast/2.0/compact?lat={qlat:.2}&lon={qlon:.2}"),
                    Duration::from_secs(900),
                ),
                "brightsky" => (
                    format!("https://api.brightsky.dev/current_weather?lat={qlat:.2}&lon={qlon:.2}"),
                    Duration::from_secs(900),
                ),
                _ => return Err((400, "Bad Request", "Unknown weather point kind".into())),
            };
            Ok(UpstreamSpec {
                cache_key: format!("weather:pt:{kind}:{qlat:.1}:{qlon:.1}"),
                url,
                ttl,
                content_type: "application/json; charset=utf-8",
                extra_headers: vec![("Accept", "application/json")],
                persist_disk: true,
            })
        }
        "/api/weather/batch" => {
            let params = parse_query_params(query);
            let kind = params.get("kind").map(|s| s.trim().to_ascii_lowercase()).unwrap_or_else(|| "wx".to_string());
            let lats = params.get("lats").map(|s| s.trim()).unwrap_or("");
            let lons = params.get("lons").map(|s| s.trim()).unwrap_or("");
            let valid_coords = |s: &str| {
                !s.is_empty()
                    && s.len() <= 2048
                    && s.bytes().all(|b| b.is_ascii_digit() || matches!(b, b'.' | b'-' | b','))
            };
            if !valid_coords(lats) || !valid_coords(lons) {
                return Err((400, "Bad Request", "Invalid lats/lons batch parameters".into()));
            }
            // Snap batch coordinates to a 0.25° lattice so nearby viewports share cached entries
            // and drastically cut Open-Meteo API usage across pans and clients.
            let snap_csv = |csv: &str| -> String {
                csv.split(',')
                    .filter_map(|tok| tok.trim().parse::<f64>().ok())
                    .map(|v| format!("{:.2}", (v * 4.0).round() * 0.25))
                    .collect::<Vec<_>>()
                    .join(",")
            };
            let snapped_lats = snap_csv(lats);
            let snapped_lons = snap_csv(lons);
            if snapped_lats.is_empty() || snapped_lons.is_empty() {
                return Err((400, "Bad Request", "Empty batch coordinates".into()));
            }
            let (url, ttl) = match kind.as_str() {
                "wx" => (
                    format!("https://api.open-meteo.com/v1/forecast?latitude={snapped_lats}&longitude={snapped_lons}&current=temperature_2m,cloud_cover,precipitation,wind_speed_10m,wind_direction_10m,visibility,relative_humidity_2m&wind_speed_unit=ms&forecast_days=1"),
                    Duration::from_secs(1200),
                ),
                "aq" => (
                    format!("https://air-quality-api.open-meteo.com/v1/air-quality?latitude={snapped_lats}&longitude={snapped_lons}&current=us_aqi&forecast_days=1"),
                    Duration::from_secs(3600),
                ),
                "wind" => (
                    format!("https://api.open-meteo.com/v1/forecast?latitude={snapped_lats}&longitude={snapped_lons}&current=wind_speed_10m,wind_direction_10m&wind_speed_unit=ms&forecast_days=1"),
                    Duration::from_secs(1200),
                ),
                _ => return Err((400, "Bad Request", "Invalid batch kind (wx|aq|wind)".into())),
            };
            let h = simple_fnv1a64(format!("{kind}:{snapped_lats}:{snapped_lons}").as_bytes());
            Ok(UpstreamSpec {
                cache_key: format!("weather:batch:{kind}:{h:016x}"),
                url,
                ttl,
                content_type: "application/json; charset=utf-8",
                extra_headers: vec![("Accept", "application/json")],
                persist_disk: false,
            })
        }
        "/api/weather/rainviewer-manifest" => Ok(UpstreamSpec {
            cache_key: "weather:rainviewer_manifest".into(),
            url: "https://api.rainviewer.com/public/weather-maps.json".into(),
            ttl: Duration::from_secs(300),
            content_type: "application/json; charset=utf-8",
            extra_headers: vec![("Accept", "application/json")],
            persist_disk: true,
        }),
        "/api/events/gdacs" => Ok(UpstreamSpec {
            cache_key: "events:gdacs".into(),
            url: "https://www.gdacs.org/gdacsapi/api/events/geteventlist/SEARCH?alertlevel=Green;Orange;Red&eventlist=TC;FL;VO;WF;DR".into(),
            ttl: TTL_EVENTS,
            content_type: "application/json; charset=utf-8",
            extra_headers: vec![("Accept", "application/json")],
            persist_disk: true,
        }),
        "/api/events/ioda" => {
            let until = Utc::now().timestamp();
            let from = until - 6 * 3600;
            Ok(UpstreamSpec {
                cache_key: "events:ioda".into(),
                url: format!(
                    "https://api.ioda.inetintel.cc.gatech.edu/v2/outages/alerts?from={from}&until={until}&entityType=country"
                ),
                ttl: TTL_EVENTS,
                content_type: "application/json; charset=utf-8",
                extra_headers: vec![("Accept", "application/json")],
                persist_disk: true,
            })
        }
        "/api/space/launches" => Ok(UpstreamSpec {
            cache_key: "space:launches".into(),
            url: "https://ll.thespacedevs.com/2.2.0/launch/upcoming/?limit=12".into(),
            ttl: TTL_LAUNCHES,
            content_type: "application/json; charset=utf-8",
            extra_headers: vec![("Accept", "application/json")],
            persist_disk: true,
        }),
        "/api/news/bbc" => Ok(UpstreamSpec {
            cache_key: "news:bbc".into(),
            url: "https://feeds.bbci.co.uk/news/world/rss.xml".into(),
            ttl: TTL_EVENTS,
            content_type: "application/xml; charset=utf-8",
            extra_headers: vec![("Accept", "application/xml, text/xml")],
            persist_disk: true,
        }),
        "/api/news/aljazeera" => Ok(UpstreamSpec {
            cache_key: "news:aljazeera".into(),
            url: "https://www.aljazeera.com/xml/rss/all.xml".into(),
            ttl: TTL_EVENTS,
            content_type: "application/xml; charset=utf-8",
            extra_headers: vec![("Accept", "application/xml, text/xml")],
            persist_disk: true,
        }),
        "/api/news/subtelforum" => Ok(UpstreamSpec {
            cache_key: "news:subtelforum".into(),
            url: "https://subtelforum.com/category/cable-faults-maintenance/feed/".into(),
            ttl: TTL_INTEL_MEDIUM,
            content_type: "application/xml; charset=utf-8",
            extra_headers: vec![("Accept", "application/xml, text/xml")],
            persist_disk: true,
        }),
        "/api/news/dw" => Ok(UpstreamSpec {
            cache_key: "news:dw".into(),
            url: "https://rss.dw.com/xml/rss-en-world".into(),
            ttl: TTL_EVENTS,
            content_type: "application/xml; charset=utf-8",
            extra_headers: vec![("Accept", "application/xml, text/xml")],
            persist_disk: true,
        }),
        "/api/news/france24" => Ok(UpstreamSpec {
            cache_key: "news:france24".into(),
            url: "https://www.france24.com/en/rss".into(),
            ttl: TTL_EVENTS,
            content_type: "application/xml; charset=utf-8",
            extra_headers: vec![("Accept", "application/xml, text/xml")],
            persist_disk: true,
        }),
        "/api/news/guardian" => Ok(UpstreamSpec {
            cache_key: "news:guardian".into(),
            url: "https://www.theguardian.com/world/rss".into(),
            ttl: TTL_EVENTS,
            content_type: "application/xml; charset=utf-8",
            extra_headers: vec![("Accept", "application/xml, text/xml")],
            persist_disk: true,
        }),
        "/api/news/npr" => Ok(UpstreamSpec {
            cache_key: "news:npr".into(),
            url: "https://feeds.npr.org/1004/rss.xml".into(),
            ttl: TTL_EVENTS,
            content_type: "application/xml; charset=utf-8",
            extra_headers: vec![("Accept", "application/xml, text/xml")],
            persist_disk: true,
        }),
        "/api/news/abc-au" => Ok(UpstreamSpec {
            cache_key: "news:abc_au".into(),
            url: "https://www.abc.net.au/news/feed/51120/rss.xml".into(),
            ttl: TTL_EVENTS,
            content_type: "application/xml; charset=utf-8",
            extra_headers: vec![("Accept", "application/xml, text/xml")],
            persist_disk: true,
        }),
        "/api/news/un-news" => Ok(UpstreamSpec {
            cache_key: "news:un_news".into(),
            url: "https://news.un.org/feed/subscribe/en/news/all/rss.xml".into(),
            ttl: TTL_EVENTS,
            content_type: "application/xml; charset=utf-8",
            extra_headers: vec![("Accept", "application/xml, text/xml")],
            persist_disk: true,
        }),
        "/api/news/article" => {
            let params = parse_query_params(query);
            let raw_url = params
                .get("url")
                .map(|s| s.trim())
                .filter(|s| s.starts_with("https://") && s.len() <= 512)
                .ok_or_else(|| (400, "Bad Request", "Missing or invalid HTTPS 'url'".into()))?;
            if !is_allowed_news_url(raw_url) {
                return Err((403, "Forbidden", "Article host not in trusted news allowlist".into()));
            }
            let h = simple_fnv1a64(raw_url.as_bytes());
            Ok(UpstreamSpec {
                cache_key: format!("news:article:{h:016x}"),
                url: raw_url.to_string(),
                ttl: Duration::from_secs(1800),
                content_type: "text/html; charset=utf-8",
                extra_headers: vec![("Accept", "text/html,application/xhtml+xml")],
                persist_disk: true,
            })
        }
        // --- Global Zero-Key Aviation, Energy & Wikipedia Enrichment Proxies ---
        _ if path.starts_with("/api/aviation/photo/") => {
            let hex = path["/api/aviation/photo/".len()..].trim().to_ascii_lowercase();
            if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err((400, "Bad Request", "Expected 6-char ICAO24 hex".into()));
            }
            Ok(UpstreamSpec {
                cache_key: format!("aviation:photo:{hex}"),
                url: format!("https://api.planespotters.net/pub/photos/hex/{hex}"),
                ttl: TTL_PHOTO,
                content_type: "application/json; charset=utf-8",
                extra_headers: vec![("Accept", "application/json")],
                persist_disk: true,
            })
        }
        "/api/energy/nrc-us" => Ok(UpstreamSpec {
            cache_key: "energy:nrc_us".into(),
            url: "https://www.nrc.gov/documents-reports/document-collections/events-reports-associated-with/power-reactor-status-reports/PowerReactorStatusForLast365Days.txt".into(),
            ttl: TTL_NRC_US,
            content_type: "text/plain; charset=utf-8",
            extra_headers: vec![("Accept", "text/plain")],
            persist_disk: true,
        }),
        "/api/energy/ieso-ca" => Ok(UpstreamSpec {
            cache_key: "energy:ieso_ca".into(),
            url: "http://reports.ieso.ca/public/GenOutputbyFuelHourly/PUB_GenOutputbyFuelHourly.xml".into(),
            ttl: TTL_IESO_CA,
            content_type: "application/xml; charset=utf-8",
            extra_headers: vec![("Accept", "application/xml, text/xml")],
            persist_disk: true,
        }),
        "/api/energy/elexon-uk" => Ok(UpstreamSpec {
            cache_key: "energy:elexon_uk".into(),
            url: "https://data.elexon.co.uk/bmrs/api/v1/generation/outturn/summary".into(),
            ttl: TTL_ENERGY_15M,
            content_type: "application/json; charset=utf-8",
            extra_headers: vec![("Accept", "application/json")],
            persist_disk: true,
        }),
        "/api/energy/carbon-uk" => Ok(UpstreamSpec {
            cache_key: "energy:carbon_uk".into(),
            url: "https://api.carbonintensity.org.uk/generation".into(),
            ttl: TTL_ENERGY_15M,
            content_type: "application/json; charset=utf-8",
            extra_headers: vec![("Accept", "application/json")],
            persist_disk: true,
        }),
        _ if path.starts_with("/api/energy/public-power/") => {
            let cc = path["/api/energy/public-power/".len()..].trim().to_ascii_lowercase();
            if cc.len() != 2 || !cc.bytes().all(|b| b.is_ascii_lowercase()) {
                return Err((400, "Bad Request", "Expected 2-letter country code".into()));
            }
            Ok(UpstreamSpec {
                cache_key: format!("energy:public_power:{cc}"),
                url: format!("https://api.energy-charts.info/public_power?country={cc}"),
                ttl: TTL_ENERGY_15M,
                content_type: "application/json; charset=utf-8",
                extra_headers: vec![("Accept", "application/json")],
                persist_disk: true,
            })
        }
        _ if path.starts_with("/api/wiki/summary/") => {
            let raw_title = path["/api/wiki/summary/".len()..].trim();
            if raw_title.is_empty()
                || raw_title.len() > 160
                || raw_title.contains('/')
                || raw_title.contains("..")
                || raw_title.contains('\\')
            {
                return Err((400, "Bad Request", "Invalid Wikipedia title".into()));
            }
            Ok(UpstreamSpec {
                cache_key: format!("wiki:summary:{}", simple_fnv1a64(raw_title.as_bytes())),
                url: format!("https://en.wikipedia.org/api/rest_v1/page/summary/{raw_title}"),
                ttl: TTL_WIKI,
                content_type: "application/json; charset=utf-8",
                extra_headers: vec![("Accept", "application/json")],
                persist_disk: true,
            })
        }
        // --- Tier 1 & Tier 2 Regional News RSS/JSON routes ---
        _ if RELAY_NEWS_SOURCES.iter().any(|s| s.route == path) => {
            let src = RELAY_NEWS_SOURCES.iter().find(|s| s.route == path).unwrap();
            let is_json = src.is_spaceflight_json;
            Ok(UpstreamSpec {
                cache_key: format!("news:{}", src.id.to_ascii_lowercase()),
                url: src.url.into(),
                ttl: TTL_NEWS_BUNDLE,
                content_type: if is_json {
                    "application/json; charset=utf-8"
                } else {
                    "application/xml; charset=utf-8"
                },
                extra_headers: vec![(
                    "Accept",
                    if is_json {
                        "application/json"
                    } else {
                        "application/xml, text/xml"
                    },
                )],
                persist_disk: true,
            })
        }
        "/api/space/aurora" => Ok(UpstreamSpec {
            cache_key: "space:aurora".into(),
            url: "https://services.swpc.noaa.gov/json/ovation_aurora_latest.json".into(),
            ttl: Duration::from_secs(180),
            content_type: "application/json; charset=utf-8",
            extra_headers: vec![("Accept", "application/json")],
            persist_disk: true,
        }),
        "/api/space/kp" => Ok(UpstreamSpec {
            cache_key: "space:kp".into(),
            url: "https://services.swpc.noaa.gov/products/noaa-planetary-k-index.json".into(),
            ttl: Duration::from_secs(180),
            content_type: "application/json; charset=utf-8",
            extra_headers: vec![("Accept", "application/json")],
            persist_disk: true,
        }),
        "/api/space/solar-wind-speed" => Ok(UpstreamSpec {
            cache_key: "space:sw_speed".into(),
            url: "https://services.swpc.noaa.gov/products/summary/solar-wind-speed.json".into(),
            ttl: Duration::from_secs(120),
            content_type: "application/json; charset=utf-8",
            extra_headers: vec![("Accept", "application/json")],
            persist_disk: false,
        }),
        "/api/space/solar-wind-mag" => Ok(UpstreamSpec {
            cache_key: "space:sw_mag".into(),
            url: "https://services.swpc.noaa.gov/products/summary/solar-wind-mag-field.json".into(),
            ttl: Duration::from_secs(120),
            content_type: "application/json; charset=utf-8",
            extra_headers: vec![("Accept", "application/json")],
            persist_disk: false,
        }),
        "/api/space/xray" => Ok(UpstreamSpec {
            cache_key: "space:xray".into(),
            url: "https://services.swpc.noaa.gov/json/goes/primary/xray-flares-latest.json".into(),
            ttl: Duration::from_secs(120),
            content_type: "application/json; charset=utf-8",
            extra_headers: vec![("Accept", "application/json")],
            persist_disk: false,
        }),
        "/api/space/scales" => Ok(UpstreamSpec {
            cache_key: "space:scales".into(),
            url: "https://services.swpc.noaa.gov/products/noaa-scales.json".into(),
            ttl: Duration::from_secs(120),
            content_type: "application/json; charset=utf-8",
            extra_headers: vec![("Accept", "application/json")],
            persist_disk: false,
        }),
        "/api/space/alerts" => Ok(UpstreamSpec {
            cache_key: "space:alerts".into(),
            url: "https://services.swpc.noaa.gov/products/alerts.json".into(),
            ttl: Duration::from_secs(180),
            content_type: "application/json; charset=utf-8",
            extra_headers: vec![("Accept", "application/json")],
            persist_disk: true,
        }),
        "/api/space/dsn" => Ok(UpstreamSpec {
            cache_key: "space:dsn".into(),
            url: "https://eyes.nasa.gov/dsn/data/dsn.xml".into(),
            ttl: Duration::from_secs(15),
            content_type: "application/xml; charset=utf-8",
            extra_headers: vec![("Accept", "application/xml, text/xml")],
            persist_disk: false,
        }),
        "/api/events/quakes" => Ok(UpstreamSpec {
            cache_key: "events:quakes".into(),
            url: "https://earthquake.usgs.gov/earthquakes/feed/v1.0/summary/all_day.geojson".into(),
            ttl: Duration::from_secs(120),
            content_type: "application/json; charset=utf-8",
            extra_headers: vec![("Accept", "application/json")],
            persist_disk: true,
        }),
        "/api/events/volcanoes" => Ok(UpstreamSpec {
            cache_key: "events:volcanoes".into(),
            url: "https://volcanoes.usgs.gov/vsc/api/volcanoApi/elevated".into(),
            ttl: Duration::from_secs(900),
            content_type: "application/json; charset=utf-8",
            extra_headers: vec![("Accept", "application/json")],
            persist_disk: true,
        }),
        "/api/events/eonet" => Ok(UpstreamSpec {
            cache_key: "events:eonet".into(),
            url: "https://eonet.gsfc.nasa.gov/api/v3/events?status=open&limit=100".into(),
            ttl: Duration::from_secs(300),
            content_type: "application/json; charset=utf-8",
            extra_headers: vec![("Accept", "application/json")],
            persist_disk: true,
        }),
        "/api/events/nws" => Ok(UpstreamSpec {
            cache_key: "events:nws".into(),
            url: "https://api.weather.gov/alerts/active?status=actual&severity=Extreme,Severe,Moderate".into(),
            ttl: Duration::from_secs(180),
            content_type: "application/geo+json; charset=utf-8",
            extra_headers: vec![("Accept", "application/geo+json")],
            persist_disk: true,
        }),
        "/api/ocean/argovis" => {
            let now = Utc::now();
            let start = (now - chrono::Duration::hours(24))
                .to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
            let end = now.to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
            Ok(UpstreamSpec {
                cache_key: "ocean:argovis".into(),
                url: format!(
                    "https://argovis-api.colorado.edu/argo?startDate={start}&endDate={end}&compression=minimal"
                ),
                ttl: Duration::from_secs(900),
                content_type: "application/json; charset=utf-8",
                extra_headers: vec![("Accept", "application/json")],
                persist_disk: true,
            })
        }
        "/api/ocean/gliders" => {
            let cutoff = (Utc::now() - chrono::Duration::days(21))
                .to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
            Ok(UpstreamSpec {
                cache_key: "ocean:gliders".into(),
                url: format!(
                    "https://gliders.ioos.us/erddap/tabledap/allDatasets.json?datasetID%2Ctitle%2CminLatitude%2CmaxLatitude%2CminLongitude%2CmaxLongitude%2CmaxTime&maxTime%3E={cutoff}"
                ),
                ttl: Duration::from_secs(1800),
                content_type: "application/json; charset=utf-8",
                extra_headers: vec![("Accept", "application/json")],
                persist_disk: true,
            })
        }
        "/api/geo/search" => {
            let params = parse_query_params(query);
            let q_raw = params
                .get("q")
                .map(|s| s.trim())
                .filter(|s| !s.is_empty() && s.len() <= 140)
                .ok_or_else(|| (400, "Bad Request", "Missing or invalid 'q'".into()))?;
            let encoded: String = q_raw
                .bytes()
                .map(|b| match b {
                    b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' => {
                        (b as char).to_string()
                    }
                    b' ' => "+".to_string(),
                    _ => format!("%{b:02X}"),
                })
                .collect();
            let lat_opt = params.get("lat").and_then(|s| s.parse::<f64>().ok()).filter(|v| v.is_finite());
            let lon_opt = params.get("lon").and_then(|s| s.parse::<f64>().ok()).filter(|v| v.is_finite());
            let url = match (lat_opt, lon_opt) {
                (Some(la), Some(lo)) => format!("https://photon.komoot.io/api/?q={encoded}&lat={la:.2}&lon={lo:.2}&limit=3"),
                _ => format!("https://photon.komoot.io/api/?q={encoded}&limit=3"),
            };
            let h = simple_fnv1a64(format!("{}:{:?}:{:?}", q_raw.to_ascii_lowercase(), lat_opt.map(|v| v.round() as i32), lon_opt.map(|v| v.round() as i32)).as_bytes());
            Ok(UpstreamSpec {
                cache_key: format!("geo:search:{h:016x}"),
                url,
                ttl: Duration::from_secs(7 * 24 * 3600),
                content_type: "application/json; charset=utf-8",
                extra_headers: vec![("Accept", "application/json")],
                persist_disk: true,
            })
        }
        "/api/intel/fx" => Ok(UpstreamSpec {
            cache_key: "intel:fx".into(),
            url: "https://api.frankfurter.dev/v1/latest?base=USD".into(),
            ttl: TTL_INTEL_MEDIUM,
            content_type: "application/json; charset=utf-8",
            extra_headers: vec![("Accept", "application/json")],
            persist_disk: true,
        }),
        "/api/intel/crypto" => Ok(UpstreamSpec {
            cache_key: "intel:crypto".into(),
            url: "https://api.coingecko.com/api/v3/simple/price?ids=bitcoin,ethereum,pax-gold&vs_currencies=usd&include_24hr_change=true".into(),
            ttl: TTL_INTEL_FAST,
            content_type: "application/json; charset=utf-8",
            extra_headers: vec![("Accept", "application/json")],
            persist_disk: true,
        }),
        "/api/intel/debt" => Ok(UpstreamSpec {
            cache_key: "intel:debt".into(),
            url: "https://api.fiscaldata.treasury.gov/services/api/fiscal_service/v2/accounting/od/debt_to_penny?sort=-record_date&page[size]=1".into(),
            ttl: TTL_INTEL_SLOW,
            content_type: "application/json; charset=utf-8",
            extra_headers: vec![("Accept", "application/json")],
            persist_disk: true,
        }),
        "/api/intel/safecast" => Ok(UpstreamSpec {
            cache_key: "intel:safecast".into(),
            url: "https://api.safecast.org/measurements.json?order=captured_at+desc&per_page=120".into(),
            ttl: TTL_INTEL_MEDIUM,
            content_type: "application/json; charset=utf-8",
            extra_headers: vec![("Accept", "application/json")],
            persist_disk: true,
        }),
        "/api/intel/peeringdb" => Ok(UpstreamSpec {
            cache_key: "intel:peeringdb".into(),
            url: "https://www.peeringdb.com/api/fac?net_count__gte=45&depth=0".into(),
            ttl: TTL_INTEL_DAILY,
            content_type: "application/json; charset=utf-8",
            extra_headers: vec![("Accept", "application/json")],
            persist_disk: true,
        }),
        "/api/intel/neows" => {
            let params = parse_query_params(query);
            let env_key = std::env::var("NASA_API_KEY")
                .ok()
                .filter(|s| !s.trim().is_empty());
            let key = params
                .get("key")
                .map(|s| s.trim().to_string())
                .filter(|s| {
                    !s.is_empty()
                        && s.len() <= 64
                        && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                })
                .or(env_key)
                .unwrap_or_else(|| "DEMO_KEY".to_string());
            Ok(UpstreamSpec {
                cache_key: "intel:neows".into(),
                url: format!("https://api.nasa.gov/neo/rest/v1/feed/today?detailed=false&api_key={key}"),
                ttl: TTL_INTEL_SLOW,
                content_type: "application/json; charset=utf-8",
                extra_headers: vec![("Accept", "application/json")],
                persist_disk: true,
            })
        }
        "/api/intel/energy-charts" => {
            let params = parse_query_params(query);
            let cc = params
                .get("country")
                .map(|s| s.trim().to_ascii_lowercase())
                .filter(|s| s.len() == 2 && s.bytes().all(|b| b.is_ascii_lowercase()))
                .unwrap_or_else(|| "de".to_string());
            Ok(UpstreamSpec {
                cache_key: format!("intel:energy_charts:{cc}"),
                url: format!("https://api.energy-charts.info/signal?country={cc}"),
                ttl: TTL_INTEL_MEDIUM,
                content_type: "application/json; charset=utf-8",
                extra_headers: vec![("Accept", "application/json")],
                persist_disk: true,
            })
        }
        "/api/geo/streets" => {
            let params = parse_query_params(query);
            let lat: f64 = params
                .get("lat")
                .ok_or_else(|| (400, "Bad Request", "Missing 'lat'".into()))?
                .parse()
                .map_err(|_| (400, "Bad Request", "Invalid 'lat'".into()))?;
            let lon: f64 = params
                .get("lon")
                .ok_or_else(|| (400, "Bad Request", "Missing 'lon'".into()))?
                .parse()
                .map_err(|_| (400, "Bad Request", "Invalid 'lon'".into()))?;
            Ok(UpstreamSpec {
                cache_key: format!("geo:streets:{lat:.2}:{lon:.2}"),
                url: format!("https://photon.komoot.io/reverse?lon={lon:.4}&lat={lat:.4}&limit=10"),
                ttl: Duration::from_secs(600),
                content_type: "application/json; charset=utf-8",
                extra_headers: vec![("Accept", "application/json")],
                persist_disk: false,
            })
        }
        "/api/events/firms" => {
            let params = parse_query_params(query);
            let key = params
                .get("key")
                .map(|s| s.trim())
                .filter(|s| {
                    !s.is_empty() && s.len() <= 64 && s.bytes().all(|b| b.is_ascii_alphanumeric())
                })
                .ok_or_else(|| {
                    (
                        400,
                        "Bad Request",
                        "Missing or invalid 'key' query parameter".into(),
                    )
                })?;
            Ok(UpstreamSpec {
                cache_key: format!("events:firms:{key}"),
                url: format!(
                    "https://firms.modaps.eosdis.nasa.gov/api/area/csv/{key}/VIIRS_SNPP_NRT/world/1"
                ),
                ttl: TTL_KEYED_EVENTS,
                content_type: "text/csv; charset=utf-8",
                extra_headers: vec![("Accept", "text/csv, text/plain")],
                persist_disk: true,
            })
        }
        "/api/events/acled" => {
            let params = parse_query_params(query);
            let key = params
                .get("key")
                .map(|s| s.trim())
                .filter(|s| {
                    !s.is_empty()
                        && s.len() <= 128
                        && s.bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
                })
                .ok_or_else(|| {
                    (
                        400,
                        "Bad Request",
                        "Missing or invalid 'key' query parameter".into(),
                    )
                })?;
            let email = params
                .get("email")
                .map(|s| s.trim())
                .filter(|s| {
                    s.contains('@') && s.len() <= 160 && !s.contains('&') && !s.contains(' ')
                })
                .ok_or_else(|| {
                    (
                        400,
                        "Bad Request",
                        "Missing or invalid 'email' query parameter".into(),
                    )
                })?;
            Ok(UpstreamSpec {
                cache_key: format!("events:acled:{email}"),
                url: format!(
                    "https://api.acleddata.com/acled/read?key={key}&email={email}&limit=250"
                ),
                ttl: TTL_KEYED_EVENTS,
                content_type: "application/json; charset=utf-8",
                extra_headers: vec![("Accept", "application/json")],
                persist_disk: true,
            })
        }
        // ====================================================================
        // Phases 2–8 Research & Telemetry Cached Proxy Routes
        // ====================================================================
        "/api/atmosphere/sondehub" => Ok(UpstreamSpec {
            cache_key: "atmosphere:sondehub".into(),
            url: "https://api.v2.sondehub.org/sondes?lat=30&lon=0&distance=20000000".into(),
            ttl: Duration::from_secs(120),
            content_type: "application/json; charset=utf-8",
            extra_headers: vec![("Accept", "application/json")],
            persist_disk: true,
        }),
        "/api/aviation/faa-nas" => Ok(UpstreamSpec {
            cache_key: "aviation:faa_nas".into(),
            url: "https://nasstatus.faa.gov/api/airport-status-information".into(),
            ttl: Duration::from_secs(180),
            content_type: "application/xml; charset=utf-8",
            extra_headers: vec![("Accept", "application/xml, text/xml")],
            persist_disk: true,
        }),
        "/api/ocean/ioc-stations" => Ok(UpstreamSpec {
            cache_key: "ocean:ioc_stations".into(),
            url: "https://www.ioc-sealevelmonitoring.org/service.php?query=stationlist&format=json".into(),
            ttl: Duration::from_secs(1800),
            content_type: "application/json; charset=utf-8",
            extra_headers: vec![("Accept", "application/json")],
            persist_disk: true,
        }),
        "/api/maritime/portwatch" => Ok(UpstreamSpec {
            cache_key: "maritime:portwatch".into(),
            url: "https://services9.arcgis.com/weJ1QsnbMYJlCHdG/arcgis/rest/services/Daily_Chokepoints_Data/FeatureServer/0/query?where=1%3D1&outFields=*&orderByFields=date%20DESC&resultRecordCount=300&f=json".into(),
            ttl: Duration::from_secs(3600),
            content_type: "application/json; charset=utf-8",
            extra_headers: vec![("Accept", "application/json")],
            persist_disk: true,
        }),
        "/api/hazards/emsc" => Ok(UpstreamSpec {
            cache_key: "hazards:emsc".into(),
            url: "https://www.seismicportal.eu/fdsnws/event/1/query?format=json&limit=100".into(),
            ttl: Duration::from_secs(120),
            content_type: "application/json; charset=utf-8",
            extra_headers: vec![("Accept", "application/json")],
            persist_disk: true,
        }),
        "/api/hazards/smithsonian-volcanoes" => Ok(UpstreamSpec {
            cache_key: "hazards:smithsonian_volcanoes".into(),
            url: "https://volcano.si.edu/news/WeeklyVolcanoRSS.xml".into(),
            ttl: Duration::from_secs(3600),
            content_type: "application/xml; charset=utf-8",
            extra_headers: vec![("Accept", "application/xml, text/xml, application/rss+xml")],
            persist_disk: true,
        }),
        "/api/air/sensor-community" => Ok(UpstreamSpec {
            cache_key: "air:sensor_community".into(),
            url: "https://data.sensor.community/static/v2/data.1h.json".into(),
            ttl: Duration::from_secs(900),
            content_type: "application/json; charset=utf-8",
            extra_headers: vec![("Accept", "application/json")],
            persist_disk: false,
        }),
        "/api/earth/floods" => Ok(UpstreamSpec {
            cache_key: "earth:floods".into(),
            url: OPEN_METEO_FLOOD_BATCH_URL.into(),
            ttl: Duration::from_secs(21600),
            content_type: "application/json; charset=utf-8",
            extra_headers: vec![("Accept", "application/json")],
            persist_disk: true,
        }),
        "/api/energy/energinet" => Ok(UpstreamSpec {
            cache_key: "energy:energinet".into(),
            url: "https://api.energidataservice.dk/dataset/PowerSystemRightNow?limit=5".into(),
            ttl: Duration::from_secs(300),
            content_type: "application/json; charset=utf-8",
            extra_headers: vec![("Accept", "application/json")],
            persist_disk: true,
        }),
        "/api/energy/ukpn-faults" => Ok(UpstreamSpec {
            cache_key: "energy:ukpn_faults".into(),
            url: "https://ukpowernetworks.opendatasoft.com/api/explore/v2.1/catalog/datasets/ukpn-live-faults/records?limit=60".into(),
            ttl: Duration::from_secs(300),
            content_type: "application/json; charset=utf-8",
            extra_headers: vec![("Accept", "application/json")],
            persist_disk: true,
        }),
        "/api/energy/entsog" => Ok(UpstreamSpec {
            cache_key: "energy:entsog".into(),
            url: "https://transparency.entsog.eu/api/v1/operationaldata.json?indicator=Physical%20Flow&periodType=day&limit=80".into(),
            ttl: Duration::from_secs(1800),
            content_type: "application/json; charset=utf-8",
            extra_headers: vec![("Accept", "application/json")],
            persist_disk: true,
        }),
        "/api/space/jpl-fireballs" => Ok(UpstreamSpec {
            cache_key: "space:jpl_fireballs".into(),
            url: "https://ssd-api.jpl.nasa.gov/fireball.api?limit=50".into(),
            ttl: Duration::from_secs(21600),
            content_type: "application/json; charset=utf-8",
            extra_headers: vec![("Accept", "application/json")],
            persist_disk: true,
        }),
        "/api/space/jpl-sentry" => Ok(UpstreamSpec {
            cache_key: "space:jpl_sentry".into(),
            url: "https://ssd-api.jpl.nasa.gov/sentry.api?removed=0".into(),
            ttl: Duration::from_secs(43200),
            content_type: "application/json; charset=utf-8",
            extra_headers: vec![("Accept", "application/json")],
            persist_disk: true,
        }),
        "/api/space/gracedb" => Ok(UpstreamSpec {
            cache_key: "space:gracedb".into(),
            url: "https://gracedb.ligo.org/api/superevents/?format=json&count=25".into(),
            ttl: Duration::from_secs(600),
            content_type: "application/json; charset=utf-8",
            extra_headers: vec![("Accept", "application/json")],
            persist_disk: true,
        }),
        "/api/space/gwosc" => Ok(UpstreamSpec {
            cache_key: "space:gwosc".into(),
            url: "https://gwosc.org/eventapi/jsonfull/GWTC-3-confident/".into(),
            ttl: Duration::from_secs(43200),
            content_type: "application/json; charset=utf-8",
            extra_headers: vec![("Accept", "application/json")],
            persist_disk: true,
        }),
        "/api/space/fink" => Ok(UpstreamSpec {
            cache_key: "space:fink".into(),
            url: "https://api.ztf.fink-portal.org/api/v1/latests?class=Early%20SN%20Ia%20candidate&n=20".into(),
            ttl: Duration::from_secs(900),
            content_type: "application/json; charset=utf-8",
            extra_headers: vec![("Accept", "application/json")],
            persist_disk: true,
        }),
        "/api/climate/nsidc-north" => Ok(UpstreamSpec {
            cache_key: "climate:nsidc_north".into(),
            url: "https://noaadata.apps.nsidc.org/NOAA/G02135/north/daily/data/N_seaice_extent_daily_v4.0.csv".into(),
            ttl: Duration::from_secs(43200),
            content_type: "text/csv; charset=utf-8",
            extra_headers: vec![("Accept", "text/csv, text/plain")],
            persist_disk: true,
        }),
        "/api/climate/nsidc-south" => Ok(UpstreamSpec {
            cache_key: "climate:nsidc_south".into(),
            url: "https://noaadata.apps.nsidc.org/NOAA/G02135/south/daily/data/S_seaice_extent_daily_v4.0.csv".into(),
            ttl: Duration::from_secs(43200),
            content_type: "text/csv; charset=utf-8",
            extra_headers: vec![("Accept", "text/csv, text/plain")],
            persist_disk: true,
        }),
        "/api/climate/noaa-co2" => Ok(UpstreamSpec {
            cache_key: "climate:noaa_co2".into(),
            url: "https://gml.noaa.gov/webdata/ccgg/trends/co2/co2_weekly_mlo.csv".into(),
            ttl: Duration::from_secs(43200),
            content_type: "text/csv; charset=utf-8",
            extra_headers: vec![("Accept", "text/csv, text/plain")],
            persist_disk: true,
        }),
        "/api/climate/noaa-ch4" => Ok(UpstreamSpec {
            cache_key: "climate:noaa_ch4".into(),
            url: "https://gml.noaa.gov/webdata/ccgg/trends/ch4/ch4_mm_gl.csv".into(),
            ttl: Duration::from_secs(43200),
            content_type: "text/csv; charset=utf-8",
            extra_headers: vec![("Accept", "text/csv, text/plain")],
            persist_disk: true,
        }),
        "/api/humanitarian/ifrc" => Ok(UpstreamSpec {
            cache_key: "humanitarian:ifrc".into(),
            url: "https://goadmin.ifrc.org/api/v2/event/?limit=40&ordering=-disaster_start_date".into(),
            ttl: Duration::from_secs(1800),
            content_type: "application/json; charset=utf-8",
            extra_headers: vec![("Accept", "application/json")],
            persist_disk: true,
        }),
        "/api/humanitarian/who-don" => Ok(UpstreamSpec {
            cache_key: "humanitarian:who_don".into(),
            url: "https://www.who.int/api/news/diseaseoutbreaknews?$top=20&$orderby=PublicationDate%20desc".into(),
            ttl: Duration::from_secs(1800),
            content_type: "application/json; charset=utf-8",
            extra_headers: vec![("Accept", "application/json")],
            persist_disk: true,
        }),
        "/api/humanitarian/unhcr" => Ok(UpstreamSpec {
            cache_key: "humanitarian:unhcr".into(),
            url: "https://api.unhcr.org/population/v1/population/?limit=40&yearFrom=2023&coo_all=true".into(),
            ttl: Duration::from_secs(86400),
            content_type: "application/json; charset=utf-8",
            extra_headers: vec![("Accept", "application/json")],
            persist_disk: true,
        }),
        "/api/intel/worldbank" => Ok(UpstreamSpec {
            cache_key: "intel:worldbank".into(),
            url: "https://api.worldbank.org/v2/country/USA;CHN;GBR;DEU;JPN;IND;FRA;BRA/indicator/NY.GDP.MKTP.CD?format=json&mrv=1&per_page=20".into(),
            ttl: Duration::from_secs(86400),
            content_type: "application/json; charset=utf-8",
            extra_headers: vec![("Accept", "application/json")],
            persist_disk: true,
        }),
        "/api/mobility/cbp-borders" => Ok(UpstreamSpec {
            cache_key: "mobility:cbp_borders".into(),
            url: "https://bwt.cbp.gov/xml/bwt.xml".into(),
            ttl: Duration::from_secs(600),
            content_type: "application/xml; charset=utf-8",
            extra_headers: vec![("Accept", "application/xml, text/xml")],
            persist_disk: true,
        }),
        "/api/mobility/gbfs-systems" => Ok(UpstreamSpec {
            cache_key: "mobility:gbfs_systems".into(),
            url: "https://raw.githubusercontent.com/MobilityData/gbfs/master/systems.csv".into(),
            ttl: Duration::from_secs(86400),
            content_type: "text/csv; charset=utf-8",
            extra_headers: vec![("Accept", "text/csv, text/plain")],
            persist_disk: true,
        }),
        "/api/mobility/french-fuel" => Ok(UpstreamSpec {
            cache_key: "mobility:french_fuel".into(),
            url: "https://data.economie.gouv.fr/api/explore/v2.1/catalog/datasets/prix-des-carburants-en-france-flux-instantane-v2/records?limit=60".into(),
            ttl: Duration::from_secs(900),
            content_type: "application/json; charset=utf-8",
            extra_headers: vec![("Accept", "application/json")],
            persist_disk: true,
        }),
        "/api/mobility/melbourne-ped" => Ok(UpstreamSpec {
            cache_key: "mobility:melbourne_ped".into(),
            url: "https://data.melbourne.vic.gov.au/api/explore/v2.1/catalog/datasets/pedestrian-counting-system-past-hour-counts-per-minute/records?limit=40".into(),
            ttl: Duration::from_secs(600),
            content_type: "application/json; charset=utf-8",
            extra_headers: vec![("Accept", "application/json")],
            persist_disk: true,
        }),
        "/api/mobility/seattle-911" => Ok(UpstreamSpec {
            cache_key: "mobility:seattle_911".into(),
            url: "https://data.seattle.gov/resource/kzjm-xkqj.json?$limit=35".into(),
            ttl: Duration::from_secs(300),
            content_type: "application/json; charset=utf-8",
            extra_headers: vec![("Accept", "application/json")],
            persist_disk: true,
        }),
        "/api/bio/inaturalist" => Ok(UpstreamSpec {
            cache_key: "bio:inaturalist".into(),
            url: "https://api.inaturalist.org/v1/observations?per_page=40&geo=true&order_by=observed_on".into(),
            ttl: Duration::from_secs(900),
            content_type: "application/json; charset=utf-8",
            extra_headers: vec![("Accept", "application/json")],
            persist_disk: true,
        }),
        "/api/bio/gbif" => Ok(UpstreamSpec {
            cache_key: "bio:gbif".into(),
            url: "https://api.gbif.org/v1/occurrence/search?limit=40&hasCoordinate=true&hasGeospatialIssue=false".into(),
            ttl: Duration::from_secs(1800),
            content_type: "application/json; charset=utf-8",
            extra_headers: vec![("Accept", "application/json")],
            persist_disk: true,
        }),
        "/api/bio/obis" => Ok(UpstreamSpec {
            cache_key: "bio:obis".into(),
            url: "https://api.obis.org/v3/occurrence?size=40".into(),
            ttl: Duration::from_secs(1800),
            content_type: "application/json; charset=utf-8",
            extra_headers: vec![("Accept", "application/json")],
            persist_disk: true,
        }),
        // --- Wave 2 Phase 11: Aviation, Maritime, Subsea & Satellite Enrichment ---
        "/api/aviation/mil" => Ok(UpstreamSpec {
            cache_key: "aircraft:adsblol-mil".into(),
            url: "https://api.adsb.one/v2/mil".into(),
            ttl: Duration::from_secs(45),
            content_type: "application/json; charset=utf-8",
            extra_headers: vec![("Accept", "application/json")],
            persist_disk: true,
        }),
        "/api/aviation/pia" => Ok(UpstreamSpec {
            cache_key: "w2:aviation_pia".into(),
            url: "https://api.adsb.lol/v2/pia".into(),
            ttl: Duration::from_secs(45),
            content_type: "application/json; charset=utf-8",
            extra_headers: vec![("Accept", "application/json")],
            persist_disk: false,
        }),
        "/api/aviation/ladd" => Ok(UpstreamSpec {
            cache_key: "w2:aviation_ladd".into(),
            url: "https://api.adsb.lol/v2/ladd".into(),
            ttl: Duration::from_secs(60),
            content_type: "application/json; charset=utf-8",
            extra_headers: vec![("Accept", "application/json")],
            persist_disk: false,
        }),
        "/api/aviation/squawk7700" => Ok(UpstreamSpec {
            cache_key: "w2:aviation_sqk7700".into(),
            url: "https://api.adsb.lol/v2/sqk/7700".into(),
            ttl: Duration::from_secs(20),
            content_type: "application/json; charset=utf-8",
            extra_headers: vec![("Accept", "application/json")],
            persist_disk: false,
        }),
        "/api/aviation/plane-alert-db" => Ok(UpstreamSpec {
            cache_key: "w2:plane_alert_db".into(),
            url: "https://raw.githubusercontent.com/sdr-enthusiasts/plane-alert-db/main/plane-alert-db.csv".into(),
            ttl: Duration::from_secs(24 * 3600),
            content_type: "text/csv; charset=utf-8",
            extra_headers: vec![],
            persist_disk: true,
        }),
        "/api/aviation/tfr" => Ok(UpstreamSpec {
            cache_key: "w2:faa_tfr".into(),
            url: "https://tfr.faa.gov/tfrapi/exportTfrList".into(),
            ttl: Duration::from_secs(600),
            content_type: "application/json; charset=utf-8",
            extra_headers: vec![("Accept", "application/json")],
            persist_disk: true,
        }),
        "/api/aviation/isigmet" => Ok(UpstreamSpec {
            cache_key: "w2:isigmet".into(),
            url: "https://aviationweather.gov/api/data/isigmet?format=json".into(),
            ttl: Duration::from_secs(300),
            content_type: "application/json; charset=utf-8",
            extra_headers: vec![("Accept", "application/json")],
            persist_disk: true,
        }),
        "/api/aviation/datis" => {
            let params = parse_query_params(query);
            let icao = params
                .get("icao")
                .map(|s| s.trim().to_ascii_uppercase())
                .filter(|s| s.len() == 4 && s.chars().all(|c| c.is_ascii_alphanumeric()))
                .unwrap_or_else(|| "KJFK".to_string());
            Ok(UpstreamSpec {
                cache_key: format!("w2:datis:{icao}"),
                url: format!("https://datis.clowd.io/api/{icao}"),
                ttl: Duration::from_secs(300),
                content_type: "application/json; charset=utf-8",
                extra_headers: vec![("Accept", "application/json")],
                persist_disk: false,
            })
        }
        "/api/space/satnogs-stations" => Ok(UpstreamSpec {
            cache_key: "w2:satnogs_stations".into(),
            url: "https://network.satnogs.org/api/stations/?status=online&format=json&page_size=100".into(),
            ttl: Duration::from_secs(1800),
            content_type: "application/json; charset=utf-8",
            extra_headers: vec![("Accept", "application/json")],
            persist_disk: true,
        }),
        "/api/space/astronauts" => Ok(UpstreamSpec {
            cache_key: "w2:ll2_astronauts".into(),
            url: "https://ll.thespacedevs.com/2.2.0/astronaut/?in_space=true&limit=25".into(),
            ttl: Duration::from_secs(7200),
            content_type: "application/json; charset=utf-8",
            extra_headers: vec![("Accept", "application/json")],
            persist_disk: true,
        }),
        "/api/space/dockings" => Ok(UpstreamSpec {
            cache_key: "w2:ll2_dockings".into(),
            url: "https://ll.thespacedevs.com/2.2.0/docking_event/?limit=15&ordering=-docking".into(),
            ttl: Duration::from_secs(7200),
            content_type: "application/json; charset=utf-8",
            extra_headers: vec![("Accept", "application/json")],
            persist_disk: true,
        }),
        "/api/space/iss-blog" => Ok(UpstreamSpec {
            cache_key: "w2:nasa_iss_blog".into(),
            url: "https://blogs.nasa.gov/spacestation/feed/".into(),
            ttl: Duration::from_secs(900),
            content_type: "application/rss+xml; charset=utf-8",
            extra_headers: vec![("Accept", "application/rss+xml, application/xml, text/xml")],
            persist_disk: true,
        }),
        "/api/space/iss-news" => Ok(UpstreamSpec {
            cache_key: "w2:snapi_iss_news".into(),
            url: "https://api.spaceflightnewsapi.net/v4/articles/?search=International%20Space%20Station&limit=10".into(),
            ttl: Duration::from_secs(900),
            content_type: "application/json; charset=utf-8",
            extra_headers: vec![("Accept", "application/json")],
            persist_disk: true,
        }),
        "/api/hazards/usgs-focal" => Ok(UpstreamSpec {
            cache_key: "w2:usgs_focal".into(),
            url: "https://earthquake.usgs.gov/fdsnws/event/1/query?format=geojson&limit=30&producttype=focal-mechanism".into(),
            ttl: Duration::from_secs(900),
            content_type: "application/json; charset=utf-8",
            extra_headers: vec![("Accept", "application/json")],
            persist_disk: true,
        }),
        "/api/earth/submarine-cables-v3" => Ok(UpstreamSpec {
            cache_key: "w2:subsea_cables_v3".into(),
            url: "https://www.submarinecablemap.com/api/v3/cable/cable-geo.json".into(),
            ttl: Duration::from_secs(24 * 3600),
            content_type: "application/json; charset=utf-8",
            extra_headers: vec![("Accept", "application/json")],
            persist_disk: true,
        }),
        // --- Wave 2 Phase 12: Ionosphere, Global HF RF & SWPC+ ---
        "/api/space/wspr" => Ok(UpstreamSpec {
            cache_key: "w2:wspr_live".into(),
            url: "https://db1.wspr.live/?query=SELECT+tx_sign,rx_sign,tx_lat,tx_lon,rx_lat,rx_lon,band,snr,distance,frequency+FROM+wspr.rx+WHERE+time+%3E+now()-INTERVAL+15+MINUTE+AND+distance+%3E+1500+ORDER+BY+distance+DESC+LIMIT+800+FORMAT+JSON".into(),
            ttl: Duration::from_secs(120),
            content_type: "application/json; charset=utf-8",
            extra_headers: vec![("Accept", "application/json")],
            persist_disk: true,
        }),
        "/api/space/ionosonde" => Ok(UpstreamSpec {
            cache_key: "w2:kc2g_ionosonde".into(),
            url: "https://prop.kc2g.com/api/stations.json".into(),
            ttl: Duration::from_secs(900),
            content_type: "application/json; charset=utf-8",
            extra_headers: vec![("Accept", "application/json")],
            persist_disk: true,
        }),
        "/api/space/drap" => Ok(UpstreamSpec {
            cache_key: "w2:swpc_drap".into(),
            url: "https://services.swpc.noaa.gov/text/drap_global_frequencies.txt".into(),
            ttl: Duration::from_secs(300),
            content_type: "text/plain; charset=utf-8",
            extra_headers: vec![],
            persist_disk: true,
        }),
        "/api/space/goes-protons" => Ok(UpstreamSpec {
            cache_key: "w2:goes_protons".into(),
            url: "https://services.swpc.noaa.gov/json/goes/primary/integral-protons-1-day.json".into(),
            ttl: Duration::from_secs(300),
            content_type: "application/json; charset=utf-8",
            extra_headers: vec![("Accept", "application/json")],
            persist_disk: true,
        }),
        "/api/space/goes-electrons" => Ok(UpstreamSpec {
            cache_key: "w2:goes_electrons".into(),
            url: "https://services.swpc.noaa.gov/json/goes/primary/integral-electrons-1-day.json".into(),
            ttl: Duration::from_secs(300),
            content_type: "application/json; charset=utf-8",
            extra_headers: vec![("Accept", "application/json")],
            persist_disk: true,
        }),
        "/api/space/f107" => Ok(UpstreamSpec {
            cache_key: "w2:swpc_f107".into(),
            url: "https://services.swpc.noaa.gov/json/f107_cm_flux.json".into(),
            ttl: Duration::from_secs(1800),
            content_type: "application/json; charset=utf-8",
            extra_headers: vec![("Accept", "application/json")],
            persist_disk: true,
        }),
        "/api/space/solar-suvi" => Ok(UpstreamSpec {
            cache_key: "w2:solar_suvi_171".into(),
            url: "https://services.swpc.noaa.gov/images/animations/suvi/primary/171/latest.png".into(),
            ttl: Duration::from_secs(600),
            content_type: "image/png",
            extra_headers: vec![],
            persist_disk: true,
        }),
        // --- Wave 2 Phase 13: Shooting Stars (GMN), Neutrinos (IceCube), GRBs & CERN ---
        "/api/space/gmn-meteors" => Ok(UpstreamSpec {
            cache_key: "w2:gmn_meteors".into(),
            url: "https://globalmeteornetwork.org/data/traj_summary_data/daily/traj_summary_yesterday.txt".into(),
            ttl: Duration::from_secs(6 * 3600),
            content_type: "text/plain; charset=utf-8",
            extra_headers: vec![],
            persist_disk: true,
        }),
        "/api/space/icecube-neutrinos" => Ok(UpstreamSpec {
            cache_key: "w2:icecube_neutrinos".into(),
            url: "https://gcn.gsfc.nasa.gov/amon_icecube_gold_bronze_events.html".into(),
            ttl: Duration::from_secs(1800),
            content_type: "text/html; charset=utf-8",
            extra_headers: vec![],
            persist_disk: true,
        }),
        "/api/space/grbweb" => Ok(UpstreamSpec {
            cache_key: "w2:grbweb_summary".into(),
            url: "https://user-web.icecube.wisc.edu/~grbweb_public/Summary_table.txt".into(),
            ttl: Duration::from_secs(3600),
            content_type: "text/plain; charset=utf-8",
            extra_headers: vec![],
            persist_disk: true,
        }),
        "/api/space/cern-lhc" => Ok(UpstreamSpec {
            cache_key: "w2:cern_lhc1".into(),
            url: "https://vistar-capture.s3.cern.ch/lhc1.png".into(),
            ttl: Duration::from_secs(300),
            content_type: "image/png",
            extra_headers: vec![],
            persist_disk: true,
        }),
        // --- Wave 2 Phase 14: Deep Earth, Geomag, Cryosphere, Floods & France Grid ---
        "/api/earth/gfz-hp30" => {
            let now = Utc::now();
            let start = (now - chrono::Duration::hours(24)).format("%Y-%m-%dT%H:%M:%SZ");
            let end = now.format("%Y-%m-%dT%H:%M:%SZ");
            Ok(UpstreamSpec {
                cache_key: "w2:gfz_hp30".into(),
                url: format!("https://kp.gfz.de/app/json/?start={start}&end={end}&index=Hp30"),
                ttl: Duration::from_secs(900),
                content_type: "application/json; charset=utf-8",
                extra_headers: vec![("Accept", "application/json")],
                persist_disk: true,
            })
        }
        "/api/earth/geomag-obs" => Ok(UpstreamSpec {
            cache_key: "w2:usgs_geomag_obs".into(),
            url: "https://geomag.usgs.gov/ws/observatories/".into(),
            ttl: Duration::from_secs(24 * 3600),
            content_type: "application/json; charset=utf-8",
            extra_headers: vec![("Accept", "application/json")],
            persist_disk: true,
        }),
        "/api/earth/vedur-quakes" => {
            let now = Utc::now();
            let start = (now - chrono::Duration::hours(48)).format("%Y-%m-%dT%H:%M:%SZ");
            let end = now.format("%Y-%m-%dT%H:%M:%SZ");
            Ok(UpstreamSpec {
                cache_key: "w2:vedur_quakes".into(),
                url: format!("https://api.vedur.is/quakes/events?start_time={start}&end_time={end}&size_min=1.5"),
                ttl: Duration::from_secs(300),
                content_type: "application/json; charset=utf-8",
                extra_headers: vec![("Accept", "application/json")],
                persist_disk: true,
            })
        }
        "/api/earth/icebergs" => Ok(UpstreamSpec {
            cache_key: "w2:usnic_icebergs".into(),
            url: "https://usicecenter.gov/pub/Iceberg_Tabular.csv".into(),
            ttl: Duration::from_secs(12 * 3600),
            content_type: "text/csv; charset=utf-8",
            extra_headers: vec![],
            persist_disk: true,
        }),
        "/api/earth/uk-floods" => Ok(UpstreamSpec {
            cache_key: "w2:uk_ea_floods".into(),
            url: "https://environment.data.gov.uk/flood-monitoring/id/floods".into(),
            ttl: Duration::from_secs(900),
            content_type: "application/json; charset=utf-8",
            extra_headers: vec![("Accept", "application/json")],
            persist_disk: true,
        }),
        "/api/earth/usgs-water" => Ok(UpstreamSpec {
            cache_key: "w2:usgs_water".into(),
            url: "https://api.waterdata.usgs.gov/ogcapi/v0/collections/latest-continuous/items?parameter_code=00060&limit=120&f=json".into(),
            ttl: Duration::from_secs(900),
            content_type: "application/json; charset=utf-8",
            extra_headers: vec![("Accept", "application/json")],
            persist_disk: true,
        }),
        "/api/energy/france-eco2mix" => Ok(UpstreamSpec {
            cache_key: "w2:france_eco2mix".into(),
            url: "https://odre.opendatasoft.com/api/explore/v2.1/catalog/datasets/eco2mix-national-tr/records?limit=5&order_by=date_heure%20desc".into(),
            ttl: Duration::from_secs(900),
            content_type: "application/json; charset=utf-8",
            extra_headers: vec![("Accept", "application/json")],
            persist_disk: true,
        }),
        // --- Wave 2 Phase 15: Global OSINT, Tor, RIPE Atlas, IXPs, Cyber & Decentralized Infra ---
        "/api/osint/tor-exits" => Ok(UpstreamSpec {
            cache_key: "w2:tor_exits".into(),
            url: "https://onionoo.torproject.org/details?running=true&flag=Exit&fields=nickname,country,as,latitude,longitude,observed_bandwidth&limit=300".into(),
            ttl: Duration::from_secs(3600),
            content_type: "application/json; charset=utf-8",
            extra_headers: vec![("Accept", "application/json")],
            persist_disk: true,
        }),
        "/api/osint/ripe-atlas" => Ok(UpstreamSpec {
            cache_key: "w2:ripe_atlas".into(),
            url: "https://atlas.ripe.net/api/v2/probes/?status=1&page_size=200".into(),
            ttl: Duration::from_secs(6 * 3600),
            content_type: "application/json; charset=utf-8",
            extra_headers: vec![("Accept", "application/json")],
            persist_disk: true,
        }),
        "/api/osint/peeringdb-ix" => Ok(UpstreamSpec {
            cache_key: "w2:peeringdb_ix".into(),
            url: "https://www.peeringdb.com/api/ix?limit=250".into(),
            ttl: Duration::from_secs(12 * 3600),
            content_type: "application/json; charset=utf-8",
            extra_headers: vec![("Accept", "application/json")],
            persist_disk: true,
        }),
        "/api/osint/ransomware" => Ok(UpstreamSpec {
            cache_key: "w2:ransomware_live".into(),
            url: "https://api.ransomware.live/v2/recentvictims".into(),
            ttl: Duration::from_secs(1800),
            content_type: "application/json; charset=utf-8",
            extra_headers: vec![("Accept", "application/json")],
            persist_disk: true,
        }),
        "/api/osint/feodo" => Ok(UpstreamSpec {
            cache_key: "w2:feodo_botnet".into(),
            url: "https://feodotracker.abuse.ch/downloads/ipblocklist.json".into(),
            ttl: Duration::from_secs(900),
            content_type: "application/json; charset=utf-8",
            extra_headers: vec![("Accept", "application/json")],
            persist_disk: true,
        }),
        "/api/osint/bitnodes" => Ok(UpstreamSpec {
            cache_key: "w2:bitnodes_latest".into(),
            url: "https://bitnodes.io/api/v1/snapshots/latest/".into(),
            ttl: Duration::from_secs(1800),
            content_type: "application/json; charset=utf-8",
            extra_headers: vec![("Accept", "application/json")],
            persist_disk: true,
        }),
        "/api/osint/lightning-hubs" => Ok(UpstreamSpec {
            cache_key: "w2:mempool_lightning".into(),
            url: "https://mempool.space/api/v1/lightning/nodes/rankings/connectivity".into(),
            ttl: Duration::from_secs(1800),
            content_type: "application/json; charset=utf-8",
            extra_headers: vec![("Accept", "application/json")],
            persist_disk: true,
        }),
        // --- Wave 2 Phase 16: Global Ferries ---
        "/api/transit/bc-ferries" => Ok(UpstreamSpec {
            cache_key: "w2:bc_ferries".into(),
            url: "https://www.bcferriesapi.ca/v2/capacity/".into(),
            ttl: Duration::from_secs(300),
            content_type: "application/json; charset=utf-8",
            extra_headers: vec![("Accept", "application/json")],
            persist_disk: true,
        }),
        _ => Err((
            404,
            "Not Found",
            format!("Unknown route '{path}'. Try /health"),
        )),
    }
}

async fn handle_aircraft_point(
    stream: &TcpStream,
    state: &AppState,
    query: &str,
    accept_gzip: bool,
) -> Result<(), String> {
    let params = parse_query_params(query);
    let Some(lat) = params.get("lat").and_then(|s| s.parse::<f64>().ok()).filter(|v| v.is_finite() && (-90.0..=90.0).contains(v)) else {
        return send_json_error(stream, 400, "Bad Request", "Missing or invalid 'lat'").await;
    };
    let Some(lon) = params.get("lon").and_then(|s| s.parse::<f64>().ok()).filter(|v| v.is_finite() && (-180.0..=180.0).contains(v)) else {
        return send_json_error(stream, 400, "Bad Request", "Missing or invalid 'lon'").await;
    };
    let dist = params
        .get("dist")
        .and_then(|s| s.parse::<f64>().ok())
        .unwrap_or(250.0)
        .clamp(10.0, 250.0);

    // Tighter 5s RAM cache for close-zoom airport queries (<=90 NM), 12s for regional 250 NM
    let ttl = if dist <= 90.0 {
        Duration::from_secs(5)
    } else {
        Duration::from_secs(12)
    };
    let cache_key = format!("aircraft:pt:{:.1}:{:.1}:{:.0}", lat, lon, dist);
    {
        let cache = state.cache.read().await;
        if let Some(entry) = cache.get(&cache_key) {
            if entry.is_fresh() {
                return send_response(
                    stream,
                    200,
                    "OK",
                    "application/json; charset=utf-8",
                    Some("HIT"),
                    &[],
                    accept_gzip,
                    entry.body.as_slice(),
                )
                .await;
            }
        }
    }

    let now_unix = Utc::now().timestamp();
    let al_url = format!("https://api.airplanes.live/v2/point/{lat:.2}/{lon:.2}/{dist:.0}");
    let fi_url = format!("https://opendata.adsb.fi/api/v3/lat/{lat:.2}/lon/{lon:.2}/dist/{dist:.0}");
    let (al_res, fi_res) = tokio::join!(
        state.client.get(&al_url).timeout(Duration::from_secs(6)).send(),
        state.client.get(&fi_url).timeout(Duration::from_secs(6)).send(),
    );

    let mut merged: HashMap<String, RelayAircraftWire> = HashMap::with_capacity(512);
    let mut srcs: Vec<&'static str> = Vec::new();
    for (res, tag) in [(al_res, "AIRPLANES.LIVE"), (fi_res, "ADSB.FI")] {
        if let Ok(resp) = res {
            if resp.status().is_success() {
                if let Ok(body) = resp.text().await {
                    let parsed = parse_adsbv2_wire(&body, false, now_unix);
                    if !parsed.is_empty() {
                        srcs.push(tag);
                        for ac in parsed {
                            merge_wire_aircraft(&mut merged, ac);
                        }
                    }
                }
            }
        }
    }
    if merged.is_empty() {
        let one_url = format!("https://api.adsb.one/v2/point/{lat:.2}/{lon:.2}/{dist:.0}");
        if let Ok(resp) = state.client.get(&one_url).timeout(Duration::from_secs(6)).send().await {
            if resp.status().is_success() {
                if let Ok(body) = resp.text().await {
                    let parsed = parse_adsbv2_wire(&body, false, now_unix);
                    if !parsed.is_empty() {
                        srcs.push("ADSB.ONE");
                        for ac in parsed {
                            merge_wire_aircraft(&mut merged, ac);
                        }
                    }
                }
            }
        }
    }

    let source_str = if srcs.is_empty() {
        "EMPTY".to_string()
    } else {
        srcs.join("+")
    };
    let list: Vec<&RelayAircraftWire> = merged.values().collect();
    let resp_obj = RelayGlobalAircraftResponse {
        updated_unix: now_unix,
        source: &source_str,
        aircraft: list,
    };
    let bytes = serde_json::to_vec(&resp_obj).unwrap_or_else(|_| b"{}".to_vec());
    if !merged.is_empty() {
        let mut cache = state.cache.write().await;
        cache.insert(
            cache_key,
            CacheEntry {
                body: Arc::new(bytes.clone()),
                content_type: Arc::new("application/json; charset=utf-8".to_string()),
                fetched_at: Instant::now(),
                ttl,
            },
        );
    }
    send_response(
        stream,
        200,
        "OK",
        "application/json; charset=utf-8",
        Some("MISS"),
        &[("X-Terra-Source", source_str.as_str())],
        accept_gzip,
        &bytes,
    )
    .await
}

async fn handle_aircraft_enrich(
    stream: &TcpStream,
    state: &AppState,
    query: &str,
    accept_gzip: bool,
) -> Result<(), String> {
    let params = parse_query_params(query);
    let icao24 = params
        .get("icao24")
        .map(|s| s.trim().to_ascii_uppercase())
        .filter(|s| s.len() == 6 && s.bytes().all(|b| b.is_ascii_hexdigit()))
        .unwrap_or_default();
    if icao24.is_empty() {
        return send_json_error(
            stream,
            400,
            "Bad Request",
            "Missing or invalid 6-hex-char 'icao24' query parameter",
        )
        .await;
    }
    let callsign = params
        .get("callsign")
        .map(|s| s.trim().to_ascii_uppercase())
        .filter(|s| s.len() >= 3 && s.len() <= 12 && s.bytes().all(|b| b.is_ascii_alphanumeric()))
        .unwrap_or_default();

    let now_unix = Utc::now().timestamp();
    let av_db = state.aviation_db.read().await.clone();
    let mut payload = AircraftEnrichPayload {
        icao24: icao24.clone(),
        airframe_fetched_unix: now_unix,
        ..Default::default()
    };
    let mut source_parts: Vec<&'static str> = Vec::new();

    // 1. Sub-millisecond local OpenSky + tar1090-db airframe lookup!
    if let Some(af) = av_db.airframes.get(&icao24) {
        payload.registration = af.registration.clone();
        payload.manufacturer = af.manufacturer.clone();
        payload.model = af.model.clone();
        payload.icao_type = af.icao_type.clone();
        payload.owner_operator = af.owner_operator.clone();
        source_parts.push("LOCAL-AIRFRAME");
    } else {
        // Fallback to HexDB only if completely absent from all 700,000+ local airframes
        let url = format!(
            "https://hexdb.io/api/v1/aircraft/{}",
            icao24.to_ascii_lowercase()
        );
        if let Ok(resp) = state
            .client
            .get(&url)
            .timeout(Duration::from_secs(6))
            .send()
            .await
        {
            if resp.status().is_success() {
                if let Ok(v) = resp.json::<Value>().await {
                    let gs = |k: &str| {
                        v.get(k)
                            .and_then(|x| x.as_str())
                            .map(|s| s.trim().to_string())
                            .unwrap_or_default()
                    };
                    payload.registration = gs("Registration");
                    payload.manufacturer = gs("Manufacturer");
                    payload.model = gs("Type");
                    payload.icao_type = gs("ICAOTypeCode").to_ascii_uppercase();
                    payload.owner_operator = gs("RegisteredOwners");
                    source_parts.push("HEXDB-AIRFRAME");
                }
            }
        }
    }

    // 2. Shared 12-hour per-callsign flight plan route cache (persisted on NVMe!)
    if !callsign.is_empty() {
        payload.route_callsign = callsign.clone();
        let cached_route = {
            let guard = state.routes_cache.read().await;
            guard
                .get(&callsign)
                .filter(|r| (now_unix - r.fetched_unix) < ROUTE_CACHE_TTL_SECS)
                .cloned()
        };

        let resolved_route = if let Some(cr) = cached_route {
            source_parts.push("ROUTE-CACHE");
            Some(cr)
        } else {
            let mut found: Option<CachedRoute> = None;
            // 1) Try HexDB route lookup
            let url = format!("https://hexdb.io/api/v1/route/icao/{callsign}");
            if let Ok(resp) = state
                .client
                .get(&url)
                .timeout(Duration::from_secs(5))
                .send()
                .await
            {
                if resp.status().is_success() {
                    if let Ok(v) = resp.json::<Value>().await {
                        if let Some(route_str) = v.get("route").and_then(|x| x.as_str()).map(str::trim) {
                            let mut parts = route_str.split('-');
                            let orig = parts.next().unwrap_or("").trim().to_ascii_uppercase();
                            let dest = parts.next_back().unwrap_or("").trim().to_ascii_uppercase();
                            if orig.len() >= 3 && dest.len() >= 3 && orig != dest {
                                source_parts.push("HEXDB-ROUTE");
                                found = Some(CachedRoute {
                                    origin_icao: orig,
                                    dest_icao: dest,
                                    route_str: route_str.to_string(),
                                    fetched_unix: now_unix,
                                });
                            }
                        }
                    }
                }
            }
            // 2) Fallback to adsbdb.com (rich commercial route + airframe DB, keyless <512 req/min!)
            if found.is_none() {
                let db_url = format!("https://api.adsbdb.com/v0/aircraft/{icao24}?callsign={callsign}");
                if let Ok(resp) = state
                    .client
                    .get(&db_url)
                    .timeout(Duration::from_secs(5))
                    .send()
                    .await
                {
                    if resp.status().is_success() {
                        if let Ok(v) = resp.json::<Value>().await {
                            if let Some(r) = v.get("response") {
                                if payload.model.is_empty() {
                                    if let Some(ac) = r.get("aircraft") {
                                        if let Some(s) = ac.get("registration").and_then(|x| x.as_str()) {
                                            if payload.registration.is_empty() { payload.registration = s.trim().to_string(); }
                                        }
                                        if let Some(s) = ac.get("manufacturer").and_then(|x| x.as_str()) {
                                            if payload.manufacturer.is_empty() { payload.manufacturer = s.trim().to_string(); }
                                        }
                                        if let Some(s) = ac.get("type").and_then(|x| x.as_str()) {
                                            payload.model = s.trim().to_string();
                                        }
                                        if let Some(s) = ac.get("icao_type").and_then(|x| x.as_str()) {
                                            if payload.icao_type.is_empty() { payload.icao_type = s.trim().to_ascii_uppercase(); }
                                        }
                                        if let Some(s) = ac.get("registered_owner").and_then(|x| x.as_str()) {
                                            if payload.owner_operator.is_empty() { payload.owner_operator = s.trim().to_string(); }
                                        }
                                    }
                                }
                                if let Some(fr) = r.get("flightroute") {
                                    let orig = fr.get("origin").and_then(|o| o.get("icao_code")).and_then(|x| x.as_str()).unwrap_or("").trim().to_ascii_uppercase();
                                    let dest = fr.get("destination").and_then(|d| d.get("icao_code")).and_then(|x| x.as_str()).unwrap_or("").trim().to_ascii_uppercase();
                                    if orig.len() >= 3 && dest.len() >= 3 && orig != dest {
                                        source_parts.push("ADSBDB-ROUTE");
                                        found = Some(CachedRoute {
                                            origin_icao: orig.clone(),
                                            dest_icao: dest.clone(),
                                            route_str: format!("{orig}-{dest}"),
                                            fetched_unix: now_unix,
                                        });
                                    }
                                }
                            }
                        }
                    }
                }
            }
            if let Some(ref cr) = found {
                let mut guard = state.routes_cache.write().await;
                guard.insert(callsign.clone(), cr.clone());
                if guard.len() > 20_000 {
                    let cutoff = now_unix - ROUTE_CACHE_TTL_SECS;
                    guard.retain(|_, v| v.fetched_unix >= cutoff);
                }
                if let Ok(bytes) = serde_json::to_vec(&*guard) {
                    let _ = fs::write(state.cache_dir.join("routes_cache.json"), bytes);
                }
            }
            found
        };

        // 3. Sub-millisecond local OurAirports coordinate lookup (zero HexDB airport calls!)
        if let Some(cr) = resolved_route {
            payload.origin_icao = cr.origin_icao.clone();
            payload.dest_icao = cr.dest_icao.clone();
            payload.route_str = cr.route_str;
            payload.route_fetched_unix = cr.fetched_unix;

            if let Some(ap) = av_db.airports.get(&cr.origin_icao) {
                payload.origin_name = ap.label.clone();
                payload.origin_lat_lon = Some((ap.lat_deg, ap.lon_deg));
            }
            if let Some(ap) = av_db.airports.get(&cr.dest_icao) {
                payload.dest_name = ap.label.clone();
                payload.dest_lat_lon = Some((ap.lat_deg, ap.lon_deg));
            }
            if payload.origin_lat_lon.is_some() || payload.dest_lat_lon.is_some() {
                source_parts.push("LOCAL-AIRPORTS");
            }
        }
    }

    let src_tag = if source_parts.is_empty() {
        "MISS".to_string()
    } else {
        source_parts.join("+")
    };
    let body = serde_json::to_vec(&payload).unwrap_or_else(|_| b"{}".to_vec());
    send_response(
        stream,
        200,
        "OK",
        "application/json; charset=utf-8",
        Some("ENRICH"),
        &[("X-Terra-Enrich-Source", src_tag.as_str())],
        accept_gzip,
        &body,
    )
    .await
}

fn simple_fnv1a64(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

// ============================================================================
// Phase 2: 24/7 Global Ships AIS Collector, Global Open-Meteo Collector & Radar/GIBS Cache
// ============================================================================

fn rebuild_ships_snapshot(guard: &mut GlobalShipsState) {
    let now_unix = Utc::now().timestamp();
    let cutoff = now_unix - 25 * 60;
    guard.ships.retain(|_, s| s.ts >= cutoff);
    if !guard.ships.is_empty() && guard.source != "BOOTING" {
        guard.updated_unix = now_unix;
    }
    let list: Vec<&RelayShipWire> = guard.ships.values().collect();
    let resp = RelayGlobalShipsResponse {
        updated_unix: guard.updated_unix,
        source: &guard.source,
        ships: list,
    };
    if let Ok(bytes) = serde_json::to_vec(&resp) {
        guard.json_bytes = Arc::new(bytes);
    }
}

fn apply_ship_meta(ship: &mut RelayShipWire, meta: &ShipMetaRecord) {
    if !meta.name.is_empty() {
        ship.n = meta.name.clone();
    }
    if !meta.callsign.is_empty() {
        ship.cs = meta.callsign.clone();
    }
    if meta.imo.is_some() {
        ship.imo = meta.imo;
    }
    if !meta.destination.is_empty() {
        ship.d = meta.destination.clone();
    }
    if meta.ship_type > 0 {
        ship.st = meta.ship_type;
    }
    if meta.draught_m.is_some() {
        ship.dr = meta.draught_m;
    }
    if meta.length_m.is_some() {
        ship.ln = meta.length_m;
    }
    if meta.beam_m.is_some() {
        ship.bm = meta.beam_m;
    }
}

async fn run_global_ships_digitraffic_collector(state: AppState) {
    let mut cycle = 0u64;
    loop {
        if cycle % 15 == 0 {
            if let Ok(resp) = state
                .client
                .get("https://meri.digitraffic.fi/api/ais/v1/vessels")
                .header("Digitraffic-User", "TERRA-MCTL-Relay/0.2")
                .header("Accept", "application/json")
                .timeout(Duration::from_secs(15))
                .send()
                .await
            {
                if resp.status().is_success() {
                    if let Ok(body) = resp.text().await {
                        if let Ok(arr) = serde_json::from_str::<Vec<Value>>(&body) {
                            let mut guard = state.global_ships.write().await;
                            for v in arr {
                                let Some(mmsi) = v.get("mmsi").and_then(|x| x.as_u64()) else { continue };
                                let rec = ShipMetaRecord {
                                    name: v.get("name").and_then(|x| x.as_str()).unwrap_or("").trim().to_string(),
                                    callsign: v.get("callSign").and_then(|x| x.as_str()).unwrap_or("").trim().to_string(),
                                    imo: v.get("imo").and_then(|x| x.as_u64()).filter(|&i| i > 0),
                                    destination: v.get("destination").and_then(|x| x.as_str()).unwrap_or("").trim().to_string(),
                                    ship_type: v.get("shipType").and_then(|x| x.as_u64()).unwrap_or(0) as u8,
                                    draught_m: v.get("draught").and_then(|x| x.as_f64()).filter(|&d| d > 0.0).map(|d| (d * 0.1) as f32),
                                    length_m: match (
                                        v.get("referencePointA").and_then(|x| x.as_u64()),
                                        v.get("referencePointB").and_then(|x| x.as_u64()),
                                    ) {
                                        (Some(a), Some(b)) if a + b > 0 => Some((a + b).min(600) as u16),
                                        _ => None,
                                    },
                                    beam_m: match (
                                        v.get("referencePointC").and_then(|x| x.as_u64()),
                                        v.get("referencePointD").and_then(|x| x.as_u64()),
                                    ) {
                                        (Some(c), Some(d)) if c + d > 0 => Some((c + d).min(120) as u16),
                                        _ => None,
                                    },
                                };
                                if let Some(sh) = guard.ships.get_mut(&mmsi) {
                                    apply_ship_meta(sh, &rec);
                                }
                                guard.meta.insert(mmsi, rec);
                            }
                        }
                    }
                }
            }
        }

        if let Ok(resp) = state
            .client
            .get("https://meri.digitraffic.fi/api/ais/v1/locations")
            .header("Digitraffic-User", "TERRA-MCTL-Relay/0.2")
            .header("Accept", "application/json")
            .timeout(Duration::from_secs(15))
            .send()
            .await
        {
            if resp.status().is_success() {
                if let Ok(body) = resp.text().await {
                    if let Ok(root) = serde_json::from_str::<Value>(&body) {
                        if let Some(feats) = root.get("features").and_then(|v| v.as_array()) {
                            let now_unix = Utc::now().timestamp();
                            let mut guard = state.global_ships.write().await;
                            for f in feats.iter().take(2_500) {
                                let Some(mmsi) = f.get("mmsi").and_then(|v| v.as_u64()) else { continue };
                                let Some(coords) = f.get("geometry").and_then(|g| g.get("coordinates")).and_then(|c| c.as_array()) else { continue };
                                if coords.len() < 2 { continue; }
                                let (Some(lon), Some(lat)) = (coords[0].as_f64(), coords[1].as_f64()) else { continue };
                                if !lat.is_finite() || !lon.is_finite() || lat.abs() > 90.0 || lon.abs() > 180.0 { continue; }
                                let props = f.get("properties");
                                let mut ship = RelayShipWire {
                                    m: mmsi,
                                    n: String::new(),
                                    cs: String::new(),
                                    imo: None,
                                    d: String::new(),
                                    st: 0,
                                    dr: None,
                                    ln: None,
                                    bm: None,
                                    la: lat,
                                    lo: lon,
                                    sog: props.and_then(|p| p.get("sog")).and_then(|v| v.as_f64()).unwrap_or(0.0),
                                    cog: props.and_then(|p| p.get("cog")).and_then(|v| v.as_f64()).unwrap_or(0.0),
                                    nav: props.and_then(|p| p.get("navStat")).and_then(|v| v.as_u64()).unwrap_or(0) as u8,
                                    ts: now_unix,
                                };
                                if let Some(meta) = guard.meta.get(&mmsi).cloned() {
                                    apply_ship_meta(&mut ship, &meta);
                                }
                                guard.ships.insert(mmsi, ship);
                            }
                            if !guard.source.contains("DIGITRAFFIC") {
                                if guard.source == "BOOTING" {
                                    guard.source = "DIGITRAFFIC".to_string();
                                } else {
                                    guard.source.push_str("+DIGITRAFFIC");
                                }
                            }
                            rebuild_ships_snapshot(&mut guard);
                        }
                    }
                }
            }
        }
        cycle = cycle.wrapping_add(1);
        tokio::time::sleep(Duration::from_secs(60)).await;
    }
}

fn parse_openwaters_wire(json: &str, now_unix: i64) -> Option<RelayShipWire> {
    let root: Value = serde_json::from_str(json).ok()?;
    if !root.get("type").and_then(|v| v.as_str()).is_some_and(|t| t.eq_ignore_ascii_case("event")) {
        return None;
    }
    let obj = root.get("data").or_else(|| root.get("payload")).unwrap_or(&root);
    let mmsi = obj
        .get("mmsi")
        .or_else(|| root.get("mmsi"))
        .and_then(|v| v.as_u64().or_else(|| v.as_str().and_then(|s| s.trim().parse().ok())))?;
    if mmsi == 0 {
        return None;
    }
    let lat = obj.get("lat").or_else(|| root.get("lat")).and_then(|v| v.as_f64())?;
    let lon = obj.get("lon").or_else(|| root.get("lon")).and_then(|v| v.as_f64())?;
    if !lat.is_finite() || !lon.is_finite() || lat.abs() > 90.0 || lon.abs() > 180.0 {
        return None;
    }
    Some(RelayShipWire {
        m: mmsi,
        n: obj.get("name").or_else(|| obj.get("vesselName")).and_then(|v| v.as_str()).unwrap_or("").trim().to_string(),
        cs: obj.get("callsign").and_then(|v| v.as_str()).unwrap_or("").trim().to_string(),
        imo: obj.get("imo").and_then(|v| v.as_u64()).filter(|&i| i > 0),
        d: obj.get("destination").and_then(|v| v.as_str()).unwrap_or("").trim().to_string(),
        st: obj.get("shipType").or_else(|| obj.get("type")).and_then(|v| v.as_u64()).unwrap_or(0) as u8,
        dr: None,
        ln: None,
        bm: None,
        la: lat,
        lo: lon,
        sog: obj.get("sog").or_else(|| obj.get("speed")).and_then(|v| v.as_f64()).unwrap_or(0.0),
        cog: obj.get("cog").or_else(|| obj.get("course")).or_else(|| obj.get("heading")).and_then(|v| v.as_f64()).unwrap_or(0.0),
        nav: obj.get("navStatus").and_then(|v| v.as_u64()).unwrap_or(0) as u8,
        ts: now_unix,
    })
}

async fn run_global_ships_openwaters_collector(state: AppState) {
    let ow_key = std::env::var("OPENWATERS_API_KEY")
        .ok()
        .filter(|s| !s.trim().is_empty());
    let ws_url = match ow_key {
        Some(ref k) => format!("wss://ais.openwaters.io/v1/stream?token={k}"),
        None => "wss://ais.openwaters.io/v1/stream".to_string(),
    };
    let mut backoff = 5u64;
    let mut cp_idx = 0usize;

    loop {
        if let Ok((mut ws, _)) = tokio_tungstenite::connect_async(&ws_url).await {
            let make_sub = |idx: usize| -> String {
                let bbox = if ow_key.is_some() {
                    [[-65.0_f64, -180.0_f64, 75.0_f64, 180.0_f64]]
                } else {
                    [OPENWATERS_CHOKEPOINTS[idx % OPENWATERS_CHOKEPOINTS.len()]]
                };
                serde_json::json!({"type": "subscribe", "bbox": bbox}).to_string()
            };
            if ws.send(Message::Text(make_sub(cp_idx).into())).await.is_ok() {
                println!("[terra-relay] Connected to Open Waters AIS stream");
                backoff = 5;
                let mut last_rotate = Instant::now();
                let mut last_flush = Instant::now();
                let mut dirty = false;

                loop {
                    if ow_key.is_none() && last_rotate.elapsed() >= Duration::from_secs(45) {
                        cp_idx = cp_idx.wrapping_add(1);
                        if ws.send(Message::Text(make_sub(cp_idx).into())).await.is_err() {
                            break;
                        }
                        last_rotate = Instant::now();
                    }
                    if dirty && last_flush.elapsed() >= Duration::from_secs(10) {
                        let mut guard = state.global_ships.write().await;
                        rebuild_ships_snapshot(&mut guard);
                        dirty = false;
                        last_flush = Instant::now();
                    }
                    match tokio::time::timeout(Duration::from_secs(12), ws.next()).await {
                        Ok(Some(Ok(msg))) => {
                            let txt = match msg {
                                Message::Text(t) => Some(t.to_string()),
                                Message::Binary(b) => String::from_utf8(b.to_vec()).ok(),
                                Message::Ping(p) => {
                                    let _ = ws.send(Message::Pong(p)).await;
                                    None
                                }
                                Message::Close(_) => break,
                                _ => None,
                            };
                            if let Some(s) = txt {
                                if let Some(mut ship) = parse_openwaters_wire(&s, Utc::now().timestamp()) {
                                    let mut guard = state.global_ships.write().await;
                                    if let Some(meta) = guard.meta.get(&ship.m).cloned() {
                                        apply_ship_meta(&mut ship, &meta);
                                    } else if let Some(prev) = guard.ships.get(&ship.m) {
                                        if ship.n.is_empty() { ship.n = prev.n.clone(); }
                                        if ship.st == 0 { ship.st = prev.st; }
                                        if ship.d.is_empty() { ship.d = prev.d.clone(); }
                                    }
                                    if guard.ships.len() < 15_000 || guard.ships.contains_key(&ship.m) {
                                        guard.ships.insert(ship.m, ship);
                                        if !guard.source.contains("OPENWATERS") {
                                            if guard.source == "BOOTING" {
                                                guard.source = "OPENWATERS".to_string();
                                            } else {
                                                guard.source.push_str("+OPENWATERS");
                                            }
                                        }
                                        dirty = true;
                                    }
                                }
                            }
                        }
                        Ok(Some(Err(_))) | Ok(None) => break,
                        Err(_) => continue,
                    }
                }
            }
        }
        tokio::time::sleep(Duration::from_secs(backoff)).await;
        backoff = (backoff * 2).min(60);
    }
}

fn build_global_weather_urls() -> (String, String) {
    let mut lats = Vec::with_capacity(288);
    let mut lons = Vec::with_capacity(288);
    for iy in 0..12 {
        let lat = -82.5 + (iy as f64) * 15.0;
        for ix in 0..24 {
            let lon = -172.5 + (ix as f64) * 15.0;
            lats.push(format!("{lat:.1}"));
            lons.push(format!("{lon:.1}"));
        }
    }
    let lat_q = lats.join(",");
    let lon_q = lons.join(",");
    let wx = format!(
        "https://api.open-meteo.com/v1/forecast?latitude={lat_q}&longitude={lon_q}&current=temperature_2m,cloud_cover,cloud_cover_low,cloud_cover_high,precipitation,wind_speed_10m,wind_direction_10m,visibility,relative_humidity_2m&wind_speed_unit=ms&forecast_days=1"
    );
    let aq = format!(
        "https://air-quality-api.open-meteo.com/v1/air-quality?latitude={lat_q}&longitude={lon_q}&current=us_aqi&forecast_days=1"
    );
    (wx, aq)
}

fn load_disk_global_weather(cache_dir: &Path) -> GlobalWeatherSnapshot {
    let gfs_wire = fs::read(cache_dir.join("noaa_gfs_global_grid.bin.gz"))
        .ok()
        .filter(|b| b.len() > 200)
        .map(Arc::new);
    let wx = fs::read(cache_dir.join("open_meteo_global_wx.json"))
        .ok()
        .filter(|b| b.len() > 200)
        .map(Arc::new);
    let aq = fs::read(cache_dir.join("open_meteo_global_aq.json"))
        .ok()
        .filter(|b| b.len() > 200)
        .map(Arc::new);
    GlobalWeatherSnapshot {
        gfs_wire_bytes: gfs_wire,
        gfs_tag: String::new(),
        wx_bytes: wx,
        aq_bytes: aq,
        updated_unix: 0,
    }
}

async fn run_global_weather_collector(state: AppState) {
    let (wx_url, aq_url) = build_global_weather_urls();
    let mut cycle: u64 = 0;
    loop {
        let mut sleep_secs = 3600u64; // Hourly NOAA GFS 0.25° refresh (zero Open-Meteo wx quota!)

        // 1. Refresh global AQI only every 3 hours (CAMS updates 12-hourly -> saves 83% Open-Meteo quota!)
        if cycle % 3 == 0 {
            if let Ok(resp) = state
                .client
                .get(&aq_url)
                .timeout(Duration::from_secs(20))
                .send()
                .await
            {
                if resp.status().is_success() {
                    if let Ok(bytes) = resp.bytes().await {
                        if bytes.len() > 500 {
                            let raw = bytes.to_vec();
                            let _ = fs::write(state.cache_dir.join("open_meteo_global_aq.json"), &raw);
                            let mut g = state.global_weather.write().await;
                            g.aq_bytes = Some(Arc::new(raw));
                        }
                    }
                }
            }
        }

        // 2. Primary Global Field: NOAA GFS 0.25° GRIB2 from AWS Open Data (1,440x721 -> 360x180, ZERO Open-Meteo calls!)
        let mut got_gfs = false;
        match gfs_grib::fetch_latest_gfs_global_grid(&state.client, 0).await {
            Ok(mut grid) => {
                let aq_opt = state.global_weather.read().await.aq_bytes.clone();
                if let Some(aq_b) = aq_opt {
                    if let Ok(aq_s) = std::str::from_utf8(aq_b.as_slice()) {
                        if let Some(aqi_288) = weather::parse_open_meteo_aqi_24x12(aq_s) {
                            grid.apply_aqi_overlay(&aqi_288);
                        }
                    }
                }
                if let Some(wire) = weather::encode_gfs_grid_wire(&grid) {
                    let wire_kb = wire.len() / 1024;
                    let _ = fs::write(state.cache_dir.join("noaa_gfs_global_grid.bin.gz"), &wire);
                    let mut g = state.global_weather.write().await;
                    g.gfs_tag = grid.source_tag.clone();
                    g.gfs_wire_bytes = Some(Arc::new(wire));
                    g.updated_unix = Utc::now().timestamp();
                    got_gfs = true;
                    println!(
                        "[terra-relay] Updated global 360x180 {} ({wire_kb} KiB gzipped; 0 Open-Meteo calls)",
                        grid.source_tag
                    );
                }
            }
            Err(e) => {
                eprintln!("[terra-relay] NOAA GFS 0.25° AWS fetch fallback: {e}");
            }
        }

        // 3. Fallback to legacy 24x12 Open-Meteo JSON ONLY if AWS GFS failed (every 4h max to respect quota!)
        if !got_gfs && cycle % 4 == 0 {
            let wx_res = state
                .client
                .get(&wx_url)
                .timeout(Duration::from_secs(20))
                .send()
                .await;
            match wx_res {
                Ok(resp) if resp.status().is_success() => {
                    if let Ok(bytes) = resp.bytes().await {
                        if bytes.len() > 500 {
                            let raw = bytes.to_vec();
                            let _ = fs::write(state.cache_dir.join("open_meteo_global_wx.json"), &raw);
                            let mut g = state.global_weather.write().await;
                            g.wx_bytes = Some(Arc::new(raw));
                            g.updated_unix = Utc::now().timestamp();
                            println!("[terra-relay] Updated fallback 24x12 Open-Meteo weather grid");
                        }
                    }
                }
                Ok(resp) if resp.status().as_u16() == 429 => {
                    sleep_secs = 1800;
                    eprintln!("[terra-relay] Open-Meteo fallback 429; backing off 30m");
                }
                _ => {
                    sleep_secs = 600;
                }
            }
        }
        cycle = cycle.wrapping_add(1);
        tokio::time::sleep(Duration::from_secs(sleep_secs)).await;
    }
}

async fn handle_rainviewer_tile(
    stream: &TcpStream,
    state: &AppState,
    query: &str,
) -> Result<(), String> {
    let params = parse_query_params(query);
    let path = params.get("path").map(|s| s.trim()).unwrap_or("");
    let size: u32 = params.get("size").and_then(|s| s.parse().ok()).unwrap_or(512);
    let z: u32 = params.get("z").and_then(|s| s.parse().ok()).unwrap_or(2);
    let x: u32 = params.get("x").and_then(|s| s.parse().ok()).unwrap_or(0);
    let y: u32 = params.get("y").and_then(|s| s.parse().ok()).unwrap_or(0);
    let valid_path = path.starts_with("/v2/")
        && path.len() <= 96
        && !path.contains("..")
        && path
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'-' | b'_'));
    if !valid_path || !matches!(size, 256 | 512) || z > 10 {
        return send_json_error(stream, 400, "Bad Request", "Invalid RainViewer tile params").await;
    }

    let hash = simple_fnv1a64(format!("{path}:{size}:{z}:{x}:{y}").as_bytes());
    let disk_file = state.cache_dir.join("radar").join(format!("rv_{hash:016x}.png"));
    if let Ok(meta) = fs::metadata(&disk_file) {
        if meta.modified().ok().and_then(|m| m.elapsed().ok()).is_some_and(|age| age < Duration::from_secs(900)) {
            if let Ok(bytes) = fs::read(&disk_file) {
                return send_response(
                    stream,
                    200,
                    "OK",
                    "image/png",
                    Some("HIT-DISK"),
                    &[("Cache-Control", "public, max-age=600")],
                    false,
                    &bytes,
                )
                .await;
            }
        }
    }

    let url = format!("https://tilecache.rainviewer.com{path}/{size}/{z}/{x}/{y}/2/1_1.png");
    match state.client.get(&url).timeout(Duration::from_secs(8)).send().await {
        Ok(resp) if resp.status().is_success() => match resp.bytes().await {
            Ok(bytes) => {
                let raw = bytes.to_vec();
                let _ = fs::write(&disk_file, &raw);
                send_response(
                    stream,
                    200,
                    "OK",
                    "image/png",
                    Some("MISS-CACHED"),
                    &[("Cache-Control", "public, max-age=600")],
                    false,
                    &raw,
                )
                .await
            }
            Err(e) => send_json_error(stream, 502, "Bad Gateway", &format!("RV read err: {e}")).await,
        },
        Ok(resp) => send_json_error(stream, resp.status().as_u16(), "Upstream Error", "RainViewer tile unavailable").await,
        Err(e) => send_json_error(stream, 502, "Bad Gateway", &format!("RV err: {e}")).await,
    }
}

async fn handle_sat_tile(
    stream: &TcpStream,
    state: &AppState,
    rest: &str,
) -> Result<(), String> {
    // Expected: `{layer}/{z}/{x}/{y}` (optional `.jpg`/`.jpeg` suffix on y)
    let mut parts = rest.split('/');
    let layer = parts.next().unwrap_or("");
    let z: u32 = match parts.next().and_then(|s| s.parse().ok()) {
        Some(v) if v <= 19 => v,
        _ => return send_json_error(stream, 400, "Bad Request", "Invalid satellite tile zoom").await,
    };
    let max_coord = 1u32 << z;
    let x: u32 = match parts.next().and_then(|s| s.parse().ok()) {
        Some(v) if v < max_coord => v,
        _ => return send_json_error(stream, 400, "Bad Request", "Invalid satellite tile x").await,
    };
    let y_raw = parts.next().unwrap_or("");
    let y_str = y_raw
        .strip_suffix(".jpg")
        .or_else(|| y_raw.strip_suffix(".jpeg"))
        .or_else(|| y_raw.strip_suffix(".png"))
        .unwrap_or(y_raw);
    let y: u32 = match y_str.parse() {
        Ok(v) if v < max_coord => v,
        _ => return send_json_error(stream, 400, "Bad Request", "Invalid satellite tile y").await,
    };

    let Some((resolved_layer, url, attr, content_type, max_age_secs)) =
        resolve_open_sat_tile_spec(layer, z, x, y)
    else {
        return send_json_error(
            stream,
            404,
            "Not Found",
            "No open high-res ortho available for tile/zoom",
        )
        .await;
    };

    let ext = if content_type == "image/png" { "png" } else { "jpg" };
    let tile_dir = state
        .cache_dir
        .join("sat_tiles")
        .join(resolved_layer)
        .join(z.to_string())
        .join(x.to_string());
    let disk_file = tile_dir.join(format!("{y}.{ext}"));
    let cache_fresh = if let Some(ttl_s) = max_age_secs {
        fs::metadata(&disk_file)
            .ok()
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age < Duration::from_secs(ttl_s))
    } else {
        true
    };
    if cache_fresh {
        if let Ok(bytes) = fs::read(&disk_file) {
            if bytes.len() > 200 {
                let cc = if max_age_secs.is_some() {
                    "public, max-age=21600"
                } else {
                    "public, max-age=2592000, immutable"
                };
                return send_response(
                    stream,
                    200,
                    "OK",
                    content_type,
                    Some("HIT-DISK"),
                    &[("Cache-Control", cc), ("X-Terra-Attribution", attr)],
                    false,
                    &bytes,
                )
                .await;
            }
        }
    }

    match state.client.get(&url).timeout(Duration::from_secs(10)).send().await {
        Ok(resp) if resp.status().is_success() => match resp.bytes().await {
            Ok(bytes) if bytes.len() > 200 => {
                let raw = bytes.to_vec();
                let _ = fs::create_dir_all(&tile_dir);
                let _ = fs::write(&disk_file, &raw);
                let cc = if max_age_secs.is_some() {
                    "public, max-age=21600"
                } else {
                    "public, max-age=2592000, immutable"
                };
                send_response(
                    stream,
                    200,
                    "OK",
                    content_type,
                    Some("MISS-CACHED"),
                    &[("Cache-Control", cc), ("X-Terra-Attribution", attr)],
                    false,
                    &raw,
                )
                .await
            }
            _ => send_json_error(stream, 404, "Not Found", "Empty satellite tile").await,
        },
        Ok(resp) => send_json_error(stream, resp.status().as_u16(), "Upstream Error", "Satellite tile unavailable").await,
        Err(e) => send_json_error(stream, 502, "Bad Gateway", &format!("Sat tile err: {e}")).await,
    }
}

/// Resolves 100% open, cacheable global & 8-country sub-meter aerial orthophoto tiles (`z0..=19`),
/// plus NASA GIBS VIIRS NRT Daily True Color (`z0..=9`) and Black Marble Night (`z0..=8`).
/// Returns `(layer_key, upstream_url, attribution, content_type, optional_ttl_secs)`.
fn resolve_open_sat_tile_spec(
    layer: &str,
    z: u32,
    x: u32,
    y: u32,
) -> Option<(&'static str, String, &'static str, &'static str, Option<u64>)> {
    let max_coord = 1u32 << z;
    let n = max_coord as f64;
    let lon_deg = ((x as f64 + 0.5) / n) * 360.0 - 180.0;
    let lat_rad = (std::f64::consts::PI * (1.0 - 2.0 * (y as f64 + 0.5) / n))
        .sinh()
        .atan();
    let lat_deg = lat_rad.to_degrees();

    let resolved: &'static str = match layer {
        "auto" => {
            if z <= 4 {
                "gibs"
            } else if z <= 13 {
                "s2"
            } else if (45.82..=47.82).contains(&lat_deg) && (5.96..=10.50).contains(&lon_deg) {
                "swisstopo"
            } else if (50.75..=53.55).contains(&lat_deg) && (3.35..=7.23).contains(&lon_deg) {
                "pdok"
            } else if (46.37..=49.02).contains(&lat_deg) && (9.53..=17.16).contains(&lon_deg) {
                "basemap_at"
            } else if (41.33..=51.10).contains(&lat_deg) && (-5.15..=9.56).contains(&lon_deg) {
                "ign"
            } else if (36.00..=43.80).contains(&lat_deg) && (-9.30..=4.35).contains(&lon_deg) {
                "pnoa"
            } else if z <= 18 && (49.00..=54.85).contains(&lat_deg) && (14.12..=24.15).contains(&lon_deg) {
                "gugik"
            } else if z <= 18 && (24.0..=45.6).contains(&lat_deg) && (122.9..=145.9).contains(&lon_deg) {
                "gsi_jp"
            } else if z <= 17 && (24.0..=50.0).contains(&lat_deg) && (-125.5..=-66.5).contains(&lon_deg) {
                "usgs"
            } else if z == 14 {
                "s2"
            } else {
                return None;
            }
        }
        "gibs" => "gibs",
        "s2" => "s2",
        "viirs" => {
            if z > 9 {
                return None;
            }
            "viirs"
        }
        "night" => {
            if z > 8 {
                return None;
            }
            "night"
        }
        "usgs" => "usgs",
        "ign" => "ign",
        "swisstopo" => "swisstopo",
        "pdok" => "pdok",
        "basemap_at" => "basemap_at",
        "pnoa" => "pnoa",
        "gsi_jp" => "gsi_jp",
        "gugik" => "gugik",
        _ => return None,
    };

    let (url, attr, ctype, ttl_s) = match resolved {
        "gibs" => (
            format!(
                "https://gibs.earthdata.nasa.gov/wmts/epsg3857/best/BlueMarble_NextGeneration/default/GoogleMapsCompatible_Level8/{z}/{y}/{x}.jpeg"
            ),
            "NASA GIBS Blue Marble",
            "image/jpeg",
            None,
        ),
        "viirs" => (
            format!(
                "https://gibs.earthdata.nasa.gov/wmts/epsg3857/best/VIIRS_SNPP_CorrectedReflectance_TrueColor/default/GoogleMapsCompatible_Level9/{z}/{y}/{x}.jpg"
            ),
            "NASA GIBS VIIRS NRT",
            "image/jpeg",
            Some(12 * 3600),
        ),
        "night" => (
            format!(
                "https://gibs.earthdata.nasa.gov/wmts/epsg3857/best/VIIRS_Black_Marble/default/2016-01-01/GoogleMapsCompatible_Level8/{z}/{y}/{x}.png"
            ),
            "NASA Black Marble Night",
            "image/png",
            None,
        ),
        "s2" => (
            format!(
                "https://tiles.maps.eox.at/wmts/1.0.0/s2cloudless-2025_3857/default/g/{z}/{y}/{x}.jpg"
            ),
            "EOxCloudless 2025 (Sentinel-2)",
            "image/jpeg",
            None,
        ),
        "usgs" => (
            format!(
                "https://basemap.nationalmap.gov/arcgis/rest/services/USGSImageryOnly/MapServer/tile/{z}/{y}/{x}"
            ),
            "USGS National Map / NAIP 30cm",
            "image/jpeg",
            None,
        ),
        "swisstopo" => (
            format!(
                "https://wmts.geo.admin.ch/1.0.0/ch.swisstopo.swissimage/default/current/3857/{z}/{x}/{y}.jpeg"
            ),
            "swisstopo SWISSIMAGE 10cm",
            "image/jpeg",
            None,
        ),
        "pdok" => (
            format!(
                "https://service.pdok.nl/hwh/luchtfotorgb/wmts/v1_0/Actueel_orthoHR/OGC:1.0:GoogleMapsCompatible/{z}/{x}/{y}.jpeg"
            ),
            "PDOK Luchtfoto NL 8cm",
            "image/jpeg",
            None,
        ),
        "basemap_at" => (
            format!(
                "https://mapsneu.wien.gv.at/basemap/bmaporthofoto30cm/normal/google3857/{z}/{y}/{x}.jpeg"
            ),
            "basemap.at Orthofoto 15cm",
            "image/jpeg",
            None,
        ),
        "ign" => (
            format!(
                "https://data.geopf.fr/wmts?SERVICE=WMTS&REQUEST=GetTile&VERSION=1.0.0&LAYER=ORTHOIMAGERY.ORTHOPHOTOS&STYLE=normal&TILEMATRIXSET=PM&TILEMATRIX={z}&TILEROW={y}&TILECOL={x}&FORMAT=image/jpeg"
            ),
            "IGN France Ortho 20cm",
            "image/jpeg",
            None,
        ),
        "pnoa" => (
            format!(
                "https://www.ign.es/wmts/pnoa-ma?SERVICE=WMTS&REQUEST=GetTile&VERSION=1.0.0&LAYER=OI.OrthoimageCoverage&STYLE=default&TILEMATRIXSET=GoogleMapsCompatible&FORMAT=image/jpeg&TILEMATRIX={z}&TILEROW={y}&TILECOL={x}"
            ),
            "IGN Spain PNOA 25cm",
            "image/jpeg",
            None,
        ),
        "gsi_jp" => (
            format!("https://cyberjapandata.gsi.go.jp/xyz/seamlessphoto/{z}/{x}/{y}.jpg"),
            "Japan GSI Seamlessphoto 20cm",
            "image/jpeg",
            None,
        ),
        "gugik" => (
            format!(
                "https://mapy.geoportal.gov.pl/wss/service/PZGIK/ORTO/WMTS/StandardResolution?SERVICE=WMTS&REQUEST=GetTile&VERSION=1.0.0&LAYER=ORTOFOTOMAPA&STYLE=default&TILEMATRIXSET=EPSG:3857&FORMAT=image/jpeg&TILEMATRIX=EPSG:3857:{z}&TILEROW={y}&TILECOL={x}"
            ),
            "Poland GUGiK Ortho 10cm",
            "image/jpeg",
            None,
        ),
        _ => return None,
    };
    Some((resolved, url, attr, ctype, ttl_s))
}

async fn handle_gibs_tile(
    stream: &TcpStream,
    state: &AppState,
    query: &str,
) -> Result<(), String> {
    let params = parse_query_params(query);
    let layer = params.get("layer").map(|s| s.trim()).unwrap_or("");
    let z: u32 = params.get("z").and_then(|s| s.parse().ok()).unwrap_or(1);
    let row: u32 = params.get("row").and_then(|s| s.parse().ok()).unwrap_or(0);
    let col: u32 = params.get("col").and_then(|s| s.parse().ok()).unwrap_or(0);
    let valid_layer = !layer.is_empty()
        && layer.len() <= 96
        && layer
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'));
    if !valid_layer || z > 6 || row > 64 || col > 128 {
        return send_json_error(stream, 400, "Bad Request", "Invalid GIBS tile params").await;
    }

    let disk_file = state
        .cache_dir
        .join("gibs")
        .join(format!("gibs_{layer}_{z}_{row}_{col}.png"));
    if let Ok(meta) = fs::metadata(&disk_file) {
        if meta.modified().ok().and_then(|m| m.elapsed().ok()).is_some_and(|age| age < Duration::from_secs(2700)) {
            if let Ok(bytes) = fs::read(&disk_file) {
                return send_response(
                    stream,
                    200,
                    "OK",
                    "image/png",
                    Some("HIT-DISK"),
                    &[("Cache-Control", "public, max-age=1800")],
                    false,
                    &bytes,
                )
                .await;
            }
        }
    }

    let url = format!(
        "https://gibs.earthdata.nasa.gov/wmts/epsg4326/best/{layer}/default/default/2km/{z}/{row}/{col}.png"
    );
    match state.client.get(&url).timeout(Duration::from_secs(10)).send().await {
        Ok(resp) if resp.status().is_success() => match resp.bytes().await {
            Ok(bytes) => {
                let raw = bytes.to_vec();
                let _ = fs::write(&disk_file, &raw);
                send_response(
                    stream,
                    200,
                    "OK",
                    "image/png",
                    Some("MISS-CACHED"),
                    &[("Cache-Control", "public, max-age=1800")],
                    false,
                    &raw,
                )
                .await
            }
            Err(e) => send_json_error(stream, 502, "Bad Gateway", &format!("GIBS read err: {e}")).await,
        },
        Ok(resp) => send_json_error(stream, resp.status().as_u16(), "Upstream Error", "GIBS tile unavailable").await,
        Err(e) => send_json_error(stream, 502, "Bad Gateway", &format!("GIBS err: {e}")).await,
    }
}

struct RelayNewsSource {
    id: &'static str,
    route: &'static str,
    url: &'static str,
    is_spaceflight_json: bool,
}

const RELAY_NEWS_SOURCES: &[RelayNewsSource] = &[
    RelayNewsSource { id: "AL-JAZEERA", route: "/api/news/aljazeera", url: "https://www.aljazeera.com/xml/rss/all.xml", is_spaceflight_json: false },
    RelayNewsSource { id: "DW-WORLD", route: "/api/news/dw", url: "https://rss.dw.com/xml/rss-en-world", is_spaceflight_json: false },
    RelayNewsSource { id: "NPR-WORLD", route: "/api/news/npr", url: "https://feeds.npr.org/1004/rss.xml", is_spaceflight_json: false },
    RelayNewsSource { id: "ABC-AU", route: "/api/news/abc-au", url: "https://www.abc.net.au/news/feed/51120/rss.xml", is_spaceflight_json: false },
    RelayNewsSource { id: "SUBTEL-CABLE", route: "/api/news/subtelforum", url: "https://subtelforum.com/category/cable-faults-maintenance/feed/", is_spaceflight_json: false },
    // Tier 1 Regional: BBC (6)
    RelayNewsSource { id: "BBC-AFRICA", route: "/api/news/bbc-africa", url: "https://feeds.bbci.co.uk/news/world/africa/rss.xml", is_spaceflight_json: false },
    RelayNewsSource { id: "BBC-ASIA", route: "/api/news/bbc-asia", url: "https://feeds.bbci.co.uk/news/world/asia/rss.xml", is_spaceflight_json: false },
    RelayNewsSource { id: "BBC-LATAM", route: "/api/news/bbc-latam", url: "https://feeds.bbci.co.uk/news/world/latin_america/rss.xml", is_spaceflight_json: false },
    RelayNewsSource { id: "BBC-MENA", route: "/api/news/bbc-mena", url: "https://feeds.bbci.co.uk/news/world/middle_east/rss.xml", is_spaceflight_json: false },
    RelayNewsSource { id: "BBC-EUROPE", route: "/api/news/bbc-europe", url: "https://feeds.bbci.co.uk/news/world/europe/rss.xml", is_spaceflight_json: false },
    RelayNewsSource { id: "BBC-US-CA", route: "/api/news/bbc-us-canada", url: "https://feeds.bbci.co.uk/news/world/us_and_canada/rss.xml", is_spaceflight_json: false },
    // Tier 1 Regional: France 24 (5)
    RelayNewsSource { id: "F24-AFRICA", route: "/api/news/france24-africa", url: "https://www.france24.com/en/africa/rss", is_spaceflight_json: false },
    RelayNewsSource { id: "F24-AMERICAS", route: "/api/news/france24-americas", url: "https://www.france24.com/en/americas/rss", is_spaceflight_json: false },
    RelayNewsSource { id: "F24-ASIAPAC", route: "/api/news/france24-asiapac", url: "https://www.france24.com/en/asia-pacific/rss", is_spaceflight_json: false },
    RelayNewsSource { id: "F24-MENA", route: "/api/news/france24-mena", url: "https://www.france24.com/en/middle-east/rss", is_spaceflight_json: false },
    RelayNewsSource { id: "F24-EUROPE", route: "/api/news/france24-europe", url: "https://www.france24.com/en/europe/rss", is_spaceflight_json: false },
    // Tier 1 Regional: Guardian (5)
    RelayNewsSource { id: "GDN-AFRICA", route: "/api/news/guardian-africa", url: "https://www.theguardian.com/world/africa/rss", is_spaceflight_json: false },
    RelayNewsSource { id: "GDN-AMERICAS", route: "/api/news/guardian-americas", url: "https://www.theguardian.com/world/americas/rss", is_spaceflight_json: false },
    RelayNewsSource { id: "GDN-ASIA", route: "/api/news/guardian-asia", url: "https://www.theguardian.com/world/asia/rss", is_spaceflight_json: false },
    RelayNewsSource { id: "GDN-MENA", route: "/api/news/guardian-mena", url: "https://www.theguardian.com/world/middleeast/rss", is_spaceflight_json: false },
    RelayNewsSource { id: "GDN-EUROPE", route: "/api/news/guardian-europe", url: "https://www.theguardian.com/world/europe-news/rss", is_spaceflight_json: false },
    // Tier 1 Regional: UN News (5, including Asia-Pacific!)
    RelayNewsSource { id: "UN-AFRICA", route: "/api/news/un-africa", url: "https://news.un.org/feed/subscribe/en/news/region/africa/feed/rss.xml", is_spaceflight_json: false },
    RelayNewsSource { id: "UN-AMERICAS", route: "/api/news/un-americas", url: "https://news.un.org/feed/subscribe/en/news/region/americas/feed/rss.xml", is_spaceflight_json: false },
    RelayNewsSource { id: "UN-ASIAPAC", route: "/api/news/un-asiapac", url: "https://news.un.org/feed/subscribe/en/news/region/asia-pacific/feed/rss.xml", is_spaceflight_json: false },
    RelayNewsSource { id: "UN-EUROPE", route: "/api/news/un-europe", url: "https://news.un.org/feed/subscribe/en/news/region/europe/feed/rss.xml", is_spaceflight_json: false },
    RelayNewsSource { id: "UN-MENA", route: "/api/news/un-mena", url: "https://news.un.org/feed/subscribe/en/news/region/middle-east/feed/rss.xml", is_spaceflight_json: false },
    // Tier 2 Regional Outlets
    RelayNewsSource { id: "AFRICANEWS", route: "/api/news/africanews", url: "https://www.africanews.com/feed/rss", is_spaceflight_json: false },
    RelayNewsSource { id: "ALLAFRICA", route: "/api/news/allafrica", url: "https://allafrica.com/tools/headlines/rdf/latest/headlines.rdf", is_spaceflight_json: false },
    RelayNewsSource { id: "DAILY-MAVERICK", route: "/api/news/dailymaverick", url: "https://www.dailymaverick.co.za/dmrss/", is_spaceflight_json: false },
    RelayNewsSource { id: "BA-TIMES", route: "/api/news/batimes", url: "https://www.batimes.com.ar/feed", is_spaceflight_json: false },
    RelayNewsSource { id: "MERCOPRESS", route: "/api/news/mercopress", url: "https://en.mercopress.com/rss/", is_spaceflight_json: false },
    RelayNewsSource { id: "AGENCIA-BR", route: "/api/news/agenciabrasil", url: "https://agenciabrasil.ebc.com.br/rss/internacional/feed.xml", is_spaceflight_json: false },
    RelayNewsSource { id: "MEXICO-NEWS", route: "/api/news/mexiconewsdaily", url: "https://mexiconewsdaily.com/feed/", is_spaceflight_json: false },
    RelayNewsSource { id: "CARIBBEAN-NG", route: "/api/news/caribbean", url: "https://www.caribbeannewsglobal.com/feed/", is_spaceflight_json: false },
    RelayNewsSource { id: "CBC-CANADA", route: "/api/news/cbc-canada", url: "https://www.cbc.ca/webfeed/rss/rss-canada", is_spaceflight_json: false },
    RelayNewsSource { id: "CBC-WORLD", route: "/api/news/cbc-world", url: "https://www.cbc.ca/webfeed/rss/rss-world", is_spaceflight_json: false },
    RelayNewsSource { id: "PBS-WORLD", route: "/api/news/pbs-world", url: "https://www.pbs.org/newshour/feeds/rss/world", is_spaceflight_json: false },
    RelayNewsSource { id: "YONHAP", route: "/api/news/yonhap", url: "https://en.yna.co.kr/RSS/news.xml", is_spaceflight_json: false },
    RelayNewsSource { id: "JAPAN-TIMES", route: "/api/news/japantimes", url: "https://www.japantimes.co.jp/feed/", is_spaceflight_json: false },
    RelayNewsSource { id: "TAIPEI-TIMES", route: "/api/news/taipeitimes", url: "https://www.taipeitimes.com/xml/index.rss", is_spaceflight_json: false },
    RelayNewsSource { id: "THE-HINDU", route: "/api/news/thehindu", url: "https://www.thehindu.com/news/national/feeder/default.rss", is_spaceflight_json: false },
    RelayNewsSource { id: "DAWN", route: "/api/news/dawn", url: "https://www.dawn.com/feeds/home", is_spaceflight_json: false },
    RelayNewsSource { id: "STRAITS-TIMES", route: "/api/news/straitstimes", url: "https://www.straitstimes.com/news/asia/rss.xml", is_spaceflight_json: false },
    RelayNewsSource { id: "CNA-ASIA", route: "/api/news/cna-asia", url: "https://www.channelnewsasia.com/api/v1/rss-outbound-feed?_format=xml&category=6511", is_spaceflight_json: false },
    RelayNewsSource { id: "BANGKOK-POST", route: "/api/news/bangkokpost", url: "https://www.bangkokpost.com/rss/data/topstories.xml", is_spaceflight_json: false },
    RelayNewsSource { id: "RNZ-PACIFIC", route: "/api/news/rnz-pacific", url: "https://www.rnz.co.nz/rss/pacific.xml", is_spaceflight_json: false },
    RelayNewsSource { id: "RNZ-NATIONAL", route: "/api/news/rnz-national", url: "https://www.rnz.co.nz/rss/national.xml", is_spaceflight_json: false },
    RelayNewsSource { id: "EURONEWS", route: "/api/news/euronews", url: "https://www.euronews.com/rss?format=mrss&level=theme&name=news", is_spaceflight_json: false },
    RelayNewsSource { id: "BALKAN-INSIGHT", route: "/api/news/balkaninsight", url: "https://balkaninsight.com/feed/", is_spaceflight_json: false },
    RelayNewsSource { id: "RFERL", route: "/api/news/rferl", url: "https://www.rferl.org/api/z$qimet$_km", is_spaceflight_json: false },
    RelayNewsSource { id: "CENTRAL-ASIA", route: "/api/news/timesca", url: "https://timesca.com/feed/", is_spaceflight_json: false },
    RelayNewsSource { id: "MOSCOW-TIMES", route: "/api/news/moscowtimes", url: "https://www.themoscowtimes.com/rss/news", is_spaceflight_json: false },
    RelayNewsSource { id: "ARAB-NEWS", route: "/api/news/arabnews", url: "https://www.arabnews.com/rss.xml", is_spaceflight_json: false },
    RelayNewsSource { id: "GLOBAL-VOICES", route: "/api/news/globalvoices", url: "https://globalvoices.org/feed/", is_spaceflight_json: false },
    RelayNewsSource { id: "GCAPTAIN", route: "/api/news/gcaptain", url: "https://gcaptain.com/feed/", is_spaceflight_json: false },
    RelayNewsSource { id: "SPACEFLIGHT-V4", route: "/api/news/spaceflight", url: "https://api.spaceflightnewsapi.net/v4/articles/?limit=15", is_spaceflight_json: true },
];

const ALLOWED_NEWS_HOSTS: &[&str] = &[
    "www.bbc.co.uk", "bbc.co.uk", "www.bbc.com", "bbc.com",
    "www.aljazeera.com", "aljazeera.com",
    "www.dw.com", "dw.com",
    "www.france24.com", "france24.com",
    "www.theguardian.com", "theguardian.com",
    "www.npr.org", "npr.org",
    "www.abc.net.au", "abc.net.au",
    "news.un.org",
    "subtelforum.com", "www.subtelforum.com",
    "www.africanews.com", "africanews.com",
    "allafrica.com", "www.allafrica.com",
    "www.dailymaverick.co.za", "dailymaverick.co.za",
    "www.batimes.com.ar", "batimes.com.ar",
    "en.mercopress.com", "mercopress.com",
    "agenciabrasil.ebc.com.br",
    "mexiconewsdaily.com", "www.mexiconewsdaily.com",
    "www.caribbeannewsglobal.com", "caribbeannewsglobal.com",
    "www.cbc.ca", "cbc.ca",
    "www.pbs.org", "pbs.org",
    "en.yna.co.kr", "yna.co.kr",
    "www.japantimes.co.jp", "japantimes.co.jp",
    "www.taipeitimes.com", "taipeitimes.com",
    "www.thehindu.com", "thehindu.com",
    "www.dawn.com", "dawn.com",
    "www.straitstimes.com", "straitstimes.com",
    "www.channelnewsasia.com", "channelnewsasia.com",
    "www.bangkokpost.com", "bangkokpost.com",
    "www.rnz.co.nz", "rnz.co.nz",
    "www.euronews.com", "euronews.com",
    "balkaninsight.com", "www.balkaninsight.com",
    "www.rferl.org", "rferl.org",
    "timesca.com", "www.timesca.com",
    "www.themoscowtimes.com", "themoscowtimes.com",
    "www.arabnews.com", "arabnews.com",
    "globalvoices.org", "www.globalvoices.org",
    "gcaptain.com", "www.gcaptain.com",
    "api.spaceflightnewsapi.net",
];

fn is_allowed_news_url(raw_url: &str) -> bool {
    let Some(rest) = raw_url.strip_prefix("https://") else {
        return false;
    };
    let host_port = rest.split('/').next().unwrap_or("");
    let host = host_port.split(':').next().unwrap_or("").to_ascii_lowercase();
    ALLOWED_NEWS_HOSTS.contains(&host.as_str())
}

fn evict_cache_map(
    map: &mut HashMap<String, CacheEntry>,
    max_entries: usize,
    max_bytes: u64,
) -> u64 {
    let mut total_bytes: u64 = map.values().map(|e| e.body.len() as u64).sum();
    if map.len() <= max_entries && total_bytes <= max_bytes {
        return total_bytes;
    }
    let mut keys_by_age: Vec<(String, Instant, usize)> = map
        .iter()
        .map(|(k, v)| (k.clone(), v.fetched_at, v.body.len()))
        .collect();
    keys_by_age.sort_by_key(|(_, ts, _)| *ts);
    for (k, _, sz) in keys_by_age {
        if map.len() <= max_entries && total_bytes <= max_bytes {
            break;
        }
        if map.remove(&k).is_some() {
            total_bytes = total_bytes.saturating_sub(sz as u64);
        }
    }
    total_bytes
}

async fn insert_cache_bounded(state: &AppState, key: String, entry: CacheEntry) {
    let mut cache = state.cache.write().await;
    cache.insert(key, entry);
    let bytes = evict_cache_map(&mut cache, MAX_RAM_CACHE_ENTRIES, MAX_RAM_CACHE_BYTES);
    state
        .cache_ram_bytes
        .store(bytes, std::sync::atomic::Ordering::Relaxed);
}

async fn record_route_stat(
    state: &AppState,
    route: &str,
    ttl_s: u64,
    hit: bool,
    stale: bool,
    updated: bool,
) {
    let mut stats = state.route_stats.write().await;
    let st = stats.entry(route.to_string()).or_default();
    st.ttl_s = ttl_s;
    if hit {
        st.hits = st.hits.saturating_add(1);
    }
    if stale {
        st.stale_served = st.stale_served.saturating_add(1);
    }
    if updated {
        st.last_ok_unix = Utc::now().timestamp();
    }
}

#[derive(Serialize)]
struct RelayBundleItem {
    source: &'static str,
    title: String,
    summary: String,
    url: String,
    published_unix: Option<i64>,
}

fn relay_extract_xml_tag<'a>(xml: &'a str, tag: &str) -> Option<&'a str> {
    let open = format!("<{tag}");
    let close = format!("</{tag}>");
    let start_idx = xml.find(&open)?;
    let after_open = xml[start_idx + open.len()..].find('>')?;
    let body_start = start_idx + open.len() + after_open + 1;
    let end_rel = xml[body_start..].find(&close)?;
    Some(xml[body_start..body_start + end_rel].trim())
}

fn relay_clean_text(s: &str) -> String {
    let inner = s
        .trim()
        .strip_prefix("<![CDATA[")
        .and_then(|x| x.strip_suffix("]]>"))
        .unwrap_or(s.trim());
    let mut out = String::with_capacity(inner.len());
    let mut in_tag = false;
    for ch in inner.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => {
                in_tag = false;
                out.push(' ');
            }
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    out.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .replace("&amp;", "&")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
}

fn parse_relay_news_source_items(body: &str, src: &RelayNewsSource) -> Vec<RelayBundleItem> {
    let mut items = Vec::with_capacity(15);
    if src.is_spaceflight_json {
        let Ok(root) = serde_json::from_str::<Value>(body) else {
            return items;
        };
        let Some(arr) = root.get("results").and_then(|v| v.as_array()) else {
            return items;
        };
        for entry in arr.iter().take(15) {
            let title = entry.get("title").and_then(|v| v.as_str()).unwrap_or("").trim();
            if title.is_empty() {
                continue;
            }
            let summary: String = entry
                .get("summary")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .chars()
                .take(400)
                .collect();
            let url = entry.get("url").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
            let published_unix = entry
                .get("published_at")
                .and_then(|v| v.as_str())
                .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
                .map(|dt| dt.timestamp());
            items.push(RelayBundleItem {
                source: src.id,
                title: title.to_string(),
                summary,
                url,
                published_unix,
            });
        }
        return items;
    }

    let mut cursor = 0usize;
    while let Some(rel) = body[cursor..].find("<item") {
        let start = cursor + rel;
        let Some(end_rel) = body[start..].find("</item>") else {
            break;
        };
        let block = &body[start..start + end_rel + "</item>".len()];
        cursor = start + end_rel + "</item>".len();

        let title = relay_extract_xml_tag(block, "title")
            .map(relay_clean_text)
            .unwrap_or_default();
        if title.is_empty() {
            continue;
        }
        let summary: String = relay_extract_xml_tag(block, "description")
            .map(relay_clean_text)
            .unwrap_or_default()
            .chars()
            .take(400)
            .collect();
        let url = relay_extract_xml_tag(block, "link")
            .map(relay_clean_text)
            .unwrap_or_default();
        let published_unix = relay_extract_xml_tag(block, "pubDate")
            .or_else(|| relay_extract_xml_tag(block, "dc:date"))
            .map(relay_clean_text)
            .and_then(|s| {
                chrono::DateTime::parse_from_rfc2822(s.trim())
                    .or_else(|_| chrono::DateTime::parse_from_rfc3339(s.trim()))
                    .ok()
            })
            .map(|dt| dt.timestamp());
        items.push(RelayBundleItem {
            source: src.id,
            title,
            summary,
            url,
            published_unix,
        });
        if items.len() >= 15 {
            break;
        }
    }
    items
}

async fn refresh_news_bundle_bytes(state: &AppState) -> (Arc<Vec<u8>>, usize) {
    let sem = Arc::new(tokio::sync::Semaphore::new(8));
    let mut handles = Vec::with_capacity(RELAY_NEWS_SOURCES.len());
    for src in RELAY_NEWS_SOURCES {
        let client = state.client.clone();
        let sem_c = Arc::clone(&sem);
        handles.push(tokio::spawn(async move {
            let Ok(_permit) = sem_c.acquire().await else {
                return (src.id, false, Vec::new());
            };
            match client
                .get(src.url)
                .timeout(Duration::from_secs(7))
                .send()
                .await
            {
                Ok(resp) if resp.status().is_success() => {
                    if let Ok(txt) = resp.text().await {
                        let parsed = parse_relay_news_source_items(&txt, src);
                        let ok = !parsed.is_empty();
                        return (src.id, ok, parsed);
                    }
                    (src.id, false, Vec::new())
                }
                _ => (src.id, false, Vec::new()),
            }
        }));
    }

    let mut all_items: Vec<RelayBundleItem> = Vec::new();
    let mut sources_ok = 0usize;
    let mut per_source_status: Vec<Value> = Vec::with_capacity(RELAY_NEWS_SOURCES.len());
    for h in handles {
        if let Ok((id, ok, items)) = h.await {
            if ok {
                sources_ok += 1;
            }
            per_source_status.push(serde_json::json!({
                "id": id,
                "ok": ok,
                "items": items.len(),
            }));
            all_items.extend(items);
        }
    }
    let now_unix = Utc::now().timestamp();
    let payload = serde_json::json!({
        "updated_unix": now_unix,
        "sources_ok": sources_ok,
        "sources_total": RELAY_NEWS_SOURCES.len(),
        "sources": per_source_status,
        "items": all_items,
    });
    let bytes = Arc::new(serde_json::to_vec(&payload).unwrap_or_else(|_| b"{}".to_vec()));
    if sources_ok > 0 {
        let _ = fs::write(state.cache_dir.join("news_bundle.json"), bytes.as_slice());
        *state.news_bundle.write().await = Some((Instant::now(), now_unix, Arc::clone(&bytes)));
        record_route_stat(state, "/api/news/bundle", TTL_NEWS_BUNDLE.as_secs(), false, false, true).await;
    }
    (bytes, sources_ok)
}

async fn handle_news_bundle(
    stream: &TcpStream,
    state: &AppState,
    accept_gzip: bool,
) -> Result<(), String> {
    if let Some((fetched_at, _, ref bytes)) = *state.news_bundle.read().await {
        if fetched_at.elapsed() < TTL_NEWS_BUNDLE {
            state
                .cache_hits
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            record_route_stat(state, "/api/news/bundle", TTL_NEWS_BUNDLE.as_secs(), true, false, false).await;
            return send_response(
                stream,
                200,
                "OK",
                "application/json; charset=utf-8",
                Some("HIT"),
                &[],
                accept_gzip,
                bytes.as_slice(),
            )
            .await;
        }
    }
    state
        .cache_misses
        .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let (bytes, sources_ok) = refresh_news_bundle_bytes(state).await;
    if sources_ok > 0 {
        send_response(
            stream,
            200,
            "OK",
            "application/json; charset=utf-8",
            Some("MISS"),
            &[],
            accept_gzip,
            bytes.as_slice(),
        )
        .await
    } else if let Some((_, _, ref stale)) = *state.news_bundle.read().await {
        state
            .cache_stale_served
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        record_route_stat(state, "/api/news/bundle", TTL_NEWS_BUNDLE.as_secs(), false, true, false).await;
        send_response(
            stream,
            200,
            "OK",
            "application/json; charset=utf-8",
            Some("STALE"),
            &[],
            accept_gzip,
            stale.as_slice(),
        )
        .await
    } else {
        send_json_error(stream, 502, "Bad Gateway", "No news sources responded").await
    }
}

async fn handle_cameras(
    stream: &TcpStream,
    state: &AppState,
    path: &str,
    query: &str,
    accept_gzip: bool,
) -> Result<(), String> {
    let cameras = match relay_cams::cameras() {
        Ok(cameras) => cameras,
        Err(message) => return send_json_error(stream, 503, "Service Unavailable", message).await,
    };
    if path == "/api/cameras" {
        let body = cameras.list(&state.client).await;
        return send_response(
            stream, 200, "OK", "application/json; charset=utf-8", None,
            &[("Vary", "Accept-Encoding")], accept_gzip, &body,
        ).await;
    }

    let Some(id) = relay_cams::image_id(query) else {
        return send_json_error(stream, 400, "Bad Request", "Expected one camera id").await;
    };
    match cameras.image(&id).await {
        Ok(body) => send_response(
            stream, 200, "OK", "image/jpeg", None,
            &[("Cache-Control", "public, max-age=15"), ("X-Content-Type-Options", "nosniff")],
            false, &body,
        ).await,
        Err(404) => send_json_error(stream, 404, "Not Found", "Camera snapshot unavailable").await,
        Err(503) => send_json_error(stream, 503, "Service Unavailable", "Camera snapshot service busy").await,
        Err(_) => send_json_error(stream, 502, "Bad Gateway", "Camera snapshot upstream failed").await,
    }
}

async fn handle_aviation_routeset(
    stream: &TcpStream,
    state: &AppState,
    req_body: &[u8],
    accept_gzip: bool,
) -> Result<(), String> {
    if req_body.is_empty() || serde_json::from_slice::<Value>(req_body).is_err() {
        return send_json_error(stream, 400, "Bad Request", "Expected JSON body for routeset").await;
    }
    let cache_key = format!("aviation:routeset:{:016x}", simple_fnv1a64(req_body));
    {
        let cache = state.cache.read().await;
        if let Some(entry) = cache.get(&cache_key) {
            if entry.is_fresh() {
                state
                    .cache_hits
                    .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                return send_response(
                    stream,
                    200,
                    "OK",
                    entry.content_type.as_str(),
                    Some("HIT"),
                    &[],
                    accept_gzip,
                    entry.body.as_slice(),
                )
                .await;
            }
        }
    }
    state
        .cache_misses
        .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    match state
        .client
        .post("https://api.adsb.lol/api/0/routeset")
        .header("Content-Type", "application/json")
        .header("Accept", "application/json")
        .body(req_body.to_vec())
        .timeout(Duration::from_secs(10))
        .send()
        .await
    {
        Ok(resp) if resp.status().is_success() => {
            if let Ok(bytes) = resp.bytes().await {
                let body_arc = Arc::new(bytes.to_vec());
                insert_cache_bounded(
                    state,
                    cache_key,
                    CacheEntry {
                        body: Arc::clone(&body_arc),
                        content_type: Arc::new("application/json; charset=utf-8".to_string()),
                        fetched_at: Instant::now(),
                        ttl: TTL_ROUTESET,
                    },
                )
                .await;
                record_route_stat(state, "/api/aviation/routeset", TTL_ROUTESET.as_secs(), false, false, true).await;
                return send_response(
                    stream,
                    200,
                    "OK",
                    "application/json; charset=utf-8",
                    Some("MISS"),
                    &[],
                    accept_gzip,
                    body_arc.as_slice(),
                )
                .await;
            }
            send_json_error(stream, 502, "Bad Gateway", "Failed reading routeset body").await
        }
        _ => {
            serve_stale_or_error(
                stream,
                state,
                "/api/aviation/routeset",
                TTL_ROUTESET.as_secs(),
                &cache_key,
                "application/json; charset=utf-8",
                false,
                accept_gzip,
                "adsb.lol routeset upstream failed",
            )
            .await
        }
    }
}

/// Build redacted `/api/system/status` JSON matching `BackendStatusSnapshot`.
/// NEVER leaks API keys, emails, raw keyed URLs, or local server file paths!
async fn build_system_status_json(state: &AppState) -> Value {
    let now_unix = Utc::now().timestamp();
    let pmtiles_ready = state.pmtiles.read().await.is_some();
    let cache_entries = state.cache.read().await.len();
    let air = state.global_aircraft.read().await;
    let air_count = air.count;
    let air_src = air.source.clone();
    let air_ts = air.updated_unix;
    drop(air);
    let sat = state.global_satellites.read().await;
    let sat_count = sat.count;
    let sat_src = sat.source.clone();
    let sat_ts = sat.updated_unix;
    drop(sat);
    let ships = state.global_ships.read().await;
    let ships_count = ships.ships.len();
    let ships_src = ships.source.clone();
    let ships_ts = ships.updated_unix;
    drop(ships);
    let trains = state.global_trains.read().await;
    let trains_count = trains.count;
    let trains_src = trains.source.clone();
    let trains_ts = trains.updated_unix;
    drop(trains);
    let ripe = state.ripe_ris.read().await;
    let ripe_spikes = ripe.spike_count;
    let ripe_ts = ripe.updated_unix;
    drop(ripe);
    let wx = state.global_weather.read().await;
    let wx_count = usize::from(wx.gfs_wire_bytes.is_some() || wx.wx_bytes.is_some());
    let wx_ts = wx.updated_unix;
    drop(wx);
    let light_count = state.lightning.lock().map(|g| g.len()).unwrap_or(0);
    let light_ts = state
        .lightning_last_ok_unix
        .load(std::sync::atomic::Ordering::Relaxed);

    let warm = state.warm_done.load(std::sync::atomic::Ordering::Relaxed);
    let total = state.warm_total.load(std::sync::atomic::Ordering::Relaxed);
    let complete = state.warm_complete.load(std::sync::atomic::Ordering::Relaxed);
    let cold = total.saturating_sub(warm);

    let stats_guard = state.route_stats.read().await;
    let mut feeds: Vec<Value> = stats_guard
        .iter()
        .map(|(route, st)| {
            let age_s = if st.last_ok_unix > 0 {
                (now_unix - st.last_ok_unix).max(0) as u64
            } else {
                u64::MAX / 2
            };
            let fresh = st.last_ok_unix > 0 && age_s <= st.ttl_s.max(60);
            serde_json::json!({
                "route": route,
                "fresh": fresh,
                "age_s": if st.last_ok_unix > 0 { age_s } else { 0 },
                "hits": st.hits,
                "stale_served": st.stale_served,
            })
        })
        .collect();
    feeds.sort_by(|a, b| a["route"].as_str().cmp(&b["route"].as_str()));
    drop(stats_guard);

    let db_status = state.history_db.db_status_label().await;
    let history_stats = state.history_db.stats_snapshot().await;

    serde_json::json!({
        "schema": 1,
        "version": env!("CARGO_PKG_VERSION"),
        "uptime_s": state.started_at.elapsed().as_secs(),
        "connected": true,
        "rtt_ms": 0,
        "legacy_relay": false,
        "hydration": {
            "warm": warm,
            "total": total,
            "cold": cold,
            "complete": complete,
        },
        "cache": {
            "entries": cache_entries,
            "ram_bytes": state.cache_ram_bytes.load(std::sync::atomic::Ordering::Relaxed),
            "disk_bytes": state.disk_cache_bytes.load(std::sync::atomic::Ordering::Relaxed),
            "hits": state.cache_hits.load(std::sync::atomic::Ordering::Relaxed),
            "misses": state.cache_misses.load(std::sync::atomic::Ordering::Relaxed),
            "stale_served": state.cache_stale_served.load(std::sync::atomic::Ordering::Relaxed),
        },
        "collectors": [
            { "id": "aircraft", "count": air_count, "source": air_src, "last_ok_unix": air_ts },
            { "id": "satellites", "count": sat_count, "source": sat_src, "last_ok_unix": sat_ts },
            { "id": "ships", "count": ships_count, "source": ships_src, "last_ok_unix": ships_ts },
            { "id": "trains", "count": trains_count, "source": trains_src, "last_ok_unix": trains_ts },
            { "id": "weather_grid", "count": wx_count, "source": "OPEN-METEO", "last_ok_unix": wx_ts },
            { "id": "lightning", "count": light_count, "source": "BLITZORTUNG", "last_ok_unix": light_ts },
            { "id": "ripe_ris", "count": ripe_spikes, "source": "RIPE-RIS-LIVE", "last_ok_unix": ripe_ts },
        ],
        "feeds": feeds,
        "pmtiles_ready": pmtiles_ready,
        "db_status": db_status,
        "history": history_stats,
    })
}

async fn handle_history_api(
    stream: &TcpStream,
    state: &AppState,
    path: &str,
    query: &str,
    accept_gzip: bool,
) -> Result<(), String> {
    let params: HashMap<String, String> = query
        .split('&')
        .filter_map(|pair| {
            let (k, v) = pair.split_once('=')?;
            Some((k.to_string(), percent_decode(v)))
        })
        .collect();

    let res = match path {
        "/api/history/keys" => state.history_db.query_keys().await,
        "/api/history/series" => {
            let key = params.get("key").map(String::as_str).unwrap_or("");
            if key.is_empty() {
                return send_json_error(stream, 400, "Bad Request", "Missing ?key= parameter").await;
            }
            let hours = params
                .get("hours")
                .and_then(|s| s.parse::<i64>().ok())
                .unwrap_or(24);
            state.history_db.query_series(key, hours).await
        }
        "/api/history/events" => {
            let domain = params.get("domain").map(String::as_str);
            let hours = params
                .get("hours")
                .and_then(|s| s.parse::<i64>().ok())
                .unwrap_or(168);
            let limit = params
                .get("limit")
                .and_then(|s| s.parse::<i64>().ok())
                .unwrap_or(200);
            state.history_db.query_events(domain, hours, limit).await
        }
        "/api/history/track" => {
            let domain = params.get("domain").map(String::as_str).unwrap_or("");
            let id = params.get("id").map(String::as_str).unwrap_or("");
            if domain.is_empty() || id.is_empty() {
                return send_json_error(stream, 400, "Bad Request", "Missing ?domain= or ?id=").await;
            }
            let hours = params
                .get("hours")
                .and_then(|s| s.parse::<i64>().ok())
                .unwrap_or(24);
            state.history_db.query_track(domain, id, hours).await
        }
        _ => return send_json_error(stream, 404, "Not Found", "Unknown history endpoint").await,
    };

    match res {
        Ok(val) => {
            let body = serde_json::to_vec(&val).unwrap_or_else(|_| b"{}".to_vec());
            send_response(
                stream,
                200,
                "OK",
                "application/json; charset=utf-8",
                Some("TIMESCALE"),
                &[],
                accept_gzip,
                &body,
            )
            .await
        }
        Err(msg) => send_json_error(stream, 503, "Service Unavailable", &msg).await,
    }
}

/// Extract the first file entry from a standard ZIP archive using `flate2` (stored=0 or deflate=8).
fn extract_first_zip_entry(zip_bytes: &[u8]) -> Option<Vec<u8>> {
    use std::io::Read;
    // Local file header signature: PK\x03\x04
    if zip_bytes.len() < 30 || &zip_bytes[0..4] != b"PK\x03\x04" {
        return None;
    }
    let method = u16::from_le_bytes([zip_bytes[8], zip_bytes[9]]);
    let comp_size = u32::from_le_bytes([zip_bytes[18], zip_bytes[19], zip_bytes[20], zip_bytes[21]]) as usize;
    let name_len = u16::from_le_bytes([zip_bytes[26], zip_bytes[27]]) as usize;
    let extra_len = u16::from_le_bytes([zip_bytes[28], zip_bytes[29]]) as usize;
    let data_start = 30usize.checked_add(name_len)?.checked_add(extra_len)?;
    if data_start >= zip_bytes.len() {
        return None;
    }
    let data_end = if comp_size > 0 && data_start + comp_size <= zip_bytes.len() {
        data_start + comp_size
    } else {
        zip_bytes.len()
    };
    let slice = &zip_bytes[data_start..data_end];
    match method {
        0 => Some(slice.to_vec()),
        8 => {
            let mut dec = flate2::read::DeflateDecoder::new(slice);
            let mut out = Vec::new();
            // Cap to 24 MiB to protect relay memory
            let _ = dec.by_ref().take(24 * 1024 * 1024).read_to_end(&mut out);
            (!out.is_empty()).then_some(out)
        }
        _ => None,
    }
}

async fn handle_gdelt_latest(
    stream: &TcpStream,
    state: &AppState,
    accept_gzip: bool,
) -> Result<(), String> {
    let cache_key = "w2:gdelt_latest_tsv";
    let ttl = Duration::from_secs(900);
    if let Some(entry) = state.cache.read().await.get(cache_key).cloned() {
        if entry.fetched_at.elapsed() < ttl {
            state.cache_hits.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            record_route_stat(state, "/api/osint/gdelt", ttl.as_secs(), true, false, false).await;
            return send_response(
                stream,
                200,
                "OK",
                "text/tab-separated-values; charset=utf-8",
                Some("HIT"),
                &[],
                accept_gzip,
                &entry.body,
            )
            .await;
        }
    }
    state.cache_misses.fetch_add(1, std::sync::atomic::Ordering::Relaxed);

    let mut body_opt: Option<Vec<u8>> = None;
    if let Ok(resp) = state
        .client
        .get("https://data.gdeltproject.org/gdeltv2/lastupdate.txt")
        .timeout(Duration::from_secs(10))
        .send()
        .await
    {
        if resp.status().is_success() {
            if let Ok(txt) = resp.text().await {
                if let Some(zip_url_raw) = txt
                    .split_whitespace()
                    .find(|w| w.starts_with("http") && w.ends_with(".export.CSV.zip"))
                {
                    let zip_url = zip_url_raw.replace("http://", "https://");
                    if let Ok(zresp) = state
                        .client
                        .get(&zip_url)
                        .timeout(Duration::from_secs(15))
                        .send()
                        .await
                    {
                        if zresp.status().is_success() {
                            if let Ok(zbytes) = zresp.bytes().await {
                                body_opt = extract_first_zip_entry(&zbytes);
                            }
                        }
                    }
                }
            }
        }
    }

    let disk_path = state.cache_dir.join("w2_gdelt_latest.tsv");
    if let Some(raw) = body_opt {
        let p = disk_path.clone();
        let raw_c = raw.clone();
        let _ = tokio::task::spawn_blocking(move || write_atomic_file(&p, &raw_c)).await;
        insert_cache_bounded(
            state,
            cache_key.to_string(),
            CacheEntry {
                body: Arc::new(raw.clone()),
                content_type: Arc::new("text/tab-separated-values; charset=utf-8".into()),
                fetched_at: Instant::now(),
                ttl,
            },
        )
        .await;
        record_route_stat(state, "/api/osint/gdelt", ttl.as_secs(), false, false, true).await;
        return send_response(
            stream,
            200,
            "OK",
            "text/tab-separated-values; charset=utf-8",
            Some("MISS"),
            &[],
            accept_gzip,
            &raw,
        )
        .await;
    }

    if let Ok(stale) = fs::read(&disk_path) {
        return send_response(
            stream,
            200,
            "OK",
            "text/tab-separated-values; charset=utf-8",
            Some("STALE"),
            &[],
            accept_gzip,
            &stale,
        )
        .await;
    }
    send_json_error(stream, 502, "Bad Gateway", "GDELT v2 export unavailable").await
}

async fn handle_geonames_cities(
    stream: &TcpStream,
    state: &AppState,
    accept_gzip: bool,
) -> Result<(), String> {
    let cache_key = "w2:geonames_cities15000";
    let ttl = Duration::from_secs(7 * 24 * 3600);
    if let Some(entry) = state.cache.read().await.get(cache_key).cloned() {
        if entry.fetched_at.elapsed() < ttl {
            state.cache_hits.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            return send_response(
                stream,
                200,
                "OK",
                "text/tab-separated-values; charset=utf-8",
                Some("HIT"),
                &[],
                accept_gzip,
                &entry.body,
            )
            .await;
        }
    }
    let disk_path = state.cache_dir.join("w2_geonames_cities15000.tsv");
    if let Ok(meta) = fs::metadata(&disk_path) {
        if meta.modified().ok().and_then(|m| m.elapsed().ok()).is_some_and(|a| a < ttl) {
            if let Ok(raw) = fs::read(&disk_path) {
                insert_cache_bounded(
                    state,
                    cache_key.to_string(),
                    CacheEntry {
                        body: Arc::new(raw.clone()),
                        content_type: Arc::new("text/tab-separated-values; charset=utf-8".into()),
                        fetched_at: Instant::now(),
                        ttl,
                    },
                )
                .await;
                return send_response(
                    stream,
                    200,
                    "OK",
                    "text/tab-separated-values; charset=utf-8",
                    Some("HIT-DISK"),
                    &[],
                    accept_gzip,
                    &raw,
                )
                .await;
            }
        }
    }

    let mut body_opt: Option<Vec<u8>> = None;
    if let Ok(resp) = state
        .client
        .get("https://download.geonames.org/export/dump/cities15000.zip")
        .timeout(Duration::from_secs(20))
        .send()
        .await
    {
        if resp.status().is_success() {
            if let Ok(zbytes) = resp.bytes().await {
                body_opt = extract_first_zip_entry(&zbytes);
            }
        }
    }

    if let Some(raw) = body_opt {
        let p = disk_path.clone();
        let raw_c = raw.clone();
        let _ = tokio::task::spawn_blocking(move || write_atomic_file(&p, &raw_c)).await;
        insert_cache_bounded(
            state,
            cache_key.to_string(),
            CacheEntry {
                body: Arc::new(raw.clone()),
                content_type: Arc::new("text/tab-separated-values; charset=utf-8".into()),
                fetched_at: Instant::now(),
                ttl,
            },
        )
        .await;
        record_route_stat(state, "/api/earth/geonames-cities", ttl.as_secs(), false, false, true).await;
        return send_response(
            stream,
            200,
            "OK",
            "text/tab-separated-values; charset=utf-8",
            Some("MISS"),
            &[],
            accept_gzip,
            &raw,
        )
        .await;
    }
    send_json_error(stream, 502, "Bad Gateway", "GeoNames cities15000 unavailable").await
}

/// Continuously archives live scalar metrics, discrete events, hot moving tracks, and hourly
/// H3 density rollups into TimescaleDB so multi-year history & graphs accumulate from Day 1.
async fn run_history_archiver(state: AppState) {
    if !state.history_db.is_configured() {
        return;
    }
    // Give collectors 20s to hydrate initial snapshots before the first archive tick
    tokio::time::sleep(Duration::from_secs(20)).await;
    let mut cycle: u64 = 0;

    loop {
        let now = Utc::now();
        let hour_bucket = chrono::DateTime::from_timestamp((now.timestamp() / 3600) * 3600, 0).unwrap_or(now);

        // --- 1. Tier A: Live Global Scalar Metrics (every 60s) ---
        let mut metrics: Vec<(String, f64, String)> = Vec::with_capacity(32);
        let air_count = state.global_aircraft.read().await.count;
        let sat_count = state.global_satellites.read().await.count;
        let ships_count = state.global_ships.read().await.ships.len();
        let trains_count = state.global_trains.read().await.count;
        let (ripe_rate, ripe_spikes) = {
            let r = state.ripe_ris.read().await;
            (r.msg_rate_per_min, r.spike_count)
        };
        let light_count = state.lightning.lock().map(|g| g.len()).unwrap_or(0);

        metrics.push(("counts.aircraft".into(), air_count as f64, "entities".into()));
        metrics.push(("counts.satellites".into(), sat_count as f64, "entities".into()));
        metrics.push(("counts.ships".into(), ships_count as f64, "entities".into()));
        metrics.push(("counts.trains".into(), trains_count as f64, "entities".into()));
        metrics.push(("counts.lightning".into(), light_count as f64, "strikes".into()));
        metrics.push(("counts.ripe_bgp_rate".into(), ripe_rate as f64, "msg/min".into()));
        metrics.push(("counts.ripe_bgp_spikes".into(), ripe_spikes as f64, "rrcs".into()));

        let hits = state.cache_hits.load(std::sync::atomic::Ordering::Relaxed);
        let misses = state.cache_misses.load(std::sync::atomic::Ordering::Relaxed);
        if hits + misses > 0 {
            metrics.push((
                "relay.cache_hit_pct".into(),
                (hits as f64 * 100.0) / (hits + misses) as f64,
                "%".into(),
            ));
        }
        metrics.push((
            "relay.disk_cache_mb".into(),
            state.disk_cache_bytes.load(std::sync::atomic::Ordering::Relaxed) as f64 / (1024.0 * 1024.0),
            "MiB".into(),
        ));

        // Extract scalar values from already-warmed RAM cache entries (zero extra upstream calls!)
        {
            let cache = state.cache.read().await;
            if let Some(kp_entry) = cache.get("space_kp") {
                if let Ok(Value::Array(rows)) = serde_json::from_slice::<Value>(&kp_entry.body) {
                    if let Some(last) = rows.last() {
                        let kp = last
                            .get("Kp")
                            .or_else(|| last.get(1))
                            .and_then(|v| v.as_f64().or_else(|| v.as_str().and_then(|s| s.parse().ok())));
                        if let Some(v) = kp {
                            metrics.push(("space.kp".into(), v, "Kp".into()));
                        }
                    }
                }
            }
            if let Some(sw_entry) = cache.get("space_sw_speed") {
                if let Ok(Value::Array(rows)) = serde_json::from_slice::<Value>(&sw_entry.body) {
                    if let Some(last) = rows.last() {
                        if let Some(v) = last
                            .get(2)
                            .and_then(|x| x.as_str().and_then(|s| s.parse::<f64>().ok()).or_else(|| x.as_f64()))
                        {
                            metrics.push(("space.solar_wind_kms".into(), v, "km/s".into()));
                        }
                    }
                }
            }
            if let Some(mag_entry) = cache.get("space_sw_mag") {
                if let Ok(Value::Array(rows)) = serde_json::from_slice::<Value>(&mag_entry.body) {
                    if let Some(last) = rows.last() {
                        if let Some(v) = last
                            .get(3)
                            .and_then(|x| x.as_str().and_then(|s| s.parse::<f64>().ok()).or_else(|| x.as_f64()))
                        {
                            metrics.push(("space.bz_nt".into(), v, "nT".into()));
                        }
                    }
                }
            }
            if let Some(xr_entry) = cache.get("space_xray") {
                if let Ok(Value::Array(rows)) = serde_json::from_slice::<Value>(&xr_entry.body) {
                    if let Some(last) = rows.last() {
                        if let Some(v) = last.get("flux").and_then(Value::as_f64) {
                            metrics.push(("space.xray_flux".into(), v, "W/m2".into()));
                        }
                    }
                }
            }
            if let Some(uk_c) = cache.get("energy_carbon_uk") {
                if let Ok(val) = serde_json::from_slice::<Value>(&uk_c.body) {
                    if let Some(actual) = val
                        .pointer("/data/0/intensity/actual")
                        .or_else(|| val.pointer("/data/0/intensity/forecast"))
                        .and_then(Value::as_f64)
                    {
                        metrics.push(("energy.uk_carbon_gco2".into(), actual, "gCO2/kWh".into()));
                    }
                }
            }
            if let Some(dk) = cache.get("energy_energinet") {
                if let Ok(val) = serde_json::from_slice::<Value>(&dk.body) {
                    if let Some(co2) = val
                        .pointer("/records/0/CO2Emission")
                        .and_then(Value::as_f64)
                    {
                        metrics.push(("energy.dk_co2_gkwh".into(), co2, "gCO2/kWh".into()));
                    }
                }
            }
            if let Some(co2_e) = cache.get("climate_noaa_co2") {
                if let Ok(txt) = std::str::from_utf8(&co2_e.body) {
                    if let Some(line) = txt.lines().rev().find(|l| !l.trim().is_empty() && !l.starts_with('#')) {
                        if let Some(ppm) = line.split_whitespace().nth(3).and_then(|s| s.parse::<f64>().ok()) {
                            if ppm > 300.0 && ppm < 600.0 {
                                metrics.push(("climate.co2_ppm".into(), ppm, "ppm".into()));
                            }
                        }
                    }
                }
            }
            if let Some(hp_e) = cache.get("w2:gfz_hp30") {
                if let Ok(val) = serde_json::from_slice::<Value>(&hp_e.body) {
                    if let Some(v) = val.get("Hp30").and_then(Value::as_array).and_then(|a| a.last()).and_then(Value::as_f64) {
                        metrics.push(("space.hp30".into(), v, "Hp30".into()));
                    }
                }
            }
            if let Some(f107_e) = cache.get("w2:swpc_f107") {
                if let Ok(Value::Array(rows)) = serde_json::from_slice::<Value>(&f107_e.body) {
                    if let Some(v) = rows.last().and_then(|r| r.get("flux")).and_then(Value::as_f64) {
                        metrics.push(("space.f107_sfu".into(), v, "sfu".into()));
                    }
                }
            }
            if let Some(fr_e) = cache.get("w2:france_eco2mix") {
                if let Ok(val) = serde_json::from_slice::<Value>(&fr_e.body) {
                    if let Some(v) = val.pointer("/results/0/taux_co2").and_then(Value::as_f64) {
                        metrics.push(("energy.fr_co2_gkwh".into(), v, "gCO2/kWh".into()));
                    }
                }
            }
            if let Some(bn_e) = cache.get("w2:bitnodes_latest") {
                if let Ok(val) = serde_json::from_slice::<Value>(&bn_e.body) {
                    if let Some(v) = val.get("total_nodes").and_then(Value::as_f64) {
                        metrics.push(("osint.bitnodes_total".into(), v, "nodes".into()));
                    }
                }
            }
        }
        state.history_db.insert_metrics(now, &metrics).await;

        // --- 2. Tier D-hot (21d) & Tier D-warm H3 Rollups (5y) ---
        let mut tracks: Vec<relay_db::TrackRow> = Vec::with_capacity(2048);
        let mut h3_acc: HashMap<(&'static str, i64), (i32, f64)> = HashMap::new();

        // Moving trains
        {
            let tr_bytes = state.global_trains.read().await.json_bytes.clone();
            if let Ok(bundle) = serde_json::from_slice::<trains::RelayTrainsBundle>(&tr_bytes) {
                for t in bundle.trains.iter().filter(|t| t.speed_kmh > 2.0).take(1200) {
                    let kts = t.speed_kmh / 1.852;
                    tracks.push(relay_db::TrackRow {
                        domain: "rail".into(),
                        entity_id: t.id.clone(),
                        lat_deg: t.lat_deg,
                        lon_deg: t.lon_deg,
                        alt_m: None,
                        speed_kts: Some(kts),
                        heading_deg: Some(t.heading_deg),
                    });
                    if let Some(cell) = relay_db::lat_lon_to_h3_res4(t.lat_deg, t.lon_deg) {
                        let e = h3_acc.entry(("rail", cell)).or_insert((0, 0.0));
                        e.0 += 1;
                        e.1 += t.speed_kmh as f64;
                    }
                }
            }
        }

        // Active ships
        {
            let ships_guard = state.global_ships.read().await;
            for (mmsi, s) in ships_guard.ships.iter().take(1000) {
                tracks.push(relay_db::TrackRow {
                    domain: "sea".into(),
                    entity_id: mmsi.to_string(),
                    lat_deg: s.la,
                    lon_deg: s.lo,
                    alt_m: None,
                    speed_kts: Some(s.sog as f32),
                    heading_deg: Some(s.cog as f32),
                });
                if let Some(cell) = relay_db::lat_lon_to_h3_res4(s.la, s.lo) {
                    let e = h3_acc.entry(("sea", cell)).or_insert((0, 0.0));
                    e.0 += 1;
                    e.1 += s.sog;
                }
            }
        }

        // Sampled airborne aircraft (every 2nd minute to keep hot track footprint super lean)
        if cycle % 2 == 0 {
            let air_bytes = state.global_aircraft.read().await.json_bytes.clone();
            if let Ok(val) = serde_json::from_slice::<Value>(&air_bytes) {
                if let Some(arr) = val.get("ac").and_then(Value::as_array) {
                    for ac in arr.iter().take(1500) {
                        let (Some(hex), Some(lat), Some(lon)) = (
                            ac.get("hex").and_then(Value::as_str),
                            ac.get("lat").and_then(Value::as_f64),
                            ac.get("lon").and_then(Value::as_f64),
                        ) else {
                            continue;
                        };
                        let alt_m = ac.get("alt_baro").and_then(Value::as_f64).map(|ft| (ft * 0.3048) as f32);
                        let gs = ac.get("gs").and_then(Value::as_f64).map(|v| v as f32);
                        let trk = ac.get("track").and_then(Value::as_f64).map(|v| v as f32);
                        tracks.push(relay_db::TrackRow {
                            domain: "air".into(),
                            entity_id: hex.to_string(),
                            lat_deg: lat,
                            lon_deg: lon,
                            alt_m,
                            speed_kts: gs,
                            heading_deg: trk,
                        });
                        if let Some(cell) = relay_db::lat_lon_to_h3_res4(lat, lon) {
                            let e = h3_acc.entry(("air", cell)).or_insert((0, 0.0));
                            e.0 += 1;
                            e.1 += gs.unwrap_or(0.0) as f64;
                        }
                    }
                }
            }
        }

        state.history_db.insert_tracks(now, &tracks).await;
        let h3_rows: Vec<(String, i64, i32, f32)> = h3_acc
            .into_iter()
            .map(|((dom, cell), (cnt, spd_sum))| {
                (dom.to_string(), cell, cnt, if cnt > 0 { (spd_sum / cnt as f64) as f32 } else { 0.0 })
            })
            .collect();
        state.history_db.upsert_h3_rollups(hour_bucket, &h3_rows).await;

        // --- 3. Tier B: Discrete Events Archive (every 5 minutes, deduped) ---
        if cycle % 5 == 0 {
            let mut events: Vec<relay_db::ArchivedEventRow> = Vec::new();
            let cache = state.cache.read().await;
            if let Some(q_entry) = cache.get("events_quakes") {
                if let Ok(val) = serde_json::from_slice::<Value>(&q_entry.body) {
                    if let Some(feats) = val.get("features").and_then(Value::as_array) {
                        for f in feats.iter().take(250) {
                            let Some(id) = f.get("id").and_then(Value::as_str) else { continue };
                            let props = f.get("properties");
                            let mag = props.and_then(|p| p.get("mag")).and_then(Value::as_f64).unwrap_or(0.0) as f32;
                            let place = props.and_then(|p| p.get("place")).and_then(Value::as_str).unwrap_or("Earthquake");
                            let ts_ms = props.and_then(|p| p.get("time")).and_then(Value::as_i64).unwrap_or(now.timestamp_millis());
                            let ts = chrono::DateTime::from_timestamp_millis(ts_ms).unwrap_or(now);
                            let coords = f.pointer("/geometry/coordinates").and_then(Value::as_array);
                            let lon = coords.and_then(|c| c.first()).and_then(Value::as_f64);
                            let lat = coords.and_then(|c| c.get(1)).and_then(Value::as_f64);
                            events.push(relay_db::ArchivedEventRow {
                                ts,
                                domain: "quake".into(),
                                event_id: id.to_string(),
                                lat_deg: lat,
                                lon_deg: lon,
                                severity: mag,
                                title: place.to_string(),
                                meta: serde_json::json!({ "mag": mag }),
                            });
                        }
                    }
                }
            }
            if let Some(fb_entry) = cache.get("space_jpl_fireballs") {
                if let Ok(val) = serde_json::from_slice::<Value>(&fb_entry.body) {
                    if let Some(rows) = val.get("data").and_then(Value::as_array) {
                        for r in rows.iter().take(60) {
                            let Some(date_s) = r.get(0).and_then(Value::as_str) else { continue };
                            let energy = r.get(1).and_then(|v| v.as_str().and_then(|s| s.parse::<f32>().ok())).unwrap_or(0.0);
                            let lat = r.get(3).and_then(|v| v.as_str().and_then(|s| s.parse::<f64>().ok()));
                            let lat_dir = r.get(4).and_then(Value::as_str).unwrap_or("N");
                            let lon = r.get(5).and_then(|v| v.as_str().and_then(|s| s.parse::<f64>().ok()));
                            let lon_dir = r.get(6).and_then(Value::as_str).unwrap_or("E");
                            let lat = lat.map(|v| if lat_dir == "S" { -v } else { v });
                            let lon = lon.map(|v| if lon_dir == "W" { -v } else { v });
                            events.push(relay_db::ArchivedEventRow {
                                ts: now,
                                domain: "fireball".into(),
                                event_id: format!("jpl:{date_s}"),
                                lat_deg: lat,
                                lon_deg: lon,
                                severity: energy,
                                title: format!("Bolide Fireball ({date_s})"),
                                meta: serde_json::json!({ "energy_e10j": energy }),
                            });
                        }
                    }
                }
            }
            drop(cache);
            state.history_db.insert_events(&events).await;
            state.history_db.refresh_stats().await;
        }

        cycle = cycle.wrapping_add(1);
        tokio::time::sleep(Duration::from_secs(60)).await;
    }
}

async fn handle_system_status(
    stream: &TcpStream,
    state: &AppState,
    accept_gzip: bool,
) -> Result<(), String> {
    let val = build_system_status_json(state).await;
    let body = serde_json::to_vec(&val).unwrap_or_else(|_| br#"{"schema":1}"#.to_vec());
    send_response(
        stream,
        200,
        "OK",
        "application/json; charset=utf-8",
        Some("LIVE"),
        &[],
        accept_gzip,
        &body,
    )
    .await
}

const WARMER_ROUTES: &[&str] = &[
    "/api/space/aurora",
    "/api/space/kp",
    "/api/space/solar-wind-speed",
    "/api/space/solar-wind-mag",
    "/api/space/xray",
    "/api/space/scales",
    "/api/space/alerts",
    "/api/events/quakes",
    "/api/events/nws",
    "/api/events/volcanoes",
    "/api/events/eonet",
    "/api/events/gdacs",
    "/api/events/nhc",
    "/api/events/launches",
    "/api/ocean/ndbc-obs",
    "/api/energy/carbon-uk",
    "/api/energy/elexon-uk",
    "/api/news/bundle",
    // Phases 2–8 core warm routes
    "/api/atmosphere/sondehub",
    "/api/aviation/faa-nas",
    "/api/ocean/ioc-stations",
    "/api/maritime/portwatch",
    "/api/hazards/emsc",
    "/api/hazards/smithsonian-volcanoes",
    "/api/earth/floods",
    "/api/energy/energinet",
    "/api/energy/ukpn-faults",
    "/api/energy/entsog",
    "/api/space/jpl-fireballs",
    "/api/space/jpl-sentry",
    "/api/space/gracedb",
    "/api/space/gwosc",
    "/api/space/fink",
    "/api/climate/nsidc-north",
    "/api/climate/nsidc-south",
    "/api/climate/noaa-co2",
    "/api/climate/noaa-ch4",
    "/api/humanitarian/ifrc",
    "/api/humanitarian/who-don",
    "/api/humanitarian/unhcr",
    "/api/intel/worldbank",
    "/api/mobility/cbp-borders",
    "/api/mobility/gbfs-systems",
    "/api/mobility/french-fuel",
    "/api/mobility/melbourne-ped",
    "/api/mobility/seattle-911",
    "/api/bio/inaturalist",
    "/api/bio/gbif",
    "/api/bio/obis",
    // Wave 2 pre-warmed core endpoints
    "/api/aviation/tfr",
    "/api/aviation/isigmet",
    "/api/space/satnogs-stations",
    "/api/space/astronauts",
    "/api/space/dockings",
    "/api/hazards/usgs-focal",
    "/api/space/wspr",
    "/api/space/ionosonde",
    "/api/space/drap",
    "/api/space/goes-protons",
    "/api/space/goes-electrons",
    "/api/space/f107",
    "/api/space/gmn-meteors",
    "/api/space/icecube-neutrinos",
    "/api/space/grbweb",
    "/api/earth/gfz-hp30",
    "/api/earth/geomag-obs",
    "/api/earth/vedur-quakes",
    "/api/earth/icebergs",
    "/api/earth/uk-floods",
    "/api/earth/usgs-water",
    "/api/energy/france-eco2mix",
    "/api/osint/tor-exits",
    "/api/osint/ripe-atlas",
    "/api/osint/peeringdb-ix",
    "/api/osint/ransomware",
    "/api/osint/feodo",
    "/api/osint/bitnodes",
    "/api/osint/lightning-hubs",
    "/api/transit/bc-ferries",
];

/// Bounded startup warmer (concurrency 4, staggered jitter, skips fresh disk-cached entries).
async fn run_startup_warmer(state: AppState) {
    tokio::time::sleep(Duration::from_secs(2)).await;
    let sem = Arc::new(tokio::sync::Semaphore::new(4));
    let mut handles = Vec::with_capacity(WARMER_ROUTES.len());
    for (idx, &route) in WARMER_ROUTES.iter().enumerate() {
        let st = state.clone();
        let sem_c = Arc::clone(&sem);
        handles.push(tokio::spawn(async move {
            // Stagger jitter slightly so we don't burst all upstreams at t=0
            tokio::time::sleep(Duration::from_millis((idx as u64) * 250)).await;
            let Ok(_permit) = sem_c.acquire().await else {
                return;
            };
            if route == "/api/news/bundle" {
                let p = st.cache_dir.join("news_bundle.json");
                let fresh_disk = fs::metadata(&p)
                    .and_then(|m| m.modified())
                    .ok()
                    .and_then(|mt| mt.elapsed().ok())
                    .is_some_and(|age| age < TTL_NEWS_BUNDLE);
                if fresh_disk {
                    if let Ok(bytes) = fs::read(&p) {
                        if !bytes.is_empty() {
                            *st.news_bundle.write().await =
                                Some((Instant::now(), Utc::now().timestamp(), Arc::new(bytes)));
                            st.warm_done.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                            return;
                        }
                    }
                }
                let (_, ok) = refresh_news_bundle_bytes(&st).await;
                if ok > 0 {
                    st.warm_done.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                }
                return;
            }
            if let Ok(spec) = resolve_upstream(route, "") {
                if spec.persist_disk {
                    let p = st.cache_dir.join(sanitize_cache_filename(&spec.cache_key));
                    let fresh_disk = fs::metadata(&p)
                        .and_then(|m| m.modified())
                        .ok()
                        .and_then(|mt| mt.elapsed().ok())
                        .is_some_and(|age| age < spec.ttl);
                    if fresh_disk {
                        if let Ok(bytes) = fs::read(&p) {
                            if !bytes.is_empty() {
                                insert_cache_bounded(
                                    &st,
                                    spec.cache_key,
                                    CacheEntry {
                                        body: Arc::new(bytes),
                                        content_type: Arc::new(spec.content_type.to_string()),
                                        fetched_at: Instant::now(),
                                        ttl: spec.ttl,
                                    },
                                )
                                .await;
                                record_route_stat(&st, route, spec.ttl.as_secs(), false, false, true).await;
                                st.warm_done.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                                return;
                            }
                        }
                    }
                }
                let mut req = st.client.get(&spec.url).timeout(Duration::from_secs(10));
                for (k, v) in &spec.extra_headers {
                    req = req.header(*k, *v);
                }
                if let Ok(resp) = req.send().await {
                    if resp.status().is_success() {
                        if let Ok(bytes) = resp.bytes().await {
                            let raw = bytes.to_vec();
                            if spec.persist_disk {
                                let p = st.cache_dir.join(sanitize_cache_filename(&spec.cache_key));
                                let _ = fs::write(&p, &raw);
                            }
                            insert_cache_bounded(
                                &st,
                                spec.cache_key,
                                CacheEntry {
                                    body: Arc::new(raw),
                                    content_type: Arc::new(spec.content_type.to_string()),
                                    fetched_at: Instant::now(),
                                    ttl: spec.ttl,
                                },
                            )
                            .await;
                            record_route_stat(&st, route, spec.ttl.as_secs(), false, false, true).await;
                            st.warm_done.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        }
                    }
                }
            }
        }));
    }
    for h in handles {
        let _ = h.await;
    }
    state
        .warm_complete
        .store(true, std::sync::atomic::Ordering::Relaxed);
    println!(
        "[terra-relay] Startup warmer complete: {}/{} core routes warm",
        state.warm_done.load(std::sync::atomic::Ordering::Relaxed),
        state.warm_total.load(std::sync::atomic::Ordering::Relaxed),
    );
}

// ============================================================================
// Phase 1 Active Global Rail Collector & Phase 5 Active RIPE RIS Collector
// ============================================================================

const GLOBAL_TRAINS_DISK_MAX_AGE_SECS: i64 = 10 * 60;

fn load_disk_global_trains(cache_dir: &Path) -> Option<GlobalTrainsSnapshot> {
    let p = cache_dir.join("global_trains.json");
    let bytes = fs::read(&p).ok()?;
    let parsed: trains::RelayTrainsBundle = serde_json::from_slice(&bytes).ok()?;
    let age = Utc::now().timestamp() - parsed.updated_unix;
    if parsed.updated_unix <= 0 || age > GLOBAL_TRAINS_DISK_MAX_AGE_SECS || (parsed.trains.is_empty() && parsed.line_statuses.is_empty()) {
        return None;
    }
    Some(GlobalTrainsSnapshot {
        count: parsed.trains.len(),
        status_count: parsed.line_statuses.len(),
        source: format!("DISK/{}", parsed.source),
        updated_unix: parsed.updated_unix,
        json_bytes: Arc::new(bytes),
    })
}

fn write_atomic_file(path: &Path, bytes: &[u8]) {
    let tmp = path.with_extension("json.tmp");
    if fs::write(&tmp, bytes).is_ok() {
        let _ = fs::rename(&tmp, path);
    }
}

const TFL_ALL_RAIL_LINES: &[&str] = &[
    "bakerloo",
    "central",
    "circle",
    "district",
    "hammersmith-city",
    "jubilee",
    "metropolitan",
    "northern",
    "piccadilly",
    "victoria",
    "waterloo-city",
    "elizabeth",
    "dlr",
    "liberty",
    "lioness",
    "mildmay",
    "suffragette",
    "weaver",
    "windrush",
];

async fn load_or_refresh_tfl_stops(
    client: &reqwest::Client,
    cache_dir: &Path,
) -> HashMap<String, (f64, f64)> {
    let disk_path = cache_dir.join("tfl_stops.json");
    if let Ok(meta) = fs::metadata(&disk_path) {
        if let Ok(modified) = meta.modified() {
            if modified.elapsed().unwrap_or_default() < Duration::from_secs(24 * 3600) {
                if let Ok(raw) = fs::read_to_string(&disk_path) {
                    if let Ok(map) = serde_json::from_str::<HashMap<String, (f64, f64)>>(&raw) {
                        if map.len() >= 100 {
                            return map;
                        }
                    }
                }
            }
        }
    }

    let mut merged: HashMap<String, (f64, f64)> = HashMap::with_capacity(600);
    for line in TFL_ALL_RAIL_LINES {
        let url = format!("https://api.tfl.gov.uk/Line/{line}/StopPoints");
        if let Ok(resp) = client
            .get(&url)
            .header("Accept", "application/json")
            .timeout(Duration::from_secs(10))
            .send()
            .await
        {
            if resp.status().is_success() {
                if let Ok(text) = resp.text().await {
                    for (k, v) in trains::parse_tfl_stop_points_json(&text) {
                        merged.entry(k).or_insert(v);
                    }
                }
            }
        }
    }

    if merged.len() >= 100 {
        if let Ok(bytes) = serde_json::to_vec(&merged) {
            let p = disk_path.clone();
            let _ = tokio::task::spawn_blocking(move || {
                write_atomic_file(&p, &bytes);
            })
            .await;
        }
    } else if let Ok(raw) = fs::read_to_string(&disk_path) {
        if let Ok(map) = serde_json::from_str::<HashMap<String, (f64, f64)>>(&raw) {
            return map;
        }
    }
    merged
}

async fn run_global_trains_collector(state: AppState) {
    let mut prev_trains: Vec<trains::Train> = Vec::new();
    let mut cached_digitraffic: Vec<trains::Train> = Vec::new();
    let mut cached_entur: Vec<trains::Train> = Vec::new();
    let mut cached_mbta: Vec<trains::Train> = Vec::new();
    let mut cached_irish: Vec<trains::Train> = Vec::new();
    let mut cached_amtraker: Vec<trains::Train> = Vec::new();
    let mut cached_tfl_live: Vec<trains::Train> = Vec::new();
    let mut cached_vbb: Vec<trains::Train> = Vec::new();
    let mut cached_septa: Vec<trains::Train> = Vec::new();
    let mut cached_global_gtfs: Vec<trains::Train> = Vec::new();
    let mut cached_tfl: Vec<trains::RailLineStatus> = Vec::new();
    let mut tfl_stops: HashMap<String, (f64, f64)> =
        load_or_refresh_tfl_stops(&state.client, &state.cache_dir).await;
    let mut tfl_stops_refreshed = Instant::now();
    let mut cycle: u64 = 0;

    loop {
        let now = Utc::now();
        let client = &state.client;
        let poll_slow = cycle % 3 == 0; // every 45s (3 * 15s)

        if tfl_stops.is_empty() || tfl_stops_refreshed.elapsed() > Duration::from_secs(24 * 3600) {
            let refreshed = load_or_refresh_tfl_stops(client, &state.cache_dir).await;
            if !refreshed.is_empty() {
                tfl_stops = refreshed;
                tfl_stops_refreshed = Instant::now();
            }
        }

        let mut ok_sources: Vec<&'static str> = Vec::new();

        // 1. Digitraffic Finland (every 15s)
        let digi_fut = async {
            let resp = client
                .get("https://rata.digitraffic.fi/api/v1/train-locations/latest/")
                .header("Digitraffic-User", "terra-mctl/0.3")
                .header("Accept", "application/json, application/geo+json")
                .timeout(Duration::from_secs(10))
                .send()
                .await
                .ok()?;
            if !resp.status().is_success() {
                return None;
            }
            let text = resp.text().await.ok()?;
            let parsed = trains::parse_digitraffic_trains(&text, now);
            (!parsed.is_empty()).then_some(parsed)
        };

        // 2. Entur Norway SIRI-VM (VYG, GOA, SJN) (every 15s)
        let entur_fut = async {
            let mut merged = Vec::new();
            let mut any_ok = false;
            for ds in ["VYG", "GOA", "SJN"] {
                let url = format!("https://api.entur.io/realtime/v1/rest/vm?datasetId={ds}");
                if let Ok(resp) = client
                    .get(&url)
                    .header("ET-Client-Name", "terra-mctl-observatory")
                    .header("Accept", "application/xml, text/xml")
                    .timeout(Duration::from_secs(10))
                    .send()
                    .await
                {
                    if resp.status().is_success() {
                        if let Ok(text) = resp.text().await {
                            any_ok = true;
                            merged.extend(trains::parse_entur_siri_vm(&text, now));
                        }
                    }
                }
            }
            (any_ok && !merged.is_empty()).then_some(merged)
        };

        // 3. Boston MBTA GTFS-RT (every 15s)
        let mbta_fut = async {
            let resp = client
                .get("https://cdn.mbta.com/realtime/VehiclePositions.json")
                .header("Accept", "application/json")
                .timeout(Duration::from_secs(10))
                .send()
                .await
                .ok()?;
            if !resp.status().is_success() {
                return None;
            }
            let text = resp.text().await.ok()?;
            let parsed = trains::parse_mbta_rail(&text, now);
            (!parsed.is_empty()).then_some(parsed)
        };

        // 4. Irish Rail XML (every 15s)
        let irish_fut = async {
            let resp = client
                .get("https://api.irishrail.ie/realtime/realtime.asmx/getCurrentTrainsXML")
                .header("Accept", "application/xml, text/xml")
                .timeout(Duration::from_secs(10))
                .send()
                .await
                .ok()?;
            if !resp.status().is_success() {
                return None;
            }
            let text = resp.text().await.ok()?;
            let parsed = trains::parse_irish_rail_xml(&text, now);
            (!parsed.is_empty()).then_some(parsed)
        };

        // 5. Amtrak & VIA Rail via Amtraker v3 (every 45s)
        let amtraker_fut = async {
            if !poll_slow {
                return None;
            }
            let resp = client
                .get("https://api-v3.amtraker.com/v3/trains")
                .header("Accept", "application/json")
                .timeout(Duration::from_secs(12))
                .send()
                .await
                .ok()?;
            if !resp.status().is_success() {
                return None;
            }
            let text = resp.text().await.ok()?;
            let parsed = trains::parse_amtraker_trains(&text, now);
            (!parsed.is_empty()).then_some(parsed)
        };

        // 6. TfL London Line Status (every 45s)
        let tfl_status_fut = async {
            if !poll_slow {
                return None;
            }
            let resp = client
                .get("https://api.tfl.gov.uk/Line/Mode/tube,elizabeth-line,overground,dlr,national-rail/Status")
                .header("Accept", "application/json")
                .timeout(Duration::from_secs(10))
                .send()
                .await
                .ok()?;
            if !resp.status().is_success() {
                return None;
            }
            let text = resp.text().await.ok()?;
            let parsed = trains::parse_tfl_line_status(&text, now);
            (!parsed.is_empty()).then_some(parsed)
        };

        // 7. UK Transport for London Live Trains (Tube + Elizabeth Line + DLR + 6 Overground lines, every 15s)
        let tfl_stops_ref = &tfl_stops;
        let tfl_live_fut = async {
            if tfl_stops_ref.is_empty() {
                return None;
            }
            let mut merged = Vec::new();
            for group in [
                "bakerloo,central,circle,district,hammersmith-city,jubilee,metropolitan,northern,piccadilly,victoria,waterloo-city,elizabeth,dlr",
                "liberty,lioness,mildmay,suffragette,weaver,windrush",
            ] {
                let url = format!("https://api.tfl.gov.uk/Line/{group}/Arrivals");
                if let Ok(resp) = client
                    .get(&url)
                    .header("Accept", "application/json")
                    .timeout(Duration::from_secs(12))
                    .send()
                    .await
                {
                    if resp.status().is_success() {
                        if let Ok(text) = resp.text().await {
                            merged.extend(trains::parse_tfl_arrivals_trains(&text, tfl_stops_ref, now));
                        }
                    }
                }
            }
            (!merged.is_empty()).then_some(merged)
        };

        // 8. Germany VBB / HAFAS Live Rail Radar (ICE/RE/RB/S-Bahn/U-Bahn, every 15s)
        let vbb_fut = async {
            let resp = client
                .get("https://v6.vbb.transport.rest/radar?north=53.6&west=11.2&south=51.1&east=15.0&results=250&suburban=true&subway=true&tram=false&bus=false&ferry=false&express=true&regional=true")
                .header("Accept", "application/json")
                .timeout(Duration::from_secs(12))
                .send()
                .await
                .ok()?;
            if !resp.status().is_success() {
                return None;
            }
            let text = resp.text().await.ok()?;
            let parsed = trains::parse_vbb_radar_trains(&text, now);
            (!parsed.is_empty()).then_some(parsed)
        };

        // 9. US SEPTA Philadelphia Regional Rail (every 15s)
        let septa_fut = async {
            let resp = client
                .get("https://www3.septa.org/api/TrainView/index.php")
                .header("Accept", "application/json")
                .timeout(Duration::from_secs(10))
                .send()
                .await
                .ok()?;
            if !resp.status().is_success() {
                return None;
            }
            let text = resp.text().await.ok()?;
            let parsed = trains::parse_septa_trainview_json(&text, now);
            (!parsed.is_empty()).then_some(parsed)
        };

        // 10. Phase 16 Multi-Modal Global GTFS-RT & JSON Transit (NL OVapi, ES Renfe, CZ PID, CH SBB,
        // FI HSL, UK National Rail RDM, NYC MTA+LIRR+MNR, Atlanta MARTA, AU Translink, Toronto TTC,
        // Seattle KCM, Denver RTD, Twin Cities, Calgary, Halifax — every 30s)
        let poll_gtfs = cycle % 2 == 0;
        let uk_rail_key = std::env::var("UK_RAIL_API_KEY")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let global_gtfs_fut = async move {
            if !poll_gtfs {
                return None;
            }
            let mut merged: Vec<trains::Train> = Vec::new();
            let pb_feeds: &[(&str, &str, &str, &str, &str, &str, usize)] = &[
                (
                    "https://gtfs.ovapi.nl/nl/vehiclePositions.pb",
                    "NL", "OVapi Netherlands", "nl-ovapi", "OVapi NL (CC0)", "nl-ovapi", 420,
                ),
                (
                    "https://gtfsrt.renfe.com/vehicle_positions.pb",
                    "ES", "Renfe Spain", "es-renfe", "Renfe Open Data (CC BY 4.0)", "es-renfe", 360,
                ),
                (
                    "https://realtime.hsl.fi/realtime/vehicle-positions/v2/hsl",
                    "FI", "HSL Helsinki", "fi-hsl", "HSL Digitransit (CC BY 4.0)", "fi-hsl", 160,
                ),
                (
                    "https://api-endpoint.mta.info/Dataservice/mtagtfsfeeds/nyct%2Fgtfs",
                    "US", "NYC MTA Subway", "us-mta", "MTA NYC Open Data", "us-mta-123456", 120,
                ),
                (
                    "https://api-endpoint.mta.info/Dataservice/mtagtfsfeeds/nyct%2Fgtfs-ace",
                    "US", "NYC MTA Subway", "us-mta", "MTA NYC Open Data", "us-mta-ace", 110,
                ),
                (
                    "https://api-endpoint.mta.info/Dataservice/mtagtfsfeeds/nyct%2Fgtfs-bdfm",
                    "US", "NYC MTA Subway", "us-mta", "MTA NYC Open Data", "us-mta-bdfm", 110,
                ),
                (
                    "https://api-endpoint.mta.info/Dataservice/mtagtfsfeeds/nyct%2Fgtfs-nqrw",
                    "US", "NYC MTA Subway", "us-mta", "MTA NYC Open Data", "us-mta-nqrw", 110,
                ),
                (
                    "https://api-endpoint.mta.info/Dataservice/mtagtfsfeeds/nyct%2Fgtfs-g",
                    "US", "NYC MTA Subway", "us-mta", "MTA NYC Open Data", "us-mta-g", 40,
                ),
                (
                    "https://api-endpoint.mta.info/Dataservice/mtagtfsfeeds/nyct%2Fgtfs-jz",
                    "US", "NYC MTA Subway", "us-mta", "MTA NYC Open Data", "us-mta-jz", 40,
                ),
                (
                    "https://api-endpoint.mta.info/Dataservice/mtagtfsfeeds/nyct%2Fgtfs-l",
                    "US", "NYC MTA Subway", "us-mta", "MTA NYC Open Data", "us-mta-l", 40,
                ),
                (
                    "https://api-endpoint.mta.info/Dataservice/mtagtfsfeeds/lirr%2Fgtfs-lirr",
                    "US", "MTA Long Island Rail Road", "us-lirr", "MTA LIRR Open Data", "us-lirr", 140,
                ),
                (
                    "https://api-endpoint.mta.info/Dataservice/mtagtfsfeeds/mnr%2Fgtfs-mnr",
                    "US", "MTA Metro-North Railroad", "us-mnr", "MTA Metro-North Open Data", "us-mnr", 140,
                ),
                (
                    "https://gtfs-rt.itsmarta.com/TMGTFSRealTimeWebService/vehicle/vehiclepositions.pb",
                    "US", "MARTA Atlanta", "us-marta", "MARTA Open Data", "us-marta", 100,
                ),
                (
                    "https://gtfsrt.api.translink.com.au/api/realtime/SEQ/VehiclePositions",
                    "AU", "Translink QLD", "au-translink", "Translink Queensland (CC BY 4.0)", "au-seq", 320,
                ),
                (
                    "https://s3.amazonaws.com/kcm-alerts-realtime-prod/vehiclepositions.pb",
                    "US", "King County Metro", "us-kcm", "King County Metro", "us-kcm", 160,
                ),
                (
                    "https://open-data.rtd-denver.com/files/gtfs-rt/rtd/VehiclePosition.pb",
                    "US", "RTD Denver", "us-rtd", "RTD Denver Open Data", "us-rtd", 140,
                ),
                (
                    "https://svc.metrotransit.org/mtgtfs/vehiclepositions.pb",
                    "US", "Metro Transit MN", "us-mn", "Metro Transit Twin Cities", "us-mn", 140,
                ),
                (
                    "https://data.calgary.ca/download/am7c-qe3u/application/octet-stream",
                    "CA", "Calgary Transit", "ca-calgary", "City of Calgary Open Data", "ca-yyc", 110,
                ),
                (
                    "https://gtfs.halifax.ca/realtime/Vehicle/VehiclePositions.pb",
                    "CA", "Halifax Transit", "ca-halifax", "Halifax Open Data", "ca-yhz", 80,
                ),
            ];
            for &(url, country, op, src, attr, pfx, cap) in pb_feeds {
                if let Ok(resp) = client.get(url).timeout(Duration::from_secs(10)).send().await {
                    if resp.status().is_success() {
                        if let Ok(bytes) = resp.bytes().await {
                            merged.extend(wave2_osint_transit::decode_gtfs_rt_vehicle_positions(
                                &bytes, country, op, src, attr, pfx, now, cap,
                            ));
                        }
                    }
                }
            }
            // Toronto TTC keyless JSON
            if let Ok(resp) = client
                .get("https://webservices.umoiq.com/service/publicJSONFeed?command=vehicleLocations&a=ttc&t=0")
                .timeout(Duration::from_secs(10))
                .send()
                .await
            {
                if resp.status().is_success() {
                    if let Ok(txt) = resp.text().await {
                        merged.extend(wave2_osint_transit::parse_ttc_umoiq_json(&txt, now, 220));
                    }
                }
            }
            // Czechia / Prague PID keyless live GPS rail & tram
            if let Ok(resp) = client
                .get("https://mapa.pid.cz/getData.php")
                .timeout(Duration::from_secs(10))
                .send()
                .await
            {
                if resp.status().is_success() {
                    if let Ok(txt) = resp.text().await {
                        merged.extend(trains::parse_pid_cz_trains(&txt, now, 260));
                    }
                }
            }
            // Switzerland SBB keyless hub stationboards (2 rotating hubs per 30s cycle)
            let sbb_idx = ((cycle / 2) as usize) % trains::SWISS_SBB_HUBS.len();
            for offset in 0..2 {
                let hub = trains::SWISS_SBB_HUBS[(sbb_idx + offset) % trains::SWISS_SBB_HUBS.len()];
                let url = format!(
                    "https://transport.opendata.ch/v1/stationboard?station={}&limit=20",
                    hub.replace(' ', "+").replace('ü', "%C3%BC").replace('è', "%C3%A8")
                );
                if let Ok(resp) = client.get(&url).timeout(Duration::from_secs(8)).send().await {
                    if resp.status().is_success() {
                        if let Ok(txt) = resp.text().await {
                            merged.extend(trains::parse_swiss_sbb_stationboard(&txt, now));
                        }
                    }
                }
            }
            // UK National Rail (Great Britain mainline including Sheffield SHF) when UK_RAIL_API_KEY is set
            if let Some(ref key) = uk_rail_key {
                let batch_start = (((cycle / 2) as usize) * 6) % trains::UK_RDM_HUB_CRS.len();
                for offset in 0..6 {
                    let crs = trains::UK_RDM_HUB_CRS[(batch_start + offset) % trains::UK_RDM_HUB_CRS.len()];
                    let url = format!(
                        "https://api1.raildata.org.uk/1010-live-departure-board-dep1_2/LDBWS/api/20220120/GetDepBoardWithDetails/{crs}?numRows=20"
                    );
                    if let Ok(resp) = client
                        .get(&url)
                        .header("x-apikey", key.as_str())
                        .header("Accept", "application/json")
                        .timeout(Duration::from_secs(8))
                        .send()
                        .await
                    {
                        if resp.status().is_success() {
                            if let Ok(txt) = resp.text().await {
                                merged.extend(trains::parse_uk_rdm_ldbws_trains(crs, &txt, now));
                            }
                        }
                    }
                }
            }
            (!merged.is_empty()).then_some(merged)
        };

        let (
            digi_res,
            entur_res,
            mbta_res,
            irish_res,
            amtr_res,
            tfl_res,
            tfl_live_res,
            vbb_res,
            septa_res,
            global_gtfs_res,
        ) = tokio::join!(
            digi_fut,
            entur_fut,
            mbta_fut,
            irish_fut,
            amtraker_fut,
            tfl_status_fut,
            tfl_live_fut,
            vbb_fut,
            septa_fut,
            global_gtfs_fut,
        );

        if let Some(v) = digi_res {
            cached_digitraffic = v;
            ok_sources.push("FI");
        }
        if let Some(v) = entur_res {
            cached_entur = v;
            ok_sources.push("NO");
        }
        if let Some(v) = mbta_res {
            cached_mbta = v;
            ok_sources.push("MBTA");
        }
        if let Some(v) = irish_res {
            cached_irish = v;
            ok_sources.push("IE");
        }
        if let Some(v) = amtr_res {
            cached_amtraker = v;
            ok_sources.push("AMTR");
        }
        if let Some(v) = tfl_live_res {
            cached_tfl_live = v;
            ok_sources.push("UK");
        }
        if let Some(v) = vbb_res {
            cached_vbb = v;
            ok_sources.push("DE");
        }
        if let Some(v) = septa_res {
            cached_septa = v;
            ok_sources.push("SEPTA");
        }
        if let Some(v) = global_gtfs_res {
            cached_global_gtfs = v;
            ok_sources.push("GTFS");
        }
        if let Some(v) = tfl_res {
            cached_tfl = v;
            ok_sources.push("TFL");
        }

        // Combine and deduplicate trains by id
        let mut seen = std::collections::HashSet::new();
        let mut combined: Vec<trains::Train> = Vec::with_capacity(
            cached_digitraffic.len()
                + cached_entur.len()
                + cached_mbta.len()
                + cached_irish.len()
                + cached_amtraker.len()
                + cached_tfl_live.len()
                + cached_vbb.len()
                + cached_septa.len()
                + cached_global_gtfs.len(),
        );
        for t in cached_tfl_live
            .iter()
            .chain(cached_vbb.iter())
            .chain(cached_digitraffic.iter())
            .chain(cached_entur.iter())
            .chain(cached_mbta.iter())
            .chain(cached_septa.iter())
            .chain(cached_irish.iter())
            .chain(cached_amtraker.iter())
            .chain(cached_global_gtfs.iter())
        {
            if seen.insert(t.id.as_str()) {
                combined.push(t.clone());
            }
        }

        trains::infer_headings_from_previous(&prev_trains, &mut combined);

        let mut counts_map: std::collections::BTreeMap<String, usize> =
            std::collections::BTreeMap::new();
        for t in &combined {
            *counts_map.entry(t.source.clone()).or_insert(0) += 1;
        }
        if !cached_tfl.is_empty() {
            counts_map.insert("tfl-status".to_string(), cached_tfl.len());
        }
        let provider_counts: Vec<(String, usize)> = counts_map.into_iter().collect();

        if !combined.is_empty() || !cached_tfl.is_empty() {
            let updated_unix = Utc::now().timestamp();
            let source = if ok_sources.is_empty() {
                "CACHED".to_string()
            } else {
                format!("LIVE({})", ok_sources.join("+"))
            };
            let bundle = trains::RelayTrainsBundle {
                updated_unix,
                source: source.clone(),
                trains: combined.clone(),
                line_statuses: cached_tfl.clone(),
                provider_counts,
            };
            if let Ok(bytes) = serde_json::to_vec(&bundle) {
                let disk_path = state.cache_dir.join("global_trains.json");
                let bytes_clone = bytes.clone();
                let _ = tokio::task::spawn_blocking(move || {
                    write_atomic_file(&disk_path, &bytes_clone);
                })
                .await;
                let count = bundle.trains.len();
                let status_count = bundle.line_statuses.len();
                *state.global_trains.write().await = GlobalTrainsSnapshot {
                    json_bytes: Arc::new(bytes),
                    count,
                    status_count,
                    source,
                    updated_unix,
                };
                if !ok_sources.is_empty() {
                    record_route_stat(&state, "/api/trains/global", 15, false, false, true).await;
                }
            }
            prev_trains = combined;
        }

        cycle = cycle.wrapping_add(1);
        tokio::time::sleep(Duration::from_secs(15)).await;
    }
}

#[derive(Default)]
struct RipeRrcBucket {
    withdrawals: u64,
    announcements: u64,
    asn_counts: HashMap<String, u64>,
    sample_prefix: Option<String>,
}

fn process_ripe_ris_message(
    raw: &str,
    buckets: &mut HashMap<&'static str, RipeRrcBucket>,
    total_msgs: &mut u64,
) {
    let Ok(val) = serde_json::from_str::<Value>(raw) else {
        return;
    };
    if val.get("type").and_then(Value::as_str) != Some("ris_message") {
        return;
    }
    let Some(data) = val.get("data") else {
        return;
    };
    let host_raw = data
        .get("host")
        .or_else(|| val.get("host"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let rrc_key = host_raw
        .trim()
        .strip_suffix(".ripe.net")
        .unwrap_or(host_raw.trim())
        .to_ascii_lowercase();
    let Some(&(matched_rrc, _, _, _)) = RIPE_RIS_RRCS.iter().find(|&&(r, _, _, _)| r == rrc_key) else {
        return;
    };

    *total_msgs = total_msgs.saturating_add(1);
    let bucket = buckets.entry(matched_rrc).or_default();

    if let Some(w_arr) = data.get("withdrawals").and_then(Value::as_array) {
        if !w_arr.is_empty() {
            bucket.withdrawals = bucket.withdrawals.saturating_add(w_arr.len() as u64);
            if bucket.sample_prefix.is_none() {
                if let Some(pfx) = w_arr.first().and_then(Value::as_str) {
                    bucket.sample_prefix = Some(pfx.to_string());
                }
            }
        }
    }

    if let Some(a_arr) = data.get("announcements").and_then(Value::as_array) {
        let mut ann_prefixes: u64 = 0;
        for ann in a_arr {
            if let Some(pfxs) = ann.get("prefixes").and_then(Value::as_array) {
                ann_prefixes = ann_prefixes.saturating_add(pfxs.len() as u64);
                if bucket.sample_prefix.is_none() {
                    if let Some(pfx) = pfxs.first().and_then(Value::as_str) {
                        bucket.sample_prefix = Some(pfx.to_string());
                    }
                }
            }
        }
        if ann_prefixes > 0 {
            bucket.announcements = bucket.announcements.saturating_add(ann_prefixes);
            if let Some(path_arr) = data.get("path").and_then(Value::as_array) {
                if let Some(origin) = path_arr.last() {
                    let asn_opt = origin
                        .as_u64()
                        .map(|n| n.to_string())
                        .or_else(|| origin.as_str().map(|s| s.to_string()));
                    if let Some(asn) = asn_opt {
                        *bucket.asn_counts.entry(asn).or_insert(0) += ann_prefixes;
                    }
                }
            }
        }
    }
}

fn build_ripe_ris_summary_json(
    buckets: &HashMap<&'static str, RipeRrcBucket>,
    total_msgs: u64,
    elapsed_secs: f64,
    updated_unix: i64,
) -> (Vec<u8>, u64, usize) {
    let scale = 60.0 / elapsed_secs.max(1.0);
    let msg_rate_per_min = (total_msgs as f64 * scale).round() as u64;
    let mut spikes = Vec::new();
    for &(rrc, city, lat, lon) in RIPE_RIS_RRCS {
        if let Some(b) = buckets.get(rrc) {
            if b.withdrawals == 0 && b.announcements == 0 {
                continue;
            }
            let withdrawals_min = (b.withdrawals as f64 * scale).round() as u64;
            let announcements_min = (b.announcements as f64 * scale).round() as u64;
            let top_asn = b
                .asn_counts
                .iter()
                .max_by_key(|&(_, count)| count)
                .map(|(asn, _)| asn.clone());
            let mut obj = serde_json::json!({
                "rrc": rrc,
                "city": city,
                "lat": lat,
                "lon": lon,
                "withdrawals_min": withdrawals_min,
                "announcements_min": announcements_min,
            });
            if let Some(asn) = top_asn {
                obj["top_asn"] = Value::String(asn);
            }
            if let Some(ref pfx) = b.sample_prefix {
                obj["sample_prefix"] = Value::String(pfx.clone());
            }
            spikes.push(obj);
        }
    }
    let spike_count = spikes.len();
    let payload = serde_json::json!({
        "updated_unix": updated_unix,
        "msg_rate_per_min": msg_rate_per_min,
        "spikes": spikes,
    });
    let bytes = serde_json::to_vec(&payload)
        .unwrap_or_else(|_| br#"{"updated_unix":0,"msg_rate_per_min":0,"spikes":[]}"#.to_vec());
    (bytes, msg_rate_per_min, spike_count)
}

async fn run_ripe_ris_collector(state: AppState) {
    let mut backoff_secs: u64 = 5;

    loop {
        let connected_at = Instant::now();
        match tokio_tungstenite::connect_async(RIPE_RIS_WS_URL).await {
            Ok((mut ws, _)) => {
                let mut sub_ok = true;
                for &(rrc, _, _, _) in RIPE_RIS_RRCS {
                    let sub_msg = serde_json::json!({
                        "type": "ris_subscribe",
                        "data": {
                            "type": "UPDATE",
                            "host": rrc,
                            "moreSpecific": false,
                        }
                    });
                    if let Err(err) = ws.send(Message::Text(sub_msg.to_string().into())).await {
                        eprintln!("[terra-relay] RIPE RIS subscribe failed ({rrc}): {err}");
                        sub_ok = false;
                        break;
                    }
                }
                if sub_ok {
                    println!("[terra-relay] Connected to RIPE RIS Live (4 filtered RRCs)");
                    let mut buckets: HashMap<&'static str, RipeRrcBucket> = HashMap::new();
                    let mut total_msgs: u64 = 0;
                    let mut window_started = Instant::now();
                    let mut flush_tick = tokio::time::interval(Duration::from_secs(15));
                    flush_tick.tick().await; // consume immediate initial tick

                    loop {
                        tokio::select! {
                            _ = flush_tick.tick() => {
                                let elapsed_secs = window_started.elapsed().as_secs_f64();
                                let now_unix = Utc::now().timestamp();
                                let (bytes, rate, spike_count) = build_ripe_ris_summary_json(
                                    &buckets,
                                    total_msgs,
                                    elapsed_secs,
                                    now_unix,
                                );
                                *state.ripe_ris.write().await = RipeRisSnapshot {
                                    json_bytes: Arc::new(bytes),
                                    msg_rate_per_min: rate,
                                    spike_count,
                                    updated_unix: now_unix,
                                };
                                if total_msgs > 0 {
                                    record_route_stat(&state, "/api/intel/ripe-ris", 30, false, false, true).await;
                                }
                                buckets.clear();
                                total_msgs = 0;
                                window_started = Instant::now();
                            }
                            frame_opt = ws.next() => {
                                match frame_opt {
                                    Some(Ok(Message::Text(text))) => {
                                        process_ripe_ris_message(text.as_str(), &mut buckets, &mut total_msgs);
                                    }
                                    Some(Ok(Message::Ping(payload))) => {
                                        let _ = ws.send(Message::Pong(payload)).await;
                                    }
                                    Some(Ok(Message::Close(_))) | None => break,
                                    Some(Ok(_)) => {}
                                    Some(Err(err)) => {
                                        eprintln!("[terra-relay] RIPE RIS read error: {err}");
                                        break;
                                    }
                                }
                            }
                        }
                    }

                    if connected_at.elapsed() >= Duration::from_secs(20) {
                        backoff_secs = 5;
                    }
                }
            }
            Err(err) => {
                eprintln!("[terra-relay] RIPE RIS connect error: {err}");
            }
        }

        tokio::time::sleep(Duration::from_secs(backoff_secs)).await;
        backoff_secs = (backoff_secs * 2).min(60);
    }
}

async fn handle_bio_birdweather(
    stream: &TcpStream,
    state: &AppState,
    _req_body: &[u8],
    accept_gzip: bool,
) -> Result<(), String> {
    const TTL_BIRDWEATHER: Duration = Duration::from_secs(900);
    // Always execute the fixed allowlisted GraphQL query to prevent cache-busting / arbitrary upstream POSTs
    let body_to_send: Vec<u8> = BIRDWEATHER_DEFAULT_QUERY.as_bytes().to_vec();
    let cache_key = "bio:birdweather".to_string();

    {
        let cache = state.cache.read().await;
        if let Some(entry) = cache.get(&cache_key) {
            if entry.is_fresh() {
                state
                    .cache_hits
                    .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                record_route_stat(state, "/api/bio/birdweather", TTL_BIRDWEATHER.as_secs(), true, false, false).await;
                return send_response(
                    stream,
                    200,
                    "OK",
                    entry.content_type.as_str(),
                    Some("HIT"),
                    &[],
                    accept_gzip,
                    entry.body.as_slice(),
                )
                .await;
            }
        }
    }

    state
        .cache_misses
        .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    match state
        .client
        .post(BIRDWEATHER_GQL_URL)
        .header("Content-Type", "application/json")
        .header("Accept", "application/json")
        .body(body_to_send)
        .timeout(Duration::from_secs(12))
        .send()
        .await
    {
        Ok(resp) if resp.status().is_success() => {
            if let Ok(bytes) = resp.bytes().await {
                let body_arc = Arc::new(bytes.to_vec());
                insert_cache_bounded(
                    state,
                    cache_key,
                    CacheEntry {
                        body: Arc::clone(&body_arc),
                        content_type: Arc::new("application/json; charset=utf-8".to_string()),
                        fetched_at: Instant::now(),
                        ttl: TTL_BIRDWEATHER,
                    },
                )
                .await;
                record_route_stat(state, "/api/bio/birdweather", TTL_BIRDWEATHER.as_secs(), false, false, true).await;
                return send_response(
                    stream,
                    200,
                    "OK",
                    "application/json; charset=utf-8",
                    Some("MISS"),
                    &[],
                    accept_gzip,
                    body_arc.as_slice(),
                )
                .await;
            }
            send_json_error(stream, 502, "Bad Gateway", "Failed reading BirdWeather response").await
        }
        _ => {
            serve_stale_or_error(
                stream,
                state,
                "/api/bio/birdweather",
                TTL_BIRDWEATHER.as_secs(),
                &cache_key,
                "application/json; charset=utf-8",
                false,
                accept_gzip,
                "BirdWeather GraphQL upstream failed",
            )
            .await
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pmtiles_hilbert_and_tile_path_parsing_work() {
        assert_eq!(pmtiles_zxy_to_id(0, 0, 0), 0);
        assert_eq!(pmtiles_zxy_to_id(1, 0, 0), 1);
        assert_eq!(pmtiles_zxy_to_id(1, 0, 1), 2);
        assert_eq!(pmtiles_zxy_to_id(1, 1, 1), 3);
        assert_eq!(pmtiles_zxy_to_id(1, 1, 0), 4);
        assert_eq!(parse_tile_path("/api/tiles/14/8089/5325.pbf"), Some((14, 8089, 5325)));
        assert_eq!(parse_tile_path("/api/tiles/14/99999/5325.pbf"), None);
        assert_eq!(parse_tile_path("/api/tiles/18/0/0.pbf"), None);
    }

    #[test]
    fn relay_aircraft_wire_parser_and_gzip_roundtrip() {
        let sample = r#"{"aircraft":[{"hex":"4cac86","flight":"RYR6FY ","r":"EI-HMZ","t":"B38M","lat":53.35,"lon":-2.27,"alt_geom":164,"gs":12.0,"track":276.0}]}"#;
        let parsed = parse_adsbv2_wire(sample, false, 1_760_000_000);
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].h, "4CAC86");
        assert_eq!(parsed[0].c, "RYR6FY");
        assert_eq!(parsed[0].t, "B38M");

        let big = sample.repeat(20);
        let gz = gzip_bytes(big.as_bytes()).unwrap();
        assert!(gz.len() < big.len());
        let mut dec = GzDecoder::new(&gz[..]);
        let mut out = String::new();
        dec.read_to_string(&mut out).unwrap();
        assert_eq!(out, big);
    }

    #[test]
    fn static_aviation_csv_loaders_parse_ourairports_opensky_and_tar1090() {
        let airports_csv = concat!(
            "\"id\",\"ident\",\"type\",\"name\",\"latitude_deg\",\"longitude_deg\",\"elevation_ft\",\"continent\",\"iso_country\",\"iso_region\",\"municipality\",\"scheduled_service\",\"icao_code\",\"iata_code\",\"gps_code\",\"local_code\"\n",
            "2406,\"EGCC\",\"large_airport\",\"Manchester Airport, UK\",53.353744,-2.27495,257,\"EU\",\"GB\",\"GB-ENG\",\"Manchester\",\"yes\",\"EGCC\",\"MAN\",\"EGCC\",\n",
            "2434,\"EGLL\",\"large_airport\",\"London Heathrow Airport\",51.4706,-0.461941,83,\"EU\",\"GB\",\"GB-ENG\",\"London\",\"yes\",\"EGLL\",\"LHR\",\"EGLL\",\n"
        );
        let mut aps = HashMap::new();
        let n_ap = load_ourairports_from_reader(std::io::Cursor::new(airports_csv), &mut aps);
        assert_eq!(n_ap, 2);
        let man = aps.get("EGCC").expect("EGCC airport");
        assert!(man.label.contains("MAN"));
        assert!(man.label.contains("Manchester Airport, UK"));
        assert!((man.lat_deg - 53.353744).abs() < 1e-5);
        assert!(aps.contains_key("LHR"));

        let opensky_csv = concat!(
            "\"icao24\",\"registration\",\"manufacturericao\",\"manufacturername\",\"model\",\"typecode\",\"operator\",\"owner\"\n",
            "\"406a91\",\"G-ZBKA\",\"BOEING\",\"Boeing\",\"787-9 Dreamliner\",\"B789\",\"British Airways\",\"British Airways\"\n"
        );
        let mut afs = HashMap::new();
        assert_eq!(
            load_opensky_from_reader(std::io::Cursor::new(opensky_csv), &mut afs),
            1
        );
        let b789 = afs.get("406A91").expect("406A91 airframe");
        assert_eq!(b789.registration, "G-ZBKA");
        assert_eq!(b789.icao_type, "B789");
        assert_eq!(b789.owner_operator, "British Airways");

        // Merge newer airframe from tar1090-db semicolon format without overwriting richer OpenSky entry
        let tar_csv = "406a91;G-ZBKA;B789;00;BOEING 787-9;;;\n4cac86;EI-HMZ;B38M;00;BOEING 737 MAX 8;2023;Ryanair;\n";
        assert_eq!(
            load_tar1090_from_reader(std::io::Cursor::new(tar_csv), &mut afs),
            2
        );
        assert_eq!(afs.get("406A91").unwrap().model, "787-9 Dreamliner");
        let ryr = afs.get("4CAC86").expect("tar1090 merged airframe");
        assert_eq!(ryr.registration, "EI-HMZ");
        assert_eq!(ryr.icao_type, "B38M");
        assert_eq!(ryr.owner_operator, "Ryanair");
    }

    #[test]
    fn phase2_ships_and_weather_snapping_routes_work() {
        let msg = r#"{"type":"event","data":{"mmsi":235001234,"lat":51.1,"lon":1.4,"sog":14.2,"cog":45.0,"name":"CHANNEL RUNNER","shipType":70}}"#;
        let sh = parse_openwaters_wire(msg, 1_760_000_000).expect("openwaters ship");
        assert_eq!(sh.m, 235001234);
        assert_eq!(sh.n, "CHANNEL RUNNER");
        assert_eq!(sh.st, 70);

        let spec1 = resolve_upstream("/api/weather/point", "kind=ensemble&lat=53.3537&lon=-2.2750").unwrap();
        let spec2 = resolve_upstream("/api/weather/point", "kind=ensemble&lat=53.3811&lon=-2.2901").unwrap();
        // Both points snap to the same 0.1° cell (53.4, -2.3) -> 100% shared cache hit!
        assert_eq!(spec1.cache_key, spec2.cache_key);

        let (wx_u, aq_u) = build_global_weather_urls();
        assert!(wx_u.contains("-82.5"));
        assert!(wx_u.contains("82.5"));
        assert!(aq_u.contains("us_aqi"));
    }

    #[test]
    fn phase3_routes_and_article_ssrf_allowlist_work() {
        assert!(resolve_upstream("/api/space/aurora", "").is_ok());
        assert!(resolve_upstream("/api/space/dsn", "").is_ok());
        assert!(resolve_upstream("/api/events/quakes", "").is_ok());
        assert!(resolve_upstream("/api/events/nws", "").is_ok());
        assert!(resolve_upstream("/api/ocean/argovis", "").is_ok());
        assert!(resolve_upstream("/api/news/guardian", "").is_ok());
        assert!(resolve_upstream("/api/geo/search", "q=Manchester+Airport&lat=53.35&lon=-2.27").is_ok());

        // Allowed trusted HTTPS news article succeeds
        assert!(resolve_upstream("/api/news/article", "url=https%3A%2F%2Fwww.bbc.co.uk%2Fnews%2Fworld-123").is_ok());
        // Localhost / non-allowlisted / HTTP SSRF attempts MUST be rejected!
        assert!(resolve_upstream("/api/news/article", "url=http%3A%2F%2F127.0.0.1%3A8787%2Fhealth").is_err());
        assert!(resolve_upstream("/api/news/article", "url=https%3A%2F%2F169.254.169.254%2Flatest").is_err());
    }

    #[test]
    fn pmtiles_leaf_lru_and_http_keep_alive_work() {
        let mut lru = LeafDirLru::new(32);
        for i in 0..48u64 {
            lru.insert((i * 1024, 512), Arc::new(Vec::new()));
        }
        assert!(lru.len() <= 32);
        assert!(lru.get((47 * 1024, 512)).is_some());

        assert!(client_wants_keep_alive("GET /health HTTP/1.1\r\nHost: x\r\n\r\n"));
        assert!(!client_wants_keep_alive(
            "GET /health HTTP/1.1\r\nConnection: close\r\n\r\n"
        ));
        assert!(!client_wants_keep_alive("GET /health HTTP/1.0\r\n\r\n"));
        assert!(client_wants_keep_alive(
            "GET /health HTTP/1.0\r\nConnection: keep-alive\r\n\r\n"
        ));
    }

    #[test]
    fn track_b_news_routes_allowlist_cache_caps_and_enrichment_proxies() {
        // Every registered regional news route resolves cleanly
        for src in RELAY_NEWS_SOURCES {
            assert!(
                resolve_upstream(src.route, "").is_ok(),
                "route failed to resolve: {}",
                src.route
            );
        }
        assert!(RELAY_NEWS_SOURCES.iter().any(|s| s.id == "UN-ASIAPAC"));

        // Expanded news allowlist accepts Tier 2 hosts & rejects HTTP / localhost / evil hosts
        assert!(is_allowed_news_url("https://www.dailymaverick.co.za/article/test"));
        assert!(is_allowed_news_url("https://www.japantimes.co.jp/news/2026/test"));
        assert!(is_allowed_news_url("https://www.rnz.co.nz/international/pacific-news/1"));
        assert!(!is_allowed_news_url("http://www.bbc.co.uk/news/1"));
        assert!(!is_allowed_news_url("https://127.0.0.1:8787/health"));
        assert!(!is_allowed_news_url("https://evil.example.com/redirect"));

        // Zero-key enrichment proxies resolve and validate params strictly
        assert!(resolve_upstream("/api/aviation/photo/4ca123", "").is_ok());
        assert!(resolve_upstream("/api/aviation/photo/zzzzzz", "").is_err());
        assert!(resolve_upstream("/api/energy/nrc-us", "").is_ok());
        assert!(resolve_upstream("/api/energy/ieso-ca", "").is_ok());
        assert!(resolve_upstream("/api/energy/elexon-uk", "").is_ok());
        assert!(resolve_upstream("/api/energy/carbon-uk", "").is_ok());
        assert!(resolve_upstream("/api/energy/public-power/de", "").is_ok());
        assert!(resolve_upstream("/api/energy/public-power/usa", "").is_err());
        assert!(resolve_upstream("/api/wiki/summary/London", "").is_ok());
        assert!(resolve_upstream("/api/wiki/summary/../etc/passwd", "").is_err());

        // Bounded RAM cache eviction enforces max_entries AND max_bytes
        let mut cache: HashMap<String, CacheEntry> = HashMap::new();
        let base = Instant::now();
        for i in 0..10usize {
            cache.insert(
                format!("k{i}"),
                CacheEntry {
                    body: Arc::new(vec![0u8; 100]),
                    content_type: Arc::new("text/plain".into()),
                    fetched_at: base + Duration::from_millis(i as u64),
                    ttl: Duration::from_secs(60),
                },
            );
        }
        let rem_bytes = evict_cache_map(&mut cache, 5, 10_000);
        assert_eq!(cache.len(), 5);
        assert_eq!(rem_bytes, 500);
        assert!(cache.contains_key("k9") && !cache.contains_key("k0"));
        let rem_bytes2 = evict_cache_map(&mut cache, 100, 250);
        assert!(rem_bytes2 <= 250);
        assert!(cache.len() <= 2);

        // Bundle parser caps summaries at 400 chars and items at 15/source
        let long_desc = "a".repeat(600);
        let mut xml = String::from("<rss><channel>");
        for i in 0..20 {
            xml.push_str(&format!(
                "<item><title>Story {i}</title><description>{long_desc}</description><link>https://www.bbc.co.uk/news/{i}</link></item>"
            ));
        }
        xml.push_str("</channel></rss>");
        let parsed = parse_relay_news_source_items(&xml, &RELAY_NEWS_SOURCES[0]);
        assert_eq!(parsed.len(), 15);
        assert_eq!(parsed[0].summary.chars().count(), 400);
    }

    #[tokio::test]
    async fn system_status_json_matches_schema_and_leaks_no_paths_or_secrets() {
        let state = AppState {
            started_at: Instant::now(),
            client: reqwest::Client::new(),
            cache: Arc::new(RwLock::new(HashMap::new())),
            cache_dir: PathBuf::from("/secret/local/cache_dir"),
            static_dir: PathBuf::from("/secret/local/static_dir"),
            pmtiles_path: PathBuf::from("/secret/local/planet.pmtiles"),
            pmtiles: Arc::new(RwLock::new(None)),
            ofm_template: Arc::new(RwLock::new(None)),
            aviation_db: Arc::new(RwLock::new(Arc::new(StaticAviationDb::default()))),
            routes_cache: Arc::new(RwLock::new(HashMap::new())),
            disk_cache_bytes: Arc::new(std::sync::atomic::AtomicU64::new(0)),
            cache_ram_bytes: Arc::new(std::sync::atomic::AtomicU64::new(0)),
            cache_hits: Arc::new(std::sync::atomic::AtomicU64::new(7)),
            cache_misses: Arc::new(std::sync::atomic::AtomicU64::new(3)),
            cache_stale_served: Arc::new(std::sync::atomic::AtomicU64::new(1)),
            warm_done: Arc::new(std::sync::atomic::AtomicU32::new(4)),
            warm_total: Arc::new(std::sync::atomic::AtomicU32::new(10)),
            warm_complete: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            route_stats: Arc::new(RwLock::new(HashMap::new())),
            news_bundle: Arc::new(RwLock::new(None)),
            global_aircraft: Arc::new(RwLock::new(GlobalAircraftSnapshot {
                json_bytes: Arc::new(b"{}".to_vec()),
                count: 0,
                source: "BOOTING".into(),
                updated_unix: 0,
            })),
            global_satellites: Arc::new(RwLock::new(GlobalSatellitesSnapshot {
                json_bytes: Arc::new(b"[]".to_vec()),
                count: 0,
                source: "BOOTING".into(),
                updated_unix: 0,
            })),
            global_ships: Arc::new(RwLock::new(GlobalShipsState {
                ships: HashMap::new(),
                meta: HashMap::new(),
                source: "BOOTING".into(),
                json_bytes: Arc::new(b"{}".to_vec()),
                updated_unix: 0,
            })),
            global_weather: Arc::new(RwLock::new(GlobalWeatherSnapshot {
                gfs_wire_bytes: None,
                gfs_tag: String::new(),
                wx_bytes: None,
                aq_bytes: None,
                updated_unix: 0,
            })),
            global_trains: Arc::new(RwLock::new(GlobalTrainsSnapshot {
                json_bytes: Arc::new(b"{}".to_vec()),
                count: 0,
                status_count: 0,
                source: "BOOTING".into(),
                updated_unix: 0,
            })),
            ripe_ris: Arc::new(RwLock::new(RipeRisSnapshot {
                json_bytes: Arc::new(b"{}".to_vec()),
                msg_rate_per_min: 0,
                spike_count: 0,
                updated_unix: 0,
            })),
            lightning: Arc::new(Mutex::new(VecDeque::new())),
            lightning_last_ok_unix: Arc::new(std::sync::atomic::AtomicI64::new(0)),
            history_db: relay_db::HistoryDb::new(None),
        };
        let status = build_system_status_json(&state).await;
        let text = serde_json::to_string(&status).unwrap();
        assert_eq!(status["schema"], 1);
        assert_eq!(status["db_status"], "not_wired");
        assert_eq!(status["hydration"]["warm"], 4);
        assert_eq!(status["hydration"]["total"], 10);
        assert_eq!(status["hydration"]["cold"], 6);
        assert_eq!(status["cache"]["hits"], 7);
        assert_eq!(status["cache"]["misses"], 3);
        assert_eq!(status["cache"]["stale_served"], 1);
        assert!(!text.contains("/secret/local"), "local path leaked in /api/system/status: {text}");
        assert!(!text.contains('@'), "email leaked in /api/system/status: {text}");
        let collectors = status["collectors"].as_array().expect("collectors array");
        assert!(collectors.iter().any(|c| c["id"] == "trains"));
        assert!(collectors.iter().any(|c| c["id"] == "ripe_ris"));
    }

    #[test]
    fn phases_1_to_8_routes_and_ripe_ris_aggregator_work() {
        let routes = [
            "/api/atmosphere/sondehub",
            "/api/aviation/faa-nas",
            "/api/ocean/ioc-stations",
            "/api/maritime/portwatch",
            "/api/hazards/emsc",
            "/api/hazards/smithsonian-volcanoes",
            "/api/air/sensor-community",
            "/api/earth/floods",
            "/api/energy/energinet",
            "/api/energy/ukpn-faults",
            "/api/energy/entsog",
            "/api/space/jpl-fireballs",
            "/api/space/jpl-sentry",
            "/api/space/gracedb",
            "/api/space/gwosc",
            "/api/space/fink",
            "/api/climate/nsidc-north",
            "/api/climate/nsidc-south",
            "/api/climate/noaa-co2",
            "/api/climate/noaa-ch4",
            "/api/humanitarian/ifrc",
            "/api/humanitarian/who-don",
            "/api/humanitarian/unhcr",
            "/api/intel/worldbank",
            "/api/mobility/cbp-borders",
            "/api/mobility/gbfs-systems",
            "/api/mobility/french-fuel",
            "/api/mobility/melbourne-ped",
            "/api/mobility/seattle-911",
            "/api/bio/inaturalist",
            "/api/bio/gbif",
            "/api/bio/obis",
        ];
        for r in routes {
            assert!(resolve_upstream(r, "").is_ok(), "route failed to resolve: {r}");
        }
        assert_eq!(OPEN_METEO_FLOOD_BATCH_URL.matches(',').count(), 62); // 31 commas in lats + 31 in lons

        let mut buckets: HashMap<&'static str, RipeRrcBucket> = HashMap::new();
        let mut total = 0u64;
        let sample = r#"{"type":"ris_message","data":{"host":"rrc01.ripe.net","path":[3356,13335],"announcements":[{"prefixes":["1.1.1.0/24","1.0.0.0/24"]}],"withdrawals":["192.0.2.0/24"]}}"#;
        process_ripe_ris_message(sample, &mut buckets, &mut total);
        assert_eq!(total, 1);
        let (bytes, rate, spike_count) = build_ripe_ris_summary_json(&buckets, total, 15.0, 1_766_262_000);
        assert_eq!(rate, 4);
        assert_eq!(spike_count, 1);
        let v: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(v["updated_unix"], 1_766_262_000);
        assert_eq!(v["msg_rate_per_min"], 4);
        assert_eq!(v["spikes"][0]["rrc"], "rrc01");
        assert_eq!(v["spikes"][0]["city"], "London LINX");
        assert_eq!(v["spikes"][0]["withdrawals_min"], 4);
        assert_eq!(v["spikes"][0]["announcements_min"], 8);
        assert_eq!(v["spikes"][0]["top_asn"], "13335");
        assert_eq!(v["spikes"][0]["sample_prefix"], "192.0.2.0/24");
    }

    #[test]
    fn open_sat_tile_router_supports_all_eight_national_orthos_viirs_and_night() {
        // Switzerland z18 -> swisstopo 10cm
        let (k, u, _, _, _) = resolve_open_sat_tile_spec("auto", 18, 137282, 91936).unwrap();
        assert_eq!(k, "swisstopo");
        assert!(u.contains("swisstopo.swissimage"));
        // Netherlands z18 -> PDOK 8cm
        let (k, u, _, _, _) = resolve_open_sat_tile_spec("auto", 18, 134636, 86081).unwrap();
        assert_eq!(k, "pdok");
        assert!(u.contains("Actueel_orthoHR"));
        // France z18 -> IGN 20cm
        let (k, u, _, _, _) = resolve_open_sat_tile_spec("auto", 18, 132775, 90177).unwrap();
        assert_eq!(k, "ign");
        assert!(u.contains("data.geopf.fr"));
        // Austria z18 -> basemap.at 15cm
        let (k, u, _, _, _) = resolve_open_sat_tile_spec("auto", 18, 143018, 90964).unwrap();
        assert_eq!(k, "basemap_at");
        assert!(u.contains("bmaporthofoto30cm"));
        // Spain z18 -> IGN PNOA 25cm
        let (k, u, _, _, _) = resolve_open_sat_tile_spec("auto", 18, 128382, 98891).unwrap();
        assert_eq!(k, "pnoa");
        assert!(u.contains("pnoa-ma"));
        // Poland z17 -> GUGiK 10cm
        let (k, u, _, _, _) = resolve_open_sat_tile_spec("auto", 17, 73188, 43165).unwrap();
        assert_eq!(k, "gugik");
        assert!(u.contains("geoportal.gov.pl"));
        // Japan z18 -> GSI 20cm
        let (k, u, _, _, _) = resolve_open_sat_tile_spec("auto", 18, 232854, 103227).unwrap();
        assert_eq!(k, "gsi_jp");
        assert!(u.contains("seamlessphoto"));
        // USA z16 -> USGS NAIP
        let (k, u, _, _, _) = resolve_open_sat_tile_spec("auto", 16, 19293, 24642).unwrap();
        assert_eq!(k, "usgs");
        assert!(u.contains("USGSImageryOnly"));
        // NASA GIBS VIIRS NRT (z7) & Black Marble Night (z8)
        let (k, _, _, _, ttl) = resolve_open_sat_tile_spec("viirs", 7, 63, 42).unwrap();
        assert_eq!(k, "viirs");
        assert!(ttl.is_some());
        assert!(resolve_open_sat_tile_spec("viirs", 12, 0, 0).is_none());
        let (k, _, _, ct, _) = resolve_open_sat_tile_spec("night", 8, 127, 85).unwrap();
        assert_eq!(k, "night");
        assert_eq!(ct, "image/png");
        assert!(resolve_open_sat_tile_spec("night", 10, 0, 0).is_none());
        // UK z18 has no open national ortho -> returns None so client uses client-direct Esri
        assert!(resolve_open_sat_tile_spec("auto", 18, 130978, 87166).is_none());
    }
}
