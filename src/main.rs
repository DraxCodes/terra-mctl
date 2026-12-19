use clap::Parser;

use terra_mctl::config::{AppConfig, LayerPreset, ProjectionMode, StyleTheme};

/// TERRA-MCTL — 1:1 WGS-84 Real-Time Planetary & Oceanic Observatory
#[derive(Parser, Debug)]
#[command(name = "terra-mctl", version, about)]
struct Cli {
    /// Visual style theme: mctl-green, mctl-amber, matrix, crisp-modern, ultra-orbital, nostromo
    #[arg(short, long, default_value = "mctl-green")]
    theme: String,

    /// Projection mode: globe | flat
    #[arg(short, long, default_value = "globe")]
    projection: String,

    /// Layer preset: all | orbital | ocean | storms | infra | clean
    #[arg(long)]
    preset: Option<String>,

    /// Attach natively behind Windows desktop icons (WorkerW wallpaper mode)
    #[arg(long)]
    wallpaper: bool,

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

    /// Optional free Open Waters AIS token (anonymous works out of the box!)
    #[arg(long, env = "OPENWATERS_API_KEY")]
    openwaters_key: Option<String>,

    /// Optional free AISStream.io API key for global real-time AIS WebSocket vessels
    #[arg(long, env = "AISSTREAM_API_KEY")]
    aisstream_key: Option<String>,

    /// Optional free NASA FIRMS MAP_KEY for orbital VIIRS thermal hotspots
    #[arg(long, env = "NASA_FIRMS_KEY")]
    nasa_firms_key: Option<String>,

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

    /// Render a single high-res headless PNG screenshot and exit
    #[arg(long)]
    screenshot: Option<String>,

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
    if let Some(theme) = StyleTheme::from_name(&cli.theme) {
        config.theme = theme;
    }
    config.projection = match cli.projection.trim().to_ascii_lowercase().as_str() {
        "flat" | "2d" | "mctl" | "map" => ProjectionMode::FlatMctl,
        _ => ProjectionMode::Globe3D,
    };
    if let Some(ref p) = cli.preset {
        let preset = match p.trim().to_ascii_lowercase().as_str() {
            "orbital" | "space" => Some(LayerPreset::Orbital),
            "ocean" | "sea" | "marine" => Some(LayerPreset::OceanScience),
            "storms" | "storm" | "weather" => Some(LayerPreset::StormWatch),
            "infra" | "infrastructure" | "net" => Some(LayerPreset::Infrastructure),
            "clean" | "minimal" => Some(LayerPreset::MinimalGeo),
            "all" | "live" => Some(LayerPreset::AllLive),
            _ => None,
        };
        if let Some(pr) = preset {
            config.layers.apply_preset(pr);
        }
    }
    config.wallpaper_mode = cli.wallpaper;
    config.borderless = cli.borderless || cli.wallpaper;
    config.fullscreen = cli.fullscreen;
    config.show_hud = !cli.no_hud && !cli.wallpaper;
    config.layers.crt_fx = cli.crt;
    if cli.no_rotate {
        config.auto_rotate = false;
    }
    config.openwaters_api_key = cli.openwaters_key;
    config.aisstream_api_key = cli.aisstream_key;
    config.nasa_firms_key = cli.nasa_firms_key;
    config.acled_api_key = cli.acled_key;
    config.acled_email = cli.acled_email;
    config.argovis_api_key = cli.argovis_key;
    config.relay_url = cli.relay;
    config.initial_lat_deg = cli.lat;
    config.initial_lon_deg = cli.lon;
    config.initial_altitude_km = cli.altitude_km;
    config.screenshot_width = cli.width;
    config.screenshot_height = cli.height;

    if let Some(path) = cli.screenshot {
        if let Err(e) = terra_mctl::render_headless_screenshot(config, &path, cli.wait_live_secs) {
            eprintln!("Screenshot render failed: {e}");
            std::process::exit(1);
        }
        return;
    }

    terra_mctl::run_app(config);
}
