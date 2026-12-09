#![cfg_attr(all(not(debug_assertions), not(test)), windows_subsystem = "windows")]

use eframe::egui;
use lightlab::cli::{execute_cli, parse_args, CliOutcome};
use lightlab::tauri_app::run_tauri_gui;
use lightlab::ui::LightLabApp;

fn load_app_icon() -> Option<egui::IconData> {
    eframe::icon_data::from_png_bytes(include_bytes!("../assets/lightlab.png")).ok()
}

fn main() {
    let raw_args: Vec<String> = std::env::args().skip(1).collect();
    let cfg = match parse_args(&raw_args) {
        Ok(c) => c,
        Err(err) => {
            eprintln!("error: {err}");
            std::process::exit(2);
        }
    };

    let (initial, classic_gui) = match execute_cli(cfg) {
        Ok(CliOutcome::ExitSuccess) => return,
        Ok(CliOutcome::LaunchGui {
            scene,
            preset_id,
            status_note,
            start_3d,
            classic_gui,
        }) => (Some((*scene, preset_id, status_note, start_3d)), classic_gui),
        Err(err) => {
            eprintln!("error: {err}");
            std::process::exit(1);
        }
    };

    if !classic_gui {
        if let Err(err) = run_tauri_gui(initial) {
            eprintln!("error: {err}");
            std::process::exit(1);
        }
        return;
    }

    let mut viewport = egui::ViewportBuilder::default()
        .with_title("LightLab — Precision Scientific Optics Studio")
        .with_app_id("lightlab")
        .with_inner_size([1440.0, 880.0])
        .with_min_inner_size([1020.0, 640.0]);

    if let Some(icon) = load_app_icon() {
        viewport = viewport.with_icon(icon);
    }

    let options = eframe::NativeOptions {
        viewport,
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };

    if let Err(err) = eframe::run_native(
        "LightLab",
        options,
        Box::new(move |cc| Ok(Box::new(LightLabApp::new(cc, initial)))),
    ) {
        eprintln!("error: {err}");
        std::process::exit(1);
    }
}
