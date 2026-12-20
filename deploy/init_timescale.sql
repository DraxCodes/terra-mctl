-- TERRA-MCTL 4-Tier TimescaleDB Historical Archive Schema (PG16 + TimescaleDB)
-- Designed for ~12-15 GB Year 1 / ~28-36 GB Year 5 on NVMe with native columnar compression.
CREATE EXTENSION IF NOT EXISTS timescaledb;

-- =============================================================================
-- TIER A: High-Value Scalar Time-Series (10-Year Retention, Compressed After 7d)
-- Covers space weather, magnetometers, energy grids, macro/crypto, CO2/sea-ice,
-- river/buoy telemetry, global entity counts & relay metrics.
-- =============================================================================
CREATE TABLE IF NOT EXISTS metric_series (
    ts          TIMESTAMPTZ NOT NULL,
    series_key  TEXT NOT NULL,
    value_num   DOUBLE PRECISION NOT NULL,
    unit        TEXT NOT NULL DEFAULT '',
    PRIMARY KEY (series_key, ts)
);
SELECT create_hypertable('metric_series', 'ts', chunk_time_interval => INTERVAL '7 days', if_not_exists => TRUE);
ALTER TABLE metric_series SET (
    timescaledb.compress,
    timescaledb.compress_segmentby = 'series_key',
    timescaledb.compress_orderby = 'ts DESC'
);
SELECT add_compression_policy('metric_series', INTERVAL '7 days', if_not_exists => TRUE);
SELECT add_retention_policy('metric_series', INTERVAL '3650 days', if_not_exists => TRUE);

-- Fast 1-hour continuous aggregate for instant 30d / 1y / 5y charts (< 10ms)
CREATE MATERIALIZED VIEW IF NOT EXISTS metric_series_hourly
WITH (timescaledb.continuous) AS
SELECT
    time_bucket('1 hour', ts) AS bucket,
    series_key,
    AVG(value_num) AS avg_val,
    MIN(value_num) AS min_val,
    MAX(value_num) AS max_val,
    COUNT(*) AS sample_count
FROM metric_series
GROUP BY bucket, series_key
WITH NO DATA;

SELECT add_continuous_aggregate_policy('metric_series_hourly',
    start_offset => INTERVAL '3 days',
    end_offset => INTERVAL '1 hour',
    schedule_interval => INTERVAL '30 minutes',
    if_not_exists => TRUE);

-- =============================================================================
-- TIER B: Discrete Events & Scientific Alerts (10-Year Retention, Compressed 14d)
-- Covers quakes, volcanoes, disasters, FAA delays/TFRs, IODA outages, fireballs,
-- meteors, neutrinos, GRBs, GWs, launches, icebergs, cyber/OSINT & news headlines.
-- =============================================================================
CREATE TABLE IF NOT EXISTS event_archive (
    ts          TIMESTAMPTZ NOT NULL,
    domain      TEXT NOT NULL,
    event_id    TEXT NOT NULL,
    lat_deg     DOUBLE PRECISION,
    lon_deg     DOUBLE PRECISION,
    severity    REAL NOT NULL DEFAULT 0,
    title       TEXT NOT NULL DEFAULT '',
    meta        JSONB NOT NULL DEFAULT '{}'::jsonb,
    PRIMARY KEY (domain, event_id, ts)
);
SELECT create_hypertable('event_archive', 'ts', chunk_time_interval => INTERVAL '14 days', if_not_exists => TRUE);
CREATE INDEX IF NOT EXISTS idx_event_archive_domain_ts ON event_archive (domain, ts DESC);
ALTER TABLE event_archive SET (
    timescaledb.compress,
    timescaledb.compress_segmentby = 'domain',
    timescaledb.compress_orderby = 'ts DESC'
);
SELECT add_compression_policy('event_archive', INTERVAL '14 days', if_not_exists => TRUE);
SELECT add_retention_policy('event_archive', INTERVAL '3650 days', if_not_exists => TRUE);

-- =============================================================================
-- TIER C: Spatial Reference & Population Catalogs (Static / Monthly Refresh)
-- =============================================================================
CREATE TABLE IF NOT EXISTS spatial_catalogs (
    catalog_key TEXT PRIMARY KEY,
    updated_at  TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    item_count  INTEGER NOT NULL DEFAULT 0,
    byte_size   INTEGER NOT NULL DEFAULT 0,
    payload     JSONB NOT NULL DEFAULT '{}'::jsonb
);

-- =============================================================================
-- TIER D-HOT: Moving Entity Tracks (21-Day Rolling Window, Compressed After 2d)
-- Downsampled aircraft, ships, trains & balloons for 21-day track replay.
-- =============================================================================
CREATE TABLE IF NOT EXISTS entity_tracks_hot (
    ts          TIMESTAMPTZ NOT NULL,
    domain      TEXT NOT NULL, -- 'air' | 'sea' | 'rail' | 'balloon'
    entity_id   TEXT NOT NULL,
    lat_deg     DOUBLE PRECISION NOT NULL,
    lon_deg     DOUBLE PRECISION NOT NULL,
    alt_m       REAL,
    speed_kts   REAL,
    heading_deg REAL
);
SELECT create_hypertable('entity_tracks_hot', 'ts', chunk_time_interval => INTERVAL '1 day', if_not_exists => TRUE);
CREATE INDEX IF NOT EXISTS idx_tracks_hot_domain_entity ON entity_tracks_hot (domain, entity_id, ts DESC);
ALTER TABLE entity_tracks_hot SET (
    timescaledb.compress,
    timescaledb.compress_segmentby = 'domain, entity_id',
    timescaledb.compress_orderby = 'ts DESC'
);
SELECT add_compression_policy('entity_tracks_hot', INTERVAL '2 days', if_not_exists => TRUE);
SELECT add_retention_policy('entity_tracks_hot', INTERVAL '21 days', if_not_exists => TRUE);

-- =============================================================================
-- TIER D-WARM: Hourly H3 Spatial Density Rollups (5-Year Retention)
-- Preserves long-term corridor heatmaps & anomaly baselines at tiny NVMe cost.
-- =============================================================================
CREATE TABLE IF NOT EXISTS h3_rollups (
    bucket       TIMESTAMPTZ NOT NULL,
    domain       TEXT NOT NULL, -- 'air' | 'sea' | 'rail' | 'wspr' | 'gpsjam'
    h3_cell      BIGINT NOT NULL,
    entity_count INTEGER NOT NULL,
    avg_speed    REAL NOT NULL DEFAULT 0,
    PRIMARY KEY (domain, h3_cell, bucket)
);
SELECT create_hypertable('h3_rollups', 'bucket', chunk_time_interval => INTERVAL '30 days', if_not_exists => TRUE);
ALTER TABLE h3_rollups SET (
    timescaledb.compress,
    timescaledb.compress_segmentby = 'domain',
    timescaledb.compress_orderby = 'bucket DESC, h3_cell'
);
SELECT add_compression_policy('h3_rollups', INTERVAL '14 days', if_not_exists => TRUE);
SELECT add_retention_policy('h3_rollups', INTERVAL '1825 days', if_not_exists => TRUE);
