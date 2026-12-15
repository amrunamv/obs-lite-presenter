#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod capture;
mod compositor;
mod config;
mod recorder;
mod types;
mod ui;

use eframe::egui;
use std::sync::Arc;

fn load_app_icon() -> Option<egui::IconData> {
    let bytes = include_bytes!("../assets/logo.png");
    let img = image::load_from_memory(bytes).ok()?.to_rgba8();
    let (width, height) = img.dimensions();
    Some(egui::IconData {
        rgba: img.into_raw(),
        width,
        height,
    })
}

fn main() -> eframe::Result<()> {
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("OBS Lite Presenter — Rekam & Berbagi Layar")
        .with_inner_size([1180.0, 760.0])
        .with_min_inner_size([860.0, 560.0]);

    if let Some(icon) = load_app_icon() {
        viewport = viewport.with_icon(Arc::new(icon));
    }

    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    eframe::run_native(
        "OBS Lite Presenter",
        options,
        Box::new(|cc| {
            cc.egui_ctx.set_visuals(egui::Visuals::dark());
            Ok(Box::new(ui::ObsPresenterApp::new(cc)))
        }),
    )
}
