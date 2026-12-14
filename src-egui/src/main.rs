//! Native pure-Rust egui entry point for LexiShield.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod i18n;
mod tabs;
mod theme;

use app::LexiApp;
use eframe::egui;

fn main() -> eframe::Result<()> {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();
    log::info!(
        "Starting LexiShield native egui v{}",
        env!("CARGO_PKG_VERSION")
    );

    let native_options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("LexiShield")
            .with_inner_size([1160.0, 720.0])
            .with_min_inner_size([900.0, 560.0]),
        ..Default::default()
    };

    eframe::run_native(
        "LexiShield",
        native_options,
        Box::new(|cc| Ok(Box::new(LexiApp::new(cc)))),
    )
}
