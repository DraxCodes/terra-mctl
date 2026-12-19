# TERRA-MCTL

**1:1 WGS-84 Real-Time Planetary Telemetry & Multi-Style Visualization Engine** written in **Rust + wgpu**.

Inspired by Liam Droog's [`mctl`](https://github.com/LiamDroog/mctl) mission-control aesthetic, scaled up to a true 1:1 WGS-84 planet with pixel-perfect continents, global submarine fiber-optic internet cables, maritime shipping corridors, live ADS-B aircraft, live AIS vessels, and real-time SGP4 orbital propagation for the ISS and hundreds of satellites.

Runs from one single Rust codebase on:
- **Native Desktop** (Windows DX12/Vulkan, macOS Metal, Linux Vulkan)
- **Native Windows Desktop Wallpaper** (`--wallpaper` attaches directly behind desktop icons via `Progman`/`WorkerW`)
- **Web Browser** (WebAssembly + WebGPU / WebGL2)
- **Wallpaper Engine & Lively Wallpaper** (both native **Application Wallpaper** and full-featured **Web Wallpaper** via `web/project.json` + live `wallpaperPropertyListener` properties)

---

## Live Real-World Data Sources

Every live data layer displays explicit `mctl`-style provenance (`SGP4-LIVE`, `LIVE`, `CACHED`, `SYNC...`):

| Layer | Live Source | Accuracy / Cadence |
|---|---|---|
| **Continents, Coastlines, Borders** | Natural Earth 50m (upgradable to 10m via `scripts/fetch_geo_data.ps1 -HighRes`) | Earcut + adaptive geodesic subdivision hugging the WGS-84 ellipsoid |
| **Satellites & ISS** | [CelesTrak](https://celestrak.org/) GP/OMM (`stations`, `visual`, `weather`, `gps-ops`) | Real **SGP4/SDP4** orbital propagation + TEME→ECEF via exact GMST at 60+ FPS, full orbital arcs & radio visibility footprint |
| **Aircraft (ADS-B)** | [OpenSky Network](https://opensky-network.org/) + [ADSB.lol](https://api.adsb.lol/) | Live global/regional flight positions at real altitude with geodesic dead-reckoning |
| **Ships & Container Vessels (AIS)** | [Digitraffic Finland AIS](https://www.digitraffic.fi/en/marine-traffic/) (free, no key) + optional [AISStream.io](https://aisstream.io/) global WebSocket (free API key) | Live vessel MMSI/SOG/COG with geodesic dead-reckoning + global maritime shipping arteries |
| **Global Internet Infrastructure** | [TeleGeography Submarine Cable Map v3](https://www.submarinecablemap.com/) + 18 Tier-1 IXPs | ~600+ real undersea fiber-optic cable systems & ~1,700 landing stations with animated bi-directional optical data pulses |
| **Day / Night Terminator** | Astronomical solar ephemeris from live UTC | Real-time subsolar point, twilight scattering, and night-side illumination |

---

## Visual Styles (Keys `1` – `6`)

1. **`MCTL PHOSPHOR` (Default)** — Classic P31 green phosphor mission-control CRT with restrained scanlines, aperture grille, and selective phosphor bloom.
2. **`MCTL AMBER`** — Vintage NASA P39 amber terminal CRT.
3. **`MATRIX CONSTRUCT`** — Continents built from anti-aliased vertical data streams over a near-black ocean with glowing emerald optical fiber pulses.
4. **`CRISP MODERN`** — Razor-sharp high-DPI dark-slate cartography with zero CRT distortion.
5. **`ULTRA ORBITAL`** — Physically inspired orbital Earth with Rayleigh atmospheric limb, dual-lobe ocean specular glint, sunset terminator band, and warm nightlights.
6. **`NOSTROMO BLUEPRINT`** — Technical cyan/violet architectural telemetry drafting view.

---

## Keyboard & Mouse Controls

| Input | Action |
|---|---|
| `Left Drag` | Inertial 3D globe orbit / 2D map pan |
| `Scroll Wheel` | Exponential zoom from 70,000 km deep space to coastal detail |
| `Left Click` | Pick & inspect any Satellite, Aircraft, Ship, or IXP/Landing Station |
| `1` – `6` | Switch visual style |
| `Tab` / `P` | Smoothly morph between **3D 1:1 WGS-84 Globe** and **2D MCTL Tactical Projection** |
| `I` | Lock / unlock live camera tracking onto **ISS (ZARYA)** |
| `Space` | Toggle gentle orbital auto-rotate |
| `H` | Toggle Mission Control HUD |
| `F1` – `F6` | Toggle Satellites/Orbits, Aircraft, Ships/Lanes, Subsea Internet, Grid/Borders, CRT Post-FX |
| `Esc` | Exit (disabled in `--wallpaper` mode) |

---

## Running Natively

```powershell
# Interactive standalone app (MCTL Phosphor default)
cargo run --release

# Start directly in another visual style or 2D MCTL projection
cargo run --release -- --theme matrix
cargo run --release -- --theme ultra-orbital
cargo run --release -- --theme crisp-modern --projection flat

# Attach natively behind your Windows desktop icons (zero extra software needed!)
cargo run --release -- --wallpaper --theme mctl-green

# Unlock full global real-time container ships with a free AISStream.io API key
cargo run --release -- --aisstream-key YOUR_FREE_KEY

# Render a crisp 1920x1080 headless verification PNG
cargo run --release -- --theme mctl-green --screenshot previews/mctl.png
```

---

## Browser & Wallpaper Engine Support

### 1. Build WebAssembly Package
```powershell
.\scripts\build_web.ps1
```

### 2. Optional Local CORS Telemetry Relay (Full Browser Feeds)
Some free ADS-B and AIS endpoints do not send browser CORS headers. Run the built-in zero-config local relay so Browser and Wallpaper Engine Web builds get 100% of native feeds with polite caching:

```powershell
cargo run --release --bin terra-relay
```
Then set **Local Relay URL** to `http://127.0.0.1:8787` in Wallpaper Engine properties (or query string).

### 3. Import into Wallpaper Engine
- **Web Wallpaper (Recommended — native live sliders & theme dropdown inside Wallpaper Engine):**
  Open Wallpaper Engine → *Wallpaper Editor* → *Open Wallpaper* → select `web/project.json`.
- **Application Wallpaper (Native DX12/Vulkan binary):**
  Select `target/release/terra-mctl.exe` with arguments `--borderless --no-hud --theme mctl-green`.

### 4. Upgrade to Natural Earth 10m Ultra-High-Resolution Coastlines
```powershell
.\scripts\fetch_geo_data.ps1 -HighRes
cargo build --release
```
