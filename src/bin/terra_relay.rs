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
use std::io::{ErrorKind, Read, Seek, SeekFrom, Write};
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

const DEFAULT_HOST: &str = "127.0.0.1";
const DEFAULT_PORT: u16 = 8787;
const DEFAULT_PMTILES_PATH: &str = "/data/tiles/planet.pmtiles";
const DEFAULT_CACHE_DIR: &str = "/data/cache";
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

const LIGHTNING_RETENTION: Duration = Duration::from_secs(90);
const LIGHTNING_MAX_STRIKES: usize = 250;
const BLITZORTUNG_WS_URLS: &[&str] = &[
    "wss://ws1.blitzortung.org/",
    "wss://ws7.blitzortung.org/",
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

struct LoadedPmtiles {
    path: PathBuf,
    file_size: u64,
    header: PmtilesHeader,
    root_entries: Vec<PmtilesDirEntry>,
}

impl LoadedPmtiles {
    fn open(path: &Path) -> Option<Self> {
        let meta = fs::metadata(path).ok()?;
        let file_size = meta.len();
        if file_size < 127 {
            return None;
        }
        let mut f = File::open(path).ok()?;
        let mut hdr = [0u8; 127];
        f.read_exact(&mut hdr).ok()?;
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
        let root_raw = read_file_range(&mut f, header.root_dir_offset, header.root_dir_length as usize)?;
        let root_bytes = pmtiles_decompress(&root_raw, header.internal_compression)?;
        let root_entries = parse_pmtiles_directory(&root_bytes)?;
        Some(Self {
            path: path.to_path_buf(),
            file_size,
            header,
            root_entries,
        })
    }

    /// Look up and read raw MVT `.pbf` bytes for `(z, x, y)` from the local PMTiles v3 archive.
    /// Returns `Ok(Some(bytes))` if tile exists, `Ok(None)` if empty ocean/absent tile.
    fn get_tile(&self, z: u8, x: u32, y: u32) -> Result<Option<Vec<u8>>, String> {
        if z < self.header.min_zoom || z > self.header.max_zoom {
            return Ok(None);
        }
        let tile_id = pmtiles_zxy_to_id(z, x, y);
        let Some(entry) = find_dir_entry(&self.root_entries, tile_id) else {
            return Ok(None);
        };

        let mut f = File::open(&self.path).map_err(|e| format!("pmtiles open: {e}"))?;
        let mut current = entry;
        let mut depth = 0u8;
        while current.run_length == 0 {
            depth += 1;
            if depth > 4 {
                return Ok(None);
            }
            let leaf_raw = read_file_range(
                &mut f,
                self.header.leaf_dirs_offset + current.offset,
                current.length as usize,
            )
            .ok_or_else(|| "pmtiles leaf range read failed".to_string())?;
            let leaf_bytes = pmtiles_decompress(&leaf_raw, self.header.internal_compression)
                .ok_or_else(|| "pmtiles leaf decompress failed".to_string())?;
            let leaf_entries = parse_pmtiles_directory(&leaf_bytes)
                .ok_or_else(|| "pmtiles leaf directory parse failed".to_string())?;
            match find_dir_entry(&leaf_entries, tile_id) {
                Some(next) => current = next,
                None => return Ok(None),
            }
        }

        let raw = read_file_range(
            &mut f,
            self.header.tile_data_offset + current.offset,
            current.length as usize,
        )
        .ok_or_else(|| "pmtiles tile range read failed".to_string())?;
        let data = pmtiles_decompress(&raw, self.header.tile_compression)
            .ok_or_else(|| "pmtiles tile decompress failed".to_string())?;
        Ok(Some(data))
    }
}

fn read_file_range(f: &mut File, offset: u64, len: usize) -> Option<Vec<u8>> {
    if len == 0 || len > 32 * 1024 * 1024 {
        return None;
    }
    f.seek(SeekFrom::Start(offset)).ok()?;
    let mut buf = vec![0u8; len];
    f.read_exact(&mut buf).ok()?;
    Some(buf)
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
// App State & CLI Config
// ============================================================================

#[derive(Clone)]
struct AppState {
    started_at: Instant,
    client: reqwest::Client,
    cache: Arc<RwLock<HashMap<String, CacheEntry>>>,
    cache_dir: PathBuf,
    pmtiles_path: PathBuf,
    pmtiles: Arc<RwLock<Option<Arc<LoadedPmtiles>>>>,
    ofm_template: Arc<RwLock<Option<(Instant, String)>>>,
    global_aircraft: Arc<RwLock<GlobalAircraftSnapshot>>,
    global_satellites: Arc<RwLock<GlobalSatellitesSnapshot>>,
    lightning: Arc<Mutex<VecDeque<LightningStrike>>>,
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

    let lightning = Arc::new(Mutex::new(VecDeque::with_capacity(LIGHTNING_MAX_STRIKES)));
    let state = AppState {
        started_at: Instant::now(),
        client,
        cache: Arc::new(RwLock::new(HashMap::new())),
        cache_dir: config.cache_dir,
        pmtiles_path: config.pmtiles_path,
        pmtiles: Arc::new(RwLock::new(initial_pmtiles)),
        ofm_template: Arc::new(RwLock::new(None)),
        global_aircraft: Arc::new(RwLock::new(GlobalAircraftSnapshot {
            json_bytes: Arc::new(
                br#"{"updated_unix":0,"source":"BOOTING","aircraft":[]}"#.to_vec(),
            ),
            count: 0,
            source: "BOOTING".to_string(),
            updated_unix: 0,
        })),
        global_satellites: Arc::new(RwLock::new(init_sats)),
        lightning: Arc::clone(&lightning),
    };

    // Spawn active background collectors
    tokio::spawn(run_blitzortung_ws(lightning));
    tokio::spawn(run_pmtiles_hot_watcher(state.clone()));
    tokio::spawn(run_global_aircraft_collector(state.clone()));
    tokio::spawn(run_global_satellites_collector(state.clone()));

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

/// Continuously collects live global ADS-B aircraft from OpenSky (polite 60s cadence w/ 5m 429 cooldown)
/// + rotating 20 global hubs (`adsb.lol` + `opendata.adsb.fi` fallback) + military & LADD,
/// maintaining a merged 240s global airspace snapshot served at `/api/aircraft/global`.
async fn run_global_aircraft_collector(state: AppState) {
    let mut store: HashMap<String, RelayAircraftWire> = HashMap::with_capacity(12_000);
    let mut hub_idx: usize = 0;
    let mut opensky_cooldown_until = Instant::now();
    let mut last_opensky: Option<Instant> = None;

    loop {
        let now_inst = Instant::now();
        let now_unix = Utc::now().timestamp();
        let mut active_sources: Vec<&'static str> = Vec::new();

        // 1. OpenSky global snapshot (polite 60s cadence, 5m backoff on 429)
        let poll_opensky = now_inst >= opensky_cooldown_until
            && last_opensky.map_or(true, |t| t.elapsed() >= Duration::from_secs(60));
        if poll_opensky {
            last_opensky = Some(now_inst);
            match state
                .client
                .get("https://opensky-network.org/api/states/all")
                .timeout(Duration::from_secs(12))
                .send()
                .await
            {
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
                    eprintln!("[terra-relay] OpenSky 429; cooling down 5m (20 global hubs still active)");
                }
                _ => {}
            }
        }

        // 2. Military + LADD feeds
        let (mil_r, ladd_r) = tokio::join!(
            state
                .client
                .get("https://api.adsb.lol/v2/mil")
                .timeout(Duration::from_secs(8))
                .send(),
            state
                .client
                .get("https://api.adsb.lol/v2/ladd")
                .timeout(Duration::from_secs(8))
                .send(),
        );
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
            if let Ok(resp) = state
                .client
                .get("https://opendata.adsb.fi/api/v2/mil")
                .timeout(Duration::from_secs(8))
                .send()
                .await
            {
                if resp.status().is_success() {
                    if let Ok(body) = resp.text().await {
                        let parsed = parse_adsbv2_wire(&body, true, now_unix);
                        if !parsed.is_empty() {
                            active_sources.push("ADSB.FI-MIL");
                            for ac in parsed {
                                merge_wire_aircraft(&mut store, ac);
                            }
                        }
                    }
                }
            }
        }
        if let Ok(resp) = ladd_r {
            if resp.status().is_success() {
                if let Ok(body) = resp.text().await {
                    for ac in parse_adsbv2_wire(&body, false, now_unix) {
                        merge_wire_aircraft(&mut store, ac);
                    }
                }
            }
        }

        // 3. Sweep 5 global hubs per cycle (full 20-hub planet sweep every ~40 seconds!)
        let mut any_lol = false;
        let mut any_fi = false;
        for step in 0..5 {
            let (hlat, hlon) = GLOBAL_ADSB_HUBS[(hub_idx + step) % GLOBAL_ADSB_HUBS.len()];
            let lol_url = format!("https://api.adsb.lol/v2/point/{hlat:.2}/{hlon:.2}/250");
            let mut got_hub = false;
            if let Ok(resp) = state
                .client
                .get(&lol_url)
                .timeout(Duration::from_secs(7))
                .send()
                .await
            {
                if resp.status().is_success() {
                    if let Ok(body) = resp.text().await {
                        let parsed = parse_adsbv2_wire(&body, false, now_unix);
                        if !parsed.is_empty() {
                            got_hub = true;
                            any_lol = true;
                            for ac in parsed {
                                merge_wire_aircraft(&mut store, ac);
                            }
                        }
                    }
                }
            }
            if !got_hub {
                let fi_url =
                    format!("https://opendata.adsb.fi/api/v2/lat/{hlat:.2}/lon/{hlon:.2}/dist/250");
                if let Ok(resp) = state
                    .client
                    .get(&fi_url)
                    .timeout(Duration::from_secs(7))
                    .send()
                    .await
                {
                    if resp.status().is_success() {
                        if let Ok(body) = resp.text().await {
                            let parsed = parse_adsbv2_wire(&body, false, now_unix);
                            if !parsed.is_empty() {
                                any_fi = true;
                                for ac in parsed {
                                    merge_wire_aircraft(&mut store, ac);
                                }
                            }
                        }
                    }
                }
            }
            tokio::time::sleep(Duration::from_millis(1100)).await;
        }
        hub_idx = hub_idx.wrapping_add(5);

        if any_lol && !active_sources.contains(&"ADSB.LOL") {
            active_sources.push("ADSB.LOL");
        }
        if any_fi && !active_sources.contains(&"ADSB.FI") {
            active_sources.push("ADSB.FI");
        }

        // Retain active tracks up to 240 seconds across full 20-hub planet rotation
        let cutoff = now_unix - 240;
        store.retain(|_, ac| ac.ts >= cutoff);

        let source_str = if active_sources.is_empty() {
            "CACHED".to_string()
        } else {
            active_sources.join("+")
        };
        let list: Vec<&RelayAircraftWire> = store.values().collect();
        let resp_obj = RelayGlobalAircraftResponse {
            updated_unix: now_unix,
            source: &source_str,
            aircraft: list,
        };
        if let Ok(json_bytes) = serde_json::to_vec(&resp_obj) {
            let mut snap = state.global_aircraft.write().await;
            snap.count = store.len();
            snap.source = source_str;
            snap.updated_unix = now_unix;
            snap.json_bytes = Arc::new(json_bytes);
        }

        tokio::time::sleep(Duration::from_secs(5)).await;
    }
}

fn merge_wire_aircraft(store: &mut HashMap<String, RelayAircraftWire>, mut incoming: RelayAircraftWire) {
    if incoming.h.is_empty() {
        return;
    }
    if let Some(prev) = store.get(&incoming.h) {
        if prev.m {
            incoming.m = true;
        }
        if incoming.r.is_empty() && !prev.r.is_empty() {
            incoming.r = prev.r.clone();
        }
        if incoming.t.is_empty() && !prev.t.is_empty() {
            incoming.t = prev.t.clone();
        }
        if incoming.o.is_empty() && !prev.o.is_empty() {
            incoming.o = prev.o.clone();
        }
        if incoming.cat.is_empty() && !prev.cat.is_empty() {
            incoming.cat = prev.cat.clone();
        }
    }
    store.insert(incoming.h.clone(), incoming);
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
        let Some(lon) = arr[5].as_f64() else { continue };
        let Some(lat) = arr[6].as_f64() else { continue };
        if !lat.is_finite() || !lon.is_finite() || lat.abs() > 90.0 || lon.abs() > 180.0 {
            continue;
        }
        let on_ground = arr[8].as_bool().unwrap_or(false);
        let alt_m = arr[13]
            .as_f64()
            .or_else(|| arr[7].as_f64())
            .unwrap_or(if on_ground { 50.0 } else { 9500.0 })
            .max(50.0);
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
            ts: now_unix,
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
        let alt_val = ac.get("alt_geom").or_else(|| ac.get("alt_baro"));
        let on_ground = alt_val
            .and_then(|v| v.as_str())
            .is_some_and(|s| s.eq_ignore_ascii_case("ground"));
        let alt_m = if on_ground {
            50.0
        } else {
            (alt_val.and_then(|v| v.as_f64()).unwrap_or(0.0) * 0.3048).max(100.0)
        };
        let db_flags = ac.get("dbFlags").and_then(|v| v.as_u64()).unwrap_or(0);
        let t = ac
            .get("t")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_ascii_uppercase();
        let o = ac
            .get("ownOp")
            .or_else(|| ac.get("desc"))
            .and_then(|v| v.as_str())
            .unwrap_or(&t)
            .to_string();
        out.push(RelayAircraftWire {
            h: icao24,
            c: ac.get("flight").and_then(|v| v.as_str()).unwrap_or("").trim().to_string(),
            r: ac.get("r").and_then(|v| v.as_str()).unwrap_or("").trim().to_string(),
            t,
            o,
            cat: ac.get("category").and_then(|v| v.as_str()).unwrap_or("").trim().to_string(),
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
            v: ac.get("gs").and_then(|v| v.as_f64()).unwrap_or(0.0) * 0.514_444,
            hd: ac
                .get("track")
                .or_else(|| ac.get("true_heading"))
                .and_then(|v| v.as_f64())
                .unwrap_or(0.0),
            vr: ac
                .get("geom_rate")
                .or_else(|| ac.get("baro_rate"))
                .and_then(|v| v.as_f64())
                .unwrap_or(0.0)
                * 0.005_08,
            sq: ac.get("squawk").and_then(|v| v.as_str()).unwrap_or("").to_string(),
            g: on_ground,
            ts: now_unix,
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

async fn read_http_head(stream: &TcpStream) -> Result<String, String> {
    let mut buf = Vec::with_capacity(1024);
    let mut tmp = [0u8; 1024];
    let deadline = Instant::now() + REQUEST_READ_TIMEOUT;

    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err("Timed out reading HTTP request".into());
        }

        tokio::time::timeout(remaining, stream.readable())
            .await
            .map_err(|_| "Timed out waiting for readable socket".to_string())?
            .map_err(|e| format!("Socket readable error: {e}"))?;

        match stream.try_read(&mut tmp) {
            Ok(0) => {
                if buf.is_empty() {
                    return Ok(String::new());
                }
                break;
            }
            Ok(n) => {
                buf.extend_from_slice(&tmp[..n]);
                if buf.windows(4).any(|w| w == b"\r\n\r\n")
                    || buf.windows(2).any(|w| w == b"\n\n")
                {
                    break;
                }
                if buf.len() >= MAX_REQUEST_BYTES {
                    return Err("Request headers exceed maximum allowed size".into());
                }
            }
            Err(ref e) if e.kind() == ErrorKind::WouldBlock => continue,
            Err(e) => return Err(format!("Socket read error: {e}")),
        }
    }

    String::from_utf8(buf).map_err(|_| "Request head is not valid UTF-8".into())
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
    hdrs.push_str("Access-Control-Allow-Methods: GET, OPTIONS\r\n");
    hdrs.push_str("Access-Control-Allow-Headers: Content-Type, Accept\r\n");
    if let Some(tag) = cache_status {
        hdrs.push_str(&format!("X-Terra-Cache: {tag}\r\n"));
    }
    for (k, v) in extra_headers {
        hdrs.push_str(&format!("{k}: {v}\r\n"));
    }
    if !extra_headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("cache-control")) {
        hdrs.push_str("Cache-Control: no-store\r\n");
    }
    hdrs.push_str("Connection: close\r\n\r\n");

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

async fn resolve_ofm_template(state: &AppState) -> String {
    {
        let guard = state.ofm_template.read().await;
        if let Some((ts, ref tmpl)) = *guard {
            if ts.elapsed() < Duration::from_secs(6 * 3600) {
                return tmpl.clone();
            }
        }
    }
    let mut resolved =
        "https://tiles.openfreemap.org/planet/20261214_190122_pt/{z}/{x}/{y}.pbf".to_string();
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
                    resolved = u.to_string();
                }
            }
        }
    }
    *state.ofm_template.write().await = Some((Instant::now(), resolved.clone()));
    resolved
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
            let res = tokio::task::spawn_blocking(move || pm.get_tile(z, x, y)).await;
            match res {
                Ok(Ok(Some(bytes))) => {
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

    let tmpl = resolve_ofm_template(state).await;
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
    let raw = read_http_head(&stream).await?;
    if raw.is_empty() {
        return Ok(());
    }
    let accept_gzip = client_accepts_gzip(&raw);

    let request_line = raw.lines().next().unwrap_or_default();
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or_default();
    let target = parts.next().unwrap_or_default();

    if method == "OPTIONS" {
        return send_response(
            &stream,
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

    if method != "GET" {
        return send_json_error(
            &stream,
            405,
            "Method Not Allowed",
            "Only GET and OPTIONS are supported",
        )
        .await;
    }

    let (path, query) = match target.split_once('?') {
        Some((p, q)) => (p, q),
        None => (target, ""),
    };

    if path == "/health" {
        let pm = state.pmtiles.read().await;
        let pm_ready = pm.is_some();
        let pm_size = pm.as_ref().map(|p| p.file_size).unwrap_or(0);
        drop(pm);
        let air = state.global_aircraft.read().await;
        let air_count = air.count;
        let air_src = air.source.clone();
        drop(air);
        let sat = state.global_satellites.read().await;
        let sat_count = sat.count;
        drop(sat);
        let light_count = state.lightning.lock().map(|g| g.len()).unwrap_or(0);
        let cache_count = state.cache.read().await.len();

        let health = serde_json::json!({
            "status": "ok",
            "version": env!("CARGO_PKG_VERSION"),
            "pmtiles_ready": pm_ready,
            "pmtiles_path": state.pmtiles_path.display().to_string(),
            "pmtiles_size_bytes": pm_size,
            "aircraft_count": air_count,
            "aircraft_source": air_src,
            "satellites_count": sat_count,
            "lightning_count": light_count,
            "cache_entries": cache_count,
            "uptime_secs": state.started_at.elapsed().as_secs(),
        });
        let body = serde_json::to_vec(&health).unwrap_or_else(|_| br#"{"status":"ok"}"#.to_vec());
        return send_response(
            &stream,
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
        return handle_tile_request(&stream, &state, z, x, y, query, accept_gzip).await;
    }

    // Unified Active Global ADS-B Snapshot (instant RAM hit!)
    if path == "/api/aircraft/global" {
        let snap = state.global_aircraft.read().await;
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
        let cache = state.cache.read().await;
        if let Some(entry) = cache.get(&spec.cache_key) {
            if entry.is_fresh() {
                return send_response(
                    &stream,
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

    // Cache miss or expired: fetch upstream (with adsb.fi fallback for `/api/aircraft/point`)
    let mut req = state.client.get(&spec.url);
    for (name, value) in &spec.extra_headers {
        req = req.header(*name, *value);
    }

    let fetched = match req.send().await {
        Ok(resp) if resp.status().is_success() => resp.bytes().await.ok().map(|b| b.to_vec()),
        _ => None,
    };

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
        {
            let mut cache = state.cache.write().await;
            cache.insert(
                spec.cache_key,
                CacheEntry {
                    body: Arc::clone(&body_arc),
                    content_type: Arc::clone(&ct_arc),
                    fetched_at: Instant::now(),
                    ttl: spec.ttl,
                },
            );
        }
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

async fn run_blitzortung_ws(store: Arc<Mutex<VecDeque<LightningStrike>>>) {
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
            url: "https://aviationweather.gov/api/data/metar?ids=KJFK,KLAX,KORD,KATL,KDFW,KDEN,KSEA,KMIA,PANC,PHNL,CYYZ,CYVR,MMMX,SBGR,SCEL,SAEZ,SKBO,SPJC,EGLL,EGCC,LFPG,EDDF,EDDM,EHAM,LEMD,LIRF,LSZH,ESSA,ENGM,EFHK,EKCH,BIKF,EIDW,LPPT,LGAV,LTFM,EPWA,HECA,FAOR,DNMM,HKJK,GMMN,OMDB,OERK,OTHH,LLBG,VIDP,VABB,VOBL,WSSS,WMKK,VTBS,WIII,RPLL,VHHH,ZBAA,ZSPD,RCTP,RJTT,RJBB,RKSI,YSSY,YMML,YPPH,NZAA,NZCH,TJSJ,MROC,SVMI,FIMP,FACT,OAKB&format=json".into(),
            ttl: TTL_NHC,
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
        _ => Err((
            404,
            "Not Found",
            format!("Unknown route '{path}'. Try /health"),
        )),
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
}
