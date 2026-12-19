-- Initial TimescaleDB schema for shared TERRA-MCTL telemetry snapshots & time-series
CREATE EXTENSION IF NOT EXISTS timescaledb;

-- 1. Generic JSONB snapshot cache (PeeringDB, Safecast, Macro FX/Crypto/Debt, NASA NeoWs, METAR, IODA, Space Weather)
CREATE TABLE IF NOT EXISTS feed_snapshots (
    feed_key    TEXT NOT NULL,
    fetched_at  TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    source_name TEXT NOT NULL,
    payload     JSONB NOT NULL,
    PRIMARY KEY (feed_key, fetched_at)
);
SELECT create_hypertable('feed_snapshots', 'fetched_at', if_not_exists => TRUE);
SELECT add_retention_policy('feed_snapshots', INTERVAL '30 days', if_not_exists => TRUE);

-- 2. Historical time-series for radiation monitors (Safecast) & grid renewable %
CREATE TABLE IF NOT EXISTS radiation_readings (
    captured_at TIMESTAMPTZ NOT NULL,
    sensor_id   TEXT NOT NULL,
    lat_deg     DOUBLE PRECISION NOT NULL,
    lon_deg     DOUBLE PRECISION NOT NULL,
    usv_h       REAL NOT NULL,
    cpm         REAL NOT NULL,
    PRIMARY KEY (sensor_id, captured_at)
);
SELECT create_hypertable('radiation_readings', 'captured_at', if_not_exists => TRUE);
SELECT add_retention_policy('radiation_readings', INTERVAL '90 days', if_not_exists => TRUE);

-- 3. Historical global macro ticks (FX, Gold, BTC, US Debt, Brent Crude, US 10Y)
CREATE TABLE IF NOT EXISTS macro_ticks (
    recorded_at TIMESTAMPTZ NOT NULL,
    metric_key  TEXT NOT NULL,
    value_num   DOUBLE PRECISION NOT NULL,
    PRIMARY KEY (metric_key, recorded_at)
);
SELECT create_hypertable('macro_ticks', 'recorded_at', if_not_exists => TRUE);
SELECT add_retention_policy('macro_ticks', INTERVAL '365 days', if_not_exists => TRUE);

-- 4. AIS / ADS-B compressed track archive (for replay / heatmap analytics)
CREATE TABLE IF NOT EXISTS track_points (
    ts          TIMESTAMPTZ NOT NULL,
    domain      TEXT NOT NULL, -- 'air' | 'sea' | 'sat'
    entity_id   TEXT NOT NULL,
    lat_deg     DOUBLE PRECISION NOT NULL,
    lon_deg     DOUBLE PRECISION NOT NULL,
    alt_m       REAL,
    speed_kts   REAL,
    heading_deg REAL
);
SELECT create_hypertable('track_points', 'ts', if_not_exists => TRUE);
CREATE INDEX IF NOT EXISTS idx_track_points_domain_entity ON track_points (domain, entity_id, ts DESC);
SELECT add_retention_policy('track_points', INTERVAL '14 days', if_not_exists => TRUE);
