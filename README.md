<p align="center">
  <img src="assets/branding/terra-mctl-hero.png" alt="TERRA-MCTL — 1:1 WGS-84 Real-Time Planetary & Oceanic Observatory" width="100%" />
</p>

<p align="center">
  <a href="https://github.com/DraxCodes/terra-mctl/actions/workflows/ci.yml">
    <img src="https://img.shields.io/github/actions/workflow/status/DraxCodes/terra-mctl/ci.yml?branch=main&style=flat-square&label=CI&color=38FF8A" alt="CI Status" />
  </a>
  <a href="https://github.com/DraxCodes/terra-mctl/releases">
    <img src="https://img.shields.io/github/v/release/DraxCodes/terra-mctl?include_prereleases&style=flat-square&label=Release&color=48E5FF" alt="Latest Release" />
  </a>
  <img src="https://img.shields.io/badge/Rust-wgpu%2024%20%2B%20egui-orange?style=flat-square" alt="Rust + wgpu 24" />
  <img src="https://img.shields.io/badge/Platforms-Windows%20%7C%20Linux%20%7C%20macOS%20%7C%20WASM-1f6feb?style=flat-square" alt="Cross-Platform" />
  <a href="LICENSE">
    <img src="https://img.shields.io/badge/License-MIT-38FF8A?style=flat-square" alt="MIT License" />
  </a>
</p>

<p align="center">
  <img src="assets/branding/terra-mctl-icon-512.png" alt="TERRA-MCTL Emblem" width="84" />
</p>

<p align="center">
  <strong>A true 1:1 WGS-84 real-time planetary, orbital, aviation, maritime, oceanic &amp; infrastructure telemetry engine — compiled from one Rust + wgpu codebase for Native Desktop, Windows Live Wallpaper, Browser (WASM), and Wallpaper Engine.</strong>
</p>

---

## Overview

Inspired by Liam Droog's [`mctl`](https://github.com/LiamDroog/mctl) mission-control aesthetic, **TERRA-MCTL** scales the orbital console up to a physically accurate **1:1 WGS-84 oblate spheroid** (`a = 6,378.137 km`, `f = 1/298.257223563`) with real-time **SGP4/SDP4 orbital propagation at 60+ FPS**, live **NOAA OVATION polar aurora curtains**, **NASA Deep Space Network** live dish azimuth/elevation beams, **18+ real-world telemetry feeds**, and seamless **650 ms 3D ↔ 2D projection morphing**.

- **Zero API keys required to start:** 18+ live official feeds stream out of the box (with optional free keys for NASA FIRMS thermal hotspots, ACLED conflicts, global AISStream/Open Waters WebSockets, and expanded Argovis queries).
- **Single Rust codebase, every target:** Native DX12 (Windows + WorkerW live desktop wallpaper), Metal (macOS Apple Silicon & Intel), Vulkan (Linux), WebGPU/WebGL2 (Browser & Wallpaper Engine Web Wallpaper).
- **Built-in local CORS relay (`terra-relay`):** Zero-config local caching proxy so Browser and Wallpaper Engine Web builds get full parity with native feeds while respecting upstream rate limits.

---

## Visual Showcase

### Multi-Style Planetary Engine (`Keys 1–6`)

| **1 · MCTL Phosphor (Live Atlantic)** | **2 · MCTL Amber (NASA P39 CRT)** |
| :---: | :---: |
| ![MCTL Phosphor 3D](previews/alpha_live_check.png) | ![MCTL Amber 3D](previews/alpha_mctl_amber_3d.png) |
| **3 · Matrix Construct** | **4 · Crisp Modern Cartography** |
| ![Matrix Construct 3D](previews/alpha_matrix_3d.png) | ![Crisp Modern 3D](previews/alpha_crisp_modern_3d.png) |
| **5 · Ultra Orbital (Rayleigh + Specular Glint)** | **6 · Nostromo Blueprint** |
| ![Ultra Orbital 3D](previews/phase2_ultra_orbital.png) | ![Nostromo Blueprint 3D](previews/alpha_nostromo_3d.png) |

### Specialized Mission Views & Projections

| **Polar Aurora Curtain & GNSS EW Interference** | **2D MCTL Tactical Projection (`Tab` / `P`)** |
| :---: | :---: |
| ![Polar Aurora Oval](previews/phase2_aurora_polar.png) | ![2D MCTL Projection](previews/phase2_mctl_2d_ortho.png) |
| **Pacific Ocean Science, Subsea Fiber & Ring of Fire** | **Atlantic Live Telemetry Overview** |
| ![Pacific Ocean View](previews/phase2_pacific_ocean.png) | ![Atlantic Live Overview](previews/phase2_mctl_atlantic.png) |

---

## Live Real-World Telemetry Sources

Every live data layer displays explicit provenance (`SGP4-LIVE`, `LIVE`, `CACHED`, `RATE-LIM`, `SYNC...`, `OFFLINE`) with hover diagnostics showing source, last update age, and rate-limit status:

| Domain | Layer | Live Source | Auth &amp; Polite Cadence |
| :--- | :--- | :--- | :--- |
| **Geography** | Continents, Coastlines, Borders | Natural Earth 50m (upgradable to 10m via `scripts/fetch_geo_data.ps1 -HighRes`) | Embedded · Zero key |
| **Space** | Satellites (9 mission classes), ISS, Tiangong, Hubble | [CelesTrak](https://celestrak.org/) GP/OMM (`stations`, `science`, `military`, `weather`, `gps-ops`, `galileo`, `resource`, `iridium-NEXT`, `visual`) + SGP4/SDP4 60 FPS | Zero key · 2h polite refresh · Per-category HUD chips |
| **Space Weather** | Aurora Oval, Kp, Solar Wind, X-Ray, R/S/G Scales &amp; Alerts | [NOAA SWPC](https://www.swpc.noaa.gov/) OVATION (360×181), Planetary Kp, Solar Wind, IMF Bz, GOES X-Ray, Scales &amp; Alerts | Zero key · 3–5 min |
| **Deep Space** | Live DSN Dish Beams &amp; Spacecraft Links | [NASA DSN Now](https://eyes.nasa.gov/dsn/dsn.html) (`dsn.xml` live Az/El beams from Goldstone, Madrid &amp; Canberra) | Zero key · 15 s |
| **Launches** | Upcoming Orbital Rocket Launches | [Launch Library 2](https://thespacedevs.com/llapi) pad coordinates, vehicle, orbit &amp; live `T-` countdown | Zero key · 30 min (2 req/hr) |
| **Aviation** | Live Civil &amp; Military ADS-B + Flight Paths + Airframe Specs | [OpenSky Network](https://opensky-network.org/) + [ADSB.lol](https://api.adsb.lol/) (`/v2/mil`, `/v2/ladd`, hubs) + [HexDB](https://hexdb.io/) aircraft/route enrichment | Zero key · Geodesic dead-reckoning &amp; live trails |
| **Maritime** | Commercial, Naval/Military &amp; Fishing AIS Vessels | [Digitraffic Finland AIS](https://www.digitraffic.fi/en/marine-traffic/) (locations + vessel static metadata) + [Open Waters AIS](https://openwaters.io/) WS + optional [AISStream.io](https://aisstream.io/) WS | Zero key · Flag state, class, IMO, draught &amp; dest |
| **Ocean Science** | Weather Buoys, DART Tsunami, Argo Floats &amp; Gliders | NOAA NDBC (800+ buoys + DART stations), [Argovis](https://argovis.colorado.edu/) Argo floats, [IOOS Gliders](https://gliders.ioos.us/) | Zero key · Optional `ARGOVIS_API_KEY` |
| **Unified Weather** | Global METAR Stations + Multi-Provider Aggregated Forecast &amp; AQI | [Aviation Weather Center](https://aviationweather.gov/) (72 airports) + [Open-Meteo](https://open-meteo.com/) (ECMWF + GFS + ICON + AQI + Marine) + [MET Norway](https://api.met.no/) + [Bright Sky DWD](https://brightsky.dev/) + NDBC Buoy blending | Zero key · Weighted consensus, spread &amp; 5-day forecast |
| **Seismic &amp; Hazards** | Earthquakes, Severe Polygons, Cyclones, Tsunamis &amp; Lightning | USGS 24h Quakes, NOAA NWS Polygons, NOAA NHC Cyclones, NOAA NTWC/PTWC Tsunami Atom, [Blitzortung](https://www.blitzortung.org/) Live WS | Zero key · 60 s–3 min / Live WS |
| **Disasters, News &amp; OSINT** | Volcanoes, Wildfires, Geolocated World/Military News, Thermal &amp; Conflict | USGS Volcanoes, NASA EONET v3, GDACS, BBC World &amp; Al Jazeera RSS (geolocated), optional NASA FIRMS VIIRS &amp; ACLED | Zero key · Optional free keys for FIRMS / ACLED |
| **Internet &amp; EW** | Capacity-Weighted Submarine Cables, IXPs, Outages &amp; Clickable GPSJam EW | [TeleGeography v3](https://www.submarinecablemap.com/) (Tbps capacity, fiber pairs, owners &amp; corridor redundancy), Georgia Tech IODA Outages, [GPSJam](https://gpsjam.org/) H3 EW | Zero key · 5 min / 60 min |
| **Cartographic Labels** | Progressive Countries → Cities → Optional Street Detail (`<250 km`) | Embedded geopolitical gazetteer + tile-cached [Photon / OpenStreetMap](https://photon.komoot.io/) reverse geocoder | Zero key · Opt-in street toggle |

---

## Quick Start

### Option 1 — Download Pre-Built Release (Recommended)

Grab the latest archive for **Windows (`x86_64`)**, **Linux (`x86_64`)**, **macOS (`arm64` / `x86_64`)**, or **Web / Wallpaper Engine (`web-wasm`)** from the [GitHub Releases](https://github.com/DraxCodes/terra-mctl/releases) page, extract, and run:

```bash
# Windows
.\terra-mctl.exe

# Linux / macOS
./terra-mctl
```

### Option 2 — Build &amp; Run from Source

Requires Rust stable (`rustup`).

```powershell
# Run in release mode (60+ FPS)
cargo run --release

# Start directly in another visual style, projection, or layer preset
cargo run --release -- --theme ultra-orbital
cargo run --release -- --theme crisp-modern --projection flat --preset orbital

# Attach natively behind Windows desktop icons (zero extra software needed)
cargo run --release -- --wallpaper --theme mctl-green

# Render a 1920x1080 headless PNG snapshot after waiting for live feeds
cargo run --release -- --theme mctl-green --wait-live-secs 8 --screenshot previews/live.png
```

### Option 3 — Browser &amp; Wallpaper Engine (WebAssembly)

```powershell
# 1. Build the WebAssembly bundle into web/pkg/
powershell -ExecutionPolicy Bypass -File scripts\build_web.ps1

# 2. (Optional) Start the local CORS telemetry relay so browser builds get 100% of native feeds
cargo run --release --bin terra-relay
```

- **Wallpaper Engine (Web Wallpaper — recommended):** Open *Wallpaper Editor* → *Open Wallpaper* → select `web/project.json`. Live sliders, theme picker, layer toggles, and optional API key fields appear directly in Wallpaper Engine's sidebar.
- **Wallpaper Engine (Application Wallpaper):** Select `terra-mctl.exe` with arguments `--borderless --no-hud --theme mctl-green`.

---

## Controls

| Input | Action |
| :--- | :--- |
| `Left Drag` | Inertial 3D globe orbit / 2D map pan |
| `Scroll Wheel` | Logarithmic zoom from 72,000 km deep space to coastal detail |
| `Left Click` | Pick &amp; inspect any Satellite, Launch Pad, Aircraft, Ship, Buoy, Argo Float, Glider, Quake, Event, Warning, Outage, DSN Dish, or IXP |
| `1` – `6` | Switch visual style |
| `Tab` / `P` | Smoothly morph between **3D 1:1 WGS-84 Globe** and **2D MCTL Projection** |
| `Home` | Reset camera to default view |
| `I` | Lock / unlock live camera tracking onto **ISS (ZARYA)** |
| `Space` | Toggle gentle orbital auto-rotate |
| `H` | Toggle Mission Control HUD |
| `F1` – `F6` | Toggle Space, Aircraft, Ocean/Ships, Internet/EW, Earth/Hazards, CRT Post-FX |
| `Esc` | Exit (disabled in `--wallpaper` mode) |

---

## Optional Free API Keys

All optional keys can be passed via CLI flags, environment variables, Wallpaper Engine properties, **or configured live inside the app** under **`API KEYS & RELAY`**:

| Service | Env Var / CLI Flag | What It Unlocks |
| :--- | :--- | :--- |
| **OpenWeatherMap** | `OPENWEATHER_API_KEY` / `--openweather-key` | Global multi-zoom cloud, precip, wind &amp; temperature raster tiles |
| **Open Waters AIS** | `OPENWATERS_API_KEY` / `--openwaters-key` | Primary long-term global AIS WebSocket stream (anonymous chokepoint rotation works out of the box) |
| **NASA Open API** | `NASA_API_KEY` / `--nasa-api-key` | Upgrades NeoWs Near-Earth Asteroids &amp; DONKI space weather to 1,000 req/hr |
| **NASA FIRMS** | `NASA_FIRMS_KEY` / `--nasa-firms-key` | Live orbital VIIRS thermal hotspots &amp; active fire detections |
| **OpenAQ v3** | `OPENAQ_API_KEY` / `--openaq-key` | Live global PM2.5 / NO2 / O3 air quality ground sensors |
| **Cloudflare Radar** | `CLOUDFLARE_RADAR_TOKEN` / `--cloudflare-radar-token` | Verified global Internet outage annotations merged with IODA |
| **FRED (St. Louis Fed)** | `FRED_API_KEY` / `--fred-key` | Live Brent Crude oil &amp; US 10Y Treasury yields for the Global Macro banner |
| **ACLED** | `ACLED_API_KEY` + `ACLED_EMAIL` (`--acled-key` / `--acled-email`) | Geolocated armed conflict &amp; explosion events |
| **Argovis** | `ARGOVIS_API_KEY` / `--argovis-key` | Higher rate limits &amp; expanded Argo robotic float query windows |

---

## Versioning &amp; Release Policy

**TERRA-MCTL** follows [Semantic Versioning 2.0.0](https://semver.org/) (`MAJOR.MINOR.PATCH[-PRERELEASE]`):

- **`v0.1.0-alpha.x`** — Alpha observatory: 1:1 WGS-84 core engine, 6 styles, 18+ live zero-key feeds, HUD, native wallpaper, WASM bundle, and `terra-relay`.
- **`v0.2.0-beta.x`** *(Current — `v0.2.0-beta.1`)* — Beta intelligence &amp; cartography release: global weather/radar/GIBS, 660+ SGP4 satellites, Nuclear/Power/Safecast Radiation, Global Finance &amp; Macro, PeeringDB Datacenters, NASA NeoWs, and Hetzner Docker relay stack.
- **`v1.0.0`** — First stable production release.

Automated GitHub Releases for Windows, Linux, macOS (Apple Silicon + Intel), and Web/WASM are triggered **exclusively when bumping the version in `Cargo.toml` and pushing a matching `v*.*.*` Git tag** (verified by CI tests first).

---

## Beta Feature Checklist (`v0.2.0-beta.1`)

- [x] **Deep Aviation &amp; Flight Paths:** Live historical &amp; projected flight paths for selected aircraft, enriched public aircraft metadata (airframe type/model, airline/operator, registration, route &amp; public seating/capacity specs).
- [x] **Clickable Red Markers &amp; Full EW/Hazard Inspection:** Every red/alert marker (GPSJam GNSS interference hexes, thermal hotspots, conflict bursts) is selectable with full contextual telemetry in the right inspector.
- [x] **Military &amp; Defense Intelligence Layer:** Distinct tactical symbology and independent toggles for civil vs. military aircraft, naval vessels, and military/exercise news dispatches.
- [x] **Multi-Provider Aggregated Global &amp; Local Weather:** Global METAR station layer plus weighted consensus aggregation across Open-Meteo (ECMWF + GFS + ICON + Air Quality + Marine), MET Norway, Bright Sky DWD, live METARs, and NOAA NDBC buoys with spread, confidence score, and 5-day forecast.
- [x] **Geolocated News Correlation:** Live BBC World &amp; Al Jazeera RSS feeds correlated geographically across 65+ regions with military/defense classification and clickable inspection.
- [x] **Progressive Cartographic Labels:** Toggleable multi-scale map labels scaling smoothly from country names and major cities down to optional zoom-in street detail (`< 250 km`).
- [x] **Expanded Maritime &amp; Fishing Fleet Telemetry:** Vessel class differentiation (commercial, naval, fishing), flag state, IMO, callsign, dimensions, draught, destination, and navigation status.
- [x] **Categorized Satellite Catalog &amp; Filters:** Expanded 9-group CelesTrak orbital catalog color-coded and filterable by mission class (`STN`, `SCI`, `MIL`, `WX`, `COM`, `GNSS`, `OBS`).
- [x] **Capacity-Accurate Submarine Cable Intelligence:** Real-world submarine cable capacity (Tbps), fiber pair counts, consortium/ownership, RFS year, corridor redundancy/fallback peer count, clickable inspection, and capacity-weighted optical pulse visualization.

---

## License

MIT — see [LICENSE](LICENSE).
