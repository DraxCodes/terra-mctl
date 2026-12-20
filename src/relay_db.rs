//! TimescaleDB 4-tier historical telemetry archiver & query engine for `terra-relay`.
//!
//! Connects asynchronously to `DATABASE_URL` (e.g. `terra-timescaledb` on Docker bridge),
//! runs idempotent hypertable + compression + continuous-aggregate + retention setup,
//! archives live telemetry batches, tracks live DB footprint/growth stats for `[F8]`,
//! and serves `/api/history/*` endpoints for multi-year graphs & track replay.

use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::sync::RwLock;
use tokio_postgres::{Client, NoTls};

pub const DEFAULT_RETENTION_SUMMARY: &str = "10y metrics/events · 5y H3 rollups · 21d hot tracks";

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct HistoryDbStats {
    pub connected: bool,
    pub pg_version: String,
    pub total_bytes: u64,
    pub compressed_bytes: u64,
    pub compression_ratio: f32,
    pub total_rows: u64,
    pub metric_rows: u64,
    pub event_rows: u64,
    pub track_rows: u64,
    pub rollup_rows: u64,
    pub chunks_total: u32,
    pub chunks_compressed: u32,
    pub oldest_unix: i64,
    pub newest_unix: i64,
    pub nvme_free_bytes: u64,
    pub retention_summary: String,
}

#[derive(Clone)]
pub struct HistoryDb {
    database_url: Option<String>,
    client: Arc<RwLock<Option<Arc<Client>>>>,
    stats: Arc<RwLock<HistoryDbStats>>,
}

impl HistoryDb {
    pub fn from_env() -> Self {
        let database_url = std::env::var("DATABASE_URL")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        Self::new(database_url)
    }

    pub fn new(database_url: Option<String>) -> Self {
        Self {
            database_url,
            client: Arc::new(RwLock::new(None)),
            stats: Arc::new(RwLock::new(HistoryDbStats {
                retention_summary: DEFAULT_RETENTION_SUMMARY.to_string(),
                ..HistoryDbStats::default()
            })),
        }
    }

    pub fn is_configured(&self) -> bool {
        self.database_url.is_some()
    }

    pub async fn stats_snapshot(&self) -> HistoryDbStats {
        self.stats.read().await.clone()
    }

    pub async fn db_status_label(&self) -> &'static str {
        if !self.is_configured() {
            return "not_wired";
        }
        let st = self.stats.read().await;
        if st.connected {
            "connected"
        } else {
            "connecting"
        }
    }

    async fn current_client(&self) -> Option<Arc<Client>> {
        let guard = self.client.read().await;
        guard.as_ref().filter(|c| !c.is_closed()).cloned()
    }

    /// Spawn a background supervisor that connects to TimescaleDB, initializes schema/policies,
    /// refreshes storage & growth statistics every 60s, and automatically reconnects if dropped.
    pub fn spawn_supervisor(&self) {
        let Some(url) = self.database_url.clone() else {
            return;
        };
        let this = self.clone();
        tokio::spawn(async move {
            loop {
                let needs_connect = this.current_client().await.is_none();
                if needs_connect {
                    match tokio_postgres::connect(&url, NoTls).await {
                        Ok((client, connection)) => {
                            let client = Arc::new(client);
                            let stats_ref = this.stats.clone();
                            let client_slot = this.client.clone();
                            tokio::spawn(async move {
                                if let Err(e) = connection.await {
                                    eprintln!("[terra-relay] TimescaleDB connection closed: {e}");
                                }
                                *client_slot.write().await = None;
                                stats_ref.write().await.connected = false;
                            });

                            if let Err(e) = ensure_schema(&client).await {
                                eprintln!("[terra-relay] TimescaleDB schema warning: {e}");
                            }
                            *this.client.write().await = Some(client.clone());
                            this.stats.write().await.connected = true;
                            eprintln!("[terra-relay] Connected to TimescaleDB (4-tier archive ready)");
                            this.refresh_stats().await;
                        }
                        Err(e) => {
                            this.stats.write().await.connected = false;
                            eprintln!("[terra-relay] TimescaleDB connect retry in 15s: {e}");
                            tokio::time::sleep(Duration::from_secs(15)).await;
                            continue;
                        }
                    }
                } else {
                    this.refresh_stats().await;
                }
                tokio::time::sleep(Duration::from_secs(60)).await;
            }
        });
    }

    /// Batch-insert Tier A scalar metrics in a single round-trip.
    pub async fn insert_metrics(&self, ts: DateTime<Utc>, rows: &[(String, f64, String)]) {
        if rows.is_empty() {
            return;
        }
        let Some(client) = self.current_client().await else {
            return;
        };
        let keys: Vec<&str> = rows.iter().map(|r| r.0.as_str()).collect();
        let vals: Vec<f64> = rows.iter().map(|r| r.1).collect();
        let units: Vec<&str> = rows.iter().map(|r| r.2.as_str()).collect();
        let _ = client
            .execute(
                "INSERT INTO metric_series (ts, series_key, value_num, unit)
                 SELECT $1, k, v, u
                 FROM UNNEST($2::text[], $3::float8[], $4::text[]) AS t(k, v, u)
                 WHERE v IS NOT NULL AND v <> 'NaN'::float8 AND v <> 'Infinity'::float8 AND v <> '-Infinity'::float8
                 ON CONFLICT (series_key, ts) DO NOTHING",
                &[&ts, &keys, &vals, &units],
            )
            .await;
    }

    /// Batch-insert Tier B discrete events with automatic deduplication.
    pub async fn insert_events(&self, rows: &[ArchivedEventRow]) {
        if rows.is_empty() {
            return;
        }
        let Some(client) = self.current_client().await else {
            return;
        };
        let tss: Vec<DateTime<Utc>> = rows.iter().map(|r| r.ts).collect();
        let domains: Vec<&str> = rows.iter().map(|r| r.domain.as_str()).collect();
        let ids: Vec<&str> = rows.iter().map(|r| r.event_id.as_str()).collect();
        let lats: Vec<Option<f64>> = rows.iter().map(|r| r.lat_deg).collect();
        let lons: Vec<Option<f64>> = rows.iter().map(|r| r.lon_deg).collect();
        let sevs: Vec<f32> = rows.iter().map(|r| r.severity).collect();
        let titles: Vec<&str> = rows.iter().map(|r| r.title.as_str()).collect();
        let metas: Vec<Value> = rows.iter().map(|r| r.meta.clone()).collect();

        let _ = client
            .execute(
                "INSERT INTO event_archive (ts, domain, event_id, lat_deg, lon_deg, severity, title, meta)
                 SELECT * FROM UNNEST($1::timestamptz[], $2::text[], $3::text[], $4::float8[], $5::float8[], $6::real[], $7::text[], $8::jsonb[])
                 ON CONFLICT (domain, event_id, ts) DO NOTHING",
                &[&tss, &domains, &ids, &lats, &lons, &sevs, &titles, &metas],
            )
            .await;
    }

    /// Batch-insert Tier D-hot downsampled moving entity tracks (21-day rolling window).
    pub async fn insert_tracks(&self, ts: DateTime<Utc>, rows: &[TrackRow]) {
        if rows.is_empty() {
            return;
        }
        let Some(client) = self.current_client().await else {
            return;
        };
        let domains: Vec<&str> = rows.iter().map(|r| r.domain.as_str()).collect();
        let ids: Vec<&str> = rows.iter().map(|r| r.entity_id.as_str()).collect();
        let lats: Vec<f64> = rows.iter().map(|r| r.lat_deg).collect();
        let lons: Vec<f64> = rows.iter().map(|r| r.lon_deg).collect();
        let alts: Vec<Option<f32>> = rows.iter().map(|r| r.alt_m).collect();
        let spds: Vec<Option<f32>> = rows.iter().map(|r| r.speed_kts).collect();
        let hdgs: Vec<Option<f32>> = rows.iter().map(|r| r.heading_deg).collect();

        let _ = client
            .execute(
                "INSERT INTO entity_tracks_hot (ts, domain, entity_id, lat_deg, lon_deg, alt_m, speed_kts, heading_deg)
                 SELECT $1, d, id, la, lo, al, sp, hd
                 FROM UNNEST($2::text[], $3::text[], $4::float8[], $5::float8[], $6::real[], $7::real[], $8::real[])
                      AS t(d, id, la, lo, al, sp, hd)",
                &[&ts, &domains, &ids, &lats, &lons, &alts, &spds, &hdgs],
            )
            .await;
    }

    /// Batch-upsert Tier D-warm hourly H3 density rollups (5-year retention).
    pub async fn upsert_h3_rollups(&self, bucket: DateTime<Utc>, rows: &[(String, i64, i32, f32)]) {
        if rows.is_empty() {
            return;
        }
        let Some(client) = self.current_client().await else {
            return;
        };
        let domains: Vec<&str> = rows.iter().map(|r| r.0.as_str()).collect();
        let cells: Vec<i64> = rows.iter().map(|r| r.1).collect();
        let cnts: Vec<i32> = rows.iter().map(|r| r.2).collect();
        let spds: Vec<f32> = rows.iter().map(|r| r.3).collect();

        let _ = client
            .execute(
                "INSERT INTO h3_rollups (bucket, domain, h3_cell, entity_count, avg_speed)
                 SELECT $1, d, c, n, s
                 FROM UNNEST($2::text[], $3::bigint[], $4::int4[], $5::real[]) AS t(d, c, n, s)
                 ON CONFLICT (domain, h3_cell, bucket) DO UPDATE
                 SET entity_count = GREATEST(h3_rollups.entity_count, EXCLUDED.entity_count),
                     avg_speed = (h3_rollups.avg_speed + EXCLUDED.avg_speed) * 0.5",
                &[&bucket, &domains, &cells, &cnts, &spds],
            )
            .await;
    }

    /// Refresh live database footprint, row counts, compression ratio, and coverage span.
    pub async fn refresh_stats(&self) {
        let Some(client) = self.current_client().await else {
            return;
        };

        let pg_version = match client
            .query_one(
                "SELECT 'PG' || current_setting('server_version_num')::int / 10000
                        || ' · TSDB ' || COALESCE((SELECT extversion FROM pg_extension WHERE extname = 'timescaledb'), '?')",
                &[],
            )
            .await
        {
            Ok(r) => r.get::<_, String>(0),
            Err(_) => "PG16 · TimescaleDB".to_string(),
        };

        let total_bytes: u64 = client
            .query_one("SELECT pg_database_size(current_database())::bigint", &[])
            .await
            .map(|r| r.get::<_, i64>(0).max(0) as u64)
            .unwrap_or(0);

        let (metric_rows, event_rows, track_rows, rollup_rows) = match client
            .query_one(
                "SELECT
                    (SELECT COUNT(*)::bigint FROM metric_series),
                    (SELECT COUNT(*)::bigint FROM event_archive),
                    (SELECT COUNT(*)::bigint FROM entity_tracks_hot),
                    (SELECT COUNT(*)::bigint FROM h3_rollups)",
                &[],
            )
            .await
        {
            Ok(r) => (
                r.get::<_, i64>(0).max(0) as u64,
                r.get::<_, i64>(1).max(0) as u64,
                r.get::<_, i64>(2).max(0) as u64,
                r.get::<_, i64>(3).max(0) as u64,
            ),
            Err(_) => (0, 0, 0, 0),
        };

        let (oldest_unix, newest_unix) = match client
            .query_one(
                "SELECT
                    COALESCE(EXTRACT(EPOCH FROM LEAST(
                        (SELECT MIN(ts) FROM metric_series),
                        (SELECT MIN(ts) FROM event_archive),
                        (SELECT MIN(ts) FROM entity_tracks_hot)
                    ))::bigint, 0),
                    COALESCE(EXTRACT(EPOCH FROM GREATEST(
                        (SELECT MAX(ts) FROM metric_series),
                        (SELECT MAX(ts) FROM event_archive),
                        (SELECT MAX(ts) FROM entity_tracks_hot)
                    ))::bigint, 0)",
                &[],
            )
            .await
        {
            Ok(r) => (r.get::<_, i64>(0), r.get::<_, i64>(1)),
            Err(_) => (0, 0),
        };

        let (chunks_total, chunks_compressed) = match client
            .query_one(
                "SELECT
                    COUNT(*)::bigint,
                    COUNT(*) FILTER (WHERE is_compressed)::bigint
                 FROM timescaledb_information.chunks
                 WHERE hypertable_schema = 'public'",
                &[],
            )
            .await
        {
            Ok(r) => (
                r.get::<_, i64>(0).max(0) as u32,
                r.get::<_, i64>(1).max(0) as u32,
            ),
            Err(_) => (0, 0),
        };

        let (before_bytes, after_bytes): (u64, u64) = match client
            .query_one(
                "SELECT
                    COALESCE(SUM(before_compression_total_bytes), 0)::bigint,
                    COALESCE(SUM(after_compression_total_bytes), 0)::bigint
                 FROM (
                    SELECT before_compression_total_bytes, after_compression_total_bytes FROM hypertable_compression_stats('metric_series')
                    UNION ALL
                    SELECT before_compression_total_bytes, after_compression_total_bytes FROM hypertable_compression_stats('event_archive')
                    UNION ALL
                    SELECT before_compression_total_bytes, after_compression_total_bytes FROM hypertable_compression_stats('entity_tracks_hot')
                    UNION ALL
                    SELECT before_compression_total_bytes, after_compression_total_bytes FROM hypertable_compression_stats('h3_rollups')
                 ) s",
                &[],
            )
            .await
        {
            Ok(r) => (
                r.get::<_, i64>(0).max(0) as u64,
                r.get::<_, i64>(1).max(0) as u64,
            ),
            Err(_) => (0, 0),
        };

        let compression_ratio = if after_bytes > 0 && before_bytes > 0 {
            (before_bytes as f64 / after_bytes as f64) as f32
        } else {
            1.0
        };

        let nvme_free_bytes = probe_free_disk_bytes("/data/cache");

        let mut guard = self.stats.write().await;
        guard.connected = true;
        guard.pg_version = pg_version;
        guard.total_bytes = total_bytes;
        guard.compressed_bytes = after_bytes;
        guard.compression_ratio = compression_ratio;
        guard.metric_rows = metric_rows;
        guard.event_rows = event_rows;
        guard.track_rows = track_rows;
        guard.rollup_rows = rollup_rows;
        guard.total_rows = metric_rows
            .saturating_add(event_rows)
            .saturating_add(track_rows)
            .saturating_add(rollup_rows);
        guard.chunks_total = chunks_total;
        guard.chunks_compressed = chunks_compressed;
        guard.oldest_unix = oldest_unix;
        guard.newest_unix = newest_unix;
        guard.nvme_free_bytes = nvme_free_bytes;
        guard.retention_summary = DEFAULT_RETENTION_SUMMARY.to_string();
    }

    // -------------------------------------------------------------------------
    // REST Query Endpoints (/api/history/*)
    // -------------------------------------------------------------------------

    pub async fn query_series(&self, key: &str, hours: i64) -> Result<Value, String> {
        let Some(client) = self.current_client().await else {
            return Err("TimescaleDB not connected".to_string());
        };
        let hours = hours.clamp(1, 43_800); // up to 5 years
        let since = Utc::now() - chrono::Duration::hours(hours);

        let points: Vec<Value> = if hours > 168 {
            // Fast 1-hour continuous aggregate for multi-week / multi-year charts
            let rows = client
                .query(
                    "SELECT EXTRACT(EPOCH FROM bucket)::bigint, avg_val, min_val, max_val
                     FROM metric_series_hourly
                     WHERE series_key = $1 AND bucket >= $2
                     ORDER BY bucket ASC
                     LIMIT 4000",
                    &[&key, &since],
                )
                .await
                .map_err(|e| format!("query hourly series: {e}"))?;
            rows.into_iter()
                .map(|r| {
                    json!([
                        r.get::<_, i64>(0),
                        r.get::<_, f64>(1),
                        r.get::<_, f64>(2),
                        r.get::<_, f64>(3)
                    ])
                })
                .collect()
        } else {
            let rows = client
                .query(
                    "SELECT EXTRACT(EPOCH FROM ts)::bigint, value_num
                     FROM metric_series
                     WHERE series_key = $1 AND ts >= $2
                     ORDER BY ts ASC
                     LIMIT 4000",
                    &[&key, &since],
                )
                .await
                .map_err(|e| format!("query raw series: {e}"))?;
            rows.into_iter()
                .map(|r| {
                    let v = r.get::<_, f64>(1);
                    json!([r.get::<_, i64>(0), v, v, v])
                })
                .collect()
        };

        Ok(json!({
            "series_key": key,
            "hours": hours,
            "resolution": if hours > 168 { "1h" } else { "raw" },
            "count": points.len(),
            "points": points,
        }))
    }

    pub async fn query_keys(&self) -> Result<Value, String> {
        let Some(client) = self.current_client().await else {
            return Err("TimescaleDB not connected".to_string());
        };
        let rows = client
            .query(
                "SELECT
                    series_key,
                    MAX(unit) AS unit,
                    COUNT(*)::bigint AS samples,
                    MIN(value_num) AS min_val,
                    MAX(value_num) AS max_val,
                    (ARRAY_AGG(value_num ORDER BY ts DESC))[1] AS latest_val,
                    EXTRACT(EPOCH FROM MIN(ts))::bigint AS first_unix,
                    EXTRACT(EPOCH FROM MAX(ts))::bigint AS last_unix
                 FROM metric_series
                 GROUP BY series_key
                 ORDER BY series_key ASC
                 LIMIT 500",
                &[],
            )
            .await
            .map_err(|e| format!("query keys: {e}"))?;
        let keys: Vec<Value> = rows
            .into_iter()
            .map(|r| {
                json!({
                    "key": r.get::<_, String>(0),
                    "unit": r.get::<_, String>(1),
                    "samples": r.get::<_, i64>(2),
                    "min": r.get::<_, f64>(3),
                    "max": r.get::<_, f64>(4),
                    "latest": r.get::<_, f64>(5),
                    "first_unix": r.get::<_, i64>(6),
                    "last_unix": r.get::<_, i64>(7),
                })
            })
            .collect();
        Ok(json!({ "count": keys.len(), "keys": keys }))
    }

    pub async fn query_events(
        &self,
        domain: Option<&str>,
        hours: i64,
        limit: i64,
    ) -> Result<Value, String> {
        let Some(client) = self.current_client().await else {
            return Err("TimescaleDB not connected".to_string());
        };
        let hours = hours.clamp(1, 43_800);
        let limit = limit.clamp(1, 2000);
        let since = Utc::now() - chrono::Duration::hours(hours);

        let rows = if let Some(dom) = domain.filter(|d| !d.is_empty()) {
            client
                .query(
                    "SELECT EXTRACT(EPOCH FROM ts)::bigint, domain, event_id, lat_deg, lon_deg, severity, title, meta
                     FROM event_archive
                     WHERE domain = $1 AND ts >= $2
                     ORDER BY ts DESC
                     LIMIT $3",
                    &[&dom, &since, &limit],
                )
                .await
        } else {
            client
                .query(
                    "SELECT EXTRACT(EPOCH FROM ts)::bigint, domain, event_id, lat_deg, lon_deg, severity, title, meta
                     FROM event_archive
                     WHERE ts >= $1
                     ORDER BY ts DESC
                     LIMIT $2",
                    &[&since, &limit],
                )
                .await
        }
        .map_err(|e| format!("query events: {e}"))?;

        let events: Vec<Value> = rows
            .into_iter()
            .map(|r| {
                json!({
                    "unix": r.get::<_, i64>(0),
                    "domain": r.get::<_, String>(1),
                    "event_id": r.get::<_, String>(2),
                    "lat": r.get::<_, Option<f64>>(3),
                    "lon": r.get::<_, Option<f64>>(4),
                    "severity": r.get::<_, f32>(5),
                    "title": r.get::<_, String>(6),
                    "meta": r.get::<_, Value>(7),
                })
            })
            .collect();
        Ok(json!({ "count": events.len(), "hours": hours, "events": events }))
    }

    pub async fn query_track(
        &self,
        domain: &str,
        entity_id: &str,
        hours: i64,
    ) -> Result<Value, String> {
        let Some(client) = self.current_client().await else {
            return Err("TimescaleDB not connected".to_string());
        };
        let hours = hours.clamp(1, 504); // up to 21d hot track retention
        let since = Utc::now() - chrono::Duration::hours(hours);
        let rows = client
            .query(
                "SELECT EXTRACT(EPOCH FROM ts)::bigint, lat_deg, lon_deg, alt_m, speed_kts, heading_deg
                 FROM entity_tracks_hot
                 WHERE domain = $1 AND entity_id = $2 AND ts >= $3
                 ORDER BY ts ASC
                 LIMIT 4000",
                &[&domain, &entity_id, &since],
            )
            .await
            .map_err(|e| format!("query track: {e}"))?;
        let points: Vec<Value> = rows
            .into_iter()
            .map(|r| {
                json!({
                    "unix": r.get::<_, i64>(0),
                    "lat": r.get::<_, f64>(1),
                    "lon": r.get::<_, f64>(2),
                    "alt_m": r.get::<_, Option<f32>>(3),
                    "speed_kts": r.get::<_, Option<f32>>(4),
                    "heading_deg": r.get::<_, Option<f32>>(5),
                })
            })
            .collect();
        Ok(json!({
            "domain": domain,
            "entity_id": entity_id,
            "hours": hours,
            "count": points.len(),
            "points": points,
        }))
    }
}

#[derive(Debug, Clone)]
pub struct ArchivedEventRow {
    pub ts: DateTime<Utc>,
    pub domain: String,
    pub event_id: String,
    pub lat_deg: Option<f64>,
    pub lon_deg: Option<f64>,
    pub severity: f32,
    pub title: String,
    pub meta: Value,
}

#[derive(Debug, Clone)]
pub struct TrackRow {
    pub domain: String,
    pub entity_id: String,
    pub lat_deg: f64,
    pub lon_deg: f64,
    pub alt_m: Option<f32>,
    pub speed_kts: Option<f32>,
    pub heading_deg: Option<f32>,
}

async fn ensure_schema(client: &Client) -> Result<(), String> {
    let stmts: &[&str] = &[
        "CREATE EXTENSION IF NOT EXISTS timescaledb",
        // Tier A: scalar metrics
        "CREATE TABLE IF NOT EXISTS metric_series (
            ts TIMESTAMPTZ NOT NULL,
            series_key TEXT NOT NULL,
            value_num DOUBLE PRECISION NOT NULL,
            unit TEXT NOT NULL DEFAULT '',
            PRIMARY KEY (series_key, ts)
        )",
        "SELECT create_hypertable('metric_series', 'ts', chunk_time_interval => INTERVAL '7 days', if_not_exists => TRUE)",
        "ALTER TABLE metric_series SET (timescaledb.compress, timescaledb.compress_segmentby = 'series_key', timescaledb.compress_orderby = 'ts DESC')",
        "SELECT add_compression_policy('metric_series', INTERVAL '7 days', if_not_exists => TRUE)",
        "SELECT add_retention_policy('metric_series', INTERVAL '3650 days', if_not_exists => TRUE)",
        "CREATE MATERIALIZED VIEW IF NOT EXISTS metric_series_hourly
         WITH (timescaledb.continuous) AS
         SELECT time_bucket('1 hour', ts) AS bucket, series_key,
                AVG(value_num) AS avg_val, MIN(value_num) AS min_val, MAX(value_num) AS max_val,
                COUNT(*) AS sample_count
         FROM metric_series
         GROUP BY bucket, series_key
         WITH NO DATA",
        "SELECT add_continuous_aggregate_policy('metric_series_hourly',
            start_offset => INTERVAL '3 days',
            end_offset => INTERVAL '1 hour',
            schedule_interval => INTERVAL '30 minutes',
            if_not_exists => TRUE)",
        // Tier B: discrete events
        "CREATE TABLE IF NOT EXISTS event_archive (
            ts TIMESTAMPTZ NOT NULL,
            domain TEXT NOT NULL,
            event_id TEXT NOT NULL,
            lat_deg DOUBLE PRECISION,
            lon_deg DOUBLE PRECISION,
            severity REAL NOT NULL DEFAULT 0,
            title TEXT NOT NULL DEFAULT '',
            meta JSONB NOT NULL DEFAULT '{}'::jsonb,
            PRIMARY KEY (domain, event_id, ts)
        )",
        "SELECT create_hypertable('event_archive', 'ts', chunk_time_interval => INTERVAL '14 days', if_not_exists => TRUE)",
        "CREATE INDEX IF NOT EXISTS idx_event_archive_domain_ts ON event_archive (domain, ts DESC)",
        "ALTER TABLE event_archive SET (timescaledb.compress, timescaledb.compress_segmentby = 'domain', timescaledb.compress_orderby = 'ts DESC')",
        "SELECT add_compression_policy('event_archive', INTERVAL '14 days', if_not_exists => TRUE)",
        "SELECT add_retention_policy('event_archive', INTERVAL '3650 days', if_not_exists => TRUE)",
        // Tier C: static / monthly spatial catalogs
        "CREATE TABLE IF NOT EXISTS spatial_catalogs (
            catalog_key TEXT PRIMARY KEY,
            updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
            item_count INTEGER NOT NULL DEFAULT 0,
            byte_size INTEGER NOT NULL DEFAULT 0,
            payload JSONB NOT NULL DEFAULT '{}'::jsonb
        )",
        // Tier D-hot: 21-day moving tracks
        "CREATE TABLE IF NOT EXISTS entity_tracks_hot (
            ts TIMESTAMPTZ NOT NULL,
            domain TEXT NOT NULL,
            entity_id TEXT NOT NULL,
            lat_deg DOUBLE PRECISION NOT NULL,
            lon_deg DOUBLE PRECISION NOT NULL,
            alt_m REAL,
            speed_kts REAL,
            heading_deg REAL
        )",
        "SELECT create_hypertable('entity_tracks_hot', 'ts', chunk_time_interval => INTERVAL '1 day', if_not_exists => TRUE)",
        "CREATE INDEX IF NOT EXISTS idx_tracks_hot_domain_entity ON entity_tracks_hot (domain, entity_id, ts DESC)",
        "ALTER TABLE entity_tracks_hot SET (timescaledb.compress, timescaledb.compress_segmentby = 'domain, entity_id', timescaledb.compress_orderby = 'ts DESC')",
        "SELECT add_compression_policy('entity_tracks_hot', INTERVAL '2 days', if_not_exists => TRUE)",
        "SELECT add_retention_policy('entity_tracks_hot', INTERVAL '21 days', if_not_exists => TRUE)",
        // Tier D-warm: 5-year hourly H3 density rollups
        "CREATE TABLE IF NOT EXISTS h3_rollups (
            bucket TIMESTAMPTZ NOT NULL,
            domain TEXT NOT NULL,
            h3_cell BIGINT NOT NULL,
            entity_count INTEGER NOT NULL,
            avg_speed REAL NOT NULL DEFAULT 0,
            PRIMARY KEY (domain, h3_cell, bucket)
        )",
        "SELECT create_hypertable('h3_rollups', 'bucket', chunk_time_interval => INTERVAL '30 days', if_not_exists => TRUE)",
        "ALTER TABLE h3_rollups SET (timescaledb.compress, timescaledb.compress_segmentby = 'domain', timescaledb.compress_orderby = 'bucket DESC, h3_cell')",
        "SELECT add_compression_policy('h3_rollups', INTERVAL '14 days', if_not_exists => TRUE)",
        "SELECT add_retention_policy('h3_rollups', INTERVAL '1825 days', if_not_exists => TRUE)",
    ];

    for sql in stmts {
        if let Err(e) = client.batch_execute(sql).await {
            // Log but keep going so idempotent policy re-runs never abort startup
            let msg = e.to_string();
            if !msg.contains("already exists") {
                eprintln!("[terra-relay] TimescaleDB init note: {msg}");
            }
        }
    }
    Ok(())
}

/// Probe free bytes on the filesystem containing `path` (via `df -B1` on Unix; 0 on Windows).
fn probe_free_disk_bytes(path: &str) -> u64 {
    #[cfg(unix)]
    {
        if let Ok(out) = std::process::Command::new("df")
            .args(["-B1", "--output=avail", path])
            .output()
        {
            if let Ok(s) = std::str::from_utf8(&out.stdout) {
                if let Some(line) = s.lines().nth(1) {
                    if let Ok(bytes) = line.trim().parse::<u64>() {
                        return bytes;
                    }
                }
            }
        }
        0
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        0
    }
}

/// Quantize a `(lat, lon)` into an H3 resolution-4 cell (`i64`) for compact 5-year rollups.
pub fn lat_lon_to_h3_res4(lat_deg: f64, lon_deg: f64) -> Option<i64> {
    if !lat_deg.is_finite() || !lon_deg.is_finite() {
        return None;
    }
    let ll = h3o::LatLng::new(lat_deg, lon_deg).ok()?;
    let cell = ll.to_cell(h3o::Resolution::Four);
    Some(u64::from(cell) as i64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn h3_res4_quantization_handles_valid_and_nan_coords() {
        let london = lat_lon_to_h3_res4(51.5074, -0.1278);
        assert!(london.is_some());
        assert_ne!(london, lat_lon_to_h3_res4(40.7128, -74.0060));
        assert!(lat_lon_to_h3_res4(f64::NAN, 0.0).is_none());
    }

    #[test]
    fn unwired_history_db_reports_not_wired_cleanly() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let db = HistoryDb::new(None);
            assert!(!db.is_configured());
            assert_eq!(db.db_status_label().await, "not_wired");
            let st = db.stats_snapshot().await;
            assert!(!st.connected);
            assert_eq!(st.retention_summary, DEFAULT_RETENTION_SUMMARY);
        });
    }
}
