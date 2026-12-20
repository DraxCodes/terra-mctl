# TERRA-MCTL Deployment, Infrastructure & Operations Runbook

> **Persistent Local Reference** — Keep this file up to date whenever infrastructure, deploy commands, or caching policies change.

---

## 1. Server Topology (`antax`)

| Property | Value |
|---|---|
| **SSH Alias** | `antax` (`~/.ssh/config`, key `C:\Users\joelp\.ssh\id_ed25519`, user `drax`, passwordless) |
| **Hardware** | Hetzner Dedicated · AMD Ryzen 7 3700X (8c/16t) · 62 GiB ECC RAM · 906 GB NVMe `/` · 1 Gbit symmetrical |
| **OS & Runtime** | Ubuntu 22.04 LTS · Docker Engine 29.x · Docker Compose v5 (`drax` is in `docker` group — no `sudo` needed) |
| **Stack Directory** | `/home/drax/terra-mctl` |
| **Planet Vector Map** | `/home/drax/terra-mctl/tiles/planet.pmtiles` (~130.8 GiB Protomaps v4 worldwide MVT archive) |
| **Persistent Relay Cache** | `/home/drax/terra-mctl/cache` (NVMe-backed feed + OpenFreeMap fallback tile cache) |
| **Active Endpoint (Tailscale)** | `http://100.68.122.81:8787` (bound on Tailscale `100.68.122.81` only; leaves `127.0.0.1:8787` free for other host services & NOT exposed publicly) |
| **WireGuard IP (for `trilux`)** | `10.0.1.2` (ready for future Nginx Proxy Manager migration on `trilux`) |

### Running Containers on `antax`
- **`terra-relay`** (`:8787`): Rust active global telemetry collector (20 ADS-B hubs + OpenSky + military, global SGP4 satellites, Blitzortung WS lightning), CORS/gzip caching proxy, and sub-millisecond native PMTiles v3 vector tile server.
- **`terra-valkey`** (internal `terra-internal` network): Valkey 8 (`2 GB` LFU cache).
- **`terra-timescaledb`** (internal `terra-internal` network): PostgreSQL 16 + TimescaleDB (`4 GB shared_buffers`, NVMe-tuned, initialized via `deploy/init_timescale.sql`).

---

## 2. Connecting the Desktop / WASM Client to `antax`

### One-off CLI flag (Tailscale)
```powershell
terra-mctl --relay http://100.68.122.81:8787
```

### Persistent Config (`%APPDATA%\terra-mctl\config.json` or inside the UI Settings drawer)
Set `"relay_url": "http://100.68.122.81:8787"` (or paste it into **Settings → Relay URL** in the top HUD bar and click Save).

### A/B Testing Vector Map Sources (`planet.pmtiles` vs `OpenFreeMap`)
`terra-relay` supports a `?source=` query parameter on `/api/tiles/{z}/{x}/{y}.pbf`, and `terra-mctl` supports the `TERRA_TILE_SOURCE` environment variable (which also bypasses the local Windows SSD `.pbf` cache during the test):
```powershell
# Force self-hosted 130.8 GiB planet.pmtiles on antax NVMe:
$env:TERRA_TILE_SOURCE = "pmtiles"
.\target\release\terra-mctl.exe --relay http://100.68.122.81:8787

# Force OpenFreeMap (cached on antax NVMe):
$env:TERRA_TILE_SOURCE = "openfreemap"
.\target\release\terra-mctl.exe --relay http://100.68.122.81:8787

# Return to normal (uses local PMTiles automatically when ready + local SSD cache):
Remove-Item Env:TERRA_TILE_SOURCE
```

---

## 3. Manual Deploy Flow (From Windows → `antax` via SSH)

Run from `C:\Users\joelp\code\terra-mctl` in PowerShell:

```powershell
# 1. Create a binary-safe source tarball and upload via scp (PowerShell 5.1 pipes corrupt binary streams!)
$pkg = "$env:TEMP\terra-relay-src.tar.gz"
git archive --format=tar.gz --output=$pkg HEAD Cargo.toml Cargo.lock src/bin/terra_relay.rs src/geodesy.rs src/feeds/trains.rs src/worldcam.rs src/cam_agencies.rs src/cam_extra.rs src/cam_pacific.rs src/relay_cams.rs deploy .dockerignore
scp $pkg antax:~/terra-relay-src.tar.gz
Remove-Item $pkg -ErrorAction SilentlyContinue

# 2. Extract, rebuild, and restart terra-relay (zero-touch on tiles/cache/DB volumes)
ssh antax "mkdir -p ~/terra-mctl && tar -xzf ~/terra-relay-src.tar.gz -C ~/terra-mctl && rm -f ~/terra-relay-src.tar.gz && cd ~/terra-mctl/deploy && docker compose up -d --build terra-relay"

# 3. Verify health over Tailscale
curl.exe -fsS http://100.68.122.81:8787/health
```

### Camera catalogue

The first `GET /api/cameras` starts up to four concurrent provider downloads and can return an empty JSON array. Repeat after the upstream requests finish. Each provider refreshes on demand at its own interval. Failed refreshes keep the last good in-memory rows. Search the container log for `[cameras]` to see failed providers. The client adds curated locations and local optional feeds separately.

`GET /api/cameras/image?id=<encoded-id>` accepts a known catalogue ID and uses the server's trusted host and path list. The relay disables redirects, checks the JPEG signature, caps upstream responses at 1 MiB, and keeps up to 32 pictures in memory for 30 seconds. Video is delivered by the original provider. Camera routes do not require a database migration.

### Inspecting Logs & Container Health on `antax`
```powershell
ssh antax "cd ~/terra-mctl/deploy && docker compose ps"
ssh antax "docker logs --tail 60 terra-relay"
ssh antax "docker exec terra-relay curl -fsS http://127.0.0.1:8787/health"
```

### First-Time `.env` Provisioning on `antax`
`/home/drax/terra-mctl/deploy/.env` is **never committed to git**. It contains:
```env
POSTGRES_DB=terra_mctl
POSTGRES_USER=terra
POSTGRES_PASSWORD=<random-32-byte-hex>
TERRA_RELAY_BIND_IP=100.68.122.81
TERRA_TILES_DIR=/home/drax/terra-mctl/tiles
TERRA_CACHE_HOST_DIR=/home/drax/terra-mctl/cache
TERRA_RELAY_IMAGE=terra-relay:local
NASA_API_KEY=DEMO_KEY
```

---

## 4. Automated GitHub Actions CI/CD Deploy (`.github/workflows/deploy-relay.yml`)

Pushes to `main` that change relay code, camera adapters, the shared camera schema, Cargo files, deployment workflow or `deploy/**` trigger this workflow.
1. Runs `cargo test --bin terra-relay`.
2. Builds and pushes `ghcr.io/<owner>/terra-relay:latest` (and `:<git-sha>`) with Docker Buildx GHA caching.
3. Automatically deploys to `antax` if the repository variable `ANTAX_DEPLOY_ENABLED` is set to `true`.

### One-Time GitHub Setup to Enable Auto-Deploy to `antax`
In GitHub → **Settings → Secrets and variables → Actions**:
- **Variable:** `ANTAX_DEPLOY_ENABLED` = `true`
- **Secret:** `ANTAX_HOST` = `<antax public IP or Tailscale hostname if using self-hosted runner>`
- **Secret:** `ANTAX_USER` = `drax`
- **Secret:** `ANTAX_PORT` = `22` (or custom SSH port)
- **Secret:** `ANTAX_SSH_KEY` = dedicated ed25519 private key whose public key is added to `antax:~/.ssh/authorized_keys`

---

## 5. Planet Vector Map (`planet.pmtiles`) Download & Monthly Updates

`terra-relay` watches `/data/tiles/planet.pmtiles` every 30 seconds and **hot-reloads automatically** with zero downtime whenever the file appears or changes size!

### Check Download Progress on `antax`
```powershell
ssh antax "ls -lh ~/terra-mctl/tiles/; tail -n 3 ~/terra-mctl/tiles/download.log"
```

### Zero-Downtime Monthly Update (Atomic Swap)
Find the latest daily build date at `https://maps.protomaps.com/builds/` (format `YYYYMMDD`), then run on `antax`:
```bash
DATE=20261219
nohup sh -c "curl --http1.1 -fL -C - --retry 10 --retry-all-errors --retry-delay 3 \
  -o ~/terra-mctl/tiles/planet.pmtiles.part \
  https://build.protomaps.com/${DATE}.pmtiles \
  && mv -f ~/terra-mctl/tiles/planet.pmtiles.part ~/terra-mctl/tiles/planet.pmtiles" \
  > ~/terra-mctl/tiles/download.log 2>&1 < /dev/null &
```
Because `mv -f` is atomic on the same NVMe filesystem, active tile requests continue seamlessly and `terra-relay` swaps to the new build within 30 seconds.

---

## 6. Future Migration: Tailscale → Nginx Proxy Manager (`trilux`)

When ready to expose `terra-relay` on a public HTTPS domain via Nginx Proxy Manager on `trilux`:
1. On `antax`, edit `~/terra-mctl/deploy/.env`:
   ```env
   TERRA_RELAY_BIND_IP=10.0.1.2
   ```
   Then recreate `terra-relay`: `cd ~/terra-mctl/deploy && docker compose up -d terra-relay`.
2. In **Nginx Proxy Manager** on `trilux`:
   - **Domain Names:** e.g. `terra-api.yourdomain.com`
   - **Scheme:** `http` · **Forward Hostname / IP:** `10.0.1.2` · **Forward Port:** `8787`
   - **Block Common Exploits:** On · **Websockets Support:** On
   - **SSL:** Request Let's Encrypt certificate + Force SSL + HTTP/2 Support
   - **Custom Nginx Config (optional caching boost):**
     ```nginx
     proxy_read_timeout 30s;
     proxy_buffering on;
     ```
3. Update `terra-mctl` clients (desktop & WASM) to `--relay https://terra-api.yourdomain.com`.

---

### Refreshing Static Aviation Databases (`~/terra-mctl/data/`, ~111 MB total)
`terra-relay` loads **OpenSky Aircraft Database** (`~520k` airframes), **tar1090-db** (`~650k` airframes), and **OurAirports** (`~86k` airports) directly into RAM on startup from `/data/static` (`~/terra-mctl/data/`):
```bash
mkdir -p ~/terra-mctl/data
curl -fsSL -o ~/terra-mctl/data/airports.csv https://davidmegginson.github.io/ourairports-data/airports.csv
curl -fsSL -o ~/terra-mctl/data/aircraftDatabase.csv https://opensky-network.org/datasets/metadata/aircraftDatabase.csv
curl -fsSL -o ~/terra-mctl/data/tar1090_aircraft.csv.gz https://raw.githubusercontent.com/wiedehopf/tar1090-db/csv/aircraft.csv.gz
cd ~/terra-mctl/deploy && docker compose restart terra-relay
```

---

## 7. Smart Caching Architecture, Storage Budget (< 250 GiB) & Rate-Limit Matrix

### Total `antax` Storage Budget (Hard-Capped Well Below 250 GiB)
- **`planet.pmtiles`** (`~/terra-mctl/tiles/`): **130.8 GiB** (full planet z=0..15)
- **Static Aviation DBs** (`~/terra-mctl/data/`): **~0.11 GiB** (OpenSky + tar1090-db + OurAirports)
- **Persistent NVMe Feed/Radar/GIBS/Article Cache** (`~/terra-mctl/cache/`): **Hard-capped at 2.0 GiB** by hourly background LRU eviction sweeper in `terra-relay`
- **Valkey + TimescaleDB Docker Volumes**: **~2–5 GiB** (bounded retention policies: 14d tracks, 30d snapshots, 90d radiation, 365d macro)
- **Grand Total:** **~133–138 GiB** (>110 GiB headroom below the 250 GiB ceiling!)

### Complete Cache Matrix (Zero Direct Client Rate-Limit Hammering)

| Data Layer | Client Cache (Windows / WASM) | Server Cache (`antax` `terra-relay`) | Why This Never Hits Rate Limits |
|---|---|---|---|
| **Vector Map Tiles (`.pbf`)** | RAM (180 tiles, viewport LRU) + SSD `%LOCALAPPDATA%\terra-mctl\vcache\` | Local 130.8 GiB `planet.pmtiles` on NVMe (`2–4 ms`, zero external calls!) | Infinite-sharpness z=0..15 worldwide maps with zero internet dependency |
| **Aircraft Specs, Airports & Routes** | Disk `aircraft_enrichment.json` (30d spec / 12h route) + `airport_cache.json` (90d) | **~700k local airframes** (OpenSky + tar1090-db) + **86k local airports** (OurAirports) in RAM (`<1 ms`) + shared 12h NVMe route cache | **0** HexDB calls for airframes & airports; multi-hour flight plans queried once across all devices |
| **Global ADS-B Aircraft** | 1 GET every 20s to `/api/aircraft/global` + 60 FPS dead-reckoning (90s clamp) | Active collector sweeps 20 hubs politely (1.1s spacing, OpenSky 60s w/ 5m cooldown, 240s merge) | Clients make **0** direct OpenSky/ADSB.lol/ADSB.fi requests |
| **Global Maritime AIS Ships** | 1 GET every 30s to `/api/ships/global` (skips client WS) | 24/7 Digitraffic REST + Open Waters AIS WS rotating 8 global chokepoints (25m retention) | Instant worldwide vessels on frame 1; zero duplicate WebSockets |
| **Global & Pinpoint Weather / AQ** | Disk `open_meteo_global_wx.json` + local METAR/NDBC merge | 30m active global 24×12 collector + 0.1° (~11 km) snapped pinpoint/batch cache (15m TTL + NVMe STALE) | Eliminates Open-Meteo `429` bursts across zoom/pan and multiple devices |
| **Doppler Radar & NASA GIBS Sat** | RAM frame cache + disk `gibs_*.bin` | NVMe PNG cache: RainViewer (15m TTL) + NASA GIBS IR/IMERG (45m TTL) | Instant startup radar & cloud composites |
| **Space Weather, Quakes, Disasters & Ocean** | Standard feed cadence | RAM + NVMe disk cache (15s DSN · 2–3m SWPC/Quakes/NWS · 15–30m Volcanoes/Argovis/Gliders) | Collapses all clients onto one shared polite upstream pull |
| **World News, Photon & Article Reader** | In-memory reader cache | 5m RSS cache + 7-day NVMe Photon geocode cache + 30m SSRF-allowlisted HTML article proxy | Unlocks Full Article Reader on WASM + zero repeat geocoding |
| **Global Intel (FX, Crypto, Debt, Grid, Rad, PeeringDB, NeoWs)** | Disk cache (3h–24h) | RAM + NVMe disk cache (5m–24h) with STALE-DISK fallback | Survives restarts & upstream outages warm |
| **Transport Compression** | `reqwest` gzip enabled | Automatic `Content-Encoding: gzip` on all responses > 1 KiB | Cuts Tailscale/Wi-Fi transfer size by 4x–8x |
