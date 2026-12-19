use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum StyleTheme {
    /// Liam Droog MCTL-inspired classic P31 phosphor green mission control (crisp native DPI)
    MctlGreen = 0,
    /// Vintage NASA P39 amber terminal mission control
    MctlAmber = 1,
    /// Matrix digital rain & emerald data construct
    Matrix = 2,
    /// Ultra-crisp high-DPI modern dark cartography
    CrispModern = 3,
    /// Physically-inspired high-quality orbital Earth with Rayleigh rim & sunlit ocean
    UltraOrbital = 4,
    /// Nostromo / sci-fi technical telemetry blueprint
    NostromoBlueprint = 5,
}

impl StyleTheme {
    pub const ALL: [StyleTheme; 6] = [
        StyleTheme::MctlGreen,
        StyleTheme::MctlAmber,
        StyleTheme::Matrix,
        StyleTheme::CrispModern,
        StyleTheme::UltraOrbital,
        StyleTheme::NostromoBlueprint,
    ];

    pub fn from_index(idx: usize) -> Self {
        Self::ALL[idx % Self::ALL.len()]
    }

    pub fn from_name(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "0" | "mctl" | "mctl-green" | "green" | "phosphor" => Some(Self::MctlGreen),
            "1" | "amber" | "mctl-amber" => Some(Self::MctlAmber),
            "2" | "matrix" => Some(Self::Matrix),
            "3" | "modern" | "crisp" | "crisp-modern" => Some(Self::CrispModern),
            "4" | "orbital" | "ultra" | "ultra-orbital" | "realistic" => Some(Self::UltraOrbital),
            "5" | "nostromo" | "blueprint" | "nostromo-blueprint" => Some(Self::NostromoBlueprint),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::MctlGreen => "MCTL PHOSPHOR",
            Self::MctlAmber => "MCTL AMBER",
            Self::Matrix => "MATRIX CONSTRUCT",
            Self::CrispModern => "CRISP MODERN",
            Self::UltraOrbital => "ULTRA ORBITAL",
            Self::NostromoBlueprint => "NOSTROMO BLUEPRINT",
        }
    }

    pub fn default_crt_enabled(self) -> bool {
        let _ = self;
        false
    }

    pub fn accent_rgb(self) -> [u8; 3] {
        match self {
            Self::MctlGreen => [56, 255, 138],
            Self::MctlAmber => [255, 178, 44],
            Self::Matrix => [0, 255, 90],
            Self::CrispModern => [96, 198, 255],
            Self::UltraOrbital => [120, 200, 255],
            Self::NostromoBlueprint => [64, 232, 232],
        }
    }

    pub fn hud_bg_rgba(self) -> [u8; 4] {
        match self {
            Self::MctlGreen => [4, 14, 10, 220],
            Self::MctlAmber => [18, 10, 3, 220],
            Self::Matrix => [2, 10, 5, 224],
            Self::CrispModern => [11, 15, 22, 224],
            Self::UltraOrbital => [8, 12, 20, 214],
            Self::NostromoBlueprint => [5, 16, 24, 222],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProjectionMode {
    /// True 1:1 WGS-84 3D oblate spheroid globe
    Globe3D,
    /// Classic MCTL 2D Equirectangular tactical mission-control projection
    FlatMctl,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum WeatherHeatmapMode {
    Off = 0,
    Temperature = 1,
    AirQuality = 2,
    WindSpeed = 3,
}

impl WeatherHeatmapMode {
    pub const ALL: [WeatherHeatmapMode; 4] = [
        Self::Off,
        Self::Temperature,
        Self::AirQuality,
        Self::WindSpeed,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "OFF",
            Self::Temperature => "TEMP",
            Self::AirQuality => "AQI",
            Self::WindSpeed => "WIND",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum WeatherBadgeMetric {
    Temp = 0,
    Wind = 1,
    Aqi = 2,
    Precip = 3,
    FogVis = 4,
    Humidity = 5,
}

impl WeatherBadgeMetric {
    pub const ALL: [WeatherBadgeMetric; 6] = [
        Self::Temp,
        Self::Wind,
        Self::Aqi,
        Self::Precip,
        Self::FogVis,
        Self::Humidity,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Temp => "TEMP",
            Self::Wind => "WIND",
            Self::Aqi => "AQI",
            Self::Precip => "RAIN",
            Self::FogVis => "FOG",
            Self::Humidity => "HUM",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LayerPreset {
    AllLive,
    Weather,
    StormWatch,
    Aviation,
    Maritime,
    Defense,
    Orbital,
    Infrastructure,
    Seismic,
    MinimalGeo,
}

impl LayerPreset {
    pub const ALL: [LayerPreset; 10] = [
        LayerPreset::AllLive,
        LayerPreset::Weather,
        LayerPreset::StormWatch,
        LayerPreset::Aviation,
        LayerPreset::Maritime,
        LayerPreset::Defense,
        LayerPreset::Orbital,
        LayerPreset::Infrastructure,
        LayerPreset::Seismic,
        LayerPreset::MinimalGeo,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::AllLive => "ALL LIVE",
            Self::Weather => "WEATHER",
            Self::StormWatch => "STORMS",
            Self::Aviation => "AVIATION",
            Self::Maritime => "MARITIME",
            Self::Defense => "DEFENSE",
            Self::Orbital => "ORBITAL",
            Self::Infrastructure => "INFRA",
            Self::Seismic => "SEISMIC",
            Self::MinimalGeo => "CLEAN",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "0" | "all" | "live" | "all-live" | "all_live" | "alllive" => Some(Self::AllLive),
            "1" | "weather" | "wx" | "meteo" => Some(Self::Weather),
            "2" | "storms" | "storm" | "storm-watch" | "storm_watch" | "stormwatch" => {
                Some(Self::StormWatch)
            }
            "3" | "aviation" | "air" | "flights" | "adsb" => Some(Self::Aviation),
            "4" | "maritime" | "ocean" | "sea" | "marine" | "ships" | "ocean-science"
            | "ocean_science" | "oceanscience" => Some(Self::Maritime),
            "5" | "defense" | "defence" | "military" | "mil" | "osint" => Some(Self::Defense),
            "6" | "orbital" | "space" | "satellites" => Some(Self::Orbital),
            "7" | "infra" | "infrastructure" | "network" | "net" | "cables" => {
                Some(Self::Infrastructure)
            }
            "8" | "seismic" | "quakes" | "hazards" | "volcanoes" => Some(Self::Seismic),
            "9" | "clean" | "minimal" | "minimal-geo" | "minimal_geo" | "minimalgeo" => {
                Some(Self::MinimalGeo)
            }
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LayerConfig {
    // Geography
    pub continents: bool,
    pub coastlines: bool,
    pub borders: bool,
    pub graticule: bool,
    pub day_night: bool,
    pub map_labels: bool,
    pub street_detail: bool,
    // Space
    pub satellites: bool,
    pub sat_stations: bool,
    pub sat_science: bool,
    pub sat_military: bool,
    pub sat_weather: bool,
    pub sat_comms: bool,
    pub sat_gnss: bool,
    pub sat_earth_obs: bool,
    pub orbits: bool,
    pub aurora: bool,
    pub dsn_beams: bool,
    pub launches: bool,
    // Aviation & Maritime
    pub aircraft: bool,
    pub military_aircraft: bool,
    pub ships: bool,
    pub military_ships: bool,
    pub fishing_ships: bool,
    pub shipping_lanes: bool,
    // Ocean Science
    pub ocean_buoys: bool,
    pub dart_tsunami: bool,
    pub argo_floats: bool,
    pub ocean_gliders: bool,
    // Weather & Seismic
    pub earthquakes: bool,
    pub lightning: bool,
    pub severe_weather: bool,
    pub weather_stations: bool,
    pub weather_radar: bool,
    pub weather_clouds: bool,
    pub weather_fog: bool,
    pub weather_wind: bool,
    pub weather_badges: bool,
    // Disasters, Thermal, Conflict & OSINT
    pub disasters: bool,
    pub thermal_firms: bool,
    pub conflicts: bool,
    pub news_events: bool,
    // Internet & Electronic Warfare
    pub submarine_cables: bool,
    pub landing_points: bool,
    pub internet_outages: bool,
    pub gps_jamming: bool,
    // Optional post-FX
    pub crt_fx: bool,
}

impl Default for LayerConfig {
    fn default() -> Self {
        Self {
            continents: true,
            coastlines: true,
            borders: true,
            graticule: true,
            day_night: true,
            map_labels: true,
            street_detail: false,
            satellites: true,
            sat_stations: true,
            sat_science: true,
            sat_military: true,
            sat_weather: true,
            sat_comms: true,
            sat_gnss: true,
            sat_earth_obs: true,
            orbits: true,
            aurora: true,
            dsn_beams: true,
            launches: true,
            aircraft: true,
            military_aircraft: true,
            ships: true,
            military_ships: true,
            fishing_ships: true,
            shipping_lanes: true,
            ocean_buoys: true,
            dart_tsunami: true,
            argo_floats: true,
            ocean_gliders: true,
            earthquakes: true,
            lightning: true,
            severe_weather: true,
            weather_stations: true,
            weather_radar: true,
            weather_clouds: true,
            weather_fog: false,
            weather_wind: true,
            weather_badges: true,
            disasters: true,
            thermal_firms: true,
            conflicts: true,
            news_events: true,
            submarine_cables: true,
            landing_points: true,
            internet_outages: true,
            gps_jamming: true,
            crt_fx: false,
        }
    }
}

impl LayerConfig {
    pub fn apply_preset(&mut self, preset: LayerPreset) {
        let crt = self.crt_fx;
        let street = self.street_detail;
        *self = Self {
            continents: true,
            coastlines: true,
            borders: true,
            graticule: true,
            day_night: true,
            map_labels: true,
            street_detail: street,
            crt_fx: crt,
            satellites: false,
            sat_stations: true,
            sat_science: true,
            sat_military: true,
            sat_weather: true,
            sat_comms: true,
            sat_gnss: true,
            sat_earth_obs: true,
            orbits: false,
            aurora: false,
            dsn_beams: false,
            launches: false,
            aircraft: false,
            military_aircraft: false,
            ships: false,
            military_ships: false,
            fishing_ships: false,
            shipping_lanes: false,
            ocean_buoys: false,
            dart_tsunami: false,
            argo_floats: false,
            ocean_gliders: false,
            earthquakes: false,
            lightning: false,
            severe_weather: false,
            weather_stations: false,
            weather_radar: false,
            weather_clouds: false,
            weather_fog: false,
            weather_wind: false,
            weather_badges: false,
            disasters: false,
            thermal_firms: false,
            conflicts: false,
            news_events: false,
            submarine_cables: false,
            landing_points: false,
            internet_outages: false,
            gps_jamming: false,
        };
        match preset {
            LayerPreset::AllLive => {
                *self = Self {
                    crt_fx: crt,
                    street_detail: street,
                    ..Self::default()
                };
            }
            LayerPreset::Weather => {
                self.weather_radar = true;
                self.weather_clouds = true;
                self.weather_fog = true;
                self.weather_wind = true;
                self.weather_badges = true;
                self.weather_stations = true;
                self.severe_weather = true;
                self.lightning = true;
                self.ocean_buoys = true;
                self.map_labels = true;
            }
            LayerPreset::StormWatch => {
                self.severe_weather = true;
                self.weather_radar = true;
                self.weather_clouds = true;
                self.weather_wind = true;
                self.weather_badges = true;
                self.lightning = true;
                self.disasters = true;
                self.dart_tsunami = true;
                self.ocean_buoys = true;
                self.earthquakes = true;
                self.map_labels = true;
            }
            LayerPreset::Aviation => {
                self.aircraft = true;
                self.military_aircraft = true;
                self.weather_stations = true;
                self.weather_radar = true;
                self.weather_wind = true;
                self.gps_jamming = true;
                self.map_labels = true;
            }
            LayerPreset::Maritime => {
                self.ships = true;
                self.military_ships = true;
                self.fishing_ships = true;
                self.shipping_lanes = true;
                self.ocean_buoys = true;
                self.dart_tsunami = true;
                self.argo_floats = true;
                self.ocean_gliders = true;
                self.weather_wind = true;
                self.weather_radar = true;
                self.map_labels = true;
            }
            LayerPreset::Defense => {
                self.military_aircraft = true;
                self.military_ships = true;
                self.satellites = true;
                self.sat_stations = false;
                self.sat_science = false;
                self.sat_military = true;
                self.sat_weather = false;
                self.sat_comms = false;
                self.sat_gnss = false;
                self.sat_earth_obs = false;
                self.gps_jamming = true;
                self.news_events = true;
                self.conflicts = true;
                self.internet_outages = true;
                self.submarine_cables = true;
                self.map_labels = true;
            }
            LayerPreset::Orbital => {
                self.satellites = true;
                self.orbits = true;
                self.aurora = true;
                self.dsn_beams = true;
                self.launches = true;
            }
            LayerPreset::Infrastructure => {
                self.submarine_cables = true;
                self.landing_points = true;
                self.internet_outages = true;
                self.gps_jamming = true;
                self.shipping_lanes = true;
            }
            LayerPreset::Seismic => {
                self.earthquakes = true;
                self.disasters = true;
                self.dart_tsunami = true;
                self.thermal_firms = true;
                self.map_labels = true;
            }
            LayerPreset::MinimalGeo => {}
        }
    }

    pub fn set_by_name(&mut self, name: &str, enabled: bool) {
        match name {
            "continents" => self.continents = enabled,
            "coastlines" => self.coastlines = enabled,
            "borders" => self.borders = enabled,
            "graticule" => self.graticule = enabled,
            "day_night" => self.day_night = enabled,
            "map_labels" | "labels" => self.map_labels = enabled,
            "street_detail" | "streets" => self.street_detail = enabled,
            "satellites" => self.satellites = enabled,
            "orbits" => self.orbits = enabled,
            "aurora" => self.aurora = enabled,
            "dsn_beams" | "dsn" => self.dsn_beams = enabled,
            "launches" | "rockets" => self.launches = enabled,
            "aircraft" => self.aircraft = enabled,
            "military_aircraft" | "mil_air" => self.military_aircraft = enabled,
            "ships" => self.ships = enabled,
            "military_ships" | "mil_ships" => self.military_ships = enabled,
            "fishing_ships" | "fishing" => self.fishing_ships = enabled,
            "shipping_lanes" => self.shipping_lanes = enabled,
            "ocean_buoys" | "buoys" => self.ocean_buoys = enabled,
            "dart_tsunami" | "dart" => self.dart_tsunami = enabled,
            "argo_floats" | "argo" => self.argo_floats = enabled,
            "ocean_gliders" | "gliders" => self.ocean_gliders = enabled,
            "earthquakes" | "quakes" => self.earthquakes = enabled,
            "lightning" => self.lightning = enabled,
            "severe_weather" | "weather" => self.severe_weather = enabled,
            "weather_stations" | "metar" => self.weather_stations = enabled,
            "weather_radar" | "radar" => self.weather_radar = enabled,
            "weather_clouds" | "clouds" => self.weather_clouds = enabled,
            "weather_fog" | "fog" => self.weather_fog = enabled,
            "weather_wind" | "wind" => self.weather_wind = enabled,
            "weather_badges" | "regional_weather" => self.weather_badges = enabled,
            "disasters" | "eonet" | "gdacs" => self.disasters = enabled,
            "thermal_firms" | "firms" => self.thermal_firms = enabled,
            "conflicts" | "acled" => self.conflicts = enabled,
            "news_events" | "news" => self.news_events = enabled,
            "submarine_cables" | "cables" => self.submarine_cables = enabled,
            "landing_points" | "ixp" => self.landing_points = enabled,
            "internet_outages" | "ioda" => self.internet_outages = enabled,
            "gps_jamming" | "gpsjam" => self.gps_jamming = enabled,
            "crt_fx" | "crt" => self.crt_fx = enabled,
            _ => {}
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    pub theme: StyleTheme,
    pub projection: ProjectionMode,
    pub weather_heatmap: WeatherHeatmapMode,
    pub weather_metric: WeatherBadgeMetric,
    pub layers: LayerConfig,
    pub show_hud: bool,
    pub auto_rotate: bool,
    pub auto_rotate_speed: f32,
    pub crt_intensity: f32,
    pub bloom_strength: f32,
    pub cable_pulse_speed: f32,
    pub wallpaper_mode: bool,
    pub borderless: bool,
    pub fullscreen: bool,
    /// Optional free Open Waters AIS token (anonymous already works!)
    pub openwaters_api_key: Option<String>,
    /// Legacy optional AISStream.io key
    pub aisstream_api_key: Option<String>,
    /// Optional free NASA FIRMS MAP_KEY for orbital VIIRS thermal hotspots
    pub nasa_firms_key: Option<String>,
    /// Optional free ACLED API key + email for geolocated armed conflict data
    pub acled_api_key: Option<String>,
    pub acled_email: Option<String>,
    /// Optional free Argovis API key for expanded robotic ocean float windows
    pub argovis_api_key: Option<String>,
    /// Optional local relay URL (e.g. http://127.0.0.1:8787) for browser/Wallpaper Engine CORS bypass
    pub relay_url: Option<String>,
    /// Optional headless render target path for verification screenshots
    pub screenshot_path: Option<String>,
    pub screenshot_width: u32,
    pub screenshot_height: u32,
    /// When true, render an egui HUD + callouts pass into headless screenshots
    pub render_hud_in_screenshot: bool,
    /// Active preset name tracked for HUD highlight synchronization
    #[serde(skip)]
    pub active_preset: Option<LayerPreset>,
    /// Initial camera focus latitude/longitude/altitude
    pub initial_lat_deg: f64,
    pub initial_lon_deg: f64,
    pub initial_altitude_km: f64,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            theme: StyleTheme::MctlGreen,
            projection: ProjectionMode::Globe3D,
            weather_heatmap: WeatherHeatmapMode::Off,
            weather_metric: WeatherBadgeMetric::Temp,
            layers: LayerConfig::default(),
            show_hud: true,
            auto_rotate: true,
            auto_rotate_speed: 0.035,
            crt_intensity: 0.72,
            bloom_strength: 0.65,
            cable_pulse_speed: 1.0,
            wallpaper_mode: false,
            borderless: false,
            fullscreen: false,
            openwaters_api_key: None,
            aisstream_api_key: None,
            nasa_firms_key: None,
            acled_api_key: None,
            acled_email: None,
            argovis_api_key: None,
            relay_url: None,
            screenshot_path: None,
            screenshot_width: 1920,
            screenshot_height: 1080,
            render_hud_in_screenshot: false,
            active_preset: Some(LayerPreset::AllLive),
            initial_lat_deg: 24.0,
            initial_lon_deg: -18.0,
            initial_altitude_km: 14500.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_ten_presets_apply_cleanly_and_parse_from_names() {
        assert_eq!(LayerPreset::ALL.len(), 10);
        for preset in LayerPreset::ALL {
            let mut cfg = LayerConfig::default();
            cfg.apply_preset(preset);
            assert!(cfg.continents && cfg.coastlines);
            match preset {
                LayerPreset::AllLive => {
                    assert!(cfg.satellites && cfg.aircraft && cfg.ships && cfg.weather_radar);
                }
                LayerPreset::Weather => {
                    assert!(
                        cfg.weather_radar
                            && cfg.weather_clouds
                            && cfg.weather_fog
                            && cfg.weather_wind
                            && cfg.weather_badges
                            && cfg.weather_stations
                            && cfg.severe_weather
                            && cfg.lightning
                            && cfg.ocean_buoys
                    );
                    assert!(
                        !cfg.aircraft
                            && !cfg.ships
                            && !cfg.satellites
                            && !cfg.submarine_cables
                    );
                }
                LayerPreset::StormWatch => {
                    assert!(
                        cfg.severe_weather
                            && cfg.weather_radar
                            && cfg.weather_wind
                            && cfg.lightning
                            && cfg.disasters
                            && cfg.dart_tsunami
                            && cfg.earthquakes
                    );
                }
                LayerPreset::Aviation => {
                    assert!(
                        cfg.aircraft
                            && cfg.military_aircraft
                            && cfg.weather_stations
                            && cfg.weather_radar
                            && cfg.weather_wind
                            && cfg.gps_jamming
                    );
                    assert!(!cfg.ships && !cfg.satellites);
                }
                LayerPreset::Maritime => {
                    assert!(
                        cfg.ships
                            && cfg.military_ships
                            && cfg.fishing_ships
                            && cfg.shipping_lanes
                            && cfg.ocean_buoys
                            && cfg.dart_tsunami
                            && cfg.argo_floats
                            && cfg.ocean_gliders
                            && cfg.weather_wind
                            && cfg.weather_radar
                    );
                    assert!(!cfg.aircraft && !cfg.satellites);
                }
                LayerPreset::Defense => {
                    assert!(
                        cfg.military_aircraft
                            && cfg.military_ships
                            && cfg.satellites
                            && cfg.sat_military
                            && !cfg.sat_comms
                            && !cfg.aircraft
                            && cfg.gps_jamming
                            && cfg.news_events
                            && cfg.conflicts
                            && cfg.internet_outages
                            && cfg.submarine_cables
                    );
                }
                LayerPreset::Orbital => {
                    assert!(cfg.satellites && cfg.orbits && cfg.aurora && cfg.dsn_beams && cfg.launches);
                    assert!(!cfg.aircraft && !cfg.ships);
                }
                LayerPreset::Infrastructure => {
                    assert!(
                        cfg.submarine_cables
                            && cfg.landing_points
                            && cfg.internet_outages
                            && cfg.gps_jamming
                            && cfg.shipping_lanes
                    );
                    assert!(!cfg.satellites && !cfg.aircraft);
                }
                LayerPreset::Seismic => {
                    assert!(cfg.earthquakes && cfg.disasters && cfg.dart_tsunami && cfg.thermal_firms);
                    assert!(!cfg.aircraft && !cfg.ships);
                }
                LayerPreset::MinimalGeo => {
                    assert!(!cfg.satellites && !cfg.aircraft && !cfg.ships && !cfg.weather_radar);
                }
            }
        }
        assert_eq!(LayerPreset::from_name("weather"), Some(LayerPreset::Weather));
        assert_eq!(LayerPreset::from_name("aviation"), Some(LayerPreset::Aviation));
        assert_eq!(LayerPreset::from_name("maritime"), Some(LayerPreset::Maritime));
        assert_eq!(LayerPreset::from_name("ocean"), Some(LayerPreset::Maritime));
        assert_eq!(LayerPreset::from_name("defense"), Some(LayerPreset::Defense));
        assert_eq!(LayerPreset::from_name("seismic"), Some(LayerPreset::Seismic));
        assert_eq!(LayerPreset::from_name("infra"), Some(LayerPreset::Infrastructure));
        assert_eq!(LayerPreset::from_name("clean"), Some(LayerPreset::MinimalGeo));
    }
}
