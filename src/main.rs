use clap::Parser;

use terra_mctl::config::{
    AppConfig, ClockBadgePosition, HudMode, LayerPreset, MapStyle, ProjectionMode, StyleTheme,
    WallpaperLayer, WallpaperPauseMode,
};
use terra_mctl::quality::QualityPreset;

/// TERRA-MCTL — 1:1 WGS-84 Real-Time Planetary & Oceanic Observatory
#[derive(Parser, Debug)]
#[command(name = "terra-mctl", version, about)]
struct Cli {
    /// Visual style theme: mctl-green, mctl-amber, matrix, crisp-modern, ultra-orbital, nostromo, telemetry
    #[arg(short, long)]
    theme: Option<String>,

    /// Projection mode: globe | flat
    #[arg(short, long)]
    projection: Option<String>,

    /// Surface map imagery style: vector | satellite | hybrid
    #[arg(long)]
    map_style: Option<String>,

    /// Initial headless camera view: orbital | cockpit | chase
    #[arg(long)]
    camera_view: Option<String>,

    /// Layer preset: all | weather | storms | aviation | maritime | rail | defense | orbital | energy | finance | infra | seismic | biosphere | clean | news | cams
    #[arg(long)]
    preset: Option<String>,

    /// Attach natively as a desktop live wallpaper (Wayland wlr-layer-shell on Linux, WorkerW on Windows)
    #[arg(long)]
    wallpaper: bool,

    /// Target Wayland monitor output name for --wallpaper (e.g. DP-1; defaults to primary landscape monitor)
    #[arg(long)]
    monitor: Option<String>,

    /// Target FPS cap for --wallpaper mode (10..120, default 30)
    #[arg(long)]
    wallpaper_fps: Option<u32>,

    /// Auto-pause policy for Linux Wayland/Hyprland --wallpaper mode: auto | focus | fullscreen | never
    #[arg(long)]
    wallpaper_pause: Option<String>,

    /// Wayland wlr-layer-shell layer for --wallpaper mode: background | bottom
    #[arg(long)]
    wallpaper_layer: Option<String>,

    /// Corner position for the passive/wallpaper UTC clock badge: bottom-left | bottom-right | top-left | top-right | hidden
    #[arg(long, alias = "badge-position")]
    clock_position: Option<String>,

    /// Graphics quality preset override: auto | ultra | high | balanced | eco
    #[arg(long)]
    quality: Option<String>,

    /// Borderless window (ideal for Wallpaper Engine Application Wallpaper / Lively)
    #[arg(long)]
    borderless: bool,

    /// Fullscreen borderless mode
    #[arg(long)]
    fullscreen: bool,

    /// Hide Mission Control HUD on startup (toggle anytime with H)
    #[arg(long)]
    no_hud: bool,

    /// Enable optional retro CRT post-processing scanlines
    #[arg(long)]
    crt: bool,

    /// Disable automatic gentle orbital rotation
    #[arg(long)]
    no_rotate: bool,

    /// Optional free OpenWeatherMap API key for global multi-zoom cloud/precip/wind/temp tiles
    #[arg(long, env = "OPENWEATHER_API_KEY")]
    openweather_key: Option<String>,

    /// Optional free Open Waters AIS token (primary long-term global AIS stream; anonymous works too!)
    #[arg(long, env = "OPENWATERS_API_KEY")]
    openwaters_key: Option<String>,

    /// Optional free NASA Open API key (upgrades NeoWs Asteroids & DONKI CMEs to 1k/hr)
    #[arg(long, env = "NASA_API_KEY")]
    nasa_api_key: Option<String>,

    /// Optional free NASA FIRMS MAP_KEY for orbital VIIRS thermal hotspots
    #[arg(long, env = "NASA_FIRMS_KEY")]
    nasa_firms_key: Option<String>,

    /// Optional free OpenAQ v3 API key for live global PM2.5/NO2/O3 air quality sensors
    #[arg(long, env = "OPENAQ_API_KEY")]
    openaq_key: Option<String>,

    /// Optional free Cloudflare Radar API token for live global Internet outages
    #[arg(long, env = "CLOUDFLARE_RADAR_TOKEN")]
    cloudflare_radar_token: Option<String>,

    /// Optional free FRED API key for live Brent oil & US 10Y Treasury yields
    #[arg(long, env = "FRED_API_KEY")]
    fred_key: Option<String>,

    /// Optional free ACLED API key for geolocated armed conflict events
    #[arg(long, env = "ACLED_API_KEY")]
    acled_key: Option<String>,

    /// Optional ACLED registered account email
    #[arg(long, env = "ACLED_EMAIL")]
    acled_email: Option<String>,

    /// Optional free Argovis API key for expanded robotic ocean float queries
    #[arg(long, env = "ARGOVIS_API_KEY")]
    argovis_key: Option<String>,

    /// Optional local terra-relay URL (e.g. http://127.0.0.1:8787)
    #[arg(long)]
    relay: Option<String>,

    /// Initial camera latitude (degrees)
    #[arg(long, default_value_t = 24.0, allow_hyphen_values = true)]
    lat: f64,

    /// Initial camera longitude (degrees)
    #[arg(long, default_value_t = -18.0, allow_hyphen_values = true)]
    lon: f64,

    /// Initial camera altitude above Earth surface (km)
    #[arg(long, default_value_t = 14500.0)]
    altitude_km: f64,

    /// Initial tilted orbital camera pitch angle in degrees (0..55, ideal for 3D buildings)
    #[arg(long, default_value_t = 0.0)]
    tilt: f64,

    /// Chase camera angle preset for headless screenshots (rear | close | wing | top)
    #[arg(long)]
    chase_angle: Option<String>,

    /// Render a single high-res headless PNG screenshot and exit
    #[arg(long)]
    screenshot: Option<String>,

    /// Record a live headless MP4 video via ffmpeg and exit
    #[arg(long)]
    record_video: Option<String>,

    /// Recording duration in seconds for --record-video
    #[arg(long, default_value_t = 12)]
    record_secs: u32,

    /// Recording frame rate (FPS) for --record-video
    #[arg(long, default_value_t = 24)]
    record_fps: u32,

    /// Optional camera/UI choreography script for --record-video (uk-rail | eu-rail | news-health | new-layers)
    #[arg(long)]
    demo_script: Option<String>,

    /// Include Mission Control HUD, badges, legends & callouts in headless --screenshot PNGs
    #[arg(long)]
    render_hud: bool,

    /// Pre-select a target type in headless --screenshot (nuclear | plant:<slug> | aircraft | train | balloon | chokepoint | datacenter | weather | news | ship)
    #[arg(long)]
    select_target: Option<String>,

    /// Open the full Dossier or Article Reader modal in headless --screenshot
    #[arg(long)]
    open_dossier: bool,

    /// Open the [F8] System & Endpoint Health Monitor drawer in headless --screenshot
    #[arg(long)]
    open_health: bool,

    /// Seconds to wait for live API feeds before capturing --screenshot
    #[arg(long, default_value_t = 7)]
    wait_live_secs: u64,

    /// Screenshot width in pixels
    #[arg(long, default_value_t = 1920)]
    width: u32,

    /// Screenshot height in pixels
    #[arg(long, default_value_t = 1080)]
    height: u32,
}

fn main() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();
    let cli = Cli::parse();

    let mut config = AppConfig::default();
    config.load_persisted();

    if let Some(ref t) = cli.theme {
        if let Some(theme) = StyleTheme::from_name(t) {
            config.theme = theme;
        }
    }
    if let Some(ref p) = cli.projection {
        config.projection = match p.trim().to_ascii_lowercase().as_str() {
            "flat" | "2d" | "mctl" | "map" => ProjectionMode::FlatMctl,
            _ => ProjectionMode::Globe3D,
        };
    }
    if let Some(ref ms) = cli.map_style {
        config.map_style = match ms.trim().to_ascii_lowercase().as_str() {
            "sat" | "satellite" => MapStyle::Satellite,
            "hyb" | "hybrid" => MapStyle::Hybrid,
            _ => MapStyle::Vector,
        };
    }
    if let Some(ref p) = cli.preset {
        if matches!(p.trim().to_ascii_lowercase().as_str(), "cams" | "world-cams" | "cameras") {
            config.layers.apply_preset(LayerPreset::MinimalGeo);
            config.active_preset = None;
            config.world_cams = true;
        } else if let Some(pr) = LayerPreset::from_name(p) {
            config.world_cams = false;
            config.layers.apply_preset(pr);
            config.active_preset = Some(pr);
        }
    }
    config.wallpaper_mode = cli.wallpaper;
    config.wallpaper_monitor = cli.monitor;
    if let Some(fps) = cli.wallpaper_fps {
        config.quality_overrides.wallpaper_fps_cap = Some(fps.clamp(10, 120));
    }
    if let Some(ref mode) = cli.wallpaper_pause {
        if let Some(parsed) = WallpaperPauseMode::from_name(mode) {
            config.wallpaper_pause = parsed;
        }
    }
    if let Some(ref layer) = cli.wallpaper_layer {
        if let Some(parsed) = WallpaperLayer::from_name(layer) {
            config.wallpaper_layer = parsed;
        }
    }
    if let Some(ref pos) = cli.clock_position {
        if let Some(parsed) = ClockBadgePosition::from_name(pos) {
            config.clock_badge_position = parsed;
        }
    }
    if let Some(ref q) = cli.quality {
        config.quality_preset = match q.trim().to_ascii_lowercase().as_str() {
            "ultra" | "desktop-ultra" => QualityPreset::DesktopUltra,
            "high" | "desktop-high" => QualityPreset::DesktopHigh,
            "balanced" | "desktop-balanced" => QualityPreset::DesktopBalanced,
            "eco" | "wallpaper-eco" => QualityPreset::WallpaperEco,
            _ => QualityPreset::Auto,
        };
    }
    config.borderless = cli.borderless || cli.wallpaper;
    config.fullscreen = cli.fullscreen;
    config.show_hud = !cli.no_hud;
    if cli.wallpaper {
        config.hud_mode = HudMode::Passive;
    }
    config.render_hud_in_screenshot = cli.render_hud;
    config.layers.crt_fx = cli.crt;
    if cli.no_rotate {
        config.auto_rotate = false;
    }
    if cli.openweather_key.is_some() {
        config.openweather_api_key = cli.openweather_key;
    }
    if cli.openwaters_key.is_some() {
        config.openwaters_api_key = cli.openwaters_key;
    }
    if cli.nasa_api_key.is_some() {
        config.nasa_api_key = cli.nasa_api_key;
    }
    if cli.nasa_firms_key.is_some() {
        config.nasa_firms_key = cli.nasa_firms_key;
    }
    if cli.openaq_key.is_some() {
        config.openaq_api_key = cli.openaq_key;
    }
    if cli.cloudflare_radar_token.is_some() {
        config.cloudflare_radar_token = cli.cloudflare_radar_token;
    }
    if cli.fred_key.is_some() {
        config.fred_api_key = cli.fred_key;
    }
    if cli.acled_key.is_some() {
        config.acled_api_key = cli.acled_key;
    }
    if cli.acled_email.is_some() {
        config.acled_email = cli.acled_email;
    }
    if cli.argovis_key.is_some() {
        config.argovis_api_key = cli.argovis_key;
    }
    if cli.relay.is_some() {
        config.relay_url = cli.relay;
    }
    config.initial_lat_deg = cli.lat;
    config.initial_lon_deg = cli.lon;
    config.initial_altitude_km = cli.altitude_km;
    config.initial_tilt_deg = cli.tilt.clamp(0.0, 55.0);
    config.screenshot_width = cli.width;
    config.screenshot_height = cli.height;
    config.screenshot_select_target = cli.select_target;
    config.screenshot_camera_view = cli.camera_view;
    config.screenshot_chase_angle = cli.chase_angle;
    config.screenshot_open_dossier = cli.open_dossier;
    config.screenshot_open_health = cli.open_health;

    if let Some(path) = cli.screenshot {
        if let Err(e) = terra_mctl::render_headless_screenshot(config, &path, cli.wait_live_secs) {
            eprintln!("Screenshot render failed: {e}");
            std::process::exit(1);
        }
        return;
    }

    if let Some(path) = cli.record_video {
        if let Err(e) = terra_mctl::render_headless_video(
            config,
            &path,
            cli.wait_live_secs,
            cli.record_secs,
            cli.record_fps,
            cli.demo_script.as_deref(),
        ) {
            eprintln!("Video render failed: {e}");
            std::process::exit(1);
        }
        return;
    }

    terra_mctl::run_app(config);
}
