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
  <img src="https://img.shields.io/badge/Version-v0.2.0--beta.3-38FF8A?style=flat-square" alt="v0.2.0-beta.3" />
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
  <strong>A true 1:1 WGS-84 real-time planetary, orbital, aviation, maritime, energy, news &amp; infrastructure observatory — compiled from one Rust + wgpu codebase for Native Desktop, Windows Live Wallpaper, Browser (WASM), and Wallpaper Engine.</strong>
</p>

---

## Overview

**[World Cams](docs/WORLD_CAMERAS.md)** adds searchable public cameras across seven continents, clustered map markers, favorites and nearby views for tracked objects. Open **[CAM]** in the bottom bar or launch `terra-mctl --preset cams`. Camera metadata loads on demand. Desktop HLS playback uses a system FFmpeg installation.

Inspired by Liam Droog's [`mctl`](https://github.com/LiamDroog/mctl) mission-control aesthetic, **TERRA-MCTL** renders a physically accurate **1:1 WGS-84 oblate spheroid** (`a = 6,378.137 km`, `f = 1/298.257223563`) with **4× MSAA**, **3-level Dual-Filter Kawase HDR bloom**, **3D extruded PMTiles buildings**, **60+ FPS SGP4/SDP4 orbital propagation**, **photorealistic GGX PBR 3D aircraft & dedicated `0.04 m` 3D cockpit view**, **site-specific curated 3D engineering wireframes**, **56 free zero-key global news feeds**, and an integrated **`[F8]` System & Endpoint Health Monitor**.

- **Zero API keys required to start:** 25+ live official telemetry feeds and 56 regional news outlets stream out of the box across all 6 inhabited continents (with optional free keys for NASA FIRMS thermal hotspots, ACLED conflicts, OpenWeatherMap raster tiles, FRED macro yields, OpenAQ v3, Cloudflare Radar, and expanded AIS/Argovis streams).
- **Hardware-Probed Platform-Tiered Graphics:** Automatically probes dedicated GPU VRAM (DXGI on Windows, DRM sysfs on Linux) so high-VRAM standalone desktops (e.g., 16 GB RX 7800 XT) unlock **`DESKTOP ULTRA`** (4× MSAA up to 4K, 5-level satellite mipmaps + 8× anisotropy, Kawase bloom, 3D extruded buildings) out of the gate, while Browser (`WebStandard`) and Wallpaper Engine (`WallpaperEco`) keep isolated caps that never limit desktop PCs. Tune every setting live via **`[GFX]`**.
- **Self-Hosted Caching Relay (`terra-relay`):** Single-file Rust relay serving local/remote 140 GB `planet.pmtiles` vector tiles, `/api/news/bundle`, bounded RAM/disk caches, `/api/system/status` telemetry, and zero-key aviation/energy/Wikimedia enrichment proxies with full Native + WASM parity.

---

## Visual Showcase (`v0.2.0-beta.3`)

### Planetary Engine, 3D Extruded Cities & Cartographic Legibility

| **Ultra Orbital 3D (4× MSAA · Kawase Bloom · Bathymetry)** | **Tilted 3D Extruded Manhattan (`Crisp Modern` · `Q`/`E` Tilt)** |
| :---: | :---: |
| ![Ultra Orbital 3D](previews/beta3_global_ultra_orbital.png) | ![Manhattan 3D Extruded Buildings](previews/beta3_manhattan_3d.png) |
| **Zoomed-In London 12 km (Calibrated HDR Roads & Dark Casings)** | **UK Regional Doppler Radar & Merged Haloed Labels (650 km)** |
| ![London 12 km Street Legibility](previews/beta3_london_12km.png) | ![UK Regional Weather & Radar](previews/beta3_uk_radar.png) |

### Photorealistic GGX PBR Aircraft & Dedicated `0.04 m` 3D Cockpit

| **PBR 3D Chase Cam (`Rear 3/4` · 63 Global Liveries · Warm Cabin Glow)** | **Dedicated `0.04 m` 4× MSAA 3D Cockpit + True-FOV Pitch Ladder & FPM** |
| :---: | :---: |
| ![PBR 3D Chase Cam](previews/beta3_chase_cam.png) | ![3D Cockpit View](previews/beta3_cockpit_view.png) |

### Live Nadir `"VIEW BELOW"` Optical Sensor + Curated 3D Wireframes

| **Live Aircraft Nadir `VIEW BELOW` + B737-800 3D Blueprint (`BOTH` Mode)** | **Sizewell B Real-World 0.3 m Satellite `VIEW BELOW` + Curated Wireframe** |
| :---: | :---: |
| ![Live Aircraft View Below](previews/beta3_view_below_aircraft.png) | ![Sizewell B View Below](previews/beta3_view_below_sizewell.png) |

### Site-Specific Curated 3D Wireframes, Detailed Schematics & Flight Tracker

| **Sizewell B Curated Blueprint (No Cooling Towers · Live UK Elexon MW)** | **Airbus A320neo Occluded CAD Blueprint & Mode-S EHS Flight Tracker** |
| :---: | :---: |
| ![Sizewell B Technical Dossier](previews/beta3_sizewell_b_dossier.png) | ![Aircraft Technical Dossier](previews/beta3_aircraft_dossier.png) |

### Global `WORLD NEWS` Preset & `[F8]` System Health Monitor

| **`WORLD NEWS` Preset (56 Free Feeds · 240 Global Stories · News Desk)** | **`[F8]` System, Backend (`terra-relay`) & Endpoint Health Monitor** |
| :---: | :---: |
| ![World News Preset](previews/beta3_world_news.png) | ![System & Endpoint Health Monitor](previews/beta3_health_monitor.png) |

---

## Key Capabilities in `v0.2.0-beta.3`

- **Hardware-Probed Quality Engine (`[GFX]`):** Auto-selects `DesktopUltra` / `DesktopHigh` / `WebStandard` / `WallpaperEco` from real VRAM & runtime host, with live MSAA, bloom, 3D buildings, and preset overrides.
- **Map & Zoom Legibility Overhaul:** Linear HDR road palettes with dark casings across all visual styles (zero blinding white road blowout when zoomed in), unified single-list haloed label engine (`CITY · TEMP` merges, altitude density budgets, repeat spacing, cross-layer city dedup), 5-level satellite mipmaps + 8× anisotropy, bathymetry/hillshade/sun glint, and numeric-height 3D extruded buildings (`0°–55°` orbital tilt).
- **Live Nadir `"VIEW BELOW"` Optical Sensor (All Targets · Alongside 3D Wireframe):** Persisted **`[VIEW | 3D MODEL | BOTH]`** inspector toggle plus a full-width **`VIEW BELOW`** Dossier tab streaming 60 FPS sub-meter aerial orthophotos (**8 open 8–30 cm national providers**: swisstopo CH, PDOK NL, IGN FR, basemap.at AT, PNOA ES, GUGiK PL, GSI JP, USGS US cached on `antax` NVMe; client-direct **Esri World Imagery / Clarity 0.3 m** globally; plus **NASA GIBS VIIRS NRT** daily clouds & automatic **Black Marble** night lights for orbital passes) with optical zoom (`0.5×–16×`), North-Up / Track-Up heading chevron, and nadir crosshair.
- **Curated Real-World 3D Wireframes & Tabbed Engineering Dossiers:** Metre-scale closed-surface blueprints with hidden-line occlusion, silhouette edges, and interactive **`[WIRE | X-RAY | SKINNED]`** modes across flagship nuclear & power sites (**Sizewell B**, **Hinkley Point C**, **Heysham 1 & 2**, **Torness**, **Gravelines**, **Flamanville**, **Chooz B**, **Byron**, **Bruce**, **Zaporizhzhia**, **Palo Verde**, **Kashiwazaki-Kariwa**, **Barakah**), arch/gravity dams, CSP/PV solar, offshore wind + HVDC, carrier hotels vs. hyperscale datacenters, AIS-scaled ships, JWST, and ocean gliders — paired with per-family engineering process schematics and worldwide free grid telemetry (**UK Elexon BMRS**, **Canada IESO**, **EU Energy-Charts `/public_power`**, **UK Carbon Intensity**, **US NRC**).
- **32 Upgraded Airframes + GGX PBR Exterior + 3D Cockpit:** All 32 aircraft wireframes upgraded first, then re-skinned to 3,200–7,000 triangles each with UVs, vertex AO, Cook-Torrance GGX PBR shading, 63 calibrated global airline liveries, procedural single/double-deck/747-hump cabin windows, and HDR aviation lights. Includes 4 dedicated `0.04 m` near-plane 3D cockpit families (`Airliner`, `BizjetGa`, `Fighter`, `Helicopter`), damped Chase Camera presets (`REAR 3/4 | CLOSE | WING | TOP`), true-FOV pitch ladder + Flight Path Marker, Mode-S EHS telemetry (IAS/TAS/Mach/FL Wind/Headwind/OAT/QNH/Autopilot), `adsb.lol/routeset`, and Planespotters attribution.
- **Global Zero-Key News Expansion (`WORLD NEWS` Preset):** 56 free Tier 1 & Tier 2 regional RSS sources aggregated via `/api/news/bundle`, ~180-country + demonyms + 100+ city gazetteer, Jaccard story clustering, 240-item macro-region quotas, zoom-adaptive LOD, symmetrical `ALL LIVE` + `2×6` preset grid, interactive News Desk Filter Ribbon, Priority 4e non-overlapping headline pills, and `M4.5+` seismic filtering.
- **`[F8]` System & Endpoint Health Monitor:** Live top-bar status pill (`SYS OK n/n` / `WARN` / `DOWN`) opening a full-height 4-section drawer with pinned **Active Issues** + one-click copyable secret-redacted **`T3 FIX`** prompts, live `terra-relay` connection/hydration/cache/PMTiles diagnostics, client cache utilization, and a filterable endpoint matrix.
- **Collapsible 44pt Icon Rail & Wallpaper Engine Passive Mode:** Collapse the left Layer Browser to a slim 44pt rail (`[-]`), and run cleanly in Passive wallpaper mode with live callouts, UTC clock badge, and `Esc` modal-first dismissal.

---

## Live Real-World Telemetry Sources

Every live feed displays explicit provenance (`SGP4-LIVE`, `LIVE`, `CACHED`, `RATE-LIM`, `SYNC...`, `OFFLINE`) and is monitored live inside **`[F8] SYS`**:

| Domain | Layer | Live Source | Auth &amp; Cadence |
| :--- | :--- | :--- | :--- |
| **Geography &amp; 3D Cities** | Continents, Vector Streets, 3D Extruded Buildings, Satellite Tiles | Natural Earth 50m/10m + PMTiles / OpenFreeMap MVT (numeric building heights) + NASA GIBS Blue Marble + EOX Sentinel-2 | Embedded / Zero key · 5-mip GPU atlas |
| **Space** | Satellites (9 mission classes), ISS, Tiangong, Hubble | [CelesTrak](https://celestrak.org/) GP/OMM (`stations`, `science`, `military`, `weather`, `gps-ops`, `galileo`, `resource`, `iridium-NEXT`, `visual`) + SGP4/SDP4 60 FPS | Zero key · 2h polite refresh |
| **Space Weather &amp; Deep Space** | Aurora Oval, Kp, Solar Wind, X-Ray, R/S/G Scales, DSN Beams, Launches, NEOs | [NOAA SWPC](https://www.swpc.noaa.gov/), [NASA DSN Now](https://eyes.nasa.gov/dsn/dsn.html), [Launch Library 2](https://thespacedevs.com/llapi), NASA NeoWs | Zero key · Optional `NASA_API_KEY` |
| **Aviation** | Live Civil &amp; Military ADS-B, Mode-S EHS, Routes &amp; Photos | [OpenSky](https://opensky-network.org/) + [ADSB.lol](https://api.adsb.lol/) (`/v2/mil`, `/v2/ladd`, `/0/routeset`) + [HexDB](https://hexdb.io/) + [Planespotters.net](https://www.planespotters.net/) | Zero key · Curved turn prediction &amp; trails |
| **Maritime &amp; Ocean Science** | Commercial/Naval/Fishing AIS, Buoys, DART, Argo &amp; Gliders | [Digitraffic Finland AIS](https://www.digitraffic.fi/en/marine-traffic/), [Open Waters AIS](https://openwaters.io/) WS, NOAA NDBC/DART, [Argovis](https://argovis.colorado.edu/), [IOOS Gliders](https://gliders.ioos.us/) | Zero key · Optional `AISSTREAM` / `ARGOVIS` |
| **Unified Weather &amp; Radar** | Global/Local Doppler Radar, Satellite Clouds/IR, METARs &amp; Consensus Forecast | [RainViewer](https://www.rainviewer.com/), NASA GIBS IMERG/IR, [AWC METAR](https://aviationweather.gov/), [Open-Meteo](https://open-meteo.com/) (ECMWF/GFS/ICON/AQI/Marine), [MET Norway](https://api.met.no/), [Bright Sky DWD](https://brightsky.dev/) | Zero key · Animated Doppler timeline |
| **Energy, Nuclear &amp; Radiation** | 75 Nuclear Stations, 35 Mega Power Plants, Live Grids &amp; Radiation | IAEA PRIS + WRI + [Elexon BMRS UK](https://data.elexon.co.uk/) + [IESO Canada](https://www.ieso.ca/) + [Energy-Charts EU](https://api.energy-charts.info/) + [Safecast CC0](https://safecast.org/) | Zero key · Live regional MW &amp; renew % |
| **Global News &amp; Hazards** | 56 Regional News Feeds, Earthquakes, Volcanoes, Cyclones, Tsunamis, Lightning | BBC/France24/Guardian/UN regional + 30+ continental outlets, USGS Quakes/Volcanoes, NASA EONET, GDACS, NOAA NWS/NHC/NTWC, [Blitzortung](https://www.blitzortung.org/) WS | Zero key · `/api/news/bundle` 1-call sync |
| **Internet, EW &amp; Finance** | Subsea Cables, Tier-1 Datacenters, Outages, GPSJam EW &amp; Macro Markets | [TeleGeography v3](https://www.submarinecablemap.com/), [PeeringDB](https://www.peeringdb.com/), IODA, [GPSJam](https://gpsjam.org/), Frankfurter FX, CoinGecko, US Treasury | Zero key · Optional `FRED` / `CF_RADAR` |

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
# Run in release mode (auto-probes GPU VRAM for DesktopUltra + 4x MSAA)
cargo run --release

# Start directly in another visual style, preset, tilted city view, or relay
cargo run --release -- --theme ultra-orbital --map-style hybrid
cargo run --release -- --theme telemetry --preset orbital --map-style vector
cargo run --release -- --theme mctl-green --preset news
cargo run --release -- --theme crisp-modern --lat 40.7128 --lon -74.006 --altitude-km 3.5 --tilt 40

# Attach natively behind Windows desktop icons (zero extra software needed)
cargo run --release -- --wallpaper --theme mctl-green

# Render a 1920x1080 headless PNG snapshot after waiting for live feeds
cargo run --release -- --theme mctl-green --preset news --render-hud --wait-live-secs 8 --screenshot previews/live.png
```

#### Telemetry

![Telemetry globe with blue survey points and amber tracking markers](previews/telemetry.png)

Press **7** or select **Telemetry** in the visual style picker. The renderer draws an ice-blue point pattern over the existing land mesh. Points follow the map as you pan, rotate and zoom. The pattern is procedural and does not represent measured LiDAR elevations. Amber marks the priority orbit and selected targets. Satellite and hybrid views blend blue-tinted imagery into the surface.

For a quiet live wallpaper on Wayland, use the orbital preset with the clock hidden. Add `--monitor DP-1` to target a specific output.

```bash
terra-mctl --wallpaper --theme telemetry --map-style vector --preset orbital --clock-position hidden --lat 49 --lon 5 --altitude-km 17000
```

### Option 3 — Browser &amp; Wallpaper Engine (WebAssembly)

```powershell
# 1. Build the WebAssembly bundle into web/pkg/
powershell -ExecutionPolicy Bypass -File scripts\build_web.ps1

# 2. (Optional) Start the local CORS telemetry relay so browser builds get 100% of native feeds
cargo run --release --bin terra-relay
```

- **Wallpaper Engine (Web Wallpaper — recommended):** Open *Wallpaper Editor* → *Open Wallpaper* → select `web/project.json`. Live sliders, theme picker, `WORLD NEWS` / `ENERGY` / `FINANCE` presets, layer toggles, and optional API key fields appear directly in Wallpaper Engine's sidebar.
- **Wallpaper Engine (Application Wallpaper):** Select `terra-mctl.exe` with arguments `--borderless --no-hud --theme mctl-green`.

---

## Controls

| Input | Action |
| :--- | :--- |
| `Left Drag` | Inertial 3D globe orbit / 2D map pan / Flight View head look |
| `Scroll Wheel` | Logarithmic zoom from 72,000 km deep space to street-level 3D buildings (or Chase Cam distance) |
| `Q` / `E` or `PageDown` / `PageUp` | Tilt 3D orbital camera (`0°–55°`) for 3D building &amp; horizon inspection (`R` resets tilt / look) |
| `Left Click` | Pick &amp; inspect any Satellite, Aircraft, Ship, Nuclear/Power Site, Datacenter, Cable, Buoy, Quake, News Pin, Weather Station, or EW Hex |
| `C` | Cycle **Orbital → 3D Cockpit View → PBR Chase Cam 3D → Orbital** on selected aircraft |
| `1` – `7` | Switch visual style (**MCTL Phosphor**, **MCTL Amber**, **Matrix**, **Crisp Modern**, **Ultra Orbital**, **Nostromo**, **Telemetry**) |
| `Tab` / `P` | Smoothly morph between **3D 1:1 WGS-84 Globe** and **2D MCTL Projection** |
| `Home` | Reset camera to default view |
| `I` | Lock / unlock live camera tracking onto **ISS (ZARYA)** |
| `Space` | Toggle gentle orbital auto-rotate |
| `H` | Toggle Mission Control HUD |
| `F1` – `F7` | Toggle Space, Aircraft, Ocean/Ships, Internet/EW, Earth/Hazards, CRT Post-FX, Map Style (`Vector`/`Sat`/`Hybrid`) |
| `F8` | Toggle **System, Backend &amp; Endpoint Health Monitor** drawer |
| `Esc` | Close active modal / drawer / Flight View first; exit app only when clear (disabled in `--wallpaper` mode) |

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
- **`v0.2.0-beta.x`** *(Current — **`v0.2.0-beta.3`**)* — Final Beta observatory: hardware-probed platform-tiered 4× MSAA &amp; Kawase bloom, 3D extruded cities &amp; tilted camera, site-specific curated 3D wireframes &amp; schematics, 32 GGX PBR aircraft &amp; `0.04 m` 3D cockpit, 56-feed global `WORLD NEWS`, worldwide zero-key grid/aviation telemetry, and `[F8]` System Health Monitor.
- **`v1.0.0`** — First stable production release.

Automated GitHub Releases for Windows, Linux, macOS (Apple Silicon + Intel), and Web/WASM are triggered when bumping `Cargo.toml` and pushing a matching `v*.*.*` Git tag (verified by CI tests first).

---

## License

MIT — see [LICENSE](LICENSE).
