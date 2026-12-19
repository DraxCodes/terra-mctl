use std::collections::{HashMap, VecDeque};
use std::io::ErrorKind;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures_util::{SinkExt, StreamExt};
use serde::Serialize;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::RwLock;
use tokio_tungstenite::tungstenite::Message;

const DEFAULT_HOST: &str = "127.0.0.1";
const DEFAULT_PORT: u16 = 8787;
const MAX_REQUEST_BYTES: usize = 16 * 1024;
const REQUEST_READ_TIMEOUT: Duration = Duration::from_secs(5);
const UPSTREAM_TIMEOUT: Duration = Duration::from_secs(20);

const TTL_SATELLITES: Duration = Duration::from_secs(120 * 60);
const TTL_OPENSKY: Duration = Duration::from_secs(45);
const TTL_ADSBLOL: Duration = Duration::from_secs(18);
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

#[derive(Clone)]
struct AppState {
    client: reqwest::Client,
    cache: Arc<RwLock<HashMap<String, CacheEntry>>>,
    lightning: Arc<Mutex<VecDeque<LightningStrike>>>,
}

struct UpstreamSpec {
    cache_key: String,
    url: String,
    ttl: Duration,
    content_type: &'static str,
    extra_headers: Vec<(&'static str, &'static str)>,
}

#[derive(Debug)]
struct RelayConfig {
    host: String,
    port: u16,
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
            "--help" | "-h" => {
                println!(
                    "terra-relay - Local CORS telemetry relay for TERRA-MCTL\n\n\
                     USAGE:\n  terra-relay [--host 127.0.0.1] [--port 8787]\n\n\
                     ENDPOINTS:\n  \
                       GET /health\n  \
                       GET /api/satellites?group=<g>\n  \
                       GET /api/aircraft/opensky\n  \
                       GET /api/aircraft/adsblol-mil\n  \
                       GET /api/aircraft/adsblol-ladd\n  \
                       GET /api/aircraft/point?lat=..&lon=..&dist=..\n  \
                       GET /api/ships/digitraffic\n  \
                       GET /api/ocean/ndbc-obs\n  \
                       GET /api/ocean/ndbc-stations\n  \
                       GET /api/ocean/tsunami-ntwc\n  \
                       GET /api/ocean/tsunami-ptwc\n  \
                       GET /api/ew/gpsjam-manifest\n  \
                       GET /api/ew/gpsjam?date=YYYY-MM-DD\n  \
                       GET /api/weather/nhc\n  \
                       GET /api/events/ioda\n  \
                       GET /api/events/gdacs\n  \
                       GET /api/events/firms?key=<MAP_KEY>\n  \
                       GET /api/events/acled?key=<KEY>&email=<EMAIL>\n  \
                       GET /api/space/launches\n  \
                       GET /api/lightning/recent"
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

    Ok(RelayConfig { host, port })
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

    let client = match reqwest::Client::builder()
        .user_agent("TERRA-MCTL-Relay/0.1")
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

    let lightning = Arc::new(Mutex::new(VecDeque::with_capacity(LIGHTNING_MAX_STRIKES)));
    tokio::spawn(run_blitzortung_ws(Arc::clone(&lightning)));

    let state = AppState {
        client,
        cache: Arc::new(RwLock::new(HashMap::new())),
        lightning,
    };

    println!("[terra-relay] Listening on http://{addr}");
    println!("[terra-relay] CORS enabled (Access-Control-Allow-Origin: *)");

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

async fn send_response(
    stream: &TcpStream,
    status: u16,
    reason: &str,
    content_type: &str,
    cache_status: Option<&str>,
    body: &[u8],
) -> Result<(), String> {
    let cache_header = match cache_status {
        Some(tag) => format!("X-Terra-Cache: {tag}\r\n"),
        None => String::new(),
    };

    let head = format!(
        "HTTP/1.1 {status} {reason}\r\n\
         Content-Type: {content_type}\r\n\
         Content-Length: {}\r\n\
         Access-Control-Allow-Origin: *\r\n\
         Access-Control-Allow-Methods: GET, OPTIONS\r\n\
         Access-Control-Allow-Headers: Content-Type, Accept\r\n\
         Cache-Control: no-store\r\n\
         {cache_header}\
         Connection: close\r\n\
         \r\n",
        body.len()
    );

    write_all(stream, head.as_bytes()).await?;
    if !body.is_empty() {
        write_all(stream, body).await?;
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
        body.as_bytes(),
    )
    .await
}

async fn handle_connection(stream: TcpStream, state: AppState) -> Result<(), String> {
    let raw = read_http_head(&stream).await?;
    if raw.is_empty() {
        return Ok(());
    }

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
            b"",
        )
        .await;
    }

    if method != "GET" {
        return send_json_error(&stream, 405, "Method Not Allowed", "Only GET and OPTIONS are supported").await;
    }

    let (path, query) = match target.split_once('?') {
        Some((p, q)) => (p, q),
        None => (target, ""),
    };

    if path == "/health" {
        return send_response(
            &stream,
            200,
            "OK",
            "application/json; charset=utf-8",
            None,
            br#"{"status":"ok"}"#,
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

    // Fast path: fresh cache hit.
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
                    entry.body.as_slice(),
                )
                .await;
            }
        }
    }

    // Cache miss or expired: fetch upstream.
    let mut req = state.client.get(&spec.url);
    for (name, value) in &spec.extra_headers {
        req = req.header(*name, *value);
    }

    match req.send().await {
        Ok(resp) if resp.status().is_success() => {
            let content_type = spec.content_type.to_string();
            match resp.bytes().await {
                Ok(bytes) => {
                    let body_arc = Arc::new(bytes.to_vec());
                    let ct_arc = Arc::new(content_type);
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
                        body_arc.as_slice(),
                    )
                    .await
                }
                Err(err) => {
                    serve_stale_or_error(
                        &stream,
                        &state,
                        &spec.cache_key,
                        &format!("Failed reading upstream body: {err}"),
                    )
                    .await
                }
            }
        }
        Ok(resp) => {
            let code = resp.status();
            serve_stale_or_error(
                &stream,
                &state,
                &spec.cache_key,
                &format!("Upstream returned HTTP {code}"),
            )
            .await
        }
        Err(err) => {
            serve_stale_or_error(
                &stream,
                &state,
                &spec.cache_key,
                &format!("Upstream request failed: {err}"),
            )
            .await
        }
    }
}

async fn serve_stale_or_error(
    stream: &TcpStream,
    state: &AppState,
    cache_key: &str,
    err_msg: &str,
) -> Result<(), String> {
    let stale = {
        let cache = state.cache.read().await;
        cache
            .get(cache_key)
            .map(|e| (Arc::clone(&e.body), Arc::clone(&e.content_type)))
    };

    if let Some((body, content_type)) = stale {
        eprintln!("[terra-relay] Serving STALE cache for {cache_key}: {err_msg}");
        send_response(
            stream,
            200,
            "OK",
            content_type.as_str(),
            Some("STALE"),
            body.as_slice(),
        )
        .await
    } else {
        eprintln!("[terra-relay] Upstream failure for {cache_key}: {err_msg}");
        send_json_error(stream, 502, "Bad Gateway", err_msg).await
    }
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

/// Decompresses Blitzortung's JS-style UTF-16 LZW WebSocket text frame cleanly into UTF-8.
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
    if !lat.is_finite() || !lon.is_finite() || !(-90.0..=90.0).contains(&lat) || !(-180.0..=180.0).contains(&lon) {
        return None;
    }

    let now_ms = chrono::Utc::now().timestamp_millis();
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
                                eprintln!("[terra-relay] Blitzortung stream read error ({ws_url}): {err}");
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
                eprintln!("[terra-relay] Blitzortung WebSocket connect error ({ws_url}): {err}");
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
            })
        }
        "/api/aircraft/opensky" => Ok(UpstreamSpec {
            cache_key: "aircraft:opensky".into(),
            url: "https://opensky-network.org/api/states/all".into(),
            ttl: TTL_OPENSKY,
            content_type: "application/json; charset=utf-8",
            extra_headers: vec![("Accept", "application/json")],
        }),
        "/api/aircraft/adsblol-mil" => Ok(UpstreamSpec {
            cache_key: "aircraft:adsblol-mil".into(),
            url: "https://api.adsb.lol/v2/mil".into(),
            ttl: TTL_ADSBLOL,
            content_type: "application/json; charset=utf-8",
            extra_headers: vec![("Accept", "application/json")],
        }),
        "/api/aircraft/adsblol-ladd" => Ok(UpstreamSpec {
            cache_key: "aircraft:adsblol-ladd".into(),
            url: "https://api.adsb.lol/v2/ladd".into(),
            ttl: TTL_ADSBLOL,
            content_type: "application/json; charset=utf-8",
            extra_headers: vec![("Accept", "application/json")],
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

            // Round cache key slightly so tiny floating-point jitter still hits cache.
            let cache_key = format!("aircraft:point:{lat:.2}:{lon:.2}:{dist:.0}");
            Ok(UpstreamSpec {
                cache_key,
                url: format!("https://api.adsb.lol/v2/point/{lat:.4}/{lon:.4}/{dist:.1}"),
                ttl: TTL_ADSBLOL,
                content_type: "application/json; charset=utf-8",
                extra_headers: vec![("Accept", "application/json")],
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
        }),
        "/api/ocean/ndbc-obs" => Ok(UpstreamSpec {
            cache_key: "ocean:ndbc-obs".into(),
            url: "https://www.ndbc.noaa.gov/data/latest_obs/latest_obs.txt".into(),
            ttl: TTL_NDBC_OBS,
            content_type: "text/plain; charset=utf-8",
            extra_headers: vec![("Accept", "text/plain")],
        }),
        "/api/ocean/ndbc-stations" => Ok(UpstreamSpec {
            cache_key: "ocean:ndbc-stations".into(),
            url: "https://www.ndbc.noaa.gov/activestations.xml".into(),
            ttl: TTL_NDBC_STATIONS,
            content_type: "application/xml; charset=utf-8",
            extra_headers: vec![("Accept", "application/xml, text/xml")],
        }),
        "/api/ocean/tsunami-ntwc" => Ok(UpstreamSpec {
            cache_key: "ocean:tsunami-ntwc".into(),
            url: "https://www.tsunami.gov/events/xml/PAAQAtom.xml".into(),
            ttl: TTL_TSUNAMI,
            content_type: "application/xml; charset=utf-8",
            extra_headers: vec![("Accept", "application/atom+xml, application/xml, text/xml")],
        }),
        "/api/ocean/tsunami-ptwc" => Ok(UpstreamSpec {
            cache_key: "ocean:tsunami-ptwc".into(),
            url: "https://www.tsunami.gov/events/xml/PHEBAtom.xml".into(),
            ttl: TTL_TSUNAMI,
            content_type: "application/xml; charset=utf-8",
            extra_headers: vec![("Accept", "application/atom+xml, application/xml, text/xml")],
        }),
        "/api/ew/gpsjam-manifest" | "/api/events/gpsjam-manifest" => Ok(UpstreamSpec {
            cache_key: "ew:gpsjam-manifest".into(),
            url: "https://gpsjam.org/data/manifest.csv".into(),
            ttl: TTL_GPSJAM,
            content_type: "text/csv; charset=utf-8",
            extra_headers: vec![("Accept", "text/csv, text/plain")],
        }),
        "/api/ew/gpsjam" | "/api/events/gpsjam-day" => {
            let params = parse_query_params(query);
            let date = params
                .get("date")
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
                .ok_or_else(|| (400, "Bad Request", "Missing 'date' query parameter (YYYY-MM-DD)".into()))?;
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
            })
        }
        "/api/weather/nhc" => Ok(UpstreamSpec {
            cache_key: "weather:nhc".into(),
            url: "https://www.nhc.noaa.gov/CurrentStorms.json".into(),
            ttl: TTL_NHC,
            content_type: "application/json; charset=utf-8",
            extra_headers: vec![("Accept", "application/json")],
        }),
        "/api/weather/metar" => Ok(UpstreamSpec {
            cache_key: "weather:metar".into(),
            url: "https://aviationweather.gov/api/data/metar?ids=KJFK,KLAX,KORD,KATL,KDFW,KDEN,KSEA,KMIA,PANC,PHNL,CYYZ,CYVR,MMMX,SBGR,SCEL,SAEZ,SKBO,SPJC,EGLL,EGCC,LFPG,EDDF,EDDM,EHAM,LEMD,LIRF,LSZH,ESSA,ENGM,EFHK,EKCH,BIKF,EIDW,LPPT,LGAV,LTFM,EPWA,HECA,FAOR,DNMM,HKJK,GMMN,OMDB,OERK,OTHH,LLBG,VIDP,VABB,VOBL,WSSS,WMKK,VTBS,WIII,RPLL,VHHH,ZBAA,ZSPD,RCTP,RJTT,RJBB,RKSI,YSSY,YMML,YPPH,NZAA,NZCH,TJSJ,MROC,SVMI,FIMP,FACT,OAKB&format=json".into(),
            ttl: TTL_NHC,
            content_type: "application/json; charset=utf-8",
            extra_headers: vec![("Accept", "application/json")],
        }),
        "/api/events/gdacs" => Ok(UpstreamSpec {
            cache_key: "events:gdacs".into(),
            url: "https://www.gdacs.org/gdacsapi/api/events/geteventlist/SEARCH?alertlevel=Green;Orange;Red&eventlist=TC;FL;VO;WF;DR".into(),
            ttl: TTL_EVENTS,
            content_type: "application/json; charset=utf-8",
            extra_headers: vec![("Accept", "application/json")],
        }),
        "/api/events/ioda" => {
            let until = chrono::Utc::now().timestamp();
            let from = until - 6 * 3600;
            Ok(UpstreamSpec {
                cache_key: "events:ioda".into(),
                url: format!(
                    "https://api.ioda.inetintel.cc.gatech.edu/v2/outages/alerts?from={from}&until={until}&entityType=country"
                ),
                ttl: TTL_EVENTS,
                content_type: "application/json; charset=utf-8",
                extra_headers: vec![("Accept", "application/json")],
            })
        }
        "/api/space/launches" => Ok(UpstreamSpec {
            cache_key: "space:launches".into(),
            url: "https://ll.thespacedevs.com/2.2.0/launch/upcoming/?limit=12".into(),
            ttl: TTL_LAUNCHES,
            content_type: "application/json; charset=utf-8",
            extra_headers: vec![("Accept", "application/json")],
        }),
        "/api/news/bbc" => Ok(UpstreamSpec {
            cache_key: "news:bbc".into(),
            url: "https://feeds.bbci.co.uk/news/world/rss.xml".into(),
            ttl: TTL_EVENTS,
            content_type: "application/xml; charset=utf-8",
            extra_headers: vec![("Accept", "application/xml, text/xml")],
        }),
        "/api/news/aljazeera" => Ok(UpstreamSpec {
            cache_key: "news:aljazeera".into(),
            url: "https://www.aljazeera.com/xml/rss/all.xml".into(),
            ttl: TTL_EVENTS,
            content_type: "application/xml; charset=utf-8",
            extra_headers: vec![("Accept", "application/xml, text/xml")],
        }),
        "/api/news/subtelforum" => Ok(UpstreamSpec {
            cache_key: "news:subtelforum".into(),
            url: "https://subtelforum.com/category/cable-faults-maintenance/feed/".into(),
            ttl: TTL_INTEL_MEDIUM,
            content_type: "application/xml; charset=utf-8",
            extra_headers: vec![("Accept", "application/xml, text/xml")],
        }),
        "/api/intel/fx" => Ok(UpstreamSpec {
            cache_key: "intel:fx".into(),
            url: "https://api.frankfurter.dev/v1/latest?base=USD".into(),
            ttl: TTL_INTEL_MEDIUM,
            content_type: "application/json; charset=utf-8",
            extra_headers: vec![("Accept", "application/json")],
        }),
        "/api/intel/crypto" => Ok(UpstreamSpec {
            cache_key: "intel:crypto".into(),
            url: "https://api.coingecko.com/api/v3/simple/price?ids=bitcoin,ethereum,pax-gold&vs_currencies=usd&include_24hr_change=true".into(),
            ttl: TTL_INTEL_FAST,
            content_type: "application/json; charset=utf-8",
            extra_headers: vec![("Accept", "application/json")],
        }),
        "/api/intel/debt" => Ok(UpstreamSpec {
            cache_key: "intel:debt".into(),
            url: "https://api.fiscaldata.treasury.gov/services/api/fiscal_service/v2/accounting/od/debt_to_penny?sort=-record_date&page[size]=1".into(),
            ttl: TTL_INTEL_SLOW,
            content_type: "application/json; charset=utf-8",
            extra_headers: vec![("Accept", "application/json")],
        }),
        "/api/intel/safecast" => Ok(UpstreamSpec {
            cache_key: "intel:safecast".into(),
            url: "https://api.safecast.org/measurements.json?order=captured_at+desc&per_page=120".into(),
            ttl: TTL_INTEL_MEDIUM,
            content_type: "application/json; charset=utf-8",
            extra_headers: vec![("Accept", "application/json")],
        }),
        "/api/intel/peeringdb" => Ok(UpstreamSpec {
            cache_key: "intel:peeringdb".into(),
            url: "https://www.peeringdb.com/api/fac?net_count__gte=45&depth=0".into(),
            ttl: TTL_INTEL_DAILY,
            content_type: "application/json; charset=utf-8",
            extra_headers: vec![("Accept", "application/json")],
        }),
        "/api/intel/neows" => {
            let params = parse_query_params(query);
            let env_key = std::env::var("NASA_API_KEY").ok().filter(|s| !s.trim().is_empty());
            let key = params
                .get("key")
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty() && s.len() <= 64 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'))
                .or(env_key)
                .unwrap_or_else(|| "DEMO_KEY".to_string());
            Ok(UpstreamSpec {
                cache_key: "intel:neows".into(),
                url: format!("https://api.nasa.gov/neo/rest/v1/feed/today?detailed=false&api_key={key}"),
                ttl: TTL_INTEL_SLOW,
                content_type: "application/json; charset=utf-8",
                extra_headers: vec![("Accept", "application/json")],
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
            })
        }
        "/api/events/firms" => {
            let params = parse_query_params(query);
            let key = params
                .get("key")
                .map(|s| s.trim())
                .filter(|s| !s.is_empty() && s.len() <= 64 && s.bytes().all(|b| b.is_ascii_alphanumeric()))
                .ok_or_else(|| (400, "Bad Request", "Missing or invalid 'key' query parameter".into()))?;
            Ok(UpstreamSpec {
                cache_key: format!("events:firms:{key}"),
                url: format!(
                    "https://firms.modaps.eosdis.nasa.gov/api/area/csv/{key}/VIIRS_SNPP_NRT/world/1"
                ),
                ttl: TTL_KEYED_EVENTS,
                content_type: "text/csv; charset=utf-8",
                extra_headers: vec![("Accept", "text/csv, text/plain")],
            })
        }
        "/api/events/acled" => {
            let params = parse_query_params(query);
            let key = params
                .get("key")
                .map(|s| s.trim())
                .filter(|s| !s.is_empty() && s.len() <= 128 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'))
                .ok_or_else(|| (400, "Bad Request", "Missing or invalid 'key' query parameter".into()))?;
            let email = params
                .get("email")
                .map(|s| s.trim())
                .filter(|s| s.contains('@') && s.len() <= 160 && !s.contains('&') && !s.contains(' '))
                .ok_or_else(|| (400, "Bad Request", "Missing or invalid 'email' query parameter".into()))?;
            Ok(UpstreamSpec {
                cache_key: format!("events:acled:{email}"),
                url: format!(
                    "https://api.acleddata.com/acled/read?key={key}&email={email}&limit=250"
                ),
                ttl: TTL_KEYED_EVENTS,
                content_type: "application/json; charset=utf-8",
                extra_headers: vec![("Accept", "application/json")],
            })
        }
        _ => Err((
            404,
            "Not Found",
            format!("Unknown route '{path}'. Try /health"),
        )),
    }
}
