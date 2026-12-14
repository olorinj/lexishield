//! Binario de escritorio para la interfaz nativa Slint de LexiShield.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    let _ = env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info"))
        .try_init();

    if let Err(err) = lexishield_slint::run_app() {
        log::error!("Error fatal ejecutando LexiShield Slint: {err}");
        std::process::exit(1);
    }
}
