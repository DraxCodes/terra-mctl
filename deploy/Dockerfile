# Multi-stage build for terra-relay (TERRA-MCTL active telemetry collector & PMTiles v3 server)
FROM rust:1-bookworm AS builder

WORKDIR /build

# Cache dependency compilation first
COPY Cargo.toml Cargo.lock build.rs ./
RUN mkdir -p src/bin \
    && echo "fn main() {}" > src/main.rs \
    && echo "pub fn _stub() {}" > src/lib.rs \
    && echo "fn main() {}" > src/bin/terra_relay.rs \
    && cargo build --release --bin terra-relay

# Build standalone terra-relay binary (fast ~5s rebuild; never needs desktop GUI/assets)
COPY src/bin/terra_relay.rs ./src/bin/terra_relay.rs
COPY src/worldcam.rs src/cam_agencies.rs src/cam_extra.rs src/cam_pacific.rs src/relay_cams.rs src/relay_db.rs src/geodesy.rs ./src/
RUN mkdir -p src/feeds
COPY src/feeds/trains.rs src/feeds/wave2_osint_transit.rs src/feeds/weather.rs src/feeds/gfs_grib.rs ./src/feeds/
RUN touch src/bin/terra_relay.rs \
    && cargo build --release --bin terra-relay

FROM debian:bookworm-slim AS runtime

RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates curl tzdata \
    && rm -rf /var/lib/apt/lists/* \
    && useradd -m -u 10001 terra \
    && mkdir -p /data/tiles /data/cache \
    && chown -R terra:terra /data

COPY --from=builder /build/target/release/terra-relay /usr/local/bin/terra-relay

USER terra
ENV TERRA_RELAY_HOST=0.0.0.0
ENV TERRA_RELAY_PORT=8787
ENV TERRA_PMTILES_PATH=/data/tiles/planet.pmtiles
ENV TERRA_CACHE_DIR=/data/cache

EXPOSE 8787

HEALTHCHECK --interval=30s --timeout=5s --start-period=15s --retries=3 \
    CMD curl -fsS http://127.0.0.1:${TERRA_RELAY_PORT}/health || exit 1

ENTRYPOINT ["/usr/local/bin/terra-relay"]
