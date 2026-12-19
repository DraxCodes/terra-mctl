# Changelog

All notable changes to **TERRA-MCTL** are documented in this file.

This project adheres to [Semantic Versioning 2.0.0](https://semver.org/spec/v2.0.0.html):
- **`0.1.0-alpha.x`** — Alpha milestone: core 1:1 WGS-84 planetary engine, multi-style GPU shaders, 18+ real-time zero-key feeds, native desktop/wallpaper/WASM support, and local CORS telemetry relay.
- **`0.2.0-beta.x`** — Upcoming Beta milestone: deep aircraft/flight-path details, military & naval intelligence, clickable red markers (EW/conflicts/thermal), geolocated news correlation, country-to-street cartographic labels, expanded fishing/maritime & categorized satellite datasets, and capacity-accurate submarine cable telemetry.
- **`1.0.0`** — First stable production release.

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
