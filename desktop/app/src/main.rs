// No console window behind the GUI in release builds on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

//! Slidecue for Windows and Linux: advertises the Slidecue Bluetooth LE service, pairs
//! watches with a six-digit code, checks every command and turns it into key presses or
//! pointer input. One portable file; no installer, service, driver or admin rights.

mod config;
mod controller;
mod debuglog;
mod demo;
mod keystore;
mod strings;
mod smooth;
mod system;
mod tray;
mod ui;

use std::sync::{mpsc, Arc, Mutex};

use eframe::egui;

use crate::config::Config;
use crate::controller::UiState;
use crate::system::Instance;

fn main() -> eframe::Result<()> {
    let guard = match system::single_instance() {
        Instance::First(guard) => guard,
        // The running copy owns the Bluetooth service; on Linux it was asked to show itself.
        Instance::Second => return Ok(()),
    };
    // Autostart passes --minimized: start in the tray, the window opens from there.
    let minimized = std::env::args().any(|a| a == "--minimized");
    let config = Config::load();
    let shared = Arc::new(Mutex::new(UiState::new(config.clone())));
    let (commands, command_rx) = mpsc::channel();
    // SLIDECUE_DEMO=connected|pairing shows a made-up state without Bluetooth, for
    // screenshots and for checking the layout on a machine without an adapter.
    let demo = std::env::var("SLIDECUE_DEMO").ok();
    if let Some(scenario) = &demo {
        demo::apply(scenario, &mut shared.lock().unwrap());
    }

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Slidecue")
            .with_app_id("slidecue")
            .with_inner_size([420.0, 700.0])
            .with_min_inner_size([360.0, 460.0])
            .with_icon(egui::IconData { rgba: system::WINDOW_ICON.to_vec(), width: 64, height: 64 })
            .with_visible(!minimized),
        ..Default::default()
    };

    eframe::run_native(
        "Slidecue",
        options,
        Box::new(move |cc| {
            let ctx = cc.egui_ctx.clone();
            let wake = Box::new(move || ctx.request_repaint());
            if demo.is_none() {
                controller::spawn(config, shared.clone(), command_rx, wake);
            }
            Ok(Box::new(ui::SlidecueApp::new(cc, shared, commands, guard)))
        }),
    )
}
