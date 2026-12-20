# World Cams

Use **World Cams → Explore** in the layer browser or **[CAM]** in the bottom bar. The desktop shortcut is `terra-mctl --preset cams`. The layer starts off. Opening it loads catalogue records. Clicking a camera requests its preview. Video always requires an explicit play action.

## Operating the explorer

- Click a numbered cluster to zoom. At close range, a cluster opens its list of views. **Fly to** moves to the chosen camera.
- Search by place, provider, country or category. **Video** shows HLS and YouTube listings. Save views with the star. Favorites appear first, followed by the curated international collection. **Cams Focus** clears other layers.
- Select a tracked aircraft, vessel, buoy, weather observation, launch, infrastructure site, geolocated news story or hazard to see nearby cameras. The inspector shows up to three results. **Near Target** opens up to six candidates. The ranking uses surface distance and category, with a larger radius for a relevant specialty. Distance alone cannot establish line of sight.
- The ISS links to NASA Live. Named research ships use their AIS selection for expedition links. The map has no fixed marker for a moving vessel or orbital camera.
- **Networks** opens publisher directories, including sources that allow public viewing but restrict redistribution. **F8** reports the catalogue request state. A successful catalogue refresh does not guarantee individual playback.

## Platforms

| Surface | Playback |
|---|---|
| Desktop | JPEG previews, external publisher and YouTube links, in-app muted HLS via a system `ffmpeg` on PATH. The decoder limits output to 640×360 at 10 fps and closes on deselection. |
| Browser | JPEG previews, external links, official YouTube player, native HLS or an integrity-pinned hls.js fallback. Embed settings, regional availability, autoplay and browser security policies can still prevent playback. |
| Windows desktop wallpaper | Snapshot locations only. With the layer enabled, the first compatible saved favorite can display a still on screens at least 720 points wide. |
| Wallpaper Engine web | Turn on **Layer: World Cams (snapshot locations)**. Passive pins only. Desktop favorites do not transfer to the web host. |

A relay is optional. Browsers may need a reachable HTTPS relay to read cross-origin catalogues or images. The relay never proxies YouTube, HLS playlists or video segments. A selected still can fall back to the provider if the relay fails. A provider may return a placeholder or an unavailable page. **Fetched** reports client retrieval time. **Captured** uses the supplied observation time when available.

## Coverage and publishing conditions

The static collection in [world_cameras.json](../assets/world_cameras.json) covers all seven continents. It includes volcano observatories, city views, airports, wildlife, railways, ports, research stations and coastal views. Its publication links and video IDs can change. The [YouTube player terms](https://developers.google.com/youtube/terms/required-minimum-functionality), [EarthCam linking policy](https://www.earthcam.com/site/linktous.php) and [SkylineWebcams terms](https://www.skylinewebcams.com/en/terms-of-use.html) govern their respective services.

| Source | How the app uses it |
|---|---|
| [California DOT](https://cwwp2.dot.ca.gov/closed-circuit-television-cameras.html) and [Iowa DOT](https://data.iowadot.gov/) | Current stills and approved HTTPS playlists where listed. Only one selected video plays. |
| [Digitraffic Finland](https://www.digitraffic.fi/en/terms-of-service/) | Fintraffic road weather views, [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/). A station can have several viewing directions. |
| [Québec 511](https://www.donneesquebec.ca/recherche/dataset/camera-de-circulation) | CC BY 4.0 geodata and links to provider video pages. |
| [DriveBC](https://catalogue.data.gov.bc.ca/dataset/bc-highwaycams) | Province of British Columbia, Open Government Licence BC. Partner, stale or inactive cameras retain their publisher link. |
| [GeoNet](https://www.geonet.org.nz/policy) | Volcano images, CC BY 3.0 NZ. Thanks to GeoNet, NHC, Earth Sciences NZ, LINZ, NEMA and MBIE. |
| [Singapore LTA](https://data.gov.sg/datasets/d_6cdb6b405b25aaaacbaf7689bcc6fae0/view) | Traffic Images, [Singapore Open Data Licence](https://developers.data.gov.sg/open-data-licence). |
| [TfL](https://tfl.gov.uk/corporate/terms-and-conditions/transport-data-service), [Hong Kong](https://data.gov.hk/en-data/dataset/hk-td-tis_1-traffic-snapshot-images), [NSW](https://opendata.transport.nsw.gov.au/data/dataset/live-traffic-cameras) | JamCam stills, Transport Department snapshots and Live Traffic Cameras © Transport for NSW. |
| [Euskadi](https://opendata.euskadi.eus/), [Bilbao](https://www.bilbao.eus/opendata/es/catalogo/dato-camaras-trafico), Vitoria-Gasteiz, [Iceland](https://gagnaveita.vegagerdin.is/), [Austin](https://data.austintexas.gov/d/b4k4-adkb) | Traffic and road weather snapshots. Some hosts reject datacentre requests. Desktop also requests the Bilbao catalogue directly. |

### Optional desktop access

Set these environment variables before launching. Keep the keys local. They are never included in the web bundle or sent to the relay.

| Variable | Effect |
|---|---|
| `WINDY_WEBCAMS_API_KEY` | **Networks → Search Windy within 100 km** asks for up to 30 nearby cameras around the map centre. Results expire after nine minutes. [Access](https://api.windy.com/webcams/docs) and [terms](https://account.windy.com/agreements/windy-webcams-api-terms-of-use). |
| `TERRA_511GA_KEY` | [Georgia 511](https://511ga.org/help/endpoint/cameras) camera locations and official view links. |
| `TERRA_511_ALBERTA_KEY` | [Alberta 511](https://511.alberta.ca/help/endpoint/cameras) camera locations and official view links. |

For Norway, Taiwan and New Zealand highways, use the publisher sites in **Networks**. The current build has no registered DATEX or TDX connection. It links to [NZTA](https://www.journeys.nzta.govt.nz/traffic-cameras) because the cached catalogue can outlive an update to the provider's feed. See [NZTA terms](https://nzta.govt.nz/about-us/our-data-and-official-information/use-our-data/terms-of-use).

## Rollout and verification

1. Establish a shared Rust interchange type, stable camera IDs and separate media capabilities.
2. Build agency adapters, curated locations, relay routes, player and target matching in parallel. Keep the layer opt-in.
3. Integrate the explorer with the existing HUD palette. Exercise clustering, telemetry ranking, direct/relay delivery, player cleanup, wallpaper filtering and external fallbacks.
4. Build the native and WASM releases, deploy only the relay service, verify health, sample the catalogue and test selected media.

Run `cargo test --locked` and `cargo test --lib plays_a_live_stream -- --ignored` for the live FFmpeg check. Use `cargo build --release --locked --bins` and `scripts/build_web.ps1` for release outputs. See the [deployment runbook](DEPLOY_AND_OPERATIONS.md) for packaging and verification.
