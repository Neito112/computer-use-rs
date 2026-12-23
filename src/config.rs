use std::env;

#[derive(Debug, Clone)]
pub struct Settings {
    pub dry_run: bool,
    pub failsafe: bool,
    pub overlay_enabled: bool,
    pub smooth_mouse: bool,
    pub smooth_duration_ms: u64,
    pub cursor_linger_s: f64,
    pub cursor_fade_s: f64,
    pub max_dimension: u32,
    pub jpeg_quality: u8,
    pub lease_ttl_ms: u64,
    pub human_like: bool,
    pub use_scancode: bool,
}

fn env_bool(name: &str, default: bool) -> bool {
    match env::var(name) {
        Ok(v) => matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes" | "on"),
        Err(_) => default,
    }
}

fn env_u64(name: &str, default: u64) -> u64 {
    env::var(name)
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok())
        .unwrap_or(default)
}

fn env_f64(name: &str, default: f64) -> f64 {
    env::var(name)
        .ok()
        .and_then(|v| v.trim().parse::<f64>().ok())
        .unwrap_or(default)
}

impl Settings {
    pub fn from_env() -> Self {
        Self {
            dry_run: env_bool("COMPUTER_USE_DRY_RUN", false),
            failsafe: env_bool("COMPUTER_USE_FAILSAFE", true),
            overlay_enabled: env_bool("COMPUTER_USE_OVERLAY", true),
            smooth_mouse: env_bool("COMPUTER_USE_SMOOTH_MOUSE", true),
            smooth_duration_ms: env_u64("COMPUTER_USE_SMOOTH_DURATION_MS", 180),
            cursor_linger_s: env_f64("COMPUTER_USE_CURSOR_LINGER_S", 8.0).max(0.0),
            cursor_fade_s: env_f64("COMPUTER_USE_CURSOR_FADE_S", 1.2).max(0.05),
            max_dimension: (env_u64("COMPUTER_USE_MAX_DIM", 1280) as u32).max(256),
            jpeg_quality: (env_u64("COMPUTER_USE_JPEG_QUALITY", 80) as u8).clamp(10, 100),
            lease_ttl_ms: env_u64("COMPUTER_USE_LEASE_TTL_MS", 15_000).max(500),
            human_like: env_bool("COMPUTER_USE_HUMAN_LIKE", true),
            use_scancode: env_bool("COMPUTER_USE_SCANCODE", true),
        }
    }
}
