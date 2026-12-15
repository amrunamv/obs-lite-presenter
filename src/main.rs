#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod capture;
mod compositor;
mod config;
mod recorder;
mod types;
mod ui;

use eframe::egui;

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("OBS Lite Presenter — Rekam & Berbagi Layar")
            .with_inner_size([1180.0, 760.0])
            .with_min_inner_size([860.0, 560.0]),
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
