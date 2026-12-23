use serde::{Deserialize, Serialize};

use crate::quality::{QualityOverrides, QualityPreset};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum HudMode {
    /// Full interactive desktop/web Mission Control interface
    #[default]
    Interactive,
    /// Passive wallpaper mode: keeps map labels, clock, attribution & optional slim ticker with zero interactive chrome
    Passive,
}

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
    /// Geodetic point cloud with amber tracking cues.
    Telemetry = 6,
}

impl StyleTheme {
    pub const ALL: [StyleTheme; 7] = [
        StyleTheme::MctlGreen,
        StyleTheme::MctlAmber,
        StyleTheme::Matrix,
        StyleTheme::CrispModern,
        StyleTheme::UltraOrbital,
        StyleTheme::NostromoBlueprint,
        StyleTheme::Telemetry,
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
            "6" | "telemetry" => Some(Self::Telemetry),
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
            Self::Telemetry => "TELEMETRY",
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
            Self::Telemetry => [114, 199, 255],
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
            Self::Telemetry => [6, 13, 24, 235],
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum MapStyle {
    /// Crisp theme-harmonized vector cartography
    #[default]
    Vector,
    /// Photorealistic satellite imagery (NASA GIBS Blue Marble + EOX Sentinel-2 Cloudless + open ortho)
    Satellite,
    /// Photorealistic satellite imagery + glowing vector runways, roads, borders & labels
    Hybrid,
}

impl MapStyle {
    pub const ALL: [MapStyle; 3] = [Self::Vector, Self::Satellite, Self::Hybrid];

    pub fn label(self) -> &'static str {
        match self {
            Self::Vector => "VECTOR",
            Self::Satellite => "SATELLITE",
            Self::Hybrid => "HYBRID",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Vector => Self::Hybrid,
            Self::Hybrid => Self::Satellite,
            Self::Satellite => Self::Vector,
        }
    }

    pub fn uses_satellite(self) -> bool {
        matches!(self, Self::Satellite | Self::Hybrid)
    }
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
    Rail,
    Defense,
    Orbital,
    Energy,
    Finance,
    Infrastructure,
    Seismic,
    Biosphere,
    MinimalGeo,
    News,
}

impl LayerPreset {
    pub const ALL: [LayerPreset; 15] = [
        LayerPreset::AllLive,
        LayerPreset::Weather,
        LayerPreset::StormWatch,
        LayerPreset::Aviation,
        LayerPreset::Maritime,
        LayerPreset::Rail,
        LayerPreset::Defense,
        LayerPreset::Orbital,
        LayerPreset::Energy,
        LayerPreset::Finance,
        LayerPreset::Infrastructure,
        LayerPreset::Seismic,
        LayerPreset::Biosphere,
        LayerPreset::MinimalGeo,
        LayerPreset::News,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::AllLive => "ALL LIVE",
            Self::Weather => "WEATHER",
            Self::StormWatch => "STORMS",
            Self::Aviation => "AVIATION",
            Self::Maritime => "MARITIME",
            Self::Rail => "RAIL",
            Self::Defense => "DEFENSE",
            Self::Orbital => "ORBITAL",
            Self::Energy => "ENERGY",
            Self::Finance => "FINANCE",
            Self::Infrastructure => "INFRA",
            Self::Seismic => "SEISMIC",
            Self::Biosphere => "BIOSPHERE",
            Self::MinimalGeo => "CLEAN",
            Self::News => "WORLD NEWS",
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
            "7" | "energy" | "power" | "nuclear" | "grid" | "utilities" => Some(Self::Energy),
            "8" | "finance" | "money" | "markets" | "macro" | "trade" => Some(Self::Finance),
            "9" | "infra" | "infrastructure" | "network" | "net" | "cables" => {
                Some(Self::Infrastructure)
            }
            "10" | "seismic" | "quakes" | "hazards" | "volcanoes" => Some(Self::Seismic),
            "11" | "clean" | "minimal" | "minimal-geo" | "minimal_geo" | "minimalgeo" => {
                Some(Self::MinimalGeo)
            }
            "12" | "news" | "world-news" | "world_news" | "briefing" | "press" => Some(Self::News),
            "13" | "rail" | "trains" | "transit" | "railway" | "railways" => Some(Self::Rail),
            "14" | "biosphere" | "bio" | "nature" | "biodiversity" | "earth" => Some(Self::Biosphere),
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
    pub near_earth_objects: bool,
    // Aviation, Rail & Maritime
    pub aircraft: bool,
    pub military_aircraft: bool,
    #[serde(default = "default_true")]
    pub weather_balloons: bool,
    #[serde(default = "default_true")]
    pub airport_delays: bool,
    #[serde(default = "default_true")]
    pub railways: bool,
    #[serde(default = "default_true")]
    pub trains: bool,
    pub ships: bool,
    pub military_ships: bool,
    pub fishing_ships: bool,
    pub shipping_lanes: bool,
    #[serde(default = "default_true")]
    pub chokepoints: bool,
    // Ocean Science
    pub ocean_buoys: bool,
    pub dart_tsunami: bool,
    #[serde(default = "default_true")]
    pub tide_gauges: bool,
    pub argo_floats: bool,
    pub ocean_gliders: bool,
    #[serde(default = "default_true")]
    pub river_floods: bool,
    // Weather & Seismic
    pub earthquakes: bool,
    /// Minimum earthquake magnitude filter (0.0 = all quakes; News preset uses 4.5 for major events)
    #[serde(default)]
    pub quake_min_mag: f32,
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
    pub datacenters: bool,
    pub internet_outages: bool,
    pub gps_jamming: bool,
    // Power, Energy, Radiation & Global Finance
    pub nuclear_reactors: bool,
    pub power_plants: bool,
    pub radiation_monitors: bool,
    pub financial_hubs: bool,
    pub air_quality_stations: bool,
    // Extended Live Research Layers (Phases 5–8)
    #[serde(default = "default_true")]
    pub grid_monitors: bool,
    #[serde(default = "default_true")]
    pub deep_space_events: bool,
    #[serde(default = "default_true")]
    pub humanitarian_events: bool,
    #[serde(default)]
    pub ground_mobility: bool,
    #[serde(default)]
    pub biodiversity: bool,
    // Wave 2 Layers (Phases 11–16: RF/Ionosphere, Frontier Space, Deep Earth, Population & Cyber OSINT)
    #[serde(default)]
    pub wspr_rf: bool,
    #[serde(default = "default_true")]
    pub orbital_decay: bool,
    #[serde(default = "default_true")]
    pub meteor_streaks: bool,
    #[serde(default = "default_true")]
    pub neutrinos_grb: bool,
    #[serde(default = "default_true")]
    pub geomag_geothermal: bool,
    #[serde(default = "default_true")]
    pub icebergs_floods: bool,
    #[serde(default)]
    pub population_density: bool,
    #[serde(default = "default_true")]
    pub cyber_osint: bool,
    #[serde(default = "default_true")]
    pub sigmets_tfr: bool,
    // Optional post-FX
    pub crt_fx: bool,
}

fn default_true() -> bool {
    true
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
            street_detail: true,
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
            near_earth_objects: true,
            aircraft: true,
            military_aircraft: true,
            weather_balloons: true,
            airport_delays: true,
            railways: true,
            trains: true,
            ships: true,
            military_ships: true,
            fishing_ships: true,
            shipping_lanes: true,
            chokepoints: true,
            ocean_buoys: true,
            dart_tsunami: true,
            tide_gauges: true,
            argo_floats: true,
            ocean_gliders: true,
            river_floods: true,
            earthquakes: true,
            quake_min_mag: 0.0,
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
            datacenters: true,
            internet_outages: true,
            gps_jamming: true,
            nuclear_reactors: true,
            power_plants: true,
            radiation_monitors: true,
            financial_hubs: true,
            air_quality_stations: true,
            grid_monitors: true,
            deep_space_events: true,
            humanitarian_events: true,
            ground_mobility: false,
            biodiversity: false,
            wspr_rf: false,
            orbital_decay: true,
            meteor_streaks: true,
            neutrinos_grb: true,
            geomag_geothermal: true,
            icebergs_floods: true,
            population_density: false,
            cyber_osint: true,
            sigmets_tfr: true,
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
            near_earth_objects: false,
            aircraft: false,
            military_aircraft: false,
            weather_balloons: false,
            airport_delays: false,
            railways: false,
            trains: false,
            ships: false,
            military_ships: false,
            fishing_ships: false,
            shipping_lanes: false,
            chokepoints: false,
            ocean_buoys: false,
            dart_tsunami: false,
            tide_gauges: false,
            argo_floats: false,
            ocean_gliders: false,
            river_floods: false,
            earthquakes: false,
            quake_min_mag: 0.0,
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
            datacenters: false,
            internet_outages: false,
            gps_jamming: false,
            nuclear_reactors: false,
            power_plants: false,
            radiation_monitors: false,
            financial_hubs: false,
            air_quality_stations: false,
            grid_monitors: false,
            deep_space_events: false,
            humanitarian_events: false,
            ground_mobility: false,
            biodiversity: false,
            wspr_rf: false,
            orbital_decay: false,
            meteor_streaks: false,
            neutrinos_grb: false,
            geomag_geothermal: false,
            icebergs_floods: false,
            population_density: false,
            cyber_osint: false,
            sigmets_tfr: false,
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
                self.weather_balloons = true;
                self.river_floods = true;
                self.air_quality_stations = true;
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
                self.tide_gauges = true;
                self.river_floods = true;
                self.ocean_buoys = true;
                self.earthquakes = true;
                self.map_labels = true;
            }
            LayerPreset::Aviation => {
                self.aircraft = true;
                self.military_aircraft = true;
                self.weather_balloons = true;
                self.airport_delays = true;
                self.sigmets_tfr = true;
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
                self.chokepoints = true;
                self.ocean_buoys = true;
                self.dart_tsunami = true;
                self.tide_gauges = true;
                self.argo_floats = true;
                self.ocean_gliders = true;
                self.weather_wind = true;
                self.weather_radar = true;
                self.map_labels = true;
            }
            LayerPreset::Rail => {
                self.railways = true;
                self.trains = true;
                self.ground_mobility = true;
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
                self.sigmets_tfr = true;
                self.cyber_osint = true;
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
                self.near_earth_objects = true;
                self.deep_space_events = true;
                self.weather_balloons = true;
                self.wspr_rf = true;
                self.orbital_decay = true;
                self.meteor_streaks = true;
                self.neutrinos_grb = true;
                self.geomag_geothermal = true;
            }
            LayerPreset::Energy => {
                self.nuclear_reactors = true;
                self.power_plants = true;
                self.radiation_monitors = true;
                self.grid_monitors = true;
                self.weather_wind = true;
                self.map_labels = true;
            }
            LayerPreset::Finance => {
                self.financial_hubs = true;
                self.shipping_lanes = true;
                self.chokepoints = true;
                self.submarine_cables = true;
                self.datacenters = true;
                self.map_labels = true;
            }
            LayerPreset::Infrastructure => {
                self.submarine_cables = true;
                self.landing_points = true;
                self.datacenters = true;
                self.internet_outages = true;
                self.gps_jamming = true;
                self.shipping_lanes = true;
                self.railways = true;
                self.trains = true;
                self.grid_monitors = true;
                self.nuclear_reactors = true;
                self.power_plants = true;
            }
            LayerPreset::Seismic => {
                self.earthquakes = true;
                self.disasters = true;
                self.dart_tsunami = true;
                self.tide_gauges = true;
                self.river_floods = true;
                self.geomag_geothermal = true;
                self.icebergs_floods = true;
                self.thermal_firms = true;
                self.radiation_monitors = true;
                self.map_labels = true;
            }
            LayerPreset::Biosphere => {
                self.biodiversity = true;
                self.river_floods = true;
                self.icebergs_floods = true;
                self.population_density = true;
                self.tide_gauges = true;
                self.air_quality_stations = true;
                self.humanitarian_events = true;
                self.map_labels = true;
            }
            LayerPreset::MinimalGeo => {}
            LayerPreset::News => {
                self.news_events = true;
                self.disasters = true;
                self.humanitarian_events = true;
                self.earthquakes = true;
                self.quake_min_mag = 4.5;
                self.conflicts = true;
                self.internet_outages = true;
                self.map_labels = true;
            }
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
            "weather_balloons" | "sondehub" | "balloons" => self.weather_balloons = enabled,
            "airport_delays" | "faa" | "nas" => self.airport_delays = enabled,
            "railways" | "rail" | "tracks" => self.railways = enabled,
            "trains" | "transit" => self.trains = enabled,
            "ships" => self.ships = enabled,
            "military_ships" | "mil_ships" => self.military_ships = enabled,
            "fishing_ships" | "fishing" => self.fishing_ships = enabled,
            "shipping_lanes" => self.shipping_lanes = enabled,
            "chokepoints" | "portwatch" => self.chokepoints = enabled,
            "ocean_buoys" | "buoys" => self.ocean_buoys = enabled,
            "dart_tsunami" | "dart" => self.dart_tsunami = enabled,
            "tide_gauges" | "ioc" | "sealevel" => self.tide_gauges = enabled,
            "argo_floats" | "argo" => self.argo_floats = enabled,
            "ocean_gliders" | "gliders" => self.ocean_gliders = enabled,
            "river_floods" | "floods" => self.river_floods = enabled,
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
            "datacenters" | "peeringdb" => self.datacenters = enabled,
            "internet_outages" | "ioda" => self.internet_outages = enabled,
            "gps_jamming" | "gpsjam" => self.gps_jamming = enabled,
            "nuclear_reactors" | "nuclear" => self.nuclear_reactors = enabled,
            "power_plants" | "energy" | "power" => self.power_plants = enabled,
            "radiation_monitors" | "radiation" | "safecast" => self.radiation_monitors = enabled,
            "financial_hubs" | "finance" | "markets" => self.financial_hubs = enabled,
            "air_quality_stations" | "openaq" => self.air_quality_stations = enabled,
            "near_earth_objects" | "neos" | "asteroids" => self.near_earth_objects = enabled,
            "grid_monitors" | "grid" | "energinet" | "ukpn" | "entsog" | "bgp" => {
                self.grid_monitors = enabled
            }
            "deep_space_events" | "fireballs" | "gw" | "fink" => self.deep_space_events = enabled,
            "humanitarian_events" | "ifrc" | "who" => self.humanitarian_events = enabled,
            "ground_mobility" | "border_waits" | "gbfs" | "ev" | "fuel" => self.ground_mobility = enabled,
            "biodiversity" | "biosphere" | "inat" | "gbif" | "obis" => self.biodiversity = enabled,
            "crt_fx" | "crt" => self.crt_fx = enabled,
            _ => {}
        }
    }
}

/// Right Target Inspector preview layout mode: show both 3D Wireframe + Live Nadir "VIEW BELOW",
/// "VIEW BELOW" only, or 3D Wireframe only.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum InspectorViewportMode {
    #[default]
    Both,
    ViewBelow,
    Model3D,
}

/// Automatic pause policy for native Linux Wayland/Hyprland live wallpaper mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum WallpaperPauseMode {
    /// Pause when target monitor is covered by a window, any fullscreen app/game is active, or DPMS is off.
    #[default]
    Auto,
    /// Pause whenever any window on any monitor is focused (strict zero-impact desktop-only animation).
    Focus,
    /// Pause only when a fullscreen app/game is active or monitor DPMS is off.
    Fullscreen,
    /// Keep animating continuously (still pauses when monitor DPMS is off).
    Never,
}

impl WallpaperPauseMode {
    pub fn from_name(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "auto" | "covered" | "smart" => Some(Self::Auto),
            "focus" | "focused" | "strict" => Some(Self::Focus),
            "fullscreen" | "game" | "games" => Some(Self::Fullscreen),
            "never" | "off" | "none" => Some(Self::Never),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "AUTO",
            Self::Focus => "FOCUS",
            Self::Fullscreen => "FULLSCREEN",
            Self::Never => "NEVER",
        }
    }
}

/// Target wlr-layer-shell surface layer for Linux Wayland live wallpaper mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum WallpaperLayer {
    /// Standard compositor background layer (behind bar mist, bar, dock, and all windows).
    #[default]
    Background,
    /// Bottom layer (above existing background surfaces, still below all windows, bar, and dock).
    Bottom,
}

impl WallpaperLayer {
    pub fn from_name(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "background" | "bg" => Some(Self::Background),
            "bottom" => Some(Self::Bottom),
            _ => None,
        }
    }
}

/// Corner placement for the subtle UTC clock badge in Passive / Wallpaper mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ClockBadgePosition {
    #[default]
    BottomLeft,
    BottomRight,
    TopLeft,
    TopRight,
    Hidden,
}

impl ClockBadgePosition {
    pub fn from_name(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "bottom-left" | "bottom_left" | "lower-left" | "lower_left" | "bl" => {
                Some(Self::BottomLeft)
            }
            "bottom-right" | "bottom_right" | "lower-right" | "lower_right" | "br" => {
                Some(Self::BottomRight)
            }
            "top-left" | "top_left" | "upper-left" | "upper_left" | "tl" => Some(Self::TopLeft),
            "top-right" | "top_right" | "upper-right" | "upper_right" | "tr" => {
                Some(Self::TopRight)
            }
            "hidden" | "none" | "off" => Some(Self::Hidden),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    pub theme: StyleTheme,
    pub projection: ProjectionMode,
    #[serde(default)]
    pub map_style: MapStyle,
    /// Optional client-direct high-res Esri World Imagery at z14..z17 (bypassing server disk cache)
    #[serde(default)]
    pub satellite_highres_esri: bool,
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
    /// Optional target Wayland output name for `--wallpaper` (e.g. `"DP-1"`; None = primary monitor).
    #[serde(skip)]
    pub wallpaper_monitor: Option<String>,
    /// Auto-pause policy for Linux Wayland/Hyprland `--wallpaper` mode.
    #[serde(skip)]
    pub wallpaper_pause: WallpaperPauseMode,
    /// Wayland wlr-layer-shell layer for `--wallpaper` mode (`background` or `bottom`).
    #[serde(skip)]
    pub wallpaper_layer: WallpaperLayer,
    /// Corner placement for the subtle UTC clock badge in Passive / Wallpaper mode.
    #[serde(default)]
    pub clock_badge_position: ClockBadgePosition,
    pub borderless: bool,
    pub fullscreen: bool,
    /// Interactive vs Passive HUD mode (Wallpaper mode defaults to Passive, keeping labels & attribution)
    #[serde(default)]
    pub hud_mode: HudMode,
    /// Hardware-probed or user-selected quality tier (Auto picks DesktopUltra on ≥12 GB dGPUs)
    #[serde(default)]
    pub quality_preset: QualityPreset,
    /// Individual graphics quality overrides (MSAA, 3D buildings, GPU CAD, bloom, wallpaper FPS)
    #[serde(default)]
    pub quality_overrides: QualityOverrides,
    /// Whether the left layer browser is collapsed to the slim 44 pt vertical icon rail
    #[serde(default)]
    pub left_browser_collapsed: bool,
    /// Right inspector viewport mode: Both (3D Wireframe + View Below), ViewBelow only, or Model3D only
    #[serde(default)]
    pub inspector_view_mode: InspectorViewportMode,
    /// World Cams layer. Off by default: no camera catalogue or media requests until enabled
    #[serde(default)]
    pub world_cams: bool,
    /// Favorited camera ids, shown first in the World Cams explorer
    #[serde(default)]
    pub camera_favorites: Vec<String>,
    /// Optional free OpenWeatherMap API key for global multi-zoom cloud/precip/wind/temp tiles
    #[serde(default)]
    pub openweather_api_key: Option<String>,
    /// Optional free Open Waters AIS token (primary long-term global AIS stream; anonymous works too!)
    #[serde(default)]
    pub openwaters_api_key: Option<String>,
    /// Deprecated AISStream.io key (service shutting down Dec 31, 2026; retained only for legacy CLI compat)
    #[serde(default)]
    pub aisstream_api_key: Option<String>,
    /// Optional free NASA API key (upgrades DONKI CMEs & Near-Earth Asteroids from DEMO_KEY to 1k/hr)
    #[serde(default)]
    pub nasa_api_key: Option<String>,
    /// Optional free NASA FIRMS MAP_KEY for orbital VIIRS thermal hotspots
    #[serde(default)]
    pub nasa_firms_key: Option<String>,
    /// Optional free OpenAQ v3 API key for live global PM2.5/NO2/O3 ground sensors
    #[serde(default)]
    pub openaq_api_key: Option<String>,
    /// Optional free Cloudflare Radar API token for live country Internet outages & BGP leaks
    #[serde(default)]
    pub cloudflare_radar_token: Option<String>,
    /// Optional free FRED API key for live Brent/WTI oil & US 10Y Treasury yields
    #[serde(default)]
    pub fred_api_key: Option<String>,
    /// Optional free ACLED API key + email for geolocated armed conflict data
    #[serde(default)]
    pub acled_api_key: Option<String>,
    #[serde(default)]
    pub acled_email: Option<String>,
    /// Optional free Argovis API key for expanded robotic ocean float windows
    #[serde(default)]
    pub argovis_api_key: Option<String>,
    /// Optional free UK Rail Data Marketplace / National Rail Darwin API key (GB mainline rail)
    pub uk_rail_api_key: Option<String>,
    /// Optional free Space-Track.org credentials (authoritative reentry TIP & decay catalogs)
    pub spacetrack_user: Option<String>,
    pub spacetrack_pass: Option<String>,
    /// Optional free Abuse.ch Auth-Key (ThreatFox & URLhaus live cyber threat feeds)
    pub abusech_auth_key: Option<String>,
    /// Optional free Japan ODPT transit developer token (Tokyo rail/subway/ferry)
    pub japan_odpt_key: Option<String>,
    /// Optional free France PRIM IDFM API key (Paris rail/metro/bus/tram)
    pub france_prim_key: Option<String>,
    /// Optional local relay URL (e.g. http://127.0.0.1:8787) for browser/Wallpaper Engine CORS bypass
    #[serde(default)]
    pub relay_url: Option<String>,
    /// Optional headless render target path for verification screenshots
    #[serde(skip)]
    pub screenshot_path: Option<String>,
    #[serde(skip)]
    pub screenshot_width: u32,
    #[serde(skip)]
    pub screenshot_height: u32,
    /// When true, render an egui HUD + callouts pass into headless screenshots
    #[serde(skip)]
    pub render_hud_in_screenshot: bool,
    /// Optional headless target pre-selection (`nuclear`, `aircraft`, `datacenter`, `weather`, `news`, `ship`)
    #[serde(skip)]
    pub screenshot_select_target: Option<String>,
    /// Optional headless camera view (`orbital`, `cockpit`, `chase`)
    #[serde(skip)]
    pub screenshot_camera_view: Option<String>,
    /// When true, open the full Dossier / Article Reader modal in headless screenshots
    #[serde(skip)]
    pub screenshot_open_dossier: bool,
    /// When true, open the `[F8]` System & Endpoint Health Monitor drawer in headless screenshots
    #[serde(skip)]
    pub screenshot_open_health: bool,
    /// Optional chase camera angle preset for headless screenshots (`rear` | `close` | `wing` | `top`)
    #[serde(skip)]
    pub screenshot_chase_angle: Option<String>,
    /// Initial tilted orbital inspection pitch angle (`0.0..=55.0` degrees)
    #[serde(skip)]
    pub initial_tilt_deg: f64,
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
            map_style: MapStyle::Vector,
            satellite_highres_esri: false,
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
            wallpaper_monitor: None,
            wallpaper_pause: WallpaperPauseMode::Auto,
            wallpaper_layer: WallpaperLayer::Background,
            clock_badge_position: ClockBadgePosition::BottomLeft,
            borderless: false,
            fullscreen: false,
            hud_mode: HudMode::Interactive,
            quality_preset: QualityPreset::Auto,
            quality_overrides: QualityOverrides::default(),
            left_browser_collapsed: false,
            inspector_view_mode: InspectorViewportMode::Both,
            world_cams: false,
            camera_favorites: Vec::new(),
            openweather_api_key: None,
            openwaters_api_key: None,
            aisstream_api_key: None,
            nasa_api_key: None,
            nasa_firms_key: None,
            openaq_api_key: None,
            cloudflare_radar_token: None,
            fred_api_key: None,
            acled_api_key: None,
            acled_email: None,
            argovis_api_key: None,
            uk_rail_api_key: None,
            spacetrack_user: None,
            spacetrack_pass: None,
            abusech_auth_key: None,
            japan_odpt_key: None,
            france_prim_key: None,
            relay_url: None,
            screenshot_path: None,
            screenshot_width: 1920,
            screenshot_height: 1080,
            render_hud_in_screenshot: false,
            screenshot_select_target: None,
            screenshot_camera_view: None,
            screenshot_open_dossier: false,
            screenshot_open_health: false,
            screenshot_chase_angle: None,
            initial_tilt_deg: 0.0,
            active_preset: Some(LayerPreset::AllLive),
            initial_lat_deg: 24.0,
            initial_lon_deg: -18.0,
            initial_altitude_km: 14500.0,
        }
    }
}

/// Descriptive metadata for each optional API key shown in the HUD key manager.
#[derive(Debug, Clone, Copy)]
pub struct ApiKeySpec {
    pub id: &'static str,
    pub label: &'static str,
    pub signup_url: &'static str,
    pub cost_badge: &'static str,
    pub is_paid: bool,
    pub unlocks: &'static str,
}

/// Identifies an editable API key / relay input field in the HUD.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApiKeyField {
    OpenWeather,
    OpenWaters,
    NasaApi,
    NasaFirms,
    OpenAq,
    CloudflareRadar,
    Fred,
    AcledKey,
    AcledEmail,
    Argovis,
    UkRail,
    SpaceTrackUser,
    SpaceTrackPass,
    AbuseCh,
    JapanOdpt,
    FrancePrim,
    RelayUrl,
}

impl ApiKeyField {
    pub fn id_salt(self) -> &'static str {
        match self {
            Self::OpenWeather => "key_openweather",
            Self::OpenWaters => "key_openwaters",
            Self::NasaApi => "key_nasa_api",
            Self::NasaFirms => "key_nasa_firms",
            Self::OpenAq => "key_openaq",
            Self::CloudflareRadar => "key_cloudflare_radar",
            Self::Fred => "key_fred",
            Self::AcledKey => "key_acled",
            Self::AcledEmail => "key_acled_email",
            Self::Argovis => "key_argovis",
            Self::UkRail => "key_uk_rail",
            Self::SpaceTrackUser => "key_spacetrack_user",
            Self::SpaceTrackPass => "key_spacetrack_pass",
            Self::AbuseCh => "key_abusech",
            Self::JapanOdpt => "key_japan_odpt",
            Self::FrancePrim => "key_france_prim",
            Self::RelayUrl => "key_relay_url",
        }
    }
}

/// Clean clipboard text pasted into a single-line API key or URL input.
pub fn sanitize_pasted_key(raw: &str) -> Option<String> {
    let cleaned: String = raw
        .trim()
        .chars()
        .filter(|&c| c != '\r' && c != '\n')
        .collect();
    let trimmed = cleaned.trim().to_string();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed)
    }
}

impl AppConfig {
    pub fn api_key_slot_mut(&mut self, field: ApiKeyField) -> &mut Option<String> {
        match field {
            ApiKeyField::OpenWeather => &mut self.openweather_api_key,
            ApiKeyField::OpenWaters => &mut self.openwaters_api_key,
            ApiKeyField::NasaApi => &mut self.nasa_api_key,
            ApiKeyField::NasaFirms => &mut self.nasa_firms_key,
            ApiKeyField::OpenAq => &mut self.openaq_api_key,
            ApiKeyField::CloudflareRadar => &mut self.cloudflare_radar_token,
            ApiKeyField::Fred => &mut self.fred_api_key,
            ApiKeyField::AcledKey => &mut self.acled_api_key,
            ApiKeyField::AcledEmail => &mut self.acled_email,
            ApiKeyField::Argovis => &mut self.argovis_api_key,
            ApiKeyField::UkRail => &mut self.uk_rail_api_key,
            ApiKeyField::SpaceTrackUser => &mut self.spacetrack_user,
            ApiKeyField::SpaceTrackPass => &mut self.spacetrack_pass,
            ApiKeyField::AbuseCh => &mut self.abusech_auth_key,
            ApiKeyField::JapanOdpt => &mut self.japan_odpt_key,
            ApiKeyField::FrancePrim => &mut self.france_prim_key,
            ApiKeyField::RelayUrl => &mut self.relay_url,
        }
    }
}

pub const API_KEY_SPECS: &[ApiKeySpec] = &[
    ApiKeySpec {
        id: "openweather",
        label: "OpenWeatherMap",
        signup_url: "https://home.openweathermap.org/api_keys",
        cost_badge: "FREE · 60/min",
        is_paid: false,
        unlocks: "Global multi-zoom clouds, rain, wind & temp tiles everywhere",
    },
    ApiKeySpec {
        id: "openwaters",
        label: "OpenWaters AIS",
        signup_url: "https://www.openwaters.io/",
        cost_badge: "FREE · Global AIS",
        is_paid: false,
        unlocks: "Primary worldwide live AIS ships (replaces retiring AISStream)",
    },
    ApiKeySpec {
        id: "nasa_api",
        label: "NASA Open API",
        signup_url: "https://api.nasa.gov/",
        cost_badge: "FREE · 1k/hr",
        is_paid: false,
        unlocks: "Upgrades Near-Earth Asteroids (NeoWs) & Solar CMEs from DEMO_KEY",
    },
    ApiKeySpec {
        id: "nasa_firms",
        label: "NASA FIRMS",
        signup_url: "https://firms.modaps.eosdis.nasa.gov/api/area/",
        cost_badge: "FREE · 5k/10m",
        is_paid: false,
        unlocks: "Orbital VIIRS global wildfire & thermal hotspot telemetry",
    },
    ApiKeySpec {
        id: "openaq",
        label: "OpenAQ v3",
        signup_url: "https://explore.openaq.org/register",
        cost_badge: "FREE · 2k/hr",
        is_paid: false,
        unlocks: "Global live ground-level PM2.5 / NO2 / O3 air quality sensors",
    },
    ApiKeySpec {
        id: "cloudflare_radar",
        label: "Cloudflare Radar",
        signup_url: "https://dash.cloudflare.com/profile/api-tokens",
        cost_badge: "FREE · 1.2k/5m",
        is_paid: false,
        unlocks: "Live global Internet outage annotations & BGP anomaly feeds",
    },
    ApiKeySpec {
        id: "fred",
        label: "FRED Macro (Fed)",
        signup_url: "https://fredaccount.stlouisfed.org/apikeys",
        cost_badge: "FREE · 120/min",
        is_paid: false,
        unlocks: "Live Brent oil, WTI crude & 10Y Treasury yields in Finance HUD",
    },
    ApiKeySpec {
        id: "acled",
        label: "ACLED Conflict",
        signup_url: "https://developer.acleddata.com/",
        cost_badge: "FREE · Research",
        is_paid: false,
        unlocks: "Global geolocated armed conflict, protest & battle events",
    },
    ApiKeySpec {
        id: "argovis",
        label: "Argovis Ocean",
        signup_url: "https://argovis-keygen.colorado.edu/",
        cost_badge: "FREE · Expanded",
        is_paid: false,
        unlocks: "Expanded global robotic Argo ocean profiling float windows",
    },
    ApiKeySpec {
        id: "uk_rail",
        label: "UK National Rail (RDM)",
        signup_url: "https://raildata.org.uk/",
        cost_badge: "FREE · GB Mainline",
        is_paid: false,
        unlocks: "Nationwide Great Britain InterCity & regional mainline train telemetry",
    },
    ApiKeySpec {
        id: "spacetrack",
        label: "Space-Track.org (TIP)",
        signup_url: "https://www.space-track.org/auth/createAccount",
        cost_badge: "FREE · Orbital Decay",
        is_paid: false,
        unlocks: "Authoritative USSPACECOM TIP orbital reentry windows & decay catalogs",
    },
    ApiKeySpec {
        id: "abusech",
        label: "Abuse.ch Cyber Auth",
        signup_url: "https://auth.abuse.ch/",
        cost_badge: "FREE · ThreatFox",
        is_paid: false,
        unlocks: "Live ThreatFox IOCs & URLhaus malicious infrastructure feeds",
    },
    ApiKeySpec {
        id: "japan_odpt",
        label: "Japan ODPT Transit",
        signup_url: "https://developer.odpt.org/",
        cost_badge: "FREE · Tokyo Rail",
        is_paid: false,
        unlocks: "Greater Tokyo live train, subway, bus & ferry positions",
    },
    ApiKeySpec {
        id: "france_prim",
        label: "France PRIM IDFM",
        signup_url: "https://prim.iledefrance-mobilites.fr/",
        cost_badge: "FREE · Paris Rail",
        is_paid: false,
        unlocks: "Paris & Île-de-France live RER, Metro, Transilien & tram feeds",
    },
];

/// Persisted subset of user configuration saved to disk across restarts.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct PersistedConfig {
    openweather_api_key: Option<String>,
    openwaters_api_key: Option<String>,
    nasa_api_key: Option<String>,
    nasa_firms_key: Option<String>,
    openaq_api_key: Option<String>,
    cloudflare_radar_token: Option<String>,
    fred_api_key: Option<String>,
    acled_api_key: Option<String>,
    acled_email: Option<String>,
    argovis_api_key: Option<String>,
    uk_rail_api_key: Option<String>,
    spacetrack_user: Option<String>,
    spacetrack_pass: Option<String>,
    abusech_auth_key: Option<String>,
    japan_odpt_key: Option<String>,
    france_prim_key: Option<String>,
    relay_url: Option<String>,
    theme: Option<StyleTheme>,
    projection: Option<ProjectionMode>,
    #[serde(default)]
    map_style: Option<MapStyle>,
    #[serde(default)]
    satellite_highres_esri: Option<bool>,
    weather_heatmap: Option<WeatherHeatmapMode>,
    weather_metric: Option<WeatherBadgeMetric>,
    #[serde(default)]
    quality_preset: Option<QualityPreset>,
    #[serde(default)]
    quality_overrides: Option<QualityOverrides>,
    #[serde(default)]
    left_browser_collapsed: Option<bool>,
    #[serde(default)]
    inspector_view_mode: Option<InspectorViewportMode>,
    world_cams: Option<bool>,
    camera_favorites: Vec<String>,
}

#[cfg(not(target_arch = "wasm32"))]
pub fn app_config_dir() -> Option<std::path::PathBuf> {
    #[cfg(windows)]
    {
        std::env::var_os("APPDATA")
            .map(|p| std::path::PathBuf::from(p).join("terra-mctl"))
    }
    #[cfg(not(windows))]
    {
        if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME") {
            return Some(std::path::PathBuf::from(xdg).join("terra-mctl"));
        }
        std::env::var_os("HOME")
            .map(|h| std::path::PathBuf::from(h).join(".config").join("terra-mctl"))
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub fn app_cache_dir() -> Option<std::path::PathBuf> {
    #[cfg(windows)]
    {
        std::env::var_os("LOCALAPPDATA")
            .or_else(|| std::env::var_os("APPDATA"))
            .map(|p| std::path::PathBuf::from(p).join("terra-mctl").join("cache"))
    }
    #[cfg(not(windows))]
    {
        if let Some(xdg) = std::env::var_os("XDG_CACHE_HOME") {
            return Some(std::path::PathBuf::from(xdg).join("terra-mctl"));
        }
        std::env::var_os("HOME")
            .map(|h| std::path::PathBuf::from(h).join(".cache").join("terra-mctl"))
    }
}

/// Read a disk-cached feed payload if it exists and is younger than `max_age_secs`.
/// Returns `(bytes, age_secs)`.
#[cfg(not(target_arch = "wasm32"))]
pub fn read_cache_file(filename: &str, max_age_secs: u64) -> Option<(Vec<u8>, u64)> {
    let path = app_cache_dir()?.join(filename);
    let meta = std::fs::metadata(&path).ok()?;
    let modified = meta.modified().ok()?;
    let age_secs = std::time::SystemTime::now()
        .duration_since(modified)
        .ok()
        .map(|d| d.as_secs())
        .unwrap_or(0);
    if age_secs > max_age_secs {
        return None;
    }
    let bytes = std::fs::read(&path).ok()?;
    if bytes.is_empty() {
        return None;
    }
    Some((bytes, age_secs))
}

#[cfg(not(target_arch = "wasm32"))]
pub fn write_cache_file(filename: &str, bytes: &[u8]) {
    let Some(dir) = app_cache_dir() else { return };
    if std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    let tmp = dir.join(format!("{filename}.tmp"));
    let dst = dir.join(filename);
    if std::fs::write(&tmp, bytes).is_ok() {
        let _ = std::fs::rename(&tmp, &dst).or_else(|_| std::fs::write(&dst, bytes));
    }
}

impl AppConfig {
    /// Load saved API keys and preferences from disk (native desktop).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn load_persisted(&mut self) {
        let Some(path) = app_config_dir().map(|d| d.join("config.json")) else {
            return;
        };
        let Ok(raw) = std::fs::read_to_string(&path) else {
            return;
        };
        let Ok(saved) = serde_json::from_str::<PersistedConfig>(&raw) else {
            log::warn!("Could not parse saved config at {}", path.display());
            return;
        };
        let clean = |v: Option<String>| v.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
        self.openweather_api_key = clean(saved.openweather_api_key);
        self.openwaters_api_key = clean(saved.openwaters_api_key);
        self.nasa_api_key = clean(saved.nasa_api_key);
        self.nasa_firms_key = clean(saved.nasa_firms_key);
        self.openaq_api_key = clean(saved.openaq_api_key);
        self.cloudflare_radar_token = clean(saved.cloudflare_radar_token);
        self.fred_api_key = clean(saved.fred_api_key);
        self.acled_api_key = clean(saved.acled_api_key);
        self.acled_email = clean(saved.acled_email);
        self.argovis_api_key = clean(saved.argovis_api_key);
        self.uk_rail_api_key = clean(saved.uk_rail_api_key);
        self.spacetrack_user = clean(saved.spacetrack_user);
        self.spacetrack_pass = clean(saved.spacetrack_pass);
        self.abusech_auth_key = clean(saved.abusech_auth_key);
        self.japan_odpt_key = clean(saved.japan_odpt_key);
        self.france_prim_key = clean(saved.france_prim_key);
        self.relay_url = clean(saved.relay_url);
        if let Some(t) = saved.theme {
            self.theme = t;
        }
        if let Some(p) = saved.projection {
            self.projection = p;
        }
        if let Some(ms) = saved.map_style {
            self.map_style = ms;
        }
        if let Some(hr) = saved.satellite_highres_esri {
            self.satellite_highres_esri = hr;
        }
        if let Some(hm) = saved.weather_heatmap {
            self.weather_heatmap = hm;
        }
        if let Some(m) = saved.weather_metric {
            self.weather_metric = m;
        }
        if let Some(qp) = saved.quality_preset {
            self.quality_preset = qp;
        }
        if let Some(qo) = saved.quality_overrides {
            self.quality_overrides = qo;
        }
        if let Some(lbc) = saved.left_browser_collapsed {
            self.left_browser_collapsed = lbc;
        }
        if let Some(ivm) = saved.inspector_view_mode {
            self.inspector_view_mode = ivm;
        }
        if let Some(on) = saved.world_cams {
            self.world_cams = on;
        }
        self.camera_favorites = saved.camera_favorites;
        log::info!("Loaded persisted TERRA-MCTL config from {}", path.display());
    }

    #[cfg(target_arch = "wasm32")]
    pub fn load_persisted(&mut self) {}

    /// Persist API keys and preferences cleanly to disk (native desktop).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn save_persisted(&self) {
        let Some(dir) = app_config_dir() else {
            return;
        };
        if let Err(e) = std::fs::create_dir_all(&dir) {
            log::warn!("Failed creating config dir {}: {e}", dir.display());
            return;
        }
        let clean = |v: &Option<String>| {
            v.as_ref()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
        };
        let payload = PersistedConfig {
            openweather_api_key: clean(&self.openweather_api_key),
            openwaters_api_key: clean(&self.openwaters_api_key),
            nasa_api_key: clean(&self.nasa_api_key),
            nasa_firms_key: clean(&self.nasa_firms_key),
            openaq_api_key: clean(&self.openaq_api_key),
            cloudflare_radar_token: clean(&self.cloudflare_radar_token),
            fred_api_key: clean(&self.fred_api_key),
            acled_api_key: clean(&self.acled_api_key),
            acled_email: clean(&self.acled_email),
            argovis_api_key: clean(&self.argovis_api_key),
            uk_rail_api_key: clean(&self.uk_rail_api_key),
            spacetrack_user: clean(&self.spacetrack_user),
            spacetrack_pass: clean(&self.spacetrack_pass),
            abusech_auth_key: clean(&self.abusech_auth_key),
            japan_odpt_key: clean(&self.japan_odpt_key),
            france_prim_key: clean(&self.france_prim_key),
            relay_url: clean(&self.relay_url),
            theme: Some(self.theme),
            projection: Some(self.projection),
            map_style: Some(self.map_style),
            satellite_highres_esri: Some(self.satellite_highres_esri),
            weather_heatmap: Some(self.weather_heatmap),
            weather_metric: Some(self.weather_metric),
            quality_preset: Some(self.quality_preset),
            quality_overrides: Some(self.quality_overrides.clone()),
            left_browser_collapsed: Some(self.left_browser_collapsed),
            inspector_view_mode: Some(self.inspector_view_mode),
            world_cams: Some(self.world_cams),
            camera_favorites: self.camera_favorites.clone(),
        };
        let Ok(json) = serde_json::to_string_pretty(&payload) else {
            return;
        };
        let path = dir.join("config.json");
        let tmp = dir.join("config.json.tmp");
        if std::fs::write(&tmp, &json).is_ok() {
            let _ = std::fs::rename(&tmp, &path).or_else(|_| std::fs::write(&path, &json));
        }
        log::info!("Saved TERRA-MCTL config to {}", path.display());
    }

    #[cfg(target_arch = "wasm32")]
    pub fn save_persisted(&self) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn telemetry_preserves_style_indices_and_round_trips() {
        for (idx, theme) in StyleTheme::ALL.into_iter().enumerate() {
            assert_eq!(theme as usize, idx);
            assert_eq!(StyleTheme::from_name(&idx.to_string()), Some(theme));
        }
        let theme = StyleTheme::Telemetry;
        assert_eq!(StyleTheme::from_index(6), theme);
        assert_eq!(StyleTheme::from_name(" Telemetry "), Some(theme));
        assert_eq!(StyleTheme::from_index(7), StyleTheme::MctlGreen);
        assert_eq!(serde_json::to_string(&theme).unwrap(), r#""telemetry""#);
        assert_eq!(serde_json::from_str::<StyleTheme>(r#""telemetry""#).unwrap(), theme);
    }

    #[test]
    fn all_presets_apply_cleanly_and_parse_from_names() {
        assert_eq!(LayerPreset::ALL.len(), 15);
        for preset in LayerPreset::ALL {
            let mut cfg = LayerConfig::default();
            cfg.apply_preset(preset);
            assert!(cfg.continents && cfg.coastlines);
            match preset {
                LayerPreset::AllLive => {
                    assert!(cfg.satellites && cfg.aircraft && cfg.ships && cfg.weather_radar && cfg.nuclear_reactors && cfg.financial_hubs);
                    assert_eq!(cfg.quake_min_mag, 0.0);
                }
                LayerPreset::Energy => {
                    assert!(cfg.nuclear_reactors && cfg.power_plants && cfg.radiation_monitors && cfg.weather_wind);
                    assert!(!cfg.aircraft && !cfg.ships);
                    assert_eq!(cfg.quake_min_mag, 0.0);
                }
                LayerPreset::Finance => {
                    assert!(cfg.financial_hubs && cfg.shipping_lanes && cfg.submarine_cables && cfg.datacenters);
                    assert!(!cfg.aircraft && !cfg.satellites);
                    assert_eq!(cfg.quake_min_mag, 0.0);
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
                    assert_eq!(cfg.quake_min_mag, 0.0);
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
                    assert_eq!(cfg.quake_min_mag, 0.0);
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
                    assert_eq!(cfg.quake_min_mag, 0.0);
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
                    assert_eq!(cfg.quake_min_mag, 0.0);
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
                    assert_eq!(cfg.quake_min_mag, 0.0);
                }
                LayerPreset::Orbital => {
                    assert!(cfg.satellites && cfg.orbits && cfg.aurora && cfg.dsn_beams && cfg.launches);
                    assert!(!cfg.aircraft && !cfg.ships);
                    assert_eq!(cfg.quake_min_mag, 0.0);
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
                    assert_eq!(cfg.quake_min_mag, 0.0);
                }
                LayerPreset::Seismic => {
                    assert!(cfg.earthquakes && cfg.disasters && cfg.dart_tsunami && cfg.thermal_firms);
                    assert!(!cfg.aircraft && !cfg.ships);
                    assert_eq!(cfg.quake_min_mag, 0.0);
                }
                LayerPreset::MinimalGeo => {
                    assert!(!cfg.satellites && !cfg.aircraft && !cfg.ships && !cfg.weather_radar);
                    assert_eq!(cfg.quake_min_mag, 0.0);
                }
                LayerPreset::News => {
                    assert!(
                        cfg.news_events
                            && cfg.disasters
                            && cfg.earthquakes
                            && cfg.conflicts
                            && cfg.internet_outages
                            && cfg.map_labels
                    );
                    assert!((cfg.quake_min_mag - 4.5).abs() < 1e-6);
                    assert!(
                        !cfg.severe_weather
                            && !cfg.gps_jamming
                            && !cfg.thermal_firms
                            && !cfg.aircraft
                            && !cfg.military_aircraft
                            && !cfg.ships
                            && !cfg.military_ships
                            && !cfg.fishing_ships
                            && !cfg.shipping_lanes
                            && !cfg.satellites
                            && !cfg.orbits
                            && !cfg.aurora
                            && !cfg.dsn_beams
                            && !cfg.launches
                            && !cfg.near_earth_objects
                            && !cfg.weather_radar
                            && !cfg.weather_clouds
                            && !cfg.weather_fog
                            && !cfg.weather_wind
                            && !cfg.weather_badges
                            && !cfg.weather_stations
                            && !cfg.lightning
                            && !cfg.ocean_buoys
                            && !cfg.dart_tsunami
                            && !cfg.argo_floats
                            && !cfg.ocean_gliders
                            && !cfg.submarine_cables
                            && !cfg.landing_points
                            && !cfg.datacenters
                            && !cfg.nuclear_reactors
                            && !cfg.power_plants
                            && !cfg.radiation_monitors
                            && !cfg.financial_hubs
                            && !cfg.air_quality_stations
                    );
                }
                LayerPreset::Rail => {
                    assert!(cfg.railways && cfg.trains);
                    assert!(!cfg.aircraft && !cfg.ships);
                }
                LayerPreset::Biosphere => {
                    assert!(cfg.biodiversity && cfg.river_floods && cfg.tide_gauges);
                    assert!(!cfg.aircraft && !cfg.satellites);
                }
            }
        }
        assert_eq!(LayerPreset::from_name("rail"), Some(LayerPreset::Rail));
        assert_eq!(LayerPreset::from_name("biosphere"), Some(LayerPreset::Biosphere));
        assert_eq!(LayerPreset::from_name("weather"), Some(LayerPreset::Weather));
        assert_eq!(LayerPreset::from_name("aviation"), Some(LayerPreset::Aviation));
        assert_eq!(LayerPreset::from_name("maritime"), Some(LayerPreset::Maritime));
        assert_eq!(LayerPreset::from_name("ocean"), Some(LayerPreset::Maritime));
        assert_eq!(LayerPreset::from_name("defense"), Some(LayerPreset::Defense));
        assert_eq!(LayerPreset::from_name("seismic"), Some(LayerPreset::Seismic));
        assert_eq!(LayerPreset::from_name("infra"), Some(LayerPreset::Infrastructure));
        assert_eq!(LayerPreset::from_name("energy"), Some(LayerPreset::Energy));
        assert_eq!(LayerPreset::from_name("finance"), Some(LayerPreset::Finance));
        assert_eq!(LayerPreset::from_name("clean"), Some(LayerPreset::MinimalGeo));
        assert_eq!(LayerPreset::from_name("news"), Some(LayerPreset::News));
        assert_eq!(LayerPreset::from_name("12"), Some(LayerPreset::News));
        assert_eq!(LayerPreset::from_name("world-news"), Some(LayerPreset::News));
        assert_eq!(LayerPreset::from_name("world_news"), Some(LayerPreset::News));
        assert_eq!(LayerPreset::from_name("briefing"), Some(LayerPreset::News));
        assert_eq!(LayerPreset::from_name("press"), Some(LayerPreset::News));
        assert_eq!(LayerPreset::News.label(), "WORLD NEWS");
    }

    #[test]
    fn sanitize_pasted_key_trims_and_strips_newlines() {
        assert_eq!(
            sanitize_pasted_key("  abc123-XYZ\r\n"),
            Some("abc123-XYZ".to_string())
        );
        assert_eq!(
            sanitize_pasted_key("part1\npart2\r\n"),
            Some("part1part2".to_string())
        );
        assert_eq!(sanitize_pasted_key("   \r\n\t "), None);
    }

    #[test]
    fn api_key_slot_mut_updates_matching_field() {
        let mut cfg = AppConfig::default();
        *cfg.api_key_slot_mut(ApiKeyField::OpenWeather) = Some("owm-test".into());
        *cfg.api_key_slot_mut(ApiKeyField::AcledEmail) = Some("user@example.com".into());
        *cfg.api_key_slot_mut(ApiKeyField::RelayUrl) = Some("http://127.0.0.1:8787".into());
        assert_eq!(cfg.openweather_api_key.as_deref(), Some("owm-test"));
        assert_eq!(cfg.acled_email.as_deref(), Some("user@example.com"));
        assert_eq!(cfg.relay_url.as_deref(), Some("http://127.0.0.1:8787"));
    }

    #[test]
    fn clock_badge_position_defaults_bottom_left_and_parses_aliases() {
        assert_eq!(AppConfig::default().clock_badge_position, ClockBadgePosition::BottomLeft);
        assert_eq!(ClockBadgePosition::from_name("lower-left"), Some(ClockBadgePosition::BottomLeft));
        assert_eq!(ClockBadgePosition::from_name("bl"), Some(ClockBadgePosition::BottomLeft));
        assert_eq!(ClockBadgePosition::from_name("bottom-right"), Some(ClockBadgePosition::BottomRight));
        assert_eq!(ClockBadgePosition::from_name("top-left"), Some(ClockBadgePosition::TopLeft));
        assert_eq!(ClockBadgePosition::from_name("top-right"), Some(ClockBadgePosition::TopRight));
        assert_eq!(ClockBadgePosition::from_name("hidden"), Some(ClockBadgePosition::Hidden));
        assert_eq!(ClockBadgePosition::from_name("invalid"), None);
    }
}
