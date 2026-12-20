//! Geographically relevant webcam suggestions for the selected telemetry target.

use crate::feeds::events::{DisasterKind, LocationPrecision};
use crate::feeds::satellites::ISS_NORAD_ID;
use crate::feeds::{SelectedTarget, TelemetryState};
use crate::geo_data::GeoDataset;
use crate::geodesy::haversine_km;
use crate::worldcam::Camera;

type Position = (f64, f64);
// Maximum distance in km for a general camera and a matching specialty camera.
type Range = (f64, f64, &'static [&'static str]);

const AVIATION: Range = (6.0, 22.0, &["airport", "aviation", "airfield", "runway"]);
const COAST: Range = (
    5.0,
    25.0,
    &[
        "harbor",
        "harbour",
        "port",
        "marina",
        "coast",
        "beach",
        "maritime",
        "ocean",
        "waterfront",
        "surf",
    ],
);
const OCEAN: Range = (2.0, 18.0, COAST.2);
const WEATHER: Range = (18.0, 40.0, &["weather", "sky", "panorama"]);
const HAZARD: Range = (22.0, 40.0, &["hazard", "weather", "panorama"]);
const VOLCANO: Range = (12.0, 50.0, &["volcano", "volcanic", "hazard"]);
const LAUNCH: Range = (8.0, 28.0, &["space", "spaceport", "launch", "rocket"]);
const LOCAL: Range = (10.0, 10.0, &[]);
const CITY: Range = (20.0, 20.0, &[]);

/// Returns up to six camera indices in relevance order, with surface distances in km.
pub fn nearby(
    telemetry: &TelemetryState,
    geo: &GeoDataset,
    cameras: &[Camera],
) -> Vec<(usize, f64)> {
    selection_position(telemetry, geo)
        .map(|(position, range)| ranked_cameras(position, range, cameras))
        .unwrap_or_default()
}

/// Returns an official live feed page associated with the selected object.
pub fn special(telemetry: &TelemetryState) -> Option<(&'static str, &'static str)> {
    match telemetry.selected.as_ref()? {
        SelectedTarget::Satellite(ISS_NORAD_ID) => {
            Some(("NASA Live", "https://www.nasa.gov/live/"))
        }
        SelectedTarget::Ship(id) => vessel_feed(&telemetry.ships.get(id)?.name),
        _ => None,
    }
}

fn vessel_feed(name: &str) -> Option<(&'static str, &'static str)> {
    match name.trim().to_ascii_uppercase().as_str() {
        "NUYINA" | "RSV NUYINA" => Some((
            "RSV Nuyina webcam",
            "https://www.antarctica.gov.au/antarctic-operations/webcams/rsv-nuyina/",
        )),
        "SIR DAVID ATTENBOROUGH" | "RRS SIR DAVID ATTENBOROUGH" | "SIR DAVID ATTENBOROU" => Some((
            "British Antarctic Survey webcams",
            "https://www.bas.ac.uk/data/our-data/images/webcams/",
        )),
        "OKEANOS EXPLORER" | "NOAAS OKEANOS EXPLORER" => {
            Some(("NOAA expedition", "https://oceanexplorer.noaa.gov/"))
        }
        "E/V NAUTILUS" | "EV NAUTILUS" => Some(("Nautilus Live", "https://nautiluslive.org/")),
        _ => None,
    }
}

fn selection_position(telemetry: &TelemetryState, geo: &GeoDataset) -> Option<(Position, Range)> {
    use SelectedTarget::*;

    match telemetry.selected.as_ref()? {
        Station(idx) => geo
            .landing_stations
            .get(*idx)
            .map(|s| ((s.lat, s.lon), if s.is_ixp { LOCAL } else { COAST })),
        SubmarineCable(idx) => geo
            .cables
            .get(*idx)
            .map(|s| ((s.anchor_lat, s.anchor_lon), COAST)),
        Buoy(id) => telemetry
            .buoys
            .iter()
            .find(|s| &s.id == id)
            .map(|s| ((s.lat_deg, s.lon_deg), OCEAN)),
        ArgoFloat(id) => telemetry
            .argo_floats
            .iter()
            .find(|s| &s.id == id)
            .map(|s| ((s.lat_deg, s.lon_deg), OCEAN)),
        Glider(id) => telemetry
            .gliders
            .iter()
            .find(|s| &s.id == id)
            .map(|s| ((s.lat_deg, s.lon_deg), OCEAN)),
        Earthquake(id) => telemetry
            .earthquakes
            .iter()
            .find(|s| &s.id == id)
            .map(|s| ((s.lat_deg, s.lon_deg), HAZARD)),
        WeatherWarning(id) => telemetry
            .weather_warnings
            .iter()
            .find(|s| &s.id == id)
            .map(|s| ((s.lat_deg, s.lon_deg), WEATHER)),
        WeatherStation(id) => telemetry
            .weather_stations
            .iter()
            .find(|s| &s.icao_id == id)
            .map(|s| ((s.lat_deg, s.lon_deg), (12.0, 25.0, AVIATION.2))),
        GpsJam(id) => telemetry
            .gps_jam_zones
            .iter()
            .find(|s| &s.hex_id == id)
            .map(|s| ((s.lat_deg, s.lon_deg), LOCAL)),
        DsnDish(id) => telemetry
            .dsn_links
            .iter()
            .find(|s| &s.dish_name == id)
            .map(|s| ((s.station_lat, s.station_lon), LOCAL)),
        OrbitalLaunch(id) => telemetry
            .launches
            .iter()
            .find(|s| &s.id == id)
            .map(|s| ((s.lat_deg, s.lon_deg), LAUNCH)),
        PowerPlant(id) => telemetry
            .power_plants
            .iter()
            .find(|s| &s.id == id)
            .map(|s| ((s.lat_deg, s.lon_deg), LOCAL)),
        RadiationSensor(id) => telemetry
            .radiation_sensors
            .iter()
            .find(|s| &s.id == id)
            .map(|s| ((s.lat_deg, s.lon_deg), LOCAL)),
        FinancialHub(id) => telemetry
            .financial_hubs
            .iter()
            .find(|s| &s.id == id)
            .map(|s| ((s.lat_deg, s.lon_deg), CITY)),
        Datacenter(id) => telemetry
            .datacenters
            .iter()
            .find(|s| &s.id == id)
            .map(|s| ((s.lat_deg, s.lon_deg), LOCAL)),
        Aircraft(id) => telemetry
            .aircraft
            .iter()
            .find(|s| &s.icao24 == id)
            .map(|s| ((s.lat_deg, s.lon_deg), AVIATION)),
        Ship(id) => telemetry
            .ships
            .get(id)
            .map(|s| ((s.lat_deg, s.lon_deg), COAST)),
        Train(id) => telemetry
            .trains
            .iter()
            .find(|t| &t.id == id)
            .map(|t| ((t.lat_deg, t.lon_deg), LOCAL)),
        RailStatus(id) => telemetry
            .rail_statuses
            .iter()
            .find(|r| &r.id == id)
            .map(|r| ((r.lat_deg, r.lon_deg), CITY)),
        WeatherBalloon(id) => telemetry
            .weather_balloons
            .iter()
            .find(|b| &b.id == id)
            .map(|b| ((b.lat_deg, b.lon_deg), AVIATION)),
        AirportDelay(iata) => telemetry
            .airport_delays
            .iter()
            .find(|d| &d.iata == iata)
            .map(|d| ((d.lat_deg, d.lon_deg), AVIATION)),
        TideGauge(code) => telemetry
            .tide_gauges
            .iter()
            .find(|t| &t.code == code)
            .map(|t| ((t.lat_deg, t.lon_deg), COAST)),
        Chokepoint(id) => telemetry
            .chokepoints
            .iter()
            .find(|c| &c.id == id)
            .map(|c| ((c.lat_deg, c.lon_deg), COAST)),
        RiverFlood(id) => telemetry
            .river_floods
            .iter()
            .find(|f| &f.id == id)
            .map(|f| ((f.lat_deg, f.lon_deg), HAZARD)),
        GridNode(id) => telemetry
            .grid_nodes
            .iter()
            .find(|n| &n.id == id)
            .map(|n| ((n.lat_deg, n.lon_deg), LOCAL)),
        DeepSpaceEvent(id) => telemetry
            .deep_space_events
            .iter()
            .find(|e| &e.id == id)
            .map(|e| ((e.lat_deg, e.lon_deg), CITY)),
        Humanitarian(id) => telemetry
            .humanitarian_alerts
            .iter()
            .find(|h| &h.id == id)
            .map(|h| ((h.lat_deg, h.lon_deg), HAZARD)),
        GroundActivity(id) => telemetry
            .ground_activities
            .iter()
            .find(|a| &a.id == id)
            .map(|a| ((a.lat_deg, a.lon_deg), LOCAL)),
        BioSighting(id) => telemetry
            .bio_sightings
            .iter()
            .find(|b| &b.id == id)
            .filter(|b| !b.obscured)
            .map(|b| ((b.lat_deg, b.lon_deg), LOCAL)),
        WeatherPoint => telemetry
            .selected_weather
            .as_ref()
            .map(|s| ((s.lat_deg, s.lon_deg), WEATHER)),
        GlobalEvent(id) => telemetry
            .global_events
            .iter()
            .find(|s| &s.id == id)
            .map(|s| {
                let range = match s.category {
                    DisasterKind::Volcano => VOLCANO,
                    DisasterKind::Iceberg | DisasterKind::Tsunami => OCEAN,
                    DisasterKind::Cyclone | DisasterKind::SevereStorm | DisasterKind::Flood => {
                        WEATHER
                    }
                    _ => HAZARD,
                };
                ((s.lat_deg, s.lon_deg), range)
            }),
        NewsItem(id) => {
            let item = telemetry.news_items.iter().find(|s| &s.id == id)?;
            let range = match item.location_precision {
                LocationPrecision::Street | LocationPrecision::Landmark => (5.0, 5.0, &[][..]),
                LocationPrecision::City => CITY,
                LocationPrecision::Region | LocationPrecision::Country => return None,
            };
            Some(((item.lat_deg, item.lon_deg), range))
        }
        // Orbital subpoints and outage centroids don't locate an observable subject.
        Satellite(_) | NearEarthObject(_) | InternetOutage(_) => None,
    }
}

fn ranked_cameras((lat, lon): Position, range: Range, cameras: &[Camera]) -> Vec<(usize, f64)> {
    if !(-90.0..=90.0).contains(&lat) || !(-180.0..=180.0).contains(&lon) {
        return Vec::new();
    }

    let mut matches = Vec::new();
    for (index, camera) in cameras.iter().enumerate() {
        // Cheap latitude bound before URL validation or spherical distance on a dense catalogue.
        if (lat - camera.lat).abs() * 110.0 > range.1 {
            continue;
        }
        let distance = haversine_km(lat, lon, camera.lat, camera.lon);
        if distance > range.1 || !camera.valid() {
            continue;
        }
        let preferred = camera
            .category
            .split(|c: char| !c.is_ascii_alphanumeric())
            .any(|word| {
                range
                    .2
                    .iter()
                    .any(|category| word.eq_ignore_ascii_case(category))
            });
        if preferred || distance <= range.0 {
            // A specialty camera can outrank a closer general view without dominating distance.
            let score = if preferred { distance * 0.55 } else { distance };
            matches.push((index, distance, score));
        }
    }

    matches.sort_unstable_by(|a, b| {
        a.2.total_cmp(&b.2)
            .then_with(|| a.1.total_cmp(&b.1))
            .then_with(|| a.0.cmp(&b.0))
    });
    matches
        .into_iter()
        .take(6)
        .map(|(index, km, _)| (index, km))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn camera(lon: f64, category: &str) -> Camera {
        Camera {
            id: format!("{category}-{lon}"),
            name: category.into(),
            provider: "Test".into(),
            page: "https://example.test/camera".into(),
            category: category.into(),
            lon,
            ..Camera::default()
        }
    }

    #[test]
    fn ranks_specialty_views_and_keeps_real_distance() {
        let cameras = [
            camera(0.035, "city"),
            camera(0.050, "Airport / Runway"),
            camera(0.080, "city"),
            camera(0.300, "airport"),
        ];
        let matches = ranked_cameras((0.0, 0.0), AVIATION, &cameras);
        assert_eq!(
            matches.iter().map(|entry| entry.0).collect::<Vec<_>>(),
            [1, 0]
        );
        assert!((matches[0].1 - 5.566).abs() < 0.01);
    }

    #[test]
    fn matches_across_antimeridian_and_skips_unusable_cameras() {
        let cameras = [
            camera(-179.96, "harbour"),
            camera(-179.96, "city"),
            Camera {
                page: String::new(),
                ..camera(179.99, "port")
            },
            camera(f64::NAN, "port"),
        ];
        let matches = ranked_cameras((0.0, 179.99), OCEAN, &cameras);
        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0].0, 0);
        assert!((matches[0].1 - 5.566).abs() < 0.01);
        assert!(ranked_cameras((f64::NAN, 0.0), OCEAN, &cameras).is_empty());
    }

    #[test]
    fn limits_results_and_breaks_ties_by_catalog_order() {
        let cameras = (0..8).map(|_| camera(0.0, "city")).collect::<Vec<_>>();
        assert_eq!(
            ranked_cameras((0.0, 0.0), CITY, &cameras),
            (0..6).map(|i| (i, 0.0)).collect::<Vec<_>>()
        );
    }

    #[test]
    fn ship_cameras_do_not_match_by_substring() {
        assert!(vessel_feed(" RSV Nuyina ").is_some());
        assert!(vessel_feed("NAUTILUS").is_none());
        assert!(vessel_feed("NUYINA II").is_none());
    }

    #[test]
    fn uses_nasa_live_only_for_iss() {
        let mut telemetry = TelemetryState::new();
        telemetry.selected = Some(SelectedTarget::Satellite(ISS_NORAD_ID));
        assert_eq!(
            special(&telemetry),
            Some(("NASA Live", "https://www.nasa.gov/live/"))
        );
        telemetry.selected = Some(SelectedTarget::Satellite(ISS_NORAD_ID + 1));
        assert_eq!(special(&telemetry), None);
    }
}
