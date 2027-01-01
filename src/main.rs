#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod annotation;
mod app;
mod capture;
mod config;
mod events;
mod history;
mod hotkeys;
mod tray;
mod ui;
mod video;
mod win32;

use std::fs::OpenOptions;

use eframe::egui;
use tracing_subscriber::{fmt, layer::SubscriberExt, util::SubscriberInitExt, EnvFilter};

fn init_logging() {
    let data_dir = config::app_data_dir();
    let _ = std::fs::create_dir_all(&data_dir);
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));

    let log_file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(config::log_path())
        .ok();

    match log_file {
        Some(file) => {
            let file_layer = fmt::layer().with_ansi(false).with_writer(file);
            #[cfg(debug_assertions)]
            {
                let stderr_layer = fmt::layer().with_writer(std::io::stderr);
                let _ = tracing_subscriber::registry()
                    .with(filter)
                    .with(file_layer)
                    .with(stderr_layer)
                    .try_init();
            }
            #[cfg(not(debug_assertions))]
            {
                let _ = tracing_subscriber::registry()
                    .with(filter)
                    .with(file_layer)
                    .try_init();
            }
        }
        None => {
            let _ = tracing_subscriber::registry()
                .with(filter)
                .with(fmt::layer().with_writer(std::io::stderr))
                .try_init();
        }
    }
}

fn main() -> eframe::Result<()> {
    // CRITICAL: Must be the very first executable line so Per-Monitor V2 DPI scaling aligns
    // physical screen capture pixels with egui logical coordinates.
    win32::enable_per_monitor_dpi_awareness();

    // Prevent duplicate QuickCap instances and tray icons.
    let mutex_guard =
        win32::acquire_single_instance_mutex("Global\\QuickCap_SingleInstance_Mutex_v1");
    if mutex_guard.is_none() {
        return Ok(());
    }

    init_logging();
    tracing::info!("Starting QuickCap v{}", env!("CARGO_PKG_VERSION"));

    let mut cfg = config::load_config();
    if cfg.general.start_with_windows != win32::is_start_with_windows_enabled() {
        // Keep config accurate with actual registry state on startup if user toggled outside app.
        cfg.general.start_with_windows = win32::is_start_with_windows_enabled();
    }
    if let Err(err) = config::ensure_dirs(&cfg) {
        tracing::warn!("Could not ensure output directories: {err}");
    }

    // Keep the root viewport technically visible at [0, 0] (1x1 px) without OpenGL transparency;
    // win32::configure_root_host_window applies WS_EX_LAYERED + LWA_ALPHA=0 so it is invisible and
    // click-through at the OS level while DWM never treats it as occluded.
    let viewport = egui::ViewportBuilder::default()
        .with_title(win32::ROOT_WINDOW_TITLE)
        .with_visible(true)
        .with_decorations(false)
        .with_inner_size([1.0, 1.0])
        .with_position([0.0, 0.0])
        .with_taskbar(false)
        .with_mouse_passthrough(true)
        .with_active(false);

    let native_options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    eframe::run_native(
        "QuickCap",
        native_options,
        Box::new(move |cc| Ok(Box::new(app::QuickCapApp::new(cc, cfg, mutex_guard)))),
    )
}
