#![cfg_attr(all(not(debug_assertions), not(test)), windows_subsystem = "windows")]

use eframe::egui;
use lightlab::ui::LightLabApp;

fn load_app_icon() -> Option<egui::IconData> {
    eframe::icon_data::from_png_bytes(include_bytes!("../assets/lightlab.png")).ok()
}

fn main() -> eframe::Result<()> {
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("LightLab — Precision Scientific Optics Simulator")
        .with_app_id("lightlab")
        .with_inner_size([1380.0, 840.0])
        .with_min_inner_size([960.0, 620.0]);

    if let Some(icon) = load_app_icon() {
        viewport = viewport.with_icon(icon);
    }

    let options = eframe::NativeOptions {
        viewport,
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };

    eframe::run_native(
        "LightLab",
        options,
        Box::new(|cc| Ok(Box::new(LightLabApp::new(cc)))),
    )
}
