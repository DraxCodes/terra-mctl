# Changelog

All notable changes to **TERRA-MCTL** are documented in this file.

This project adheres to [Semantic Versioning 2.0.0](https://semver.org/spec/v2.0.0.html):
- **`0.1.0-alpha.x`** — Alpha milestone: core 1:1 WGS-84 planetary engine, multi-style GPU shaders, 18+ real-time zero-key feeds, native desktop/wallpaper/WASM support, and local CORS telemetry relay.
- **`0.2.0-beta.x`** — Upcoming Beta milestone: deep aircraft/flight-path details, military & naval intelligence, clickable red markers (EW/conflicts/thermal), geolocated news correlation, country-to-street cartographic labels, expanded fishing/maritime & categorized satellite datasets, and capacity-accurate submarine cable telemetry.
- **`1.0.0`** — First stable production release.

---

## [0.4.0-beta.6] - 2026-12-23

### Added

- **Telemetry** visual style with map-anchored blue land points, a cobalt atmospheric rim, subdued aurora and amber tracking highlights. Select it with **7**, `--theme telemetry`, the HUD or Wallpaper Engine. Existing style IDs are unchanged.

## [0.4.0-beta.5] - 2026-12-22

### Changed
- **Configurable Passive / Wallpaper Clock Badge Position (`src/config.rs`, `src/hud.rs`, `src/main.rs`)**:
  - Moved the passive/wallpaper `TERRA-MCTL` UTC clock badge default from top-right to **bottom-left** (`ClockBadgePosition::BottomLeft`) so it sits clear of desktop top bars (such as Omarchy's `omarchy-bar`).
  - Added `--clock-position <bottom-left|bottom-right|top-left|top-right|hidden>` (aliases: `lower-left`, `lower-right`, `upper-left`, `upper-right`, `bl`, `br`, `tl`, `tr`, `off`, and `--badge-position`), automatically offsetting bottom-right map attribution when `bottom-right` is chosen.

---

## [0.4.0-beta.4] - 2026-12-21

### Added
- **Native Linux Wayland (`wlr-layer-shell`) Live Wallpaper (`src/wayland_wallpaper.rs`, `src/config.rs`, `src/main.rs`)**:
  - Attaches `--wallpaper` natively to a single Wayland monitor (`--monitor <NAME>`, defaulting to the primary landscape monitor) on `zwlr_layer_shell_v1` `Background` (or `Bottom` via `--wallpaper-layer`) with `exclusive_zone = -1`, `KeyboardInteractivity::None`, and click-through input passthrough.
  - Added zero-polling **Hyprland IPC real-time auto-pause** (`.socket2.sock` + `.socket.sock`) with `--wallpaper-pause <auto|focus|fullscreen|never>`, `--wallpaper-fps <10..120>`, and `--quality <auto|ultra|high|balanced|eco>`: drops frame timers and parks feeds when covered by windows, gaming in fullscreen on any monitor, or DPMS-off (`~0.5%` single-core CPU / `0%` GPU), while resuming in `<5 ms` via `calloop::ping` when the desktop is visible.

### Performance
- **Wallpaper Performance Pass (`src/feeds/mod.rs`, `src/renderer/mod.rs`, `src/quality.rs`, `src/hud.rs`)**:
  - Added race-free `feeds::set_feeds_paused()` coordination using `AtomicBool` + `tokio::sync::Notify` so background HTTP polling loops park with zero CPU/network traffic and live WebSockets (OpenWaters AIS, AISStream, Blitzortung) disconnect cleanly while paused, resuming instantly on desktop reveal.
  - Wired `RenderQuality` `max_entities` and `wind_streamlines` caps into `PlanetRenderer`, throttled SGP4 propagation and heavy 15k+ entity/wind CPU buffer rebuilds to 10 Hz in wallpaper mode while keeping smooth 30 FPS GPU camera uniforms, skipped `egui` entirely when `--no-hud` is set, and preserved native resolution, 4× MSAA, Kawase bloom, and 3D buildings on high-VRAM discrete GPUs (`~9%` single-core CPU at 2560×1440 30 FPS).

---

## [0.4.0-beta.3] - 2026-12-21

### Fixed
- **Linux & Wayland Desktop Support (`src/quality.rs`, `src/lib.rs`, `src/cam_video.rs`)**:
  - Fixed `/sys/class/drm` VRAM probing (`probe_linux_drm_vram_mb`) skipping non-GPU connector entries (such as `card0-DP-*` and `version`) instead of exiting early with `None`, with regression unit tests.
  - Switched the `winit` event loop to `ControlFlow::Wait` with `window.pre_present_notify()` before present to eliminate Wayland inter-vblank CPU busy-spinning while maintaining full monitor refresh rate.
  - Set Wayland `app_id` and X11 `WM_CLASS` to `terra-mctl` so Wayland compositors (Hyprland/Omarchy) identify the window class cleanly, and resolved the Linux-only `dead_code` warning on `DesiredWebView`.

---

## [0.4.0-beta.2] - 2026-12-21

### Added
- **NOAA GFS 0.25° AWS Open Data GRIB2 Global Weather Engine (`src/feeds/gfs_grib.rs`, `src/feeds/weather.rs`, `src/bin/terra_relay.rs`)**:
  - Pure-Rust `grib` byte-range `.idx` fetcher pulling 13 native 0.25° global fields (1.04M points → `360×180` 1.0° grid & GPU texture, including MSLP, CAPE, and 250 hPa jet stream winds) at **zero Open-Meteo API quota**, served as a ~180 KiB gzipped binary wire bundle (`/api/weather/gfs-grid`).
  - Replaced 72/165 static METARs with AviationWeather.gov's single-file bulk global cache (`metars.cache.csv.gz`, ~5,500+ stations) + keyless Environment Canada SWOB-ML, upgraded point consensus to Barnes/OI distance+age+elevation increment blending with `ecmwf_ifs` 9 km HRES + 1–3 km regional HD models (`ukmo_seamless` 2 km UKV, `icon_d2`, `meteofrance_seamless`, `gfs_hrrr`, `jma_seamless`, `gem_seamless`), 15-min precipitation nowcasts, expanded CAMS AQI pollutants, and `/api/weather/iem-radar` NEXRAD proxy.
- **Native Desktop & Web YouTube Iframe Embeds + ISS Live Feeds (`src/cam_video.rs`, `src/cam_ui.rs`)**:
  - Embedded in-window `wry` child WebView (WebView2 on Windows, WKWebView on macOS) with a validated `127.0.0.1` loopback Referer host so YouTube cameras and the 2-feed **ISS Live** switcher (`NASA ISS Live` + `Sen 4K SpaceTV-1`) play directly in-app on Desktop and Web.
- **Enriched ISS Technical Dossier (`src/dossier.rs`, `src/feeds/wave2_enrichment.rs`)**:
  - Added full orbital/engineering specs, live Daylight/Eclipse state, continuous human presence counter, live Launch Library 2 crew manifest (ISS vs Tiangong), docked spacecraft manifest, official NASA ISS Mission Blog RSS + Spaceflight News ISS updates, embedded live video feeds, station schematic, and 14-module USOS/ROS breakdown.
- **Windows App & Taskbar Icon + Web Favicon (`build.rs`, `assets/branding/terra-mctl.ico`, `src/lib.rs`, `web/favicon.png`)**:
  - Embedded multi-resolution `.ico` into Windows `.exe` resources and set `winit` window + Windows taskbar icons at runtime.
- **Live Svalbard & Curated Cameras (`assets/world_cameras.json`)**:
  - Added verified direct live image feeds for Longyearbyen UNIS KHO Sky Cam & All-Sky Aurora, Ny-Ålesund Svalbard, and Hong Kong Observatory.

### Fixed
- **Rail Positioning Accuracy & UK/Global Coverage (`src/feeds/trains.rs`, `src/feeds/mod.rs`, `src/bin/terra_relay.rs`)**:
  - Tightened train dead-reckoning (`<= 15s` full / `<= 35s` damped / `450 m` cap) and pinned coarse 45°-cardinal Amtraker fixes to GPS positions until refined inter-fix bearings are observed so trains never drift across open fields.
  - Wired **UK National Rail (Rail Data Marketplace LDBWS)** for Sheffield (`SHF`) + 17 GB mainline hubs, brought UK TfL live trains and global GTFS-RT feeds into direct mode, and added keyless Spain Renfe, Czechia PID, Switzerland SBB, Helsinki HSL, NYC LIRR/Metro-North, Atlanta MARTA, fixed Denver RTD, and Halifax rail feeds.

---

## [0.2.0-beta.3] - 2026-12-20

### Added
- **Live Nadir `"VIEW BELOW"` Optical Sensor & 8-Country Sub-Meter Aerial Orthophotos (`src/nadir_view.rs`, `src/feeds/satellite_tiles.rs`, `src/bin/terra_relay.rs`)**:
  - Added a live scrolling/rotatable `"VIEW BELOW"` nadir satellite viewport **in addition to** the 3D CAD Wireframe in the Right Target Inspector (persisted **`[VIEW | 3D MODEL | BOTH]`** toggle) and as a full-width **`VIEW BELOW`** tab in the Technical Dossier for **every selectable target** (aircraft, satellites, nuclear/power sites, ships, datacenters, cables, quakes, news, weather stations, etc.).
  - Expanded `terra-relay` NVMe LRU caching (`32 GiB` cap) to **8 live-verified open national sub-meter aerial orthophoto providers** (`swisstopo 10cm`, `PDOK NL 8cm`, `IGN FR 20cm`, `basemap.at 15cm`, `IGN Spain PNOA 25cm`, `GUGiK PL 10cm`, `Japan GSI 20cm`, `USGS NAIP 30cm`) plus **NASA GIBS VIIRS NRT** daily true-color clouds (12h TTL) and **NASA Black Marble** night lights, with strictly client-direct non-cached **Esri World Imagery / Clarity (`z13–z19`, 0.3 m/px)** global fallback.
- **Hardware-Probed Platform-Tiered Quality Engine (`src/quality.rs`)**:
  - Probes real dedicated GPU VRAM via DXGI (Windows), DRM sysfs (Linux), and GPU heuristics so high-VRAM standalone desktops (e.g., 16 GB RX 7800 XT) automatically boot into **`DESKTOP ULTRA`** with **4× MSAA** (up to 4K), 3-level Dual-Filter Kawase bloom, 5-level satellite mipmaps + 8× anisotropy, and 3D extruded buildings.
  - Strict platform isolation: browser (`WebStandard`) and Wallpaper Engine (`WallpaperEco`) budgets never restrict standalone native desktops, and every quality setting is user-tunable live via the `[GFX]` popover.
- **Map Legibility, 4× MSAA, Kawase Bloom & Tilted 3D Buildings**:
  - Calibrated linear HDR road palettes with dark road casings across all 6 themes (eliminating blinding white zoomed-in road washout) and fixed postprocess near-plane/focal-length projection.
  - Added numeric MVT building height parsing (`render_height`, `height`, `building:levels`) and a depth-tested **3D Extruded Building** pipeline paired with a smooth **Tilted Orbital Inspection Camera** (`0°–55°`, `Q`/`E` or `PageUp`/`PageDown`, `R` reset).
  - Upgraded satellite imagery with Robin Hood bounded-probe hashing, 5-level CPU mipmaps + 8× anisotropic filtering, bathymetric relief, dual-wave ocean specular glint, land hillshade, and Rayleigh/Mie dusk limb scattering.
  - Replaced dual overlapping label lists with a **Unified Single-List Cartographic Label Engine** featuring 8-direction dark halos, merged `CITY · TEMP` labels, altitude-tiered budgets, repeat spacing, and cross-layer city deduplication.
- **Curated Real-World 3D Site Wireframes, Skinned CAD Modes & Engineering Dossiers**:
  - Added shared metre-scale closed-surface `ModelGeometry` with hidden-line occlusion, silhouette edges, provenance tags, and interactive **`[WIRE | X-RAY | SKINNED]`** viewport modes.
  - Hand-crafted real-world flagship nuclear & infrastructure blueprints synced to IAEA PRIS / WRI metadata across all 75 nuclear stations and 35 mega power plants — including **Sizewell B** (single white PWR dome, coastal turbine hall, North Sea cooling, zero cooling towers), **Hinkley Point C**, **Heysham 1 & 2**, **Torness**, **Gravelines** (6 inline coastal PWRs), **Flamanville**, **Chooz B**, **Byron**, **Bruce**, **Zaporizhzhia**, **Palo Verde**, **Kashiwazaki-Kariwa**, **Barakah**, arch vs. gravity dams, CSP vs. PV solar, offshore wind + HVDC, carrier hotels vs. hyperscale datacenters, AIS-proportioned ships, JWST, and ocean gliders.
  - Redesigned the Technical Dossier with tabs (`OVERVIEW | 3D BLUEPRINT | SYSTEMS & SCHEMATIC | LIVE & NEWS`), per-family reactor/system engineering schematics, live worldwide zero-key grid telemetry (**UK Elexon BMRS**, **UK Carbon Intensity**, **Canada IESO**, **EU Energy-Charts `/public_power`**, **US NRC**), and a **FlightAware-style Aviation Card** with Mode-S EHS telemetry (IAS, TAS, Mach, FL Wind/Headwind, OAT, QNH, Autopilot modes), `adsb.lol/routeset`, and Planespotters attribution.
- **Two-Stage Aircraft Overhaul — 32 Wireframes, GGX PBR Re-Skin & Dedicated 3D Cockpit**:
  - Upgraded all 32 aircraft wireframes (adding 8 split airframe families: B767, A340, RegionalJetAft, F-22, F/A-18, E-7 Wedgetail, A400M, RQ-4 Global Hawk) with hierarchical ICAO classification.
  - Re-skinned all 32 solid 3D aircraft (3,200–7,000 tris each) with seam-free UVs, baked vertex AO, Cook-Torrance GGX PBR shading, **63 calibrated global airline liveries**, procedural single/double-deck/747-hump cabin windows with twilight glow, recessed fan ducts, titanium exhausts, and HDR nav/strobe/beacon/landing lights.
  - Added a dedicated **`0.04 m` near-plane 4× MSAA 3D Cockpit Interior Pass** across 4 cockpit families (`Airliner`, `BizjetGa`, `Fighter`, `Helicopter`), damped Chase Camera presets (`REAR 3/4 | CLOSE | WING | TOP`), mathematically exact FOV pitch ladder + Flight Path Marker, and decluttered Flight View.
- **Global Zero-Key News Expansion & `WORLD NEWS` Layer Preset**:
  - Integrated 56 free zero-key Tier 1 & Tier 2 regional feeds (BBC/France24/Guardian/UN regional + continental outlets across all 6 inhabited continents) aggregated via `terra-relay` `/api/news/bundle` for instant 1-request Native + WASM parity.
  - Added stable FNV-1a URL IDs, ~180-country + demonyms + 100+ cities hardened gazetteer, Jaccard story clustering, 240-item macro-region quotas, zoom-adaptive LOD, symmetrical `ALL LIVE` + `2×6` preset grid, interactive **News Desk Filter Ribbon**, Priority 4e non-overlapping headline pills, and `M4.5+` seismic filtering.
- **System, Backend & Client Health Monitor (`[F8]`)**:
  - Added top-bar `[SYS]` live status pill and full-height 4-section Health Monitor drawer listing pinned **Active Issues** with one-click copyable secret-redacted **`T3 FIX`** prompts, live `terra-relay` `/api/system/status` hydration/cache/PMTiles metrics, concise client cache utilization, and a filterable endpoint matrix.

---

## [Unreleased — Beta `0.2.0-beta.1` Feature Complete]

### Added
- **Multi-Provider Aggregated Global & Local Weather Engine**:
  - Live global surface weather layer via **Aviation Weather Center** (72 major world airport METAR stations, color-coded by VFR/MVFR/IFR/LIFR flight category).
  - On-demand **Multi-Provider Weather Aggregator** (click any METAR station, or click **`LOCAL WX`** in the top bar / **`AGGREGATE VIEWPOINT WEATHER`** in the left browser) querying and cross-blending:
    - **Open-Meteo Multi-Model Ensemble** (`ECMWF IFS 0.25°`, `NOAA GFS Seamless`, `DWD ICON Seamless` + 5-day daily forecast)
    - **Open-Meteo Air Quality & UV** (US & EU AQI, PM2.5, PM10, UV Index)
    - **Open-Meteo Marine** (significant wave height, wave period, sea surface temperature)
    - **MET Norway Locationforecast 2.0** (Nordic/global high-res model)
    - **Bright Sky / DWD** (German Weather Service local ground station observations across Central Europe)
    - **In-Memory Ground-Truth Blending** with the nearest live **METAR** station (<130 km) and nearest live **NOAA NDBC** ocean buoy (<150 km)
  - Computes weighted consensus temperature, provider spread (`±°C`), confidence score (`%`), vector-averaged wind direction, full per-provider comparison breakdown, and 5-day forecast.
- **Deep Aviation, Live Flight Paths & Military Aircraft Symbology**:
  - Distinct crimson-amber delta-wing tactical markers (`Military Aircraft` layer toggle) sourced from **ADSB.lol `/v2/mil`** merged onto OpenSky live state vectors.
  - Selected aircraft render their live historical breadcrumb trail plus great-circle Origin → Aircraft → Destination route arc (or 25-minute projected geodesic track).
  - On-demand public enrichment via **HexDB** (`aircraft`, `route`, `airport` APIs) combined with an embedded 80+ ICAO airframe specification database (manufacturer, model, role, and public passenger/crew capacity estimates).
- **Maritime Class Differentiation & Static Metadata**:
  - Distinct visual symbology and independent toggles for **Commercial Ships**, **Naval / Military Vessels** (warship hull + tactical radar halo), and **Fishing Vessels** (emerald-lime trawler hull).
  - Live vessel static metadata enrichment via **Digitraffic `/api/ais/v1/vessels`** and **AISStream `ShipStaticData`** (vessel class, ~180 MID flag states, IMO, callsign, length × beam, draught, destination, and navigation status).
- **Expanded Categorized Satellite Catalog**:
  - Expanded **CelesTrak** ingestion across 9 mission groups (`stations`, `science`, `military`, `weather`, `gps-ops`, `galileo`, `resource`, `iridium-NEXT`, `visual`) with color-coded orbital markers and per-category HUD filter chips (`STN`, `SCI`, `MIL`, `WX`, `COM`, `GNSS`, `OBS`).
- **Clickable Red Markers (GPSJam EW Hex Zones)**:
  - Every GPSJam H3 electronic warfare interference hex is now clickable with full H3 index, jamming percentage, EW risk tier, and affected aircraft telemetry in the target inspector.
- **Capacity-Accurate Submarine Fiber-Optic Cable Intelligence**:
  - Enriched TeleGeography submarine cables with verified design capacities (Tbps), fiber pair counts, RFS year, consortium owners, computed geodesic route length (km), and corridor redundancy/fallback peer counts.
  - Optical cable pulse speed, frequency, and luminance now scale directly with cable capacity, and cables are clickable directly on the map or from nearby landing stations.
- **Geolocated World & Military News Correlation**:
  - Live zero-key **BBC World** & **Al Jazeera** RSS dispatches geolocated across a 65+ region geopolitical gazetteer with automatic military/defense/exercise tagging, broadcast diamond markers, clickable inspector with full dispatch summary/link, and alert ticker integration.
- **Progressive Multi-Scale Cartographic Labels**:
  - Non-overlapping country names, Tier-1 megacities, Tier-2 regional cities, and optional zoom-in street/neighborhood names (`< 250 km` altitude via tile-cached **Photon/OSM** reverse geocoder).
- **Relay & Wallpaper Engine Parity**:
  - Extended `terra-relay` with `/api/ships/digitraffic-meta`, `/api/weather/metar`, `/api/news/bbc`, `/api/news/aljazeera`, and `/api/geo/streets`.
  - Updated `web/project.json` and `web/index.html` with all new Beta layer toggles.

---

## [0.1.0-alpha.1] - 2026-12-19

### Added
- **1:1 WGS-84 Oblate Spheroid & 2D MCTL Projection Engine** (`Rust + wgpu 24 + egui`):
  - Seamless 650 ms quintic-eased morph between 3D WGS-84 globe and 2D equirectangular MCTL map (`Tab` / `P`).
  - 6 visual styles (`1`–`6`): **MCTL Phosphor**, **MCTL Amber**, **Matrix Construct**, **Crisp Modern**, **Ultra Orbital**, and **Nostromo Blueprint**.
  - Two-pass HDR rendering with selective luminance bloom, real-time solar terminator, Rayleigh atmospheric limb, volumetric 5-layer polar aurora curtain, and optional calibrated CRT scanlines.
- **18+ Real-Time Planetary, Orbital & Oceanic Telemetry Feeds**:
  - **Space:** CelesTrak GP/OMM with 60 FPS SGP4 propagation (`stations`, `visual`, `weather`, `gps-ops`), NOAA SWPC OVATION Aurora + Kp + Solar Wind + IMF Bz + GOES X-Ray Flares + R/S/G Scales + SWPC Alerts, NASA Deep Space Network Now live Az/El beams, and Launch Library 2 upcoming orbital rocket launches.
  - **Aviation & Maritime:** OpenSky Network + ADSB.lol ADS-B aircraft, Digitraffic Finland AIS, Open Waters AIS live WebSocket, and optional AISStream.io global WebSocket (`--aisstream-key` / `AISSTREAM_API_KEY`).
  - **Ocean Science:** NOAA NDBC meteorological buoys, DART deep-ocean tsunami stations, Argovis autonomous Argo floats, and IOOS underwater ocean gliders.
  - **Earth, Weather, Hazards & EW:** USGS 24h Earthquakes, USGS Elevated Volcanoes, NOAA NWS severe weather polygons, NOAA NHC active tropical cyclones, NOAA NTWC/PTWC tsunami bulletins, NASA EONET, GDACS, Blitzortung real-time lightning WebSocket, TeleGeography submarine fiber-optic cables & Tier-1 IXPs, Georgia Tech IODA internet outages, GPSJam H3 GNSS interference, plus optional NASA FIRMS thermal & ACLED conflict feeds.
- **Mission Control HUD & In-App Configuration**:
  - Categorized layer browser with 6 presets (`ALL LIVE`, `ORBITAL`, `OCEAN`, `STORMS`, `INFRA`, `CLEAN`), feed provenance badges with hover diagnostics, contextual 13-type target inspector, live alert ticker, and in-app **API KEYS & RELAY** configuration drawer.
- **Cross-Platform & Wallpaper Support**:
  - Native Windows DX12 (including `--wallpaper` WorkerW desktop attachment), macOS Metal, Linux Vulkan, Web/WASM (`web/pkg/`), and Wallpaper Engine (`web/project.json` + live property listener).
  - Built-in zero-config local CORS telemetry relay (`terra-relay`) with polite rate-limit caching.
- **Performance Optimizations**:
  - Single per-frame `CameraFrame` projection & ellipsoid-occlusion cache, cached dynamic SGP4 orbit/DSN/NWS GPU line buffers, zero per-frame staging `HashSet` allocations, precomputed landing stations, and generation-scoped background feed lifecycle management.
- **CI/CD & Automated Multi-Platform Releases**:
  - GitHub Actions CI across Windows, Linux, macOS, and WASM plus tag-driven releases (`v*.*.*`).
