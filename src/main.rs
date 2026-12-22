mod config;
mod coords;
mod input;
mod mcp;
mod orchestrator;
mod overlay;
mod uia;
mod vision;
mod windows_mgr;

use config::Settings;
use coords::enable_dpi_awareness;
use mcp::{run_stdio_server, AppState};
use std::env;

fn main() {
    enable_dpi_awareness();
    let mut settings = Settings::from_env();

    for arg in env::args().skip(1) {
        match arg.as_str() {
            "--dry-run" => settings.dry_run = true,
            "--no-failsafe" => settings.failsafe = false,
            "--no-overlay" => settings.overlay_enabled = false,
            "--no-smooth" => settings.smooth_mouse = false,
            "--help" | "-h" => {
                eprintln!("computer-use-rs [--dry-run] [--no-failsafe] [--no-overlay] [--no-smooth]");
                return;
            }
            _ => {}
        }
    }

    let state = AppState::new(settings);
    run_stdio_server(state);
}
