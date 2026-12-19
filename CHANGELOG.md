# Changelog

All notable changes to **TERRA-MCTL** are documented in this file.

This project adheres to [Semantic Versioning 2.0.0](https://semver.org/spec/v2.0.0.html):
- **`0.1.0-alpha.x`** — Alpha milestone: core 1:1 WGS-84 planetary engine, multi-style GPU shaders, 18+ real-time zero-key feeds, native desktop/wallpaper/WASM support, and local CORS telemetry relay.
- **`0.2.0-beta.x`** — Upcoming Beta milestone: deep aircraft/flight-path details, military & naval intelligence, clickable red markers (EW/conflicts/thermal), geolocated news correlation, country-to-street cartographic labels, expanded fishing/maritime & categorized satellite datasets, and capacity-accurate submarine cable telemetry.
- **`1.0.0`** — First stable production release.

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
