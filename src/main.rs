#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
#![allow(deprecated)]

mod app;
mod cache;
mod decoder;
mod image;
mod input;
mod navigation;
mod platform;
mod renderer;
mod settings;
mod thumbnails;
mod ui;
mod update;
mod utils;
mod window;

use winit::event_loop::EventLoop;

fn init_logging() {
    use tracing_subscriber::EnvFilter;
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("luma=info,wgpu=warn,naga=warn"));
    // A GUI-subsystem executable has no console: log to a file in release builds.
    if cfg!(all(windows, not(debug_assertions))) {
        if let Some(dir) = settings::Settings::config_path().and_then(|p| p.parent().map(|d| d.to_path_buf())) {
            let _ = std::fs::create_dir_all(&dir);
            if let Ok(file) = std::fs::File::create(dir.join("luma.log")) {
                tracing_subscriber::fmt().with_env_filter(filter).with_ansi(false).with_writer(std::sync::Mutex::new(file)).init();
                return;
            }
        }
    }
    tracing_subscriber::fmt().with_env_filter(filter).init();
}

fn main() {
    utils::mark_start();
    init_logging();
    let initial = std::env::args_os().skip(1).map(std::path::PathBuf::from).find(|p| p.exists());
    let event_loop = match EventLoop::<app::UserEvent>::with_user_event().build() {
        Ok(el) => el,
        Err(e) => {
            eprintln!("cannot create event loop: {e}");
            std::process::exit(1);
        }
    };
    let mut app = app::App::new(event_loop.create_proxy(), initial);
    if let Err(e) = event_loop.run_app(&mut app) {
        tracing::error!("event loop error: {e}");
    }
}
