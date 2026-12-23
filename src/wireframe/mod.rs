//! High-Fidelity Procedural 3D CAD Wireframe Engine & Real-World Dimensioned Model Library (62+ Models).
//! Renders crisp orthographic aerospace/naval/architectural blueprints directly via `egui::Painter`:
//! - Aspect-aware bounding-box framing (large, crisp scale with zero turntable zoom jitter)
//! - Interactive drag-to-orbit, scroll-wheel zoom (0.65×–2.5×), double-click reset & camera presets
//! - Major + minor engineering drafting grid, corner alignment reticles, XYZ triad & physical scale bar
//! - Static geometry cache (`get_wireframe`) for 0 ms per-frame overhead across all 62+ models
//! - Coverage: NASA-baseline ISS, Tiangong, Hubble, Starlink, GNSS, Launch Rocket, 70m DSN Dish, NEOs,
//!   24 aircraft, 12 ships, 5 nuclear architectures, 5 mega power stations, datacenters, CLS, exchanges,
//!   skyscrapers, AWOS, radiation sensors, NOAA ocean buoys & Argo profiling floats!

mod aircraft;
mod airframe_def;
mod buildings;
pub mod geometry;
mod mesh;
mod ships;
pub mod solid_aircraft;
mod space;
pub mod trains;

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use egui::{
    Align2, Color32, CornerRadius, FontId, Id, Pos2, Response, Sense, Stroke, StrokeKind, Ui, Vec2,
};
use glam::Vec3;

use crate::config::StyleTheme;
use crate::feeds::global_intel::{PowerPlant, PowerPlantKind, ReactorFamily};
use crate::feeds::satellites::{SatelliteCategory, HUBBLE_NORAD_ID, ISS_NORAD_ID, TIANGONG_NORAD_ID};
use crate::feeds::ships::ShipCategory;
use crate::hud::HudPalette;

pub use self::ships::get_ship_wireframe_for_vessel;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EdgeKind {
    /// Primary outer silhouette / heavy contour edge
    Silhouette,
    /// Structural frame / rib / bulkhead edge
    Structural,
    /// Secondary fine detail (windows, louvers, panels, truss bracing, airfoil ribs)
    Detail,
    /// Active / highlighted engineering cue (solar arrays, radar faces, rotors, cockpit glazing)
    Accent,
}

#[derive(Debug, Clone, Copy)]
pub struct WireEdge {
    pub a: usize,
    pub b: usize,
    pub kind: EdgeKind,
    /// Optional outward surface normal used for front/back hidden-line dimming
    pub normal: Option<[f32; 3]>,
}

#[derive(Debug, Clone)]
pub struct WireframeModel {
    pub designation: String,
    pub subtitle: String,
    pub dimensioned: bool,
    /// Real-world characteristic span/length corresponding to normalized model span (meters)
    pub scale_meters: f32,
    pub verts: Vec<[f32; 3]>,
    pub edges: Vec<WireEdge>,
    /// Precomputed 3D bounding-box center & half-extents for rock-solid aspect-aware framing!
    pub bounds_center: [f32; 3],
    pub bounds_half: [f32; 3],
    /// Optional animated spin group indices (e.g. helicopter rotors, wind turbine blades, AWACS rotodome)
    pub spin_axis: Option<(Vec3, Vec3)>,
    pub spin_vert_start: usize,
    pub spin_speed_rad: f32,
    /// Optional closed metre-scale surface mesh + face-linked technical edges (feeds GPU CAD & CPU hidden-line!)
    pub surface_geo: Option<Arc<geometry::ModelGeometry>>,
    /// Short provenance tag shown in viewport chrome (e.g. "CURATED BLUEPRINT", "META ARCHETYPE", "TYPE REP")
    pub provenance_label: &'static str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WireframeKind {
    // Aircraft (32 real-world airframes)
    Boeing737,
    AirbusA320,
    Boeing747,
    Boeing757,
    Boeing767,
    Boeing777,
    Boeing787,
    AirbusA330,
    AirbusA340,
    AirbusA350,
    AirbusA380,
    RegionalJet,
    RegionalJetAft,
    BusinessJet,
    TurbopropRegional,
    GeneralAviationProp,
    FighterF35,
    FighterF22,
    FighterF16,
    FighterF15,
    FighterF18,
    FighterTyphoon,
    MilitaryAwacs,
    MilitaryAwacsWedgetail,
    MilitaryBomberB2,
    MilitaryUavReaper,
    MilitaryUavGlobalHawk,
    MilitaryTransportC17,
    MilitaryTransportA400M,
    MilitaryTransportC130,
    HeliUtility,
    HeliChinook,
    // Nuclear Reactors (7 distinct architectures)
    NuclearPwr,
    NuclearEpr,
    NuclearAgr,
    NuclearBwr,
    NuclearCandu,
    NuclearVver,
    NuclearFloatingBarge,
    // Mega Power (5)
    HydroDam,
    OffshoreWindTurbine,
    SolarPowerTower,
    LngTerminal,
    CoalGasPowerPlant,
    // Ships & Maritime (12)
    ShipContainer,
    ShipOilTanker,
    ShipLngMoss,
    ShipBulkCarrier,
    ShipCruiseLiner,
    ShipRoRoFerry,
    ShipTugboat,
    ShipYacht,
    ShipNavalFrigate,
    ShipAircraftCarrier,
    ShipSubmarine,
    ShipFishingTrawler,
    // Buildings, Infrastructure & Science (10)
    DatacenterCampus,
    DatacenterCarrierHotel,
    CableLandingStation,
    FinancialHub,
    SkyscraperTower,
    WeatherStationAwos,
    RadiationSensor,
    OceanWeatherBuoy,
    OceanArgoFloat,
    OceanGlider,
    // Space, Orbital Stations, Launchers, DSN & NEOs (11)
    SpaceIss,
    SpaceTiangong,
    SpaceHubble,
    SpaceJwst,
    SpaceStarlink,
    SpaceConstellation,
    SpaceGnss,
    SpaceSatellite,
    SpaceLaunchRocket,
    DsnRadioDish,
    AsteroidNeo(u8),
    // Rail / Trains (3)
    TrainHighSpeed,
    TrainCommuter,
    TrainLocomotive,
}

/// Interactive CAD inspection display mode inside `draw_wireframe_viewport`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WireframeRenderMode {
    /// Occluded technical CAD hidden-line wireframe (default).
    #[default]
    Wire,
    /// Transparent blueprint X-Ray showing internal structure and obscured edges.
    XRay,
    /// Realistic directional-lit shaded / skinned CAD surface view.
    Skinned,
}

impl WireframeRenderMode {
    pub const ALL: [WireframeRenderMode; 3] = [Self::Wire, Self::XRay, Self::Skinned];

    pub fn label(self) -> &'static str {
        match self {
            Self::Wire => "WIRE",
            Self::XRay => "X-RAY",
            Self::Skinned => "SKINNED",
        }
    }
}

/// Interactive per-viewport orbit, zoom & display-mode state persisted in egui temporary memory.
#[derive(Debug, Clone, Copy)]
pub struct WireframeViewState {
    pub azimuth_deg: f32,
    pub elevation_deg: f32,
    pub zoom: f32,
    pub auto_spin: bool,
    pub render_mode: WireframeRenderMode,
}

impl Default for WireframeViewState {
    fn default() -> Self {
        Self {
            azimuth_deg: 34.0,
            elevation_deg: 20.0,
            zoom: 1.0,
            auto_spin: true,
            render_mode: WireframeRenderMode::Wire,
        }
    }
}

// ============================================================================
// REAL-WORLD TARGET -> WIREFRAME CLASSIFIERS
// ============================================================================

/// Hierarchical aircraft classifier: Exact ICAO Variant -> Family -> Config Archetype -> Emitter Representative.
/// Maps an ICAO type designator, ADS-B emitter category, and military flag to 32 distinct real-world airframes.
pub fn classify_aircraft_wireframe(
    aircraft_type: &str,
    emitter_category: &str,
    is_military: bool,
) -> WireframeKind {
    let t = aircraft_type.trim().to_ascii_uppercase();
    let cat = emitter_category.trim().to_ascii_uppercase();

    // Tier 1: Exact ICAO variant overrides (splits tanks/AEW/special derivatives before family prefix rules)
    if let Some(kind) = match t.as_str() {
        // Commercial narrowbody / derivatives
        "B37M" | "B38M" | "B39M" | "B3XM" | "P8" | "P8A" | "C40" | "C40A" | "C40B" | "C40C" => {
            Some(WireframeKind::Boeing737)
        }
        "A19N" | "A20N" | "A21N" | "A318" | "A319" | "A320" | "A321" => {
            Some(WireframeKind::AirbusA320)
        }
        // B757 narrowbody vs B767 / KC-46 widebody twin
        "B752" | "B753" | "C32" | "C32A" | "C32B" => Some(WireframeKind::Boeing757),
        "B762" | "B763" | "B764" | "KC46" | "K46A" | "K76" => Some(WireframeKind::Boeing767),
        // A330 twin vs A340 quad
        "A332" | "A333" | "A337" | "A338" | "A339" | "KC30" | "MRTT" => {
            Some(WireframeKind::AirbusA330)
        }
        "A342" | "A343" | "A345" | "A346" => Some(WireframeKind::AirbusA340),
        "A359" | "A35K" => Some(WireframeKind::AirbusA350),
        "A388" => Some(WireframeKind::AirbusA380),
        // Regional underwing vs aft-mounted T-tail
        "E75L" | "E75S" | "E290" | "E295" | "BCS1" | "BCS3" | "A221" | "A223" => {
            Some(WireframeKind::RegionalJet)
        }
        "E135" | "E140" | "E145" | "E14X" | "B712" | "MD81" | "MD82" | "MD83" | "MD87" | "MD88"
        | "MD90" | "DC9" | "DC93" | "DC95" | "F70" | "F100" | "CRJ1" | "CRJ2" | "CRJ7" | "CRJ9"
        | "CRJX" | "CL65" => Some(WireframeKind::RegionalJetAft),
        // Specialized AEW / Wedgetail vs rotating rotodome E-3
        "E737" | "E7WW" | "E7A" | "E7" | "WEDG" => Some(WireframeKind::MilitaryAwacsWedgetail),
        "E3" | "E3CF" | "E3TF" | "E3A" | "E3B" | "E3C" | "E767" | "E2" | "E2C" | "E2D" | "A50" => {
            Some(WireframeKind::MilitaryAwacs)
        }
        // Stealth bombers
        "B2" | "B21" | "B2S" => Some(WireframeKind::MilitaryBomberB2),
        // UAV: jet HALE RQ-4/Triton vs prop MQ-9 Reaper
        "Q4" | "RQ4" | "MQ4" | "MQ4C" | "TRIT" => Some(WireframeKind::MilitaryUavGlobalHawk),
        "Q9" | "MQ9" | "MQ1" | "Q1" | "TB2" | "UAV" => Some(WireframeKind::MilitaryUavReaper),
        // 5th/4th-gen fighters (split F-22 from F-35, F/A-18 from F-15)
        "F22" | "F22A" | "J20" | "SU57" => Some(WireframeKind::FighterF22),
        "F35" | "F35A" | "F35B" | "F35C" => Some(WireframeKind::FighterF35),
        "F18" | "F18S" | "F18H" | "FA18" | "EA18" | "EF18" | "CF18" => {
            Some(WireframeKind::FighterF18)
        }
        "F15" | "F15C" | "F15D" | "F15E" | "F15S" | "F15X" | "SU27" | "SU30" | "SU35" | "MIG29" => {
            Some(WireframeKind::FighterF15)
        }
        "EUFI" | "RFAL" | "SB39" | "GRIP" | "MIR2" | "M2K" => Some(WireframeKind::FighterTyphoon),
        "F16" | "F16C" | "F16D" | "HAWK" | "T38" | "T45" | "L159" | "M346" => {
            Some(WireframeKind::FighterF16)
        }
        // Airlifters: 4-turboprop A400M vs 4-jet C-17 vs straight-wing C-130
        "A400" | "A40M" => Some(WireframeKind::MilitaryTransportA400M),
        "C17" | "C17A" | "C5" | "C5M" | "IL76" => Some(WireframeKind::MilitaryTransportC17),
        "C130" | "C30J" | "L100" | "KC30J" | "HC30" | "MC30" | "C295" | "CN35" | "C27J" | "P3" => {
            Some(WireframeKind::MilitaryTransportC130)
        }
        // Heavy tandem rotor
        "H47" | "CH47" | "MH47" => Some(WireframeKind::HeliChinook),
        _ => None,
    } {
        return kind;
    }

    // Tier 2: ICAO family prefix matching
    if t.starts_with("B73") {
        return WireframeKind::Boeing737;
    }
    if t.starts_with("A31") || t.starts_with("A32") {
        return WireframeKind::AirbusA320;
    }
    if t.starts_with("B74") {
        return WireframeKind::Boeing747;
    }
    if t.starts_with("B76") || t.starts_with("K46") {
        return WireframeKind::Boeing767;
    }
    if t.starts_with("B75") {
        return WireframeKind::Boeing757;
    }
    if t.starts_with("B77") {
        return WireframeKind::Boeing777;
    }
    if t.starts_with("B78") {
        return WireframeKind::Boeing787;
    }
    if t.starts_with("A34") {
        return WireframeKind::AirbusA340;
    }
    if t.starts_with("A33") || t.starts_with("A30") {
        return WireframeKind::AirbusA330;
    }
    if t.starts_with("A35") {
        return WireframeKind::AirbusA350;
    }
    if t.starts_with("A38") {
        return WireframeKind::AirbusA380;
    }
    // Aft-mounted regional jets before generic underwing regionals
    if t.starts_with("CRJ")
        || t.starts_with("E13")
        || t.starts_with("E14")
        || t.starts_with("MD8")
        || t.starts_with("MD9")
        || t.starts_with("B71")
        || t.starts_with("DC9")
        || t.starts_with("F70")
        || t.starts_with("F100")
    {
        return WireframeKind::RegionalJetAft;
    }
    if t.starts_with("E17")
        || t.starts_with("E19")
        || t.starts_with("E29")
        || t.starts_with("BCS")
        || t.starts_with("A22")
    {
        return WireframeKind::RegionalJet;
    }
    // Business Jets
    if t.starts_with("GLF")
        || t.starts_with("G65")
        || t.starts_with("G55")
        || t.starts_with("G50")
        || t.starts_with("G60")
        || t.starts_with("G45")
        || t.starts_with("G28")
        || t.starts_with("GLEX")
        || t.starts_with("GL5")
        || t.starts_with("GL7")
        || t.starts_with("CL3")
        || t.starts_with("CL6")
        || t.starts_with("C56")
        || t.starts_with("C68")
        || t.starts_with("C70")
        || t.starts_with("C52")
        || t.starts_with("C51")
        || t.starts_with("C25")
        || t.starts_with("C75")
        || t.starts_with("FA7")
        || t.starts_with("FA8")
        || t.starts_with("F2TH")
        || t.starts_with("F900")
        || t.starts_with("LJ")
        || t.starts_with("E55P")
        || t.starts_with("E50P")
        || t.starts_with("E545")
        || t.starts_with("E550")
        || t.starts_with("H25")
        || t.starts_with("PC24")
        || t.starts_with("HDJT")
        || t.starts_with("PRM1")
        || t.starts_with("BE40")
    {
        return WireframeKind::BusinessJet;
    }
    // Turboprops & General Aviation
    if t.starts_with("AT7")
        || t.starts_with("AT4")
        || t.starts_with("DH8")
        || t.starts_with("DHC")
        || t.starts_with("SF34")
        || t.starts_with("BE20")
        || t.starts_with("B350")
        || t.starts_with("B190")
        || t.starts_with("JS41")
        || t.starts_with("SB20")
        || t.starts_with("E120")
        || t.starts_with("P180")
    {
        return WireframeKind::TurbopropRegional;
    }
    if t.starts_with("C172")
        || t.starts_with("C182")
        || t.starts_with("C152")
        || t.starts_with("C206")
        || t.starts_with("C208")
        || t.starts_with("C210")
        || t.starts_with("PA28")
        || t.starts_with("PA32")
        || t.starts_with("PA34")
        || t.starts_with("PA44")
        || t.starts_with("PA46")
        || t.starts_with("SR2")
        || t.starts_with("S22T")
        || t.starts_with("DA2")
        || t.starts_with("DA4")
        || t.starts_with("DA6")
        || t.starts_with("PC12")
        || t.starts_with("TBM")
        || t.starts_with("BE36")
        || t.starts_with("BE58")
        || t.starts_with("M20")
    {
        return WireframeKind::GeneralAviationProp;
    }
    // Rotorcraft family prefixes
    if t.starts_with("H47") || t.starts_with("CH47") {
        return WireframeKind::HeliChinook;
    }
    if t.starts_with("H60")
        || t.starts_with("S70")
        || t.starts_with("S76")
        || t.starts_with("S92")
        || t.starts_with("EC35")
        || t.starts_with("EC45")
        || t.starts_with("EC55")
        || t.starts_with("EC75")
        || t.starts_with("H125")
        || t.starts_with("H130")
        || t.starts_with("H135")
        || t.starts_with("H145")
        || t.starts_with("H160")
        || t.starts_with("H175")
        || t.starts_with("H225")
        || t.starts_with("A109")
        || t.starts_with("A119")
        || t.starts_with("A139")
        || t.starts_with("A169")
        || t.starts_with("A189")
        || t.starts_with("AS32")
        || t.starts_with("AS50")
        || t.starts_with("AS65")
        || t.starts_with("NH90")
        || t.starts_with("R22")
        || t.starts_with("R44")
        || t.starts_with("R66")
        || t.starts_with("B06")
        || t.starts_with("B407")
        || t.starts_with("B412")
        || t.starts_with("B429")
        || t.starts_with("B505")
        || t.starts_with("AH64")
        || t.starts_with("EH10")
        || t.starts_with("V22")
    {
        return WireframeKind::HeliUtility;
    }
    // Military family prefixes
    if t.starts_with("E73") || t.starts_with("E7W") {
        return WireframeKind::MilitaryAwacsWedgetail;
    }
    if t.starts_with("E3") || t.starts_with("E2") || t.starts_with("A50") {
        return WireframeKind::MilitaryAwacs;
    }
    if t.starts_with("B2") {
        return WireframeKind::MilitaryBomberB2;
    }
    if t.starts_with("Q4") || t.starts_with("RQ4") || t.starts_with("MQ4") {
        return WireframeKind::MilitaryUavGlobalHawk;
    }
    if t.starts_with("Q9") || t.starts_with("MQ9") || t.starts_with("MQ1") || t.starts_with("TB2") {
        return WireframeKind::MilitaryUavReaper;
    }
    if t.starts_with("F22") {
        return WireframeKind::FighterF22;
    }
    if t.starts_with("F35") {
        return WireframeKind::FighterF35;
    }
    if t.starts_with("F18") || t.starts_with("FA18") || t.starts_with("EA18") {
        return WireframeKind::FighterF18;
    }
    if t.starts_with("F15")
        || t.starts_with("SU27")
        || t.starts_with("SU30")
        || t.starts_with("SU35")
        || t.starts_with("MIG29")
    {
        return WireframeKind::FighterF15;
    }
    if t.starts_with("EUFI")
        || t.starts_with("RFAL")
        || t.starts_with("SB39")
        || t.starts_with("GRIP")
        || t.starts_with("MIR")
    {
        return WireframeKind::FighterTyphoon;
    }
    if t.starts_with("F16")
        || t.starts_with("HAWK")
        || t.starts_with("T38")
        || t.starts_with("T45")
        || t.starts_with("L159")
        || t.starts_with("PC21")
        || t.starts_with("TEX2")
    {
        return WireframeKind::FighterF16;
    }
    if t.starts_with("A400") || t.starts_with("A40M") {
        return WireframeKind::MilitaryTransportA400M;
    }
    if t.starts_with("C17")
        || t.starts_with("K35")
        || t.starts_with("KC10")
        || t.starts_with("KC13")
        || t.starts_with("IL76")
        || t.starts_with("C5")
        || t.starts_with("AN12")
    {
        return WireframeKind::MilitaryTransportC17;
    }
    if t.starts_with("C130")
        || t.starts_with("C30J")
        || t.starts_with("P3")
        || t.starts_with("CN35")
        || t.starts_with("C295")
        || t.starts_with("C27J")
        || t.starts_with("C160")
    {
        return WireframeKind::MilitaryTransportC130;
    }

    // Tier 3: Configuration Archetype (broad trijet/widebody/tanker/rotor cues)
    if t.starts_with("MD11") || t.starts_with("DC10") || t.starts_with("IL96") || t.starts_with("A310") {
        return WireframeKind::AirbusA330;
    }
    if t.starts_with("B707") || t.starts_with("KC") {
        return WireframeKind::MilitaryTransportC17;
    }
    if cat == "A7" {
        return WireframeKind::HeliUtility;
    }

    // Tier 4: Emitter Representative (never blindly default unknown military to FighterF35)
    if is_military {
        match cat.as_str() {
            "A3" | "A4" | "A5" => WireframeKind::MilitaryTransportC130,
            "A2" => WireframeKind::FighterF16,
            _ => WireframeKind::BusinessJet,
        }
    } else {
        match cat.as_str() {
            "A5" => WireframeKind::Boeing777,
            "A4" => WireframeKind::Boeing757,
            "A2" => WireframeKind::BusinessJet,
            "A1" => WireframeKind::GeneralAviationProp,
            _ => WireframeKind::Boeing737,
        }
    }
}

/// Matches a nuclear reactor or mega power station to its real-world architectural wireframe
/// using structured `PowerPlant.reactor_family` metadata.
pub fn classify_power_plant_wireframe(plant: &PowerPlant) -> WireframeKind {
    match plant.kind {
        PowerPlantKind::Nuclear => match plant.reactor_family {
            ReactorFamily::FloatingKlt40s => WireframeKind::NuclearFloatingBarge,
            ReactorFamily::Candu => WireframeKind::NuclearCandu,
            ReactorFamily::Bwr => WireframeKind::NuclearBwr,
            ReactorFamily::Vver => WireframeKind::NuclearVver,
            ReactorFamily::Agr => WireframeKind::NuclearAgr,
            ReactorFamily::Epr => WireframeKind::NuclearEpr,
            ReactorFamily::Pwr | ReactorFamily::FastBreeder | ReactorFamily::NonNuclear => {
                WireframeKind::NuclearPwr
            }
        },
        PowerPlantKind::Hydro => WireframeKind::HydroDam,
        PowerPlantKind::Wind => WireframeKind::OffshoreWindTurbine,
        PowerPlantKind::Solar => WireframeKind::SolarPowerTower,
        PowerPlantKind::LngOilGas => {
            let n = plant.name.to_ascii_lowercase();
            if n.contains("coal") || n.contains("ccgt") || n.contains("station") {
                WireframeKind::CoalGasPowerPlant
            } else {
                WireframeKind::LngTerminal
            }
        }
    }
}

/// Returns a site-specific curated flagship or metadata-driven parametric `Arc<WireframeModel>`
/// for any `PowerPlant`, cached permanently by durable `plant.id`.
pub fn get_power_plant_wireframe(plant: &PowerPlant) -> Arc<WireframeModel> {
    static SITE_CACHE: OnceLock<Mutex<HashMap<String, Arc<WireframeModel>>>> = OnceLock::new();
    let map = SITE_CACHE.get_or_init(|| Mutex::new(HashMap::with_capacity(128)));
    if let Ok(g) = map.lock() {
        if let Some(existing) = g.get(&plant.id) {
            return Arc::clone(existing);
        }
    }
    let geo = Arc::new(buildings::build_power_plant_geometry(plant));
    let built = Arc::new(geo.to_wireframe_model(true));
    if let Ok(mut g) = map.lock() {
        g.insert(plant.id.clone(), Arc::clone(&built));
    }
    built
}

/// Distinguishes multi-storey urban carrier hotels (Telehouse, 60 Hudson, Interxion urban towers)
/// from sprawling single-storey hyperscale campuses (Ashburn, Prineville, Dublin).
pub fn classify_datacenter_wireframe(name: &str, operator: &str, city: &str) -> WireframeKind {
    let s = format!("{name} {operator} {city}").to_ascii_lowercase();
    if s.contains("hudson")
        || s.contains("telehouse")
        || s.contains("harbour exchange")
        || s.contains("carrier")
        || s.contains("hotel")
        || s.contains("one wilshire")
        || s.contains("nikhef")
        || s.contains("am3")
        || s.contains("ld8")
        || s.contains("tower")
        || (s.contains("manhattan") || s.contains("new york") || s.contains("city of london") || s.contains("central"))
    {
        WireframeKind::DatacenterCarrierHotel
    } else {
        WireframeKind::DatacenterCampus
    }
}

/// Matches an AIS ship category, AIS numeric type code, and vessel name to the best of 12 vessel wireframes!
pub fn classify_ship_wireframe_detailed(
    category: ShipCategory,
    ais_type: u8,
    ship_type_name: &str,
    name: &str,
) -> WireframeKind {
    let s = format!("{} {}", ship_type_name, name).to_ascii_lowercase();
    if s.contains("carrier") && (s.contains("uss ") || s.contains("hms queen") || s.contains("charles de gaulle") || s.contains("aircraft")) {
        return WireframeKind::ShipAircraftCarrier;
    }
    if s.contains("submar") || s.contains("ssn") || s.contains("ssbn") {
        return WireframeKind::ShipSubmarine;
    }
    if category == ShipCategory::Military
        || ais_type == 35
        || s.contains("navy")
        || s.contains("warship")
        || s.contains("frigate")
        || s.contains("destroyer")
        || s.contains("corvette")
        || s.contains("patrol")
        || s.contains("coast guard")
    {
        return WireframeKind::ShipNavalFrigate;
    }
    if category == ShipCategory::Fishing || ais_type == 30 || s.contains("trawl") || s.contains("fish") {
        return WireframeKind::ShipFishingTrawler;
    }
    if ais_type == 52 || ais_type == 31 || ais_type == 32 || s.contains("tug") || s.contains("svitzer") || s.contains("boluda") || s.contains("ahts") {
        return WireframeKind::ShipTugboat;
    }
    if ais_type == 36 || ais_type == 37 || s.contains("yacht") || s.contains("s/y") || s.contains("m/y") {
        return WireframeKind::ShipYacht;
    }
    if (60..=69).contains(&ais_type) || s.contains("cruise") || s.contains("ferry") || s.contains("stena") || s.contains("dfds") || s.contains("p&o") || s.contains("viking") || s.contains("carnival") || s.contains("msc ") && s.contains("seaside") {
        if s.contains("ferry") || s.contains("stena") || s.contains("dfds") || s.contains("p&o") || s.contains("ro-ro") || s.contains("roro") || s.contains("highway") || s.contains("leader") {
            return WireframeKind::ShipRoRoFerry;
        }
        return WireframeKind::ShipCruiseLiner;
    }
    if s.contains("lng") || s.contains("gas") || s.contains("methane") || s.contains("lpg") {
        return WireframeKind::ShipLngMoss;
    }
    if (80..=89).contains(&ais_type) || s.contains("tanker") || s.contains("oil") || s.contains("chemical") || s.contains("crude") {
        return WireframeKind::ShipOilTanker;
    }
    if s.contains("bulk") || s.contains("ore ") || s.contains("star ") || s.contains("spirit") || s.contains("grain") {
        return WireframeKind::ShipBulkCarrier;
    }
    if s.contains("auto") || s.contains("car ") || s.contains("vehicle") || s.contains("roro") || s.contains("hoegh") || s.contains("wallenius") {
        return WireframeKind::ShipRoRoFerry;
    }
    WireframeKind::ShipContainer
}

/// Backwards-compatible ship classifier helper.
pub fn classify_ship_wireframe(category: ShipCategory, ship_type_name: &str, name: &str) -> WireframeKind {
    classify_ship_wireframe_detailed(category, 0, ship_type_name, name)
}

/// Matches a tracked satellite NORAD ID, name & category to the best spacecraft wireframe.
pub fn classify_satellite_wireframe(norad_id: u64, name: &str, category: SatelliteCategory) -> WireframeKind {
    if norad_id == ISS_NORAD_ID || name.to_ascii_uppercase().contains("ISS (ZARYA)") {
        return WireframeKind::SpaceIss;
    }
    if norad_id == TIANGONG_NORAD_ID || name.to_ascii_uppercase().contains("TIANGONG") || name.to_ascii_uppercase().contains("CSS") {
        return WireframeKind::SpaceTiangong;
    }
    if norad_id == HUBBLE_NORAD_ID || name.to_ascii_uppercase().contains("HST") || name.to_ascii_uppercase().contains("HUBBLE") {
        return WireframeKind::SpaceHubble;
    }
    let up = name.to_ascii_uppercase();
    if up.contains("JWST") || up.contains("JAMES WEBB") {
        return WireframeKind::SpaceJwst;
    }
    if up.contains("STARLINK") {
        return WireframeKind::SpaceStarlink;
    }
    if up.contains("ONEWEB") || up.contains("KUIPER") {
        return WireframeKind::SpaceConstellation;
    }
    if category == SatelliteCategory::NavigationGps
        || up.contains("GPS")
        || up.contains("NAVSTAR")
        || up.contains("GALILEO")
        || up.contains("GLONASS")
        || up.contains("BEIDOU")
    {
        return WireframeKind::SpaceGnss;
    }
    WireframeKind::SpaceSatellite
}

/// Distinguishes classical exchange/central-bank temples from modern supertall financial towers.
pub fn classify_financial_hub_wireframe(name: &str, city: &str) -> WireframeKind {
    let s = format!("{name} {city}").to_ascii_lowercase();
    if s.contains("tokyo")
        || s.contains("shanghai")
        || s.contains("shenzhen")
        || s.contains("hong kong")
        || s.contains("singapore")
        || s.contains("dubai")
        || s.contains("toronto")
        || s.contains("sydney")
        || s.contains("seoul")
        || s.contains("nasdaq")
        || s.contains("frankfurt")
    {
        WireframeKind::SkyscraperTower
    } else {
        WireframeKind::FinancialHub
    }
}

// ============================================================================
// CACHED WIREFRAME MODEL BUILDER (ZERO PER-FRAME ALLOCATION!)
// ============================================================================

/// Returns a cached `Arc<WireframeModel>` for `kind` (built once on first request, reused forever!).
pub fn get_wireframe(kind: WireframeKind) -> Arc<WireframeModel> {
    static CACHE: OnceLock<Mutex<HashMap<WireframeKind, Arc<WireframeModel>>>> = OnceLock::new();
    let map = CACHE.get_or_init(|| Mutex::new(HashMap::with_capacity(64)));
    if let Ok(g) = map.lock() {
        if let Some(existing) = g.get(&kind) {
            return Arc::clone(existing);
        }
    }
    let built = Arc::new(build_wireframe(kind));
    if let Ok(mut g) = map.lock() {
        g.insert(kind, Arc::clone(&built));
    }
    built
}

pub fn build_wireframe(kind: WireframeKind) -> WireframeModel {
    match kind {
        WireframeKind::TrainHighSpeed => return trains::build_high_speed_train_wireframe(),
        WireframeKind::TrainCommuter => return trains::build_commuter_metro_wireframe(),
        WireframeKind::TrainLocomotive => return trains::build_locomotive_wireframe(),
        _ => {}
    }

    // 1. Prefer closed-surface metre-scale `ModelGeometry` for aircraft, ships, space, ocean science, buildings & nuclear
    if let Some(geo) = aircraft::build_aircraft_geometry(kind)
        .or_else(|| ships::build_ship_geometry(kind))
        .or_else(|| space::build_space_geometry(kind))
        .or_else(|| buildings::build_building_geometry(kind))
    {
        return Arc::new(geo).to_wireframe_model(true);
    }

    // 2. Fallback: map NuclearEpr/NuclearAgr to representative models if queried directly without a PowerPlant
    if kind == WireframeKind::NuclearEpr {
        if let Some(geo) = buildings::build_building_geometry(WireframeKind::NuclearPwr) {
            return Arc::new(geo).to_wireframe_model(true);
        }
    }
    if kind == WireframeKind::NuclearAgr {
        let dummy = PowerPlant {
            id: "rep_agr".into(),
            site_slug: "npp_uk_torness",
            name: "AGR Representative".into(),
            country: "UK".into(),
            kind: PowerPlantKind::Nuclear,
            lat_deg: 0.0,
            lon_deg: 0.0,
            capacity_mw: 1200,
            reactors_or_units: 2,
            status: "Operating".into(),
            reactor_family: ReactorFamily::Agr,
            cooling_system: crate::feeds::global_intel::CoolingSystem::OnceThroughCoastal,
            reactor_model: "UK AGR".into(),
            operator: String::new(),
            thermal_mwt: 3200,
            commissioned_year: 1988,
            cooling_body: "North Sea".into(),
            live_renewable_pct: None,
            live_output_mw: None,
            live_power_pct: None,
            live_grid_carbon_gco2: None,
            live_site_wind_mps: None,
            live_site_irradiance_wm2: None,
            live_source_tag: None,
            wiki_summary: None,
        };
        return Arc::new(buildings::build_power_plant_geometry(&dummy)).to_wireframe_model(true);
    }

    // 3. Fallback for any unrecognized kind
    WireframeModel {
        designation: "UNKNOWN".to_string(),
        subtitle: "GENERIC MODEL".to_string(),
        dimensioned: false,
        scale_meters: 10.0,
        verts: Vec::new(),
        edges: Vec::new(),
        bounds_center: [0.0; 3],
        bounds_half: [0.5; 3],
        spin_axis: None,
        spin_vert_start: usize::MAX,
        spin_speed_rad: 0.0,
        surface_geo: None,
        provenance_label: "TYPE REP",
    }
}

// ============================================================================
// HIGH-FIDELITY ORTHOGRAPHIC 3D CAD WIREFRAME VIEWPORT RENDERER
// ============================================================================

/// Renders an interactive, theme-harmonized 3D orthographic CAD wireframe viewport directly into `egui`.
/// Supports drag-to-orbit, scroll-wheel zoom (`0.65×–2.5×`), double-click reset, gentle 4°/s auto-spin,
/// aspect-aware full-viewport scaling, and optional `[ISO] [PLAN] [SIDE] [FRONT] [ZOOM] [RESET]` controls.
#[allow(clippy::too_many_arguments)]
pub fn draw_wireframe_viewport(
    ui: &mut Ui,
    id_salt: &str,
    model: &WireframeModel,
    pal: &HudPalette,
    theme: StyleTheme,
    elapsed_sec: f32,
    size: Vec2,
    show_view_buttons: bool,
) -> Response {
    let state_id = Id::new("terra_wf_state").with(id_salt);
    let mut view = ui
        .ctx()
        .data_mut(|d| d.get_temp::<WireframeViewState>(state_id).unwrap_or_default());

    let (rect, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
    if response.dragged() {
        let delta = response.drag_delta();
        view.azimuth_deg = (view.azimuth_deg + delta.x * 0.65).rem_euclid(360.0);
        view.elevation_deg = (view.elevation_deg + delta.y * 0.55).clamp(-85.0, 85.0);
        view.auto_spin = false;
    }
    if response.hovered() {
        let scroll = ui.input(|i| i.raw_scroll_delta.y);
        if scroll.abs() > 0.1 {
            let factor = (1.0 + scroll * 0.0022).clamp(0.85, 1.18);
            view.zoom = (view.zoom * factor).clamp(0.65, 2.50);
        }
    }
    if response.double_clicked() {
        view = WireframeViewState::default();
    }

    let az_deg = if view.auto_spin {
        (view.azimuth_deg + elapsed_sec * 4.5).rem_euclid(360.0)
    } else {
        view.azimuth_deg
    };
    let el_deg = view.elevation_deg;

    let painter = ui.painter_at(rect);

    // 1. Recessed aerospace drafting background + major & minor blueprint grid
    painter.rect_filled(rect, CornerRadius::same(2), pal.bg_deep);
    let (minor_a, major_a) = match theme {
        StyleTheme::CrispModern => (14u8, 30u8),
        StyleTheme::MctlAmber => (12u8, 26u8),
        StyleTheme::Matrix => (11u8, 24u8),
        _ => (15u8, 32u8),
    };
    let minor_col = Color32::from_rgba_unmultiplied(pal.border_dim.r(), pal.border_dim.g(), pal.border_dim.b(), minor_a);
    let major_col = Color32::from_rgba_unmultiplied(pal.border_dim.r(), pal.border_dim.g(), pal.border_dim.b(), major_a);

    let step = 16.0_f32;
    let mut idx_x = 1usize;
    let mut gx = rect.left() + step;
    while gx < rect.right() {
        let is_maj = idx_x % 4 == 0;
        painter.line_segment(
            [Pos2::new(gx, rect.top()), Pos2::new(gx, rect.bottom())],
            Stroke::new(if is_maj { 0.8_f32 } else { 0.45_f32 }, if is_maj { major_col } else { minor_col }),
        );
        gx += step;
        idx_x += 1;
    }
    let mut idx_y = 1usize;
    let mut gy = rect.top() + step;
    while gy < rect.bottom() {
        let is_maj = idx_y % 4 == 0;
        painter.line_segment(
            [Pos2::new(rect.left(), gy), Pos2::new(rect.right(), gy)],
            Stroke::new(if is_maj { 0.8_f32 } else { 0.45_f32 }, if is_maj { major_col } else { minor_col }),
        );
        gy += step;
        idx_y += 1;
    }

    // Subtle corner alignment ticks inside the CAD drafting frame
    let tick_col = Color32::from_rgba_unmultiplied(pal.accent.r(), pal.accent.g(), pal.accent.b(), 110);
    let tl = 6.0_f32;
    for (cx, cy, dx, dy) in [
        (rect.left() + 3.0, rect.top() + 3.0, 1.0_f32, 1.0_f32),
        (rect.right() - 3.0, rect.top() + 3.0, -1.0_f32, 1.0_f32),
        (rect.left() + 3.0, rect.bottom() - 3.0, 1.0_f32, -1.0_f32),
        (rect.right() - 3.0, rect.bottom() - 3.0, -1.0_f32, -1.0_f32),
    ] {
        painter.line_segment([Pos2::new(cx, cy), Pos2::new(cx + dx * tl, cy)], Stroke::new(1.0_f32, tick_col));
        painter.line_segment([Pos2::new(cx, cy), Pos2::new(cx, cy + dy * tl)], Stroke::new(1.0_f32, tick_col));
    }

    // 2. Orthographic 3D projection with aspect-aware bounding-box framing (1.5–2.0× bigger & ZERO auto-spin jitter!)
    let az = az_deg.to_radians();
    let el = el_deg.to_radians();
    let (sa, ca) = az.sin_cos();
    let (se, ce) = el.sin_cos();
    let bc = Vec3::from_array(model.bounds_center);

    let rot = |p: Vec3| -> Vec3 {
        let x1 = p.x * ca - p.z * sa;
        let z1 = p.x * sa + p.z * ca;
        let y2 = p.y * ce - z1 * se;
        let z2 = p.y * se + z1 * ce;
        Vec3::new(x1, y2, z2)
    };

    // Transform vertices centered on model's true geometric center (including live rotor/rotodome spin!)
    let mut rotated: Vec<Vec3> = Vec::with_capacity(model.verts.len());
    let mut max_r = 0.25_f32;
    let spin_angle = elapsed_sec * model.spin_speed_rad;
    for (idx, v) in model.verts.iter().enumerate() {
        let mut p = Vec3::from_array(*v);
        if idx >= model.spin_vert_start {
            if let Some((pivot, axis)) = model.spin_axis {
                let rel = p - pivot;
                let q = glam::Quat::from_axis_angle(axis.normalize_or_zero(), spin_angle);
                p = pivot + q * rel;
            }
        }
        let rp = rot(p - bc);
        max_r = max_r.max(rp.length());
        rotated.push(rp);
    }

    // View-elevation-aware, yaw-invariant bounding envelope -> fills widescreen viewport cleanly with ZERO breathing!
    let inner_rect = rect.shrink2(Vec2::new(12.0, 22.0));
    let bh = model.bounds_half;
    let r_horiz = (bh[0] * bh[0] + bh[2] * bh[2]).sqrt().max(0.14);
    let r_vert = (bh[1] * ce.abs() + r_horiz * se.abs()).max(0.14);
    let scale_x = (inner_rect.width() * 0.48) / r_horiz;
    let scale_y = (inner_rect.height() * 0.47) / r_vert;
    let base_scale = scale_x.min(scale_y);
    let scale = base_scale * view.zoom;
    let center = Pos2::new(inner_rect.center().x, inner_rect.center().y + 2.0);

    // Subtle ground/orbital datum crosshair behind model center
    let datum_col = Color32::from_rgba_unmultiplied(pal.accent.r(), pal.accent.g(), pal.accent.b(), 26);
    painter.line_segment(
        [Pos2::new(center.x - 14.0, center.y), Pos2::new(center.x + 14.0, center.y)],
        Stroke::new(0.7_f32, datum_col),
    );
    painter.line_segment(
        [Pos2::new(center.x, center.y - 14.0), Pos2::new(center.x, center.y + 14.0)],
        Stroke::new(0.7_f32, datum_col),
    );

    // Theme-adaptive phosphor bloom & crisp stroke weights
    let (glow_alpha, stroke_mul) = match theme {
        StyleTheme::CrispModern | StyleTheme::Telemetry => (0u8, 1.04_f32),
        StyleTheme::NostromoBlueprint => (14u8, 1.14_f32),
        StyleTheme::Matrix => (44u8, 1.06_f32),
        StyleTheme::UltraOrbital => (34u8, 1.04_f32),
        StyleTheme::MctlGreen | StyleTheme::MctlAmber => (32u8, 1.04_f32),
    };

    // Enhanced CPU hidden-line, transparent X-Ray, OR realistic directional-lit Skinned CAD rendering!
    let mut edge_vis_flags: Option<Vec<u8>> = None; // 0 = obscured, 1 = crease/front, 2 = silhouette contour
    let is_xray = view.render_mode == WireframeRenderMode::XRay;
    let is_skinned = view.render_mode == WireframeRenderMode::Skinned;

    if let Some(geo) = &model.surface_geo {
        if !geo.triangles.is_empty() && rotated.len() == geo.positions.len() {
            let key_dir = Vec3::new(0.45, 0.72, 0.52).normalize();
            let fill_dir = Vec3::new(-0.55, 0.36, 0.74).normalize();
            let view_dir = Vec3::Z;
            let half_vec = (key_dir + view_dir).normalize();
            let mut front_flags = vec![false; geo.triangles.len()];
            let mut draw_tris: Vec<(f32, usize, Vec3)> = Vec::with_capacity(geo.triangles.len() / 2);

            for (ti, &[ia, ib, ic]) in geo.triangles.iter().enumerate() {
                let pa = rotated[ia as usize];
                let pb = rotated[ib as usize];
                let pc = rotated[ic as usize];
                // Screen-space signed area / view-space normal (+Z faces camera)
                let n = (pb - pa).cross(pc - pa);
                if n.z > 1e-6 {
                    front_flags[ti] = true;
                    if !is_xray {
                        let z_avg = (pa.z + pb.z + pc.z) * (1.0 / 3.0);
                        draw_tris.push((z_avg, ti, n.normalize_or_zero()));
                    }
                }
            }

            if !is_xray {
                draw_tris.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));

                let bg_mix = pal.bg_deep;
                let fill_alpha = if is_skinned {
                    250u8
                } else {
                    match theme {
                        StyleTheme::CrispModern => 220u8,
                        StyleTheme::NostromoBlueprint => 210u8,
                        _ => 205u8,
                    }
                };
                let mut mesh = egui::Mesh::default();
                mesh.vertices.reserve(draw_tris.len() * 3);
                mesh.indices.reserve(draw_tris.len() * 3);
                for &(_, ti, nu) in &draw_tris {
                    let [ia, ib, ic] = geo.triangles[ti];
                    let p0 = Pos2::new(
                        center.x + rotated[ia as usize].x * scale,
                        center.y - rotated[ia as usize].y * scale,
                    );
                    let p1 = Pos2::new(
                        center.x + rotated[ib as usize].x * scale,
                        center.y - rotated[ib as usize].y * scale,
                    );
                    let p2 = Pos2::new(
                        center.x + rotated[ic as usize].x * scale,
                        center.y - rotated[ic as usize].y * scale,
                    );
                    let mat = geo
                        .tri_materials
                        .get(ti)
                        .copied()
                        .unwrap_or(geometry::SurfaceMaterial::Concrete);
                    let mat_rgba = mat.base_rgba();
                    let ndotl = nu.dot(key_dir).clamp(0.0, 1.0);
                    let tint = if is_skinned {
                        // Realistic dual-light + hemisphere + subtle material specular CAD shading
                        let fill = nu.dot(fill_dir).clamp(0.0, 1.0);
                        let hemi = 0.28 + 0.14 * (nu.y * 0.5 + 0.5);
                        let (spec_w, spec_pow) = match mat {
                            geometry::SurfaceMaterial::Glazing => (0.48_f32, 48.0_f32),
                            geometry::SurfaceMaterial::WaterChannel => (0.36, 36.0),
                            geometry::SurfaceMaterial::SolarArray => (0.34, 32.0),
                            geometry::SurfaceMaterial::Steel | geometry::SurfaceMaterial::Copper => {
                                (0.28, 28.0)
                            }
                            geometry::SurfaceMaterial::WhiteDome
                            | geometry::SurfaceMaterial::Composite => (0.14, 22.0),
                            _ => (0.04, 14.0),
                        };
                        let spec = nu.dot(half_vec).clamp(0.0, 1.0).powf(spec_pow) * spec_w;
                        let lit = (hemi + 0.62 * ndotl + 0.18 * fill).clamp(0.18, 1.15);
                        let r = (mat_rgba[0] as f32 * lit + 225.0 * spec).clamp(0.0, 255.0) as u8;
                        let g = (mat_rgba[1] as f32 * lit + 232.0 * spec).clamp(0.0, 255.0) as u8;
                        let b = (mat_rgba[2] as f32 * lit + 242.0 * spec).clamp(0.0, 255.0) as u8;
                        Color32::from_rgba_unmultiplied(r, g, b, mat_rgba[3].min(fill_alpha))
                    } else if matches!(theme, StyleTheme::CrispModern | StyleTheme::NostromoBlueprint) {
                        let shade = 0.20 + 0.32 * ndotl;
                        Color32::from_rgba_unmultiplied(
                            (bg_mix.r() as f32 * (1.0 - shade) + mat_rgba[0] as f32 * shade * 0.72) as u8,
                            (bg_mix.g() as f32 * (1.0 - shade) + mat_rgba[1] as f32 * shade * 0.72) as u8,
                            (bg_mix.b() as f32 * (1.0 - shade) + mat_rgba[2] as f32 * shade * 0.72) as u8,
                            fill_alpha,
                        )
                    } else {
                        // Phosphor tactical themes keep clean dark occluded silhouette fills tinted gently by accent
                        let accent_w = 0.08 + 0.16 * ndotl;
                        Color32::from_rgba_unmultiplied(
                            (bg_mix.r() as f32 * (1.0 - accent_w) + pal.accent.r() as f32 * accent_w) as u8,
                            (bg_mix.g() as f32 * (1.0 - accent_w) + pal.accent.g() as f32 * accent_w) as u8,
                            (bg_mix.b() as f32 * (1.0 - accent_w) + pal.accent.b() as f32 * accent_w) as u8,
                            fill_alpha,
                        )
                    };
                    // Raw egui::Mesh triangles avoid epaint convex_polygon AA feathering spikes on sharp nose cones!
                    let base = mesh.vertices.len() as u32;
                    mesh.colored_vertex(p0, tint);
                    mesh.colored_vertex(p1, tint);
                    mesh.colored_vertex(p2, tint);
                    mesh.add_triangle(base, base + 1, base + 2);
                }
                if !mesh.indices.is_empty() {
                    painter.add(egui::Shape::mesh(mesh));
                }
            }

            // Compute exact face-adjacency silhouette vs visible vs hidden flags per technical edge
            if geo.edges.len() == model.edges.len() {
                let mut flags = Vec::with_capacity(geo.edges.len());
                for te in &geo.edges {
                    let vis = match (te.face_a, te.face_b) {
                        (Some(fa), Some(fb)) => {
                            let fa_f = front_flags.get(fa as usize).copied().unwrap_or(false);
                            let fb_f = front_flags.get(fb as usize).copied().unwrap_or(false);
                            if fa_f != fb_f {
                                2u8 // True outer/horizon silhouette!
                            } else if fa_f {
                                1u8 // Front-facing crease
                            } else {
                                0u8 // Back-facing occluded
                            }
                        }
                        (Some(fa), None) | (None, Some(fa)) => {
                            if front_flags.get(fa as usize).copied().unwrap_or(false) { 1u8 } else { 0u8 }
                        }
                        (None, None) => 1u8,
                    };
                    flags.push(vis);
                }
                edge_vis_flags = Some(flags);
            }
        }
    }

    // Sort edges back-to-front so foreground silhouettes draw cleanly over obscured back lines
    let mut edge_order: Vec<(f32, usize)> = model
        .edges
        .iter()
        .enumerate()
        .map(|(i, e)| ((rotated[e.a].z + rotated[e.b].z) * 0.5, i))
        .collect();
    edge_order.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));

    for (z_mid, ei) in edge_order {
        let e = &model.edges[ei];
        let pa = rotated[e.a];
        let pb = rotated[e.b];
        let sa_pt = Pos2::new(center.x + pa.x * scale, center.y - pa.y * scale);
        let sb_pt = Pos2::new(center.x + pb.x * scale, center.y - pb.y * scale);

        let z_norm = ((z_mid / max_r) * 0.5 + 0.5).clamp(0.0, 1.0);
        let (is_obscured, is_sil_edge) = if let Some(flags) = &edge_vis_flags {
            let f = flags[ei];
            (f == 0, f == 2)
        } else {
            let back_facing = e.normal.is_some_and(|n| rot(Vec3::from_array(n)).z < -0.18);
            (back_facing || (e.kind == EdgeKind::Detail && z_norm < 0.34), false)
        };

        // In SKINNED mode, omit occluded back edges and keep only subtle crisp dark contour creases
        if is_skinned && is_obscured {
            continue;
        }

        let (base_col, width) = if is_skinned {
            let a = if is_sil_edge {
                86u8
            } else if e.kind == EdgeKind::Structural {
                44u8
            } else {
                26u8
            };
            (
                Color32::from_rgba_unmultiplied(12, 16, 22, a),
                if is_sil_edge { 0.85_f32 } else { 0.50_f32 },
            )
        } else if is_xray && is_obscured {
            // Transparent X-Ray illuminates obscured internal ribs & back edges cleanly
            let a = (68.0 + 42.0 * z_norm).clamp(0.0, 255.0) as u8;
            (
                Color32::from_rgba_unmultiplied(pal.info.r(), pal.info.g(), pal.info.b(), a),
                0.68_f32 * stroke_mul,
            )
        } else if is_obscured {
            (
                Color32::from_rgba_unmultiplied(pal.accent.r(), pal.accent.g(), pal.accent.b(), 36),
                0.52_f32 * stroke_mul,
            )
        } else if is_sil_edge {
            (
                Color32::from_rgba_unmultiplied(
                    pal.accent_bright.r(),
                    pal.accent_bright.g(),
                    pal.accent_bright.b(),
                    252,
                ),
                1.55_f32 * stroke_mul,
            )
        } else {
            match e.kind {
                EdgeKind::Silhouette => {
                    let a = (200.0 + 55.0 * z_norm).clamp(0.0, 255.0) as u8;
                    (
                        Color32::from_rgba_unmultiplied(
                            pal.accent_bright.r(),
                            pal.accent_bright.g(),
                            pal.accent_bright.b(),
                            a,
                        ),
                        1.35_f32 * stroke_mul,
                    )
                }
                EdgeKind::Structural => {
                    let a = (155.0 + 80.0 * z_norm).clamp(0.0, 255.0) as u8;
                    (
                        Color32::from_rgba_unmultiplied(
                            pal.accent.r(),
                            pal.accent.g(),
                            pal.accent.b(),
                            a,
                        ),
                        0.92_f32 * stroke_mul,
                    )
                }
                EdgeKind::Detail => {
                    let a = (95.0 + 75.0 * z_norm).clamp(0.0, 255.0) as u8;
                    (
                        Color32::from_rgba_unmultiplied(
                            pal.text_dim.r(),
                            pal.text_dim.g(),
                            pal.text_dim.b(),
                            a,
                        ),
                        0.68_f32 * stroke_mul,
                    )
                }
                EdgeKind::Accent => (
                    Color32::from_rgba_unmultiplied(pal.info.r(), pal.info.g(), pal.info.b(), 240),
                    1.15_f32 * stroke_mul,
                ),
            }
        };

        if glow_alpha > 0
            && !is_skinned
            && !is_obscured
            && matches!(e.kind, EdgeKind::Silhouette | EdgeKind::Accent)
        {
            let gcol = Color32::from_rgba_unmultiplied(
                base_col.r(),
                base_col.g(),
                base_col.b(),
                glow_alpha,
            );
            painter.line_segment([sa_pt, sb_pt], Stroke::new(2.8_f32, gcol));
        }
        painter.line_segment([sa_pt, sb_pt], Stroke::new(width, base_col));
    }

    // 3. Top header chrome: designation + edge count / fidelity tag
    painter.text(
        Pos2::new(rect.left() + 8.0, rect.top() + 5.0),
        Align2::LEFT_TOP,
        format!("3D CAD // {}", model.designation),
        FontId::monospace(8.6_f32),
        pal.accent_bright,
    );
    let fidelity = if let Some(geo) = &model.surface_geo {
        format!("{} · {}T/{}E", model.provenance_label, geo.triangles.len(), model.edges.len())
    } else {
        format!("{} · {}E", model.provenance_label, model.edges.len())
    };
    painter.text(
        Pos2::new(rect.right() - 8.0, rect.top() + 5.0),
        Align2::RIGHT_TOP,
        fidelity,
        FontId::monospace(7.4_f32),
        pal.text_dim,
    );

    // 4. Bottom-left live XYZ orientation triad + AZ/EL/ZOOM readout
    let triad_c = Pos2::new(rect.left() + 18.0, rect.bottom() - 24.0);
    let triad_len = 11.0_f32;
    for (axis, lbl, col) in [
        (Vec3::X, "X", pal.err),
        (Vec3::Y, "Y", pal.ok),
        (Vec3::Z, "Z", pal.info),
    ] {
        let r = rot(axis);
        let tip = Pos2::new(triad_c.x + r.x * triad_len, triad_c.y - r.y * triad_len);
        painter.line_segment([triad_c, tip], Stroke::new(1.0_f32, col));
        painter.text(
            Pos2::new(tip.x + r.x * 4.5, tip.y - r.y * 4.5),
            Align2::CENTER_CENTER,
            lbl,
            FontId::monospace(6.8_f32),
            col,
        );
    }
    painter.text(
        Pos2::new(rect.left() + 8.0, rect.bottom() - 5.0),
        Align2::LEFT_BOTTOM,
        format!(
            "AZ {:03.0}°  EL {:+03.0}°  {:.1}×  {}",
            az_deg,
            el_deg,
            view.zoom,
            if view.auto_spin { "AUTO" } else { "ORBIT" }
        ),
        FontId::monospace(7.6_f32),
        pal.text_dim,
    );

    // 5. Bottom-right mathematically accurate physical scale bar (scales live with scroll-wheel zoom!)
    if model.dimensioned && model.scale_meters > 0.5 {
        let px_per_meter = scale / model.scale_meters;
        let nice_meters = [1.0_f32, 2.0, 5.0, 10.0, 20.0, 50.0, 100.0, 200.0]
            .into_iter()
            .find(|&m| m * px_per_meter >= 26.0 && m * px_per_meter <= 74.0)
            .unwrap_or((44.0 / px_per_meter.max(0.01)).round().max(1.0));
        let bar_px = (nice_meters * px_per_meter).clamp(22.0, 78.0);
        let bx1 = rect.right() - 8.0;
        let bx0 = bx1 - bar_px;
        let by = rect.bottom() - 16.0;
        painter.line_segment([Pos2::new(bx0, by), Pos2::new(bx1, by)], Stroke::new(1.1_f32, pal.accent));
        painter.line_segment([Pos2::new(bx0, by - 3.0), Pos2::new(bx0, by + 3.0)], Stroke::new(1.1_f32, pal.accent));
        painter.line_segment([Pos2::new(bx1, by - 3.0), Pos2::new(bx1, by + 3.0)], Stroke::new(1.1_f32, pal.accent));
        painter.text(
            Pos2::new(bx1, rect.bottom() - 5.0),
            Align2::RIGHT_BOTTOM,
            format!("{:.0} m", nice_meters),
            FontId::monospace(7.8_f32),
            pal.text,
        );
    }

    painter.rect_stroke(
        rect,
        CornerRadius::same(2),
        Stroke::new(1.0_f32, pal.border_dim),
        StrokeKind::Inside,
    );

    // Camera & [WIRE | X-RAY | SKINNED] mode toggle pills underneath the viewport
    ui.add_space(4.0_f32);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0_f32;
        if show_view_buttons {
            for (lbl, target_az, target_el, auto) in [
                ("ISO", 34.0_f32, 20.0_f32, true),
                ("PLAN", 0.0_f32, 85.0_f32, false),
                ("SIDE", 0.0_f32, 4.0_f32, false),
                ("FRONT", 90.0_f32, 8.0_f32, false),
            ] {
                if ui
                    .add(
                        egui::Button::new(
                            egui::RichText::new(lbl)
                                .font(FontId::monospace(8.5_f32))
                                .color(pal.text),
                        )
                        .fill(pal.bg_deep)
                        .stroke(Stroke::new(1.0_f32, pal.border_dim))
                        .corner_radius(CornerRadius::same(1)),
                    )
                    .clicked()
                {
                    view.azimuth_deg = target_az;
                    view.elevation_deg = target_el;
                    view.auto_spin = auto;
                }
            }
            if ui
                .add(
                    egui::Button::new(egui::RichText::new("−").font(FontId::monospace(9.5)).color(pal.text))
                        .fill(pal.bg_deep)
                        .stroke(Stroke::new(1.0_f32, pal.border_dim))
                        .corner_radius(CornerRadius::same(1)),
                )
                .clicked()
            {
                view.zoom = (view.zoom * 0.82).clamp(0.65, 2.50);
            }
            if ui
                .add(
                    egui::Button::new(egui::RichText::new("+").font(FontId::monospace(9.5)).color(pal.text))
                        .fill(pal.bg_deep)
                        .stroke(Stroke::new(1.0_f32, pal.border_dim))
                        .corner_radius(CornerRadius::same(1)),
                )
                .clicked()
            {
                view.zoom = (view.zoom * 1.22).clamp(0.65, 2.50);
            }
            if ui
                .add(
                    egui::Button::new(egui::RichText::new("RESET").font(FontId::monospace(8.5)).color(pal.accent_bright))
                        .fill(pal.bg_deep)
                        .stroke(Stroke::new(1.0_f32, pal.border_dim))
                        .corner_radius(CornerRadius::same(1)),
                )
                .clicked()
            {
                view = WireframeViewState::default();
            }
            ui.add_space(4.0_f32);
        }

        // [WIRE] [X-RAY] [SKINNED] CAD display mode toggle pills (available on every site & aircraft!)
        for mode in WireframeRenderMode::ALL {
            let active = view.render_mode == mode;
            if ui
                .add(
                    egui::Button::new(
                        egui::RichText::new(mode.label())
                            .font(FontId::monospace(8.2_f32))
                            .strong()
                            .color(if active { pal.accent_bright } else { pal.text_dim }),
                    )
                    .fill(if active { pal.bg_active } else { pal.bg_deep })
                    .stroke(Stroke::new(
                        1.0_f32,
                        if active { pal.accent } else { pal.border_dim },
                    ))
                    .corner_radius(CornerRadius::same(1)),
                )
                .clicked()
            {
                view.render_mode = mode;
            }
        }
    });

    ui.ctx().data_mut(|d| d.insert_temp(state_id, view));
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_real_world_wireframe_models_generate_valid_geometry() {
        let all_kinds = [
            // 32 Aircraft
            WireframeKind::Boeing737,
            WireframeKind::AirbusA320,
            WireframeKind::Boeing747,
            WireframeKind::Boeing757,
            WireframeKind::Boeing767,
            WireframeKind::Boeing777,
            WireframeKind::Boeing787,
            WireframeKind::AirbusA330,
            WireframeKind::AirbusA340,
            WireframeKind::AirbusA350,
            WireframeKind::AirbusA380,
            WireframeKind::RegionalJet,
            WireframeKind::RegionalJetAft,
            WireframeKind::BusinessJet,
            WireframeKind::TurbopropRegional,
            WireframeKind::GeneralAviationProp,
            WireframeKind::FighterF35,
            WireframeKind::FighterF22,
            WireframeKind::FighterF16,
            WireframeKind::FighterF15,
            WireframeKind::FighterF18,
            WireframeKind::FighterTyphoon,
            WireframeKind::MilitaryAwacs,
            WireframeKind::MilitaryAwacsWedgetail,
            WireframeKind::MilitaryBomberB2,
            WireframeKind::MilitaryUavReaper,
            WireframeKind::MilitaryUavGlobalHawk,
            WireframeKind::MilitaryTransportC17,
            WireframeKind::MilitaryTransportA400M,
            WireframeKind::MilitaryTransportC130,
            WireframeKind::HeliUtility,
            WireframeKind::HeliChinook,
            // 12 Nuclear & Power
            WireframeKind::NuclearPwr,
            WireframeKind::NuclearEpr,
            WireframeKind::NuclearAgr,
            WireframeKind::NuclearBwr,
            WireframeKind::NuclearCandu,
            WireframeKind::NuclearVver,
            WireframeKind::NuclearFloatingBarge,
            WireframeKind::HydroDam,
            WireframeKind::OffshoreWindTurbine,
            WireframeKind::SolarPowerTower,
            WireframeKind::LngTerminal,
            WireframeKind::CoalGasPowerPlant,
            // 12 Ships
            WireframeKind::ShipContainer,
            WireframeKind::ShipOilTanker,
            WireframeKind::ShipLngMoss,
            WireframeKind::ShipBulkCarrier,
            WireframeKind::ShipCruiseLiner,
            WireframeKind::ShipRoRoFerry,
            WireframeKind::ShipTugboat,
            WireframeKind::ShipYacht,
            WireframeKind::ShipNavalFrigate,
            WireframeKind::ShipAircraftCarrier,
            WireframeKind::ShipSubmarine,
            WireframeKind::ShipFishingTrawler,
            // 10 Buildings & Instruments
            WireframeKind::DatacenterCampus,
            WireframeKind::DatacenterCarrierHotel,
            WireframeKind::CableLandingStation,
            WireframeKind::FinancialHub,
            WireframeKind::SkyscraperTower,
            WireframeKind::WeatherStationAwos,
            WireframeKind::RadiationSensor,
            WireframeKind::OceanWeatherBuoy,
            WireframeKind::OceanArgoFloat,
            WireframeKind::OceanGlider,
            // 13 Space, Launch, DSN & NEOs
            WireframeKind::SpaceIss,
            WireframeKind::SpaceTiangong,
            WireframeKind::SpaceHubble,
            WireframeKind::SpaceJwst,
            WireframeKind::SpaceStarlink,
            WireframeKind::SpaceConstellation,
            WireframeKind::SpaceGnss,
            WireframeKind::SpaceSatellite,
            WireframeKind::SpaceLaunchRocket,
            WireframeKind::DsnRadioDish,
            WireframeKind::AsteroidNeo(0),
            WireframeKind::AsteroidNeo(1),
            WireframeKind::AsteroidNeo(2),
        ];
        assert!(all_kinds.len() >= 68);
        for kind in all_kinds {
            let m = get_wireframe(kind);
            assert!(!m.verts.is_empty(), "{kind:?} has no vertices");
            assert!(m.edges.len() >= 24, "{kind:?} unexpectedly low edge count: {}", m.edges.len());
            for v in &m.verts {
                assert!(v[0].is_finite() && v[1].is_finite() && v[2].is_finite());
            }
            for e in &m.edges {
                assert!(e.a < m.verts.len() && e.b < m.verts.len());
            }
            if let Some(geo) = &m.surface_geo {
                assert!(!geo.triangles.is_empty(), "{kind:?} surface_geo has no triangles");
                assert_eq!(geo.triangles.len(), geo.normals.len());
                assert_eq!(geo.triangles.len(), geo.tri_materials.len());
                for &[ia, ib, ic] in &geo.triangles {
                    assert!((ia as usize) < geo.positions.len());
                    assert!((ib as usize) < geo.positions.len());
                    assert!((ic as usize) < geo.positions.len());
                }
            }
        }
        // NASA-baseline ISS must carry rich high-fidelity geometry (truss + 8 solar wings + radiators + modules)
        let iss = get_wireframe(WireframeKind::SpaceIss);
        assert!(iss.edges.len() >= 400, "ISS fidelity too low: {} edges", iss.edges.len());
        assert!(iss.surface_geo.as_ref().unwrap().triangles.len() >= 200);
    }

    #[test]
    fn flagship_nuclear_sites_have_durable_slugs_and_accurate_blueprints() {
        let plants = crate::feeds::global_intel::load_global_power_plants();
        let nukes: Vec<_> = plants
            .iter()
            .filter(|p| p.kind == PowerPlantKind::Nuclear)
            .collect();
        assert!(nukes.len() >= 74, "Expected >= 74 nuclear plants, got {}", nukes.len());

        // Every nuclear plant must have a durable non-positional slug (never npp_0, npp_1, etc.)
        let mut seen = std::collections::HashSet::new();
        for p in &nukes {
            assert!(seen.insert(p.id.as_str()), "Duplicate slug: {}", p.id);
            assert_eq!(p.id, p.site_slug);
            let suffix = p.id.strip_prefix("npp_").expect("nuclear slug must start with npp_");
            assert!(
                !suffix.chars().all(|c| c.is_ascii_digit()),
                "Fragile positional slug detected: {}",
                p.id
            );
            let wf = get_power_plant_wireframe(p);
            assert!(wf.surface_geo.is_some(), "{} missing surface_geo", p.id);
        }

        // Flagship assertions
        let sizewell = nukes.iter().find(|p| p.id == "npp_uk_sizewell_b").expect("Sizewell B missing");
        assert_eq!(sizewell.reactor_family, ReactorFamily::Pwr);
        assert_eq!(sizewell.cooling_system.natural_draft_tower_count(), 0);
        let sz_wf = get_power_plant_wireframe(sizewell);
        assert_eq!(sz_wf.provenance_label, "CURATED BLUEPRINT");

        let gravelines = nukes.iter().find(|p| p.id == "npp_fr_gravelines").expect("Gravelines missing");
        assert_eq!(gravelines.reactors_or_units, 6);
        assert_eq!(gravelines.cooling_system.natural_draft_tower_count(), 0);

        let heysham = nukes.iter().find(|p| p.id == "npp_uk_heysham").expect("Heysham missing");
        assert_eq!(heysham.reactor_family, ReactorFamily::Agr);
        assert_eq!(heysham.cooling_system.natural_draft_tower_count(), 0);

        let chooz = nukes.iter().find(|p| p.id == "npp_fr_chooz_b").expect("Chooz B missing");
        assert_eq!(chooz.cooling_system.natural_draft_tower_count(), 2);

        let byron = nukes.iter().find(|p| p.id == "npp_us_byron").expect("Byron missing");
        assert_eq!(byron.cooling_system.natural_draft_tower_count(), 2);

        let palo_verde = nukes.iter().find(|p| p.id == "npp_us_palo_verde").expect("Palo Verde missing");
        assert_eq!(palo_verde.cooling_system.natural_draft_tower_count(), 0);
    }

    #[test]
    fn all_32_aircraft_have_closed_model_geometry_and_outward_normals() {
        let aircraft = [
            WireframeKind::Boeing737,
            WireframeKind::AirbusA320,
            WireframeKind::Boeing747,
            WireframeKind::Boeing757,
            WireframeKind::Boeing767,
            WireframeKind::Boeing777,
            WireframeKind::Boeing787,
            WireframeKind::AirbusA330,
            WireframeKind::AirbusA340,
            WireframeKind::AirbusA350,
            WireframeKind::AirbusA380,
            WireframeKind::RegionalJet,
            WireframeKind::RegionalJetAft,
            WireframeKind::BusinessJet,
            WireframeKind::TurbopropRegional,
            WireframeKind::GeneralAviationProp,
            WireframeKind::FighterF35,
            WireframeKind::FighterF22,
            WireframeKind::FighterF16,
            WireframeKind::FighterF15,
            WireframeKind::FighterF18,
            WireframeKind::FighterTyphoon,
            WireframeKind::MilitaryAwacs,
            WireframeKind::MilitaryAwacsWedgetail,
            WireframeKind::MilitaryBomberB2,
            WireframeKind::MilitaryUavReaper,
            WireframeKind::MilitaryUavGlobalHawk,
            WireframeKind::MilitaryTransportC17,
            WireframeKind::MilitaryTransportA400M,
            WireframeKind::MilitaryTransportC130,
            WireframeKind::HeliUtility,
            WireframeKind::HeliChinook,
        ];
        assert_eq!(aircraft.len(), 32);
        for kind in aircraft {
            let wf = get_wireframe(kind);
            let geo = wf
                .surface_geo
                .as_ref()
                .unwrap_or_else(|| panic!("{kind:?} missing surface_geo"));
            assert!(geo.triangles.len() >= 200, "{kind:?} too few tris: {}", geo.triangles.len());
            assert!(
                geo.edges.iter().any(|e| e.kind == EdgeKind::Silhouette && e.face_a.is_some()),
                "{kind:?} missing face-linked silhouette edges"
            );
            // Signed volume check confirms CCW outward winding on the closed airframe shell
            let mut signed_vol6 = 0.0_f64;
            for (ti, &[ia, ib, ic]) in geo.triangles.iter().enumerate() {
                let a = Vec3::from_array(geo.positions[ia as usize]);
                let b = Vec3::from_array(geo.positions[ib as usize]);
                let c = Vec3::from_array(geo.positions[ic as usize]);
                assert!(a.is_finite() && b.is_finite() && c.is_finite(), "{kind:?} non-finite vert");
                let n = Vec3::from_array(geo.normals[ti]);
                assert!(n.is_finite() && n.length() > 0.9, "{kind:?} bad normal at tri {ti}");
                signed_vol6 += a.as_dvec3().dot(b.as_dvec3().cross(c.as_dvec3()));
            }
            assert!(
                signed_vol6 > 0.0,
                "{kind:?} expected positive outward signed volume, got {signed_vol6}"
            );
        }
    }

    #[test]
    fn aircraft_type_classifier_matches_key_airframes() {
        assert_eq!(classify_aircraft_wireframe("B738", "A3", false), WireframeKind::Boeing737);
        assert_eq!(classify_aircraft_wireframe("A20N", "A3", false), WireframeKind::AirbusA320);
        assert_eq!(classify_aircraft_wireframe("B744", "A5", false), WireframeKind::Boeing747);
        assert_eq!(classify_aircraft_wireframe("A333", "A5", false), WireframeKind::AirbusA330);
        assert_eq!(classify_aircraft_wireframe("B752", "A4", false), WireframeKind::Boeing757);
        assert_eq!(classify_aircraft_wireframe("E190", "A3", false), WireframeKind::RegionalJet);
        assert_eq!(classify_aircraft_wireframe("GLF6", "A2", false), WireframeKind::BusinessJet);
        assert_eq!(classify_aircraft_wireframe("C172", "A1", false), WireframeKind::GeneralAviationProp);
        assert_eq!(classify_aircraft_wireframe("F35", "A2", true), WireframeKind::FighterF35);
        assert_eq!(classify_aircraft_wireframe("F15", "A2", true), WireframeKind::FighterF15);
        assert_eq!(classify_aircraft_wireframe("E3CF", "A5", true), WireframeKind::MilitaryAwacs);
        assert_eq!(classify_aircraft_wireframe("B2", "A5", true), WireframeKind::MilitaryBomberB2);
        assert_eq!(classify_aircraft_wireframe("MQ9", "A1", true), WireframeKind::MilitaryUavReaper);
        assert_eq!(classify_aircraft_wireframe("C17", "A5", true), WireframeKind::MilitaryTransportC17);
        assert_eq!(classify_aircraft_wireframe("CH47", "A7", true), WireframeKind::HeliChinook);
        // 8 new real-world family splits
        assert_eq!(classify_aircraft_wireframe("B763", "A4", false), WireframeKind::Boeing767);
        assert_eq!(classify_aircraft_wireframe("KC46", "A5", true), WireframeKind::Boeing767);
        assert_eq!(classify_aircraft_wireframe("A346", "A5", false), WireframeKind::AirbusA340);
        assert_eq!(classify_aircraft_wireframe("CRJ9", "A3", false), WireframeKind::RegionalJetAft);
        assert_eq!(classify_aircraft_wireframe("E145", "A3", false), WireframeKind::RegionalJetAft);
        assert_eq!(classify_aircraft_wireframe("MD82", "A3", false), WireframeKind::RegionalJetAft);
        assert_eq!(classify_aircraft_wireframe("B712", "A3", false), WireframeKind::RegionalJetAft);
        assert_eq!(classify_aircraft_wireframe("F22", "A2", true), WireframeKind::FighterF22);
        assert_eq!(classify_aircraft_wireframe("F18", "A2", true), WireframeKind::FighterF18);
        assert_eq!(classify_aircraft_wireframe("FA18", "A2", true), WireframeKind::FighterF18);
        assert_eq!(classify_aircraft_wireframe("E737", "A4", true), WireframeKind::MilitaryAwacsWedgetail);
        assert_eq!(classify_aircraft_wireframe("A400", "A5", true), WireframeKind::MilitaryTransportA400M);
        assert_eq!(classify_aircraft_wireframe("Q4", "A1", true), WireframeKind::MilitaryUavGlobalHawk);
        assert_eq!(classify_aircraft_wireframe("RQ4", "A2", true), WireframeKind::MilitaryUavGlobalHawk);
        // Unknown military aircraft must not blindly default to FighterF35
        assert_eq!(classify_aircraft_wireframe("UNKN", "A5", true), WireframeKind::MilitaryTransportC130);
        assert_eq!(classify_aircraft_wireframe("UNKN", "A3", true), WireframeKind::MilitaryTransportC130);
        assert_eq!(classify_aircraft_wireframe("UNKN", "A7", true), WireframeKind::HeliUtility);
        assert_eq!(classify_aircraft_wireframe("UNKN", "A2", true), WireframeKind::FighterF16);
        assert_eq!(classify_aircraft_wireframe("UNKN", "A1", true), WireframeKind::BusinessJet);
    }

    #[test]
    fn ship_and_satellite_classifiers_cover_expanded_library() {
        assert_eq!(classify_ship_wireframe_detailed(ShipCategory::Passenger, 60, "", "SYMPHONY OF THE SEAS"), WireframeKind::ShipCruiseLiner);
        assert_eq!(classify_ship_wireframe_detailed(ShipCategory::Passenger, 60, "", "STENA BRITANNICA FERRY"), WireframeKind::ShipRoRoFerry);
        assert_eq!(classify_ship_wireframe_detailed(ShipCategory::Special, 52, "", "SVITZER MERSEY"), WireframeKind::ShipTugboat);
        assert_eq!(classify_ship_wireframe_detailed(ShipCategory::Cargo, 70, "", "STAR BULKER"), WireframeKind::ShipBulkCarrier);
        assert_eq!(classify_ship_wireframe_detailed(ShipCategory::Military, 35, "", "USS GERALD R FORD AIRCRAFT CARRIER"), WireframeKind::ShipAircraftCarrier);
        assert_eq!(classify_satellite_wireframe(ISS_NORAD_ID, "ISS (ZARYA)", SatelliteCategory::SpaceStation), WireframeKind::SpaceIss);
        assert_eq!(classify_satellite_wireframe(TIANGONG_NORAD_ID, "CSS (TIANHE)", SatelliteCategory::SpaceStation), WireframeKind::SpaceTiangong);
        assert_eq!(classify_satellite_wireframe(HUBBLE_NORAD_ID, "HST", SatelliteCategory::Science), WireframeKind::SpaceHubble);
        assert_eq!(classify_satellite_wireframe(99999, "STARLINK-3142", SatelliteCategory::Communications), WireframeKind::SpaceStarlink);
        assert_eq!(classify_satellite_wireframe(88888, "GPS BIII-04", SatelliteCategory::NavigationGps), WireframeKind::SpaceGnss);
    }
}
