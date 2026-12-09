use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::time::Instant;

use crate::export::{render_scene_png, render_scene_svg};
use crate::optics::analysis::{
    analyze_optics, export_detector_csv, format_scientific_report,
};
use crate::optics::elements::{
    Coating, ElementKind, GratingMode, LightSource, OpticalElement, PolarizationMode,
    PolarizerKind, Scene, SimulationSettings, SourceKind, SpectrumMode,
};
use crate::optics::material::{brewster_angle_rad, critical_angle_rad, Material};
use crate::optics::optimizer::{optimize_scene, OptimizationKind};
use crate::optics::tracer::trace_scene;
use crate::optics::tracer3d::{
    analyze_optics_3d, format_scientific_report_3d, trace_scene_3d, Trace3DConfig,
};
use crate::optics::{Vec2, LAMBDA_C, LAMBDA_D, LAMBDA_E, LAMBDA_F, LAMBDA_G};
use crate::presets::{build_preset, resolve_preset_id, PRESETS};
use crate::render3d::{render_scene_3d_png, Camera3D, Render3DSettings, StudioBackdrop};

#[derive(Debug, Default)]
pub struct CliConfig {
    pub show_help: bool,
    pub show_version: bool,
    pub list_presets: bool,
    pub list_glasses: bool,
    pub glass_info: Option<String>,
    pub run_bench: bool,

    pub preset: Option<String>,
    pub scene_path: Option<PathBuf>,
    pub save_scene: Option<PathBuf>,
    pub empty_bench: bool,

    pub wavelength: Option<String>,
    pub rays: Option<usize>,
    pub beam_width: Option<f64>,
    pub polarization: Option<String>,
    pub ambient: Option<String>,
    pub ghosts: Option<bool>,

    pub add_sources: Vec<String>,
    pub add_lenses: Vec<String>,
    pub add_mirrors: Vec<String>,
    pub add_prisms: Vec<String>,
    pub add_splitters: Vec<String>,
    pub add_apertures: Vec<String>,
    pub add_gratings: Vec<String>,
    pub add_polarizers: Vec<String>,
    pub add_detectors: Vec<String>,

    pub autofocus: bool,
    pub optimize: Vec<OptimizationKind>,

    pub print_report: bool,
    pub print_json: bool,
    pub export_report: Option<PathBuf>,
    pub export_csv: Option<PathBuf>,
    pub export_svg: Option<PathBuf>,
    pub export_png: Option<PathBuf>,
    pub image_size: (u32, u32),
    pub mode_3d: bool,
    pub cam_3d: Option<(f64, f64, Option<f64>)>,
    pub studio_3d: Option<StudioBackdrop>,
    pub spp_3d: Option<u32>,
    pub caustics_3d: Option<bool>,
    pub gobo_3d: Option<bool>,
    pub dof_3d: Option<f32>,
    pub bloom_3d: Option<f32>,
    pub exposure_3d: Option<f32>,

    pub force_headless: bool,
    pub force_gui: bool,
    pub classic_gui: bool,
}

pub enum CliOutcome {
    /// CLI completed all requested work; exit process with exit code 0.
    ExitSuccess,
    /// Launch interactive GUI initialized with the configured `Scene` and optional preset id.
    LaunchGui {
        scene: Box<Scene>,
        preset_id: String,
        status_note: Option<String>,
        start_3d: bool,
        classic_gui: bool,
    },
}

pub fn help_text() -> String {
    format!(
        "LightLab v{ver} — Precision Scientific 2D Optics Simulator & CLI
Exact Sellmeier Dispersion · Mueller-Stokes Polarization · Conic/Asphere Ray Tracer · ABCD Paraxial & OPD Solver

USAGE:
    lightlab                         Launch interactive Obsidian Glass Studio GUI
    lightlab <scene.json>            Open scene JSON in GUI
    lightlab [OPTIONS]               Configure bench, optimize, analyze, or export headlessly

DISCOVERY & REFERENCE:
    --list-presets                   List all {n_pre} scientific optical bench presets
    --list-glasses                   Table of optical glasses (n_d, V_d, Brewster, TIR critical angle)
    --glass-info <glass>             Detailed Sellmeier dispersion & group index table (e.g. nbk7, nsf11, sio2)
    --bench                          Run headless ray-tracing & optical solver throughput benchmark

SCENE SELECTION & OVERRIDES:
    -p, --preset <id|1..{n_pre}|query>   Load preset by number, ID, or keyword (e.g. '2', 'cassegrain', 'prism')
    -s, --scene <file.json>          Load optical bench from JSON file
    --save-scene <file.json>         Save resulting optical bench to JSON file
    --empty                          Start from an empty optical bench
    -w, --wavelength <nm|fdc|vis>    Override source spectrum (e.g. 532, 632.8, fdc, visible)
    -r, --rays <N>                   Override ray count per beam/fan source
    --beam-width <mm>                Override collimated source width (mm)
    --polarization <mode>            unpol | p | s | rcp | lcp | <angle_deg>
    --ambient <medium>               vacuum | air | water
    --ghosts / --no-ghosts           Enable or disable secondary Fresnel ghost reflections

QUICK CLI BENCH BUILDER (key=value comma pairs):
    --add-source <spec>              e.g. 'beam:x=-100,y=0,w=32,rays=15,lam=fdc' or 'laser:x=-90,ang=12,lam=532'
    --add-lens <spec>                e.g. 'x=0,r1=60,r2=-350,t=6,ap=24,glass=nbk7,k1=0,a4=0'
    --add-mirror <spec>              e.g. 'x=80,r=-200,k=-1,ap=45,hole=0'
    --add-prism <spec>               e.g. 'x=0,apex=60,side=75,glass=nsf11'
    --add-splitter <spec>            e.g. 'x=0,ang=-45,r=0.5,ap=30'
    --add-aperture <spec>            e.g. 'x=-20,open=10,outer=35'
    --add-grating <spec>             e.g. 'x=0,lpmm=600,order=2,mode=trans'
    --add-polarizer <spec>           e.g. 'x=20,kind=linear,axis=45' (linear | qwp | hwp)
    --add-detector <spec>            e.g. 'x=100,y=0,ang=0,ap=25'

OPTIMIZATION, HEADLESS ANALYSIS & EXPORT:
    --autofocus                      Place/snap detector at exact minimum-RMS Best Focus
    --optimize <mode>                bending | asphere | focus (repeatable!)
    --report                         Print scientific Paraxial + Aberration + Detector report to stdout
    --json                           Print machine-readable JSON optical analysis to stdout
    --export-report <file.txt>       Save scientific text report to file
    --export-csv <file.csv>          Export detector ray-hit telemetry table to CSV
    --export-svg <file.svg>          Render publication-grade vector SVG bench diagram
    --export-png <file.png>          Render anti-aliased RGBA PNG bench diagram (or real 3D raytrace with --3d)
    --3d                             Enable real 3D skew-ray tracing & 3D physically-based raytraced rendering
    --3d-studio <mode>               3D studio backdrop: breadboard | bright | darkroom | void
    --spp <N>                        Progressive spectral path-tracing samples per pixel [default: 32]
    --caustics / --no-caustics       Enable/disable photon-mapped continuous spectral tabletop caustics
    --gobo                           Enable dramatic studio split shadow flag (for rainbow photography)
    --dof <mm>                       Physical camera lens aperture (mm) for Depth-of-Field bokeh
    --bloom <0..1.5>                 Physical HDR optical bloom glow strength [default: 0.28]
    --exposure <mult>                HDR exposure multiplier [default: 1.0]
    --cam <yaw,pitch[,dist]>         Override 3D camera angles in degrees and optional distance (mm)
    --size <WxH>                     SVG/PNG dimensions [default: 1600x900]
    --headless                       Force headless execution (prints report if no export flags set)
    --gui                            Open Tauri Liquid Glass GUI after applying CLI edits/exports
    --classic-gui                    Launch classic eframe/egui GUI instead of Tauri Liquid Glass
    -v, --version                    Print version
    -h, --help                       Show this help message

EXAMPLES:
    lightlab -p cassegrain --report
    lightlab -p 1 --optimize bending --autofocus --report --export-svg singlet_opt.svg
    lightlab -p prism --export-png prism.png --size 1920x1080
    lightlab --empty --add-source beam:x=-80,w=30,rays=21 --add-lens x=0,r1=70,r2=-70,glass=nbk7 --optimize asphere --report",
        ver = env!("CARGO_PKG_VERSION"),
        n_pre = PRESETS.len(),
    )
}

pub fn parse_args<I, S>(args: I) -> Result<CliConfig, String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut cfg = CliConfig {
        image_size: (1600, 900),
        ..Default::default()
    };

    let vec: Vec<String> = args.into_iter().map(|s| s.as_ref().to_string()).collect();
    let mut i = 0usize;

    let next_val = |i: &mut usize, flag: &str| -> Result<String, String> {
        *i += 1;
        vec.get(*i)
            .cloned()
            .ok_or_else(|| format!("Missing value for '{flag}'"))
    };

    while i < vec.len() {
        let arg = vec[i].as_str();
        // Handle --flag=value syntax seamlessly
        if let Some((k, v)) = arg.split_once('=') {
            if k.starts_with('-') {
                apply_kv_flag(&mut cfg, k, v)?;
                i += 1;
                continue;
            }
        }

        match arg {
            "-h" | "--help" => cfg.show_help = true,
            "-v" | "-V" | "--version" => cfg.show_version = true,
            "--list-presets" | "--presets" => cfg.list_presets = true,
            "--list-glasses" | "--glasses" => cfg.list_glasses = true,
            "--glass-info" | "--glass" => cfg.glass_info = Some(next_val(&mut i, arg)?),
            "--bench" | "--benchmark" => cfg.run_bench = true,
            "-p" | "--preset" => cfg.preset = Some(next_val(&mut i, arg)?),
            "-s" | "--scene" => cfg.scene_path = Some(PathBuf::from(next_val(&mut i, arg)?)),
            "--save-scene" => cfg.save_scene = Some(PathBuf::from(next_val(&mut i, arg)?)),
            "--empty" => cfg.empty_bench = true,
            "-w" | "--wavelength" | "--lambda" => cfg.wavelength = Some(next_val(&mut i, arg)?),
            "-r" | "--rays" => {
                let v = next_val(&mut i, arg)?;
                cfg.rays = Some(
                    v.parse::<usize>()
                        .map_err(|_| format!("Invalid ray count '{v}'"))?,
                );
            }
            "--beam-width" => {
                let v = next_val(&mut i, arg)?;
                cfg.beam_width = Some(
                    v.parse::<f64>()
                        .map_err(|_| format!("Invalid beam width '{v}'"))?,
                );
            }
            "--polarization" | "--pol" => cfg.polarization = Some(next_val(&mut i, arg)?),
            "--ambient" => cfg.ambient = Some(next_val(&mut i, arg)?),
            "--ghosts" => cfg.ghosts = Some(true),
            "--no-ghosts" => cfg.ghosts = Some(false),
            "--add-source" | "--source" => cfg.add_sources.push(next_val(&mut i, arg)?),
            "--add-lens" | "--lens" => cfg.add_lenses.push(next_val(&mut i, arg)?),
            "--add-mirror" | "--mirror" => cfg.add_mirrors.push(next_val(&mut i, arg)?),
            "--add-prism" | "--prism" => cfg.add_prisms.push(next_val(&mut i, arg)?),
            "--add-splitter" | "--splitter" => cfg.add_splitters.push(next_val(&mut i, arg)?),
            "--add-aperture" | "--aperture" => cfg.add_apertures.push(next_val(&mut i, arg)?),
            "--add-grating" | "--grating" => cfg.add_gratings.push(next_val(&mut i, arg)?),
            "--add-polarizer" | "--polarizer" | "--waveplate" => {
                cfg.add_polarizers.push(next_val(&mut i, arg)?)
            }
            "--add-detector" | "--detector" => cfg.add_detectors.push(next_val(&mut i, arg)?),
            "--autofocus" => cfg.autofocus = true,
            "--optimize" | "--opt" => {
                let v = next_val(&mut i, arg)?;
                cfg.optimize.push(parse_opt_kind(&v)?);
            }
            "--report" => cfg.print_report = true,
            "--json" => cfg.print_json = true,
            "--export-report" => cfg.export_report = Some(PathBuf::from(next_val(&mut i, arg)?)),
            "--export-csv" | "--csv" => {
                cfg.export_csv = Some(PathBuf::from(next_val(&mut i, arg)?))
            }
            "--export-svg" | "--svg" => {
                cfg.export_svg = Some(PathBuf::from(next_val(&mut i, arg)?))
            }
            "--export-png" | "--png" => {
                cfg.export_png = Some(PathBuf::from(next_val(&mut i, arg)?))
            }
            "--size" => {
                let v = next_val(&mut i, arg)?;
                cfg.image_size = parse_image_size(&v)?;
            }
            "--3d" => cfg.mode_3d = true,
            "--3d-studio" => {
                let v = next_val(&mut i, arg)?;
                cfg.studio_3d = Some(StudioBackdrop::from_slug(&v).ok_or_else(|| {
                    format!("Unknown --3d-studio '{v}'. Use: breadboard | bright | darkroom | void")
                })?);
                cfg.mode_3d = true;
            }
            "--spp" => {
                let v = next_val(&mut i, arg)?;
                cfg.spp_3d = Some(
                    v.parse::<u32>()
                        .map_err(|_| format!("Invalid --spp '{v}'"))?
                        .clamp(1, 256),
                );
                cfg.mode_3d = true;
            }
            "--caustics" => {
                cfg.caustics_3d = Some(true);
                cfg.mode_3d = true;
            }
            "--no-caustics" => {
                cfg.caustics_3d = Some(false);
                cfg.mode_3d = true;
            }
            "--gobo" => {
                cfg.gobo_3d = Some(true);
                cfg.mode_3d = true;
            }
            "--dof" => {
                let v = next_val(&mut i, arg)?;
                cfg.dof_3d = Some(v.parse::<f32>().map_err(|_| format!("Invalid --dof '{v}'"))?);
                cfg.mode_3d = true;
            }
            "--bloom" => {
                let v = next_val(&mut i, arg)?;
                cfg.bloom_3d = Some(v.parse::<f32>().map_err(|_| format!("Invalid --bloom '{v}'"))?);
                cfg.mode_3d = true;
            }
            "--exposure" => {
                let v = next_val(&mut i, arg)?;
                cfg.exposure_3d =
                    Some(v.parse::<f32>().map_err(|_| format!("Invalid --exposure '{v}'"))?);
                cfg.mode_3d = true;
            }
            "--cam" => {
                let v = next_val(&mut i, arg)?;
                let parts: Vec<&str> = v.split(',').collect();
                if parts.len() < 2 || parts.len() > 3 {
                    return Err(format!("Invalid --cam '{v}'. Expected 'yaw,pitch' or 'yaw,pitch,dist'."));
                }
                let yaw: f64 = parts[0]
                    .trim()
                    .parse()
                    .map_err(|_| format!("Invalid --cam yaw '{}'", parts[0]))?;
                let pitch: f64 = parts[1]
                    .trim()
                    .parse()
                    .map_err(|_| format!("Invalid --cam pitch '{}'", parts[1]))?;
                let dist = if parts.len() == 3 {
                    Some(
                        parts[2]
                            .trim()
                            .parse::<f64>()
                            .map_err(|_| format!("Invalid --cam dist '{}'", parts[2]))?,
                    )
                } else {
                    None
                };
                cfg.cam_3d = Some((yaw, pitch, dist));
                cfg.mode_3d = true;
            }
            "--headless" => cfg.force_headless = true,
            "--gui" => cfg.force_gui = true,
            "--classic-gui" | "--eframe" => {
                cfg.force_gui = true;
                cfg.classic_gui = true;
            }
            other if !other.starts_with('-') && cfg.scene_path.is_none() => {
                cfg.scene_path = Some(PathBuf::from(other));
            }
            other => {
                return Err(format!(
                    "Unknown argument '{other}'. Run 'lightlab --help' for usage."
                ));
            }
        }
        i += 1;
    }

    Ok(cfg)
}

fn apply_kv_flag(cfg: &mut CliConfig, k: &str, v: &str) -> Result<(), String> {
    let mut sub = vec![k.to_string(), v.to_string()];
    if matches!(
        k,
        "--help"
            | "-h"
            | "--version"
            | "-v"
            | "--report"
            | "--json"
            | "--autofocus"
            | "--headless"
            | "--gui"
            | "--3d"
            | "--caustics"
            | "--no-caustics"
            | "--gobo"
            | "--empty"
            | "--ghosts"
            | "--no-ghosts"
    ) {
        sub.truncate(1);
    }
    let parsed = parse_args(sub)?;
    if parsed.preset.is_some() {
        cfg.preset = parsed.preset;
    }
    if parsed.scene_path.is_some() {
        cfg.scene_path = parsed.scene_path;
    }
    if parsed.save_scene.is_some() {
        cfg.save_scene = parsed.save_scene;
    }
    if parsed.glass_info.is_some() {
        cfg.glass_info = parsed.glass_info;
    }
    if parsed.wavelength.is_some() {
        cfg.wavelength = parsed.wavelength;
    }
    if parsed.rays.is_some() {
        cfg.rays = parsed.rays;
    }
    if parsed.beam_width.is_some() {
        cfg.beam_width = parsed.beam_width;
    }
    if parsed.polarization.is_some() {
        cfg.polarization = parsed.polarization;
    }
    if parsed.ambient.is_some() {
        cfg.ambient = parsed.ambient;
    }
    cfg.add_sources.extend(parsed.add_sources);
    cfg.add_lenses.extend(parsed.add_lenses);
    cfg.add_mirrors.extend(parsed.add_mirrors);
    cfg.add_prisms.extend(parsed.add_prisms);
    cfg.add_splitters.extend(parsed.add_splitters);
    cfg.add_apertures.extend(parsed.add_apertures);
    cfg.add_gratings.extend(parsed.add_gratings);
    cfg.add_polarizers.extend(parsed.add_polarizers);
    cfg.add_detectors.extend(parsed.add_detectors);
    cfg.optimize.extend(parsed.optimize);
    if parsed.export_report.is_some() {
        cfg.export_report = parsed.export_report;
    }
    if parsed.export_csv.is_some() {
        cfg.export_csv = parsed.export_csv;
    }
    if parsed.export_svg.is_some() {
        cfg.export_svg = parsed.export_svg;
    }
    if parsed.export_png.is_some() {
        cfg.export_png = parsed.export_png;
    }
    if parsed.image_size != (1600, 900) {
        cfg.image_size = parsed.image_size;
    }
    if parsed.mode_3d {
        cfg.mode_3d = true;
    }
    if parsed.cam_3d.is_some() {
        cfg.cam_3d = parsed.cam_3d;
    }
    if parsed.studio_3d.is_some() {
        cfg.studio_3d = parsed.studio_3d;
    }
    if parsed.spp_3d.is_some() {
        cfg.spp_3d = parsed.spp_3d;
    }
    if parsed.caustics_3d.is_some() {
        cfg.caustics_3d = parsed.caustics_3d;
    }
    if parsed.gobo_3d.is_some() {
        cfg.gobo_3d = parsed.gobo_3d;
    }
    if parsed.dof_3d.is_some() {
        cfg.dof_3d = parsed.dof_3d;
    }
    if parsed.bloom_3d.is_some() {
        cfg.bloom_3d = parsed.bloom_3d;
    }
    if parsed.exposure_3d.is_some() {
        cfg.exposure_3d = parsed.exposure_3d;
    }
    Ok(())
}

pub fn execute_cli(cfg: CliConfig) -> Result<CliOutcome, String> {
    if cfg.show_help {
        println!("{}", help_text());
        return Ok(CliOutcome::ExitSuccess);
    }
    if cfg.show_version {
        println!("lightlab {}", env!("CARGO_PKG_VERSION"));
        return Ok(CliOutcome::ExitSuccess);
    }
    if cfg.list_presets {
        print_presets_table();
        return Ok(CliOutcome::ExitSuccess);
    }
    if cfg.list_glasses {
        print_glasses_table();
        return Ok(CliOutcome::ExitSuccess);
    }
    if let Some(ref glass_str) = cfg.glass_info {
        let lam = cfg
            .wavelength
            .as_deref()
            .and_then(|w| w.parse::<f64>().ok())
            .unwrap_or(LAMBDA_D);
        print_glass_details(glass_str, lam)?;
        return Ok(CliOutcome::ExitSuccess);
    }
    if cfg.run_bench {
        run_benchmark();
        return Ok(CliOutcome::ExitSuccess);
    }

    // Build initial scene
    let mut preset_id = String::from("biconvex_aberration");
    let mut scene = if cfg.empty_bench {
        preset_id = String::from("custom");
        Scene {
            name: "CLI Custom Optical Bench".into(),
            description: "Constructed via LightLab CLI".into(),
            settings: SimulationSettings::default(),
            sources: Vec::new(),
            elements: Vec::new(),
            next_id: 1,
            transforms_3d: Default::default(),
        }
    } else if let Some(ref path) = cfg.scene_path {
        let raw = fs::read_to_string(path)
            .map_err(|e| format!("Failed to read scene '{}': {e}", path.display()))?;
        preset_id = String::from("custom");
        serde_json::from_str::<Scene>(&raw)
            .map_err(|e| format!("Invalid scene JSON '{}': {e}", path.display()))?
    } else if let Some(ref q) = cfg.preset {
        let resolved = resolve_preset_id(q).ok_or_else(|| {
            format!("Unknown preset '{q}'. Run 'lightlab --list-presets' to see valid presets.")
        })?;
        preset_id = resolved.to_string();
        build_preset(resolved)
    } else {
        build_preset(&preset_id)
    };

    // Apply CLI overrides & additions
    apply_cli_modifications(&mut scene, &cfg)?;

    // Run requested optimizations
    let mut notes: Vec<String> = Vec::new();
    let mut opt_queue = cfg.optimize.clone();
    if cfg.autofocus && !opt_queue.contains(&OptimizationKind::Autofocus) {
        opt_queue.push(OptimizationKind::Autofocus);
    }
    for kind in opt_queue {
        let summary = optimize_scene(&mut scene, kind, None)?;
        notes.push(summary.message);
    }

    if let Some(ref out_scene) = cfg.save_scene {
        let json = serde_json::to_string_pretty(&scene)
            .map_err(|e| format!("Failed to serialize scene: {e}"))?;
        fs::write(out_scene, json)
            .map_err(|e| format!("Failed to write '{}': {e}", out_scene.display()))?;
    }

    let has_headless_outputs = cfg.print_report
        || cfg.print_json
        || cfg.export_report.is_some()
        || cfg.export_csv.is_some()
        || cfg.export_svg.is_some()
        || cfg.export_png.is_some()
        || cfg.save_scene.is_some();

    let run_headless = cfg.force_headless || (has_headless_outputs && !cfg.force_gui);

    if run_headless || has_headless_outputs {
        let trace = trace_scene(&scene);
        let analysis = analyze_optics(&scene, &trace);

        for n in &notes {
            if !cfg.print_json {
                eprintln!("[optimize] {n}");
            }
        }

        if cfg.mode_3d {
            let trace3d = trace_scene_3d(&scene, Trace3DConfig::default());
            let analysis3d = analyze_optics_3d(&scene, &trace3d);

            if let Some(ref p) = cfg.export_report {
                let rep = format_scientific_report_3d(&scene, &analysis3d);
                fs::write(p, rep)
                    .map_err(|e| format!("Failed to write '{}': {e}", p.display()))?;
            }
            if let Some(ref p) = cfg.export_png {
                let mut rset = if preset_id == "studio_prism_caustic" {
                    Render3DSettings::studio_photo()
                } else {
                    Render3DSettings::default()
                };
                if let Some(b) = cfg.studio_3d {
                    rset.backdrop = b;
                    if b == StudioBackdrop::BrightStudio {
                        rset.show_emitters = false;
                        rset.caustics_enabled = true;
                    }
                }
                if let Some(spp) = cfg.spp_3d {
                    rset.target_spp = spp;
                }
                if let Some(c) = cfg.caustics_3d {
                    rset.caustics_enabled = c;
                }
                if let Some(g) = cfg.gobo_3d {
                    rset.gobo_shadow = g;
                }
                if let Some(d) = cfg.dof_3d {
                    rset.dof_aperture_mm = d;
                }
                if let Some(bl) = cfg.bloom_3d {
                    rset.bloom_strength = bl;
                }
                if let Some(ev) = cfg.exposure_3d {
                    rset.exposure = ev;
                }
                let mut cam = Camera3D::default();
                if preset_id == "studio_prism_caustic" && cfg.cam_3d.is_none() {
                    cam.fit_studio_hero(&scene);
                } else {
                    cam.fit_scene(&scene);
                }
                if let Some((yaw, pitch, dist)) = cfg.cam_3d {
                    cam.yaw_rad = yaw.to_radians();
                    cam.pitch_rad = pitch.to_radians().clamp(-1.52, 1.54);
                    if let Some(d) = dist {
                        cam.distance = d.clamp(35.0, 2600.0);
                    }
                }
                let png = render_scene_3d_png(
                    &scene,
                    &trace3d,
                    &cam,
                    &rset,
                    cfg.image_size.0,
                    cfg.image_size.1,
                )?;
                fs::write(p, png)
                    .map_err(|e| format!("Failed to write '{}': {e}", p.display()))?;
            }
            if cfg.print_json {
                let j = serde_json::to_string_pretty(&analysis3d)
                    .map_err(|e| format!("JSON serialization error: {e}"))?;
                println!("{j}");
            } else if cfg.print_report || (cfg.force_headless && !has_headless_outputs) {
                print!("{}", format_scientific_report_3d(&scene, &analysis3d));
            }
        } else {
            if let Some(ref p) = cfg.export_report {
                let rep = format_scientific_report(&scene, &analysis);
                fs::write(p, rep)
                    .map_err(|e| format!("Failed to write '{}': {e}", p.display()))?;
            }
            if let Some(ref p) = cfg.export_csv {
                let csv = export_detector_csv(&trace);
                fs::write(p, csv)
                    .map_err(|e| format!("Failed to write '{}': {e}", p.display()))?;
            }
            if let Some(ref p) = cfg.export_svg {
                let svg = render_scene_svg(
                    &scene,
                    &trace,
                    &analysis,
                    cfg.image_size.0,
                    cfg.image_size.1,
                );
                fs::write(p, svg)
                    .map_err(|e| format!("Failed to write '{}': {e}", p.display()))?;
            }
            if let Some(ref p) = cfg.export_png {
                let png = render_scene_png(
                    &scene,
                    &trace,
                    &analysis,
                    cfg.image_size.0,
                    cfg.image_size.1,
                )?;
                fs::write(p, png)
                    .map_err(|e| format!("Failed to write '{}': {e}", p.display()))?;
            }

            if cfg.print_json {
                let j = serde_json::to_string_pretty(&analysis)
                    .map_err(|e| format!("JSON serialization error: {e}"))?;
                println!("{j}");
            } else if cfg.print_report || (cfg.force_headless && !has_headless_outputs) {
                print!("{}", format_scientific_report(&scene, &analysis));
            }
        }
    }

    if run_headless {
        Ok(CliOutcome::ExitSuccess)
    } else {
        let start_3d = cfg.mode_3d || scene.has_3d_offsets();
        Ok(CliOutcome::LaunchGui {
            scene: Box::new(scene),
            preset_id,
            status_note: if notes.is_empty() {
                None
            } else {
                Some(notes.join(" | "))
            },
            start_3d,
            classic_gui: cfg.classic_gui,
        })
    }
}

fn apply_cli_modifications(scene: &mut Scene, cfg: &CliConfig) -> Result<(), String> {
    if let Some(ref amb_s) = cfg.ambient {
        scene.settings.ambient = Material::from_slug(amb_s)
            .ok_or_else(|| format!("Unknown ambient material '{amb_s}'"))?;
    }
    if let Some(g) = cfg.ghosts {
        scene.settings.trace_fresnel_ghosts = g;
    }

    // Add CLI-specified sources & elements first so overrides also apply if desired
    for spec in &cfg.add_sources {
        let id = scene.alloc_id();
        scene.sources.push(parse_source_spec(id, spec)?);
    }
    for spec in &cfg.add_lenses {
        let id = scene.alloc_id();
        scene.elements.push(parse_lens_spec(id, spec)?);
    }
    for spec in &cfg.add_mirrors {
        let id = scene.alloc_id();
        scene.elements.push(parse_mirror_spec(id, spec)?);
    }
    for spec in &cfg.add_prisms {
        let id = scene.alloc_id();
        scene.elements.push(parse_prism_spec(id, spec)?);
    }
    for spec in &cfg.add_splitters {
        let id = scene.alloc_id();
        scene.elements.push(parse_splitter_spec(id, spec)?);
    }
    for spec in &cfg.add_apertures {
        let id = scene.alloc_id();
        scene.elements.push(parse_aperture_spec(id, spec)?);
    }
    for spec in &cfg.add_gratings {
        let id = scene.alloc_id();
        scene.elements.push(parse_grating_spec(id, spec)?);
    }
    for spec in &cfg.add_polarizers {
        let id = scene.alloc_id();
        scene.elements.push(parse_polarizer_spec(id, spec)?);
    }
    for spec in &cfg.add_detectors {
        let id = scene.alloc_id();
        scene.elements.push(parse_detector_spec(id, spec)?);
    }

    // Apply global source overrides
    if let Some(ref w_str) = cfg.wavelength {
        let spec_mode = parse_spectrum(w_str)?;
        for s in &mut scene.sources {
            s.spectrum = spec_mode;
        }
    }
    if let Some(rc) = cfg.rays {
        for s in &mut scene.sources {
            match &mut s.kind {
                SourceKind::Collimated { ray_count, .. }
                | SourceKind::PointFan { ray_count, .. } => *ray_count = rc.clamp(1, 251),
                SourceKind::SingleRay => {}
            }
        }
    }
    if let Some(bw) = cfg.beam_width {
        for s in &mut scene.sources {
            if let SourceKind::Collimated { beam_width, .. } = &mut s.kind {
                *beam_width = bw.max(0.1);
            }
        }
    }
    if let Some(ref pol_s) = cfg.polarization {
        let pol = parse_polarization(pol_s)?;
        for s in &mut scene.sources {
            s.polarization = pol;
        }
    }

    Ok(())
}

fn parse_kv_map(spec: &str) -> (Option<String>, HashMap<String, String>) {
    let (prefix, body) = if let Some((p, rest)) = spec.split_once(':') {
        if !p.contains('=') {
            (Some(p.trim().to_ascii_lowercase()), rest)
        } else {
            (None, spec)
        }
    } else {
        (None, spec)
    };

    let mut map = HashMap::new();
    for part in body.split(',') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        if let Some((k, v)) = part.split_once('=') {
            map.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }
    (prefix, map)
}

fn get_f64(map: &HashMap<String, String>, keys: &[&str], default: f64) -> Result<f64, String> {
    for &k in keys {
        if let Some(v) = map.get(k) {
            return v
                .parse::<f64>()
                .map_err(|_| format!("Invalid number '{v}' for '{k}'"));
        }
    }
    Ok(default)
}

fn parse_spectrum(s: &str) -> Result<SpectrumMode, String> {
    match s.trim().to_ascii_lowercase().as_str() {
        "fdc" | "fraunhofer" | "3" => Ok(SpectrumMode::FraunhoferFDC),
        "vis" | "visible" | "white" | "7" => Ok(SpectrumMode::Visible7),
        "d" => Ok(SpectrumMode::Monochromatic {
            lambda_nm: LAMBDA_D,
        }),
        "f" => Ok(SpectrumMode::Monochromatic {
            lambda_nm: LAMBDA_F,
        }),
        "c" => Ok(SpectrumMode::Monochromatic {
            lambda_nm: LAMBDA_C,
        }),
        other => {
            let nm = other
                .parse::<f64>()
                .map_err(|_| format!("Invalid wavelength/spectrum '{s}'"))?;
            Ok(SpectrumMode::Monochromatic { lambda_nm: nm })
        }
    }
}

fn parse_polarization(s: &str) -> Result<PolarizationMode, String> {
    match s.trim().to_ascii_lowercase().as_str() {
        "unpol" | "unpolarized" | "u" => Ok(PolarizationMode::Unpolarized),
        "p" | "tm" => Ok(PolarizationMode::PPolarized),
        "s" | "te" => Ok(PolarizationMode::SPolarized),
        "rcp" | "right" => Ok(PolarizationMode::CircularRight),
        "lcp" | "left" => Ok(PolarizationMode::CircularLeft),
        other => {
            let deg = other
                .parse::<f64>()
                .map_err(|_| format!("Invalid polarization '{s}'"))?;
            Ok(PolarizationMode::LinearAngle { deg })
        }
    }
}

fn parse_source_spec(id: u64, spec: &str) -> Result<LightSource, String> {
    let (prefix, map) = parse_kv_map(spec);
    let kind_tag = prefix
        .or_else(|| map.get("kind").cloned())
        .unwrap_or_else(|| "beam".into());
    let x = get_f64(&map, &["x"], -100.0)?;
    let y = get_f64(&map, &["y"], 0.0)?;
    let angle_deg = get_f64(&map, &["ang", "angle"], 0.0)?;
    let power_mw = get_f64(&map, &["power", "p"], 10.0)?;
    let rays = get_f64(&map, &["rays", "n"], 15.0)? as usize;

    let kind = match kind_tag.as_str() {
        "laser" | "ray" | "single" => SourceKind::SingleRay,
        "point" | "fan" => SourceKind::PointFan {
            half_angle_deg: get_f64(&map, &["cone", "half_angle", "w"], 15.0)?,
            ray_count: rays.clamp(1, 251),
        },
        _ => SourceKind::Collimated {
            beam_width: get_f64(&map, &["w", "width"], 30.0)?,
            ray_count: rays.clamp(1, 251),
        },
    };

    let spectrum = if let Some(lam) = map.get("lam").or_else(|| map.get("wavelength")) {
        parse_spectrum(lam)?
    } else {
        SpectrumMode::Monochromatic {
            lambda_nm: LAMBDA_D,
        }
    };

    let polarization = if let Some(pol) = map.get("pol") {
        parse_polarization(pol)?
    } else {
        PolarizationMode::Unpolarized
    };

    Ok(LightSource {
        id,
        name: map
            .get("name")
            .cloned()
            .unwrap_or_else(|| format!("CLI Source {id}")),
        enabled: true,
        position: Vec2::new(x, y),
        angle_deg,
        kind,
        spectrum,
        polarization,
        power_mw,
    })
}

fn parse_lens_spec(id: u64, spec: &str) -> Result<OpticalElement, String> {
    let (_, map) = parse_kv_map(spec);
    let x = get_f64(&map, &["x"], 0.0)?;
    let y = get_f64(&map, &["y"], 0.0)?;
    let ang = get_f64(&map, &["ang", "angle"], 0.0)?;
    let r1 = get_f64(&map, &["r1"], 100.0)?;
    let r2 = get_f64(&map, &["r2"], -100.0)?;
    let k1 = get_f64(&map, &["k1"], 0.0)?;
    let k2 = get_f64(&map, &["k2"], 0.0)?;
    let t = get_f64(&map, &["t", "thickness"], 8.0)?;
    let ap = get_f64(&map, &["ap", "h"], 24.0)?;
    let a4 = get_f64(&map, &["a4", "a4_front"], 0.0)?;
    let a6 = get_f64(&map, &["a6", "a6_front"], 0.0)?;
    let mat = map
        .get("glass")
        .or_else(|| map.get("mat"))
        .map(|g| Material::from_slug(g).ok_or_else(|| format!("Unknown glass '{g}'")))
        .transpose()?
        .unwrap_or(Material::NBk7);
    let coating = match map.get("coat").map(|s| s.as_str()) {
        Some("uncoated") | Some("fresnel") => Coating::Uncoated,
        _ => Coating::IdealAR,
    };

    Ok(OpticalElement {
        id,
        name: map
            .get("name")
            .cloned()
            .unwrap_or_else(|| format!("Lens {id} ({})", mat.slug())),
        enabled: true,
        position: Vec2::new(x, y),
        angle_deg: ang,
        kind: ElementKind::ThickLens {
            r1,
            k1,
            r2,
            k2,
            thickness: t,
            half_height: ap,
            material: mat,
            coating,
            a4_front: a4,
            a6_front: a6,
            a4_back: 0.0,
            a6_back: 0.0,
        },
    })
}

fn parse_mirror_spec(id: u64, spec: &str) -> Result<OpticalElement, String> {
    let (_, map) = parse_kv_map(spec);
    Ok(OpticalElement {
        id,
        name: map
            .get("name")
            .cloned()
            .unwrap_or_else(|| format!("Mirror {id}")),
        enabled: true,
        position: Vec2::new(get_f64(&map, &["x"], 80.0)?, get_f64(&map, &["y"], 0.0)?),
        angle_deg: get_f64(&map, &["ang", "angle"], 0.0)?,
        kind: ElementKind::Mirror {
            radius: get_f64(&map, &["r", "radius"], -200.0)?,
            conic: get_f64(&map, &["k", "conic"], -1.0)?,
            half_height: get_f64(&map, &["ap", "h"], 40.0)?,
            reflectivity: get_f64(&map, &["refl"], 0.99)?,
            hole_half_height: get_f64(&map, &["hole"], 0.0)?,
        },
    })
}

fn parse_prism_spec(id: u64, spec: &str) -> Result<OpticalElement, String> {
    let (_, map) = parse_kv_map(spec);
    let mat = map
        .get("glass")
        .or_else(|| map.get("mat"))
        .map(|g| Material::from_slug(g).ok_or_else(|| format!("Unknown glass '{g}'")))
        .transpose()?
        .unwrap_or(Material::NSf11);
    Ok(OpticalElement {
        id,
        name: map
            .get("name")
            .cloned()
            .unwrap_or_else(|| format!("Prism {id}")),
        enabled: true,
        position: Vec2::new(get_f64(&map, &["x"], 0.0)?, get_f64(&map, &["y"], 0.0)?),
        angle_deg: get_f64(&map, &["ang", "angle"], 0.0)?,
        kind: ElementKind::Prism {
            apex_deg: get_f64(&map, &["apex"], 60.0)?,
            side_length: get_f64(&map, &["side"], 70.0)?,
            material: mat,
            coating: Coating::Uncoated,
        },
    })
}

fn parse_splitter_spec(id: u64, spec: &str) -> Result<OpticalElement, String> {
    let (_, map) = parse_kv_map(spec);
    Ok(OpticalElement {
        id,
        name: map
            .get("name")
            .cloned()
            .unwrap_or_else(|| format!("Splitter {id}")),
        enabled: true,
        position: Vec2::new(get_f64(&map, &["x"], 0.0)?, get_f64(&map, &["y"], 0.0)?),
        angle_deg: get_f64(&map, &["ang", "angle"], -45.0)?,
        kind: ElementKind::BeamSplitter {
            half_height: get_f64(&map, &["ap", "h"], 28.0)?,
            reflectivity: get_f64(&map, &["r", "refl"], 0.5)?,
        },
    })
}

fn parse_aperture_spec(id: u64, spec: &str) -> Result<OpticalElement, String> {
    let (_, map) = parse_kv_map(spec);
    Ok(OpticalElement {
        id,
        name: map
            .get("name")
            .cloned()
            .unwrap_or_else(|| format!("Aperture {id}")),
        enabled: true,
        position: Vec2::new(get_f64(&map, &["x"], -25.0)?, get_f64(&map, &["y"], 0.0)?),
        angle_deg: get_f64(&map, &["ang", "angle"], 0.0)?,
        kind: ElementKind::Aperture {
            opening_half_height: get_f64(&map, &["open", "inner"], 10.0)?,
            outer_half_height: get_f64(&map, &["outer", "ap"], 35.0)?,
        },
    })
}

fn parse_grating_spec(id: u64, spec: &str) -> Result<OpticalElement, String> {
    let (_, map) = parse_kv_map(spec);
    let mode = match map.get("mode").map(|s| s.as_str()) {
        Some("refl") | Some("reflection") => GratingMode::Reflection,
        _ => GratingMode::Transmission,
    };
    Ok(OpticalElement {
        id,
        name: map
            .get("name")
            .cloned()
            .unwrap_or_else(|| format!("Grating {id}")),
        enabled: true,
        position: Vec2::new(get_f64(&map, &["x"], 0.0)?, get_f64(&map, &["y"], 0.0)?),
        angle_deg: get_f64(&map, &["ang", "angle"], 0.0)?,
        kind: ElementKind::Grating {
            half_height: get_f64(&map, &["ap", "h"], 28.0)?,
            lines_per_mm: get_f64(&map, &["lpmm", "g"], 600.0)?,
            max_order: get_f64(&map, &["order", "m"], 2.0)? as i32,
            mode,
        },
    })
}

fn parse_polarizer_spec(id: u64, spec: &str) -> Result<OpticalElement, String> {
    let (prefix, map) = parse_kv_map(spec);
    let k_str = prefix
        .or_else(|| map.get("kind").cloned())
        .unwrap_or_else(|| "linear".into());
    let kind = match k_str.as_str() {
        "qwp" | "quarter" => PolarizerKind::QuarterWavePlate,
        "hwp" | "half" => PolarizerKind::HalfWavePlate,
        _ => PolarizerKind::LinearPolarizer,
    };
    Ok(OpticalElement {
        id,
        name: map
            .get("name")
            .cloned()
            .unwrap_or_else(|| format!("{} {id}", kind.label())),
        enabled: true,
        position: Vec2::new(get_f64(&map, &["x"], 20.0)?, get_f64(&map, &["y"], 0.0)?),
        angle_deg: get_f64(&map, &["ang", "angle"], 0.0)?,
        kind: ElementKind::Waveplate {
            half_height: get_f64(&map, &["ap", "h"], 22.0)?,
            kind,
            axis_deg: get_f64(&map, &["axis"], 0.0)?,
        },
    })
}

fn parse_detector_spec(id: u64, spec: &str) -> Result<OpticalElement, String> {
    let (_, map) = parse_kv_map(spec);
    Ok(OpticalElement {
        id,
        name: map
            .get("name")
            .cloned()
            .unwrap_or_else(|| format!("Detector {id}")),
        enabled: true,
        position: Vec2::new(get_f64(&map, &["x"], 100.0)?, get_f64(&map, &["y"], 0.0)?),
        angle_deg: get_f64(&map, &["ang", "angle"], 0.0)?,
        kind: ElementKind::Detector {
            half_height: get_f64(&map, &["ap", "h"], 25.0)?,
        },
    })
}

fn parse_opt_kind(s: &str) -> Result<OptimizationKind, String> {
    match s.trim().to_ascii_lowercase().as_str() {
        "bending" | "bend" | "coddington" | "shape" => Ok(OptimizationKind::LensBending),
        "asphere" | "asph" | "conic" => Ok(OptimizationKind::LensAsphere),
        "focus" | "autofocus" => Ok(OptimizationKind::Autofocus),
        _ => Err(format!(
            "Unknown optimization mode '{s}' (expected: bending | asphere | focus)"
        )),
    }
}

fn parse_image_size(s: &str) -> Result<(u32, u32), String> {
    let (a, b) = s
        .to_ascii_lowercase()
        .split_once('x')
        .map(|(x, y)| (x.to_string(), y.to_string()))
        .ok_or_else(|| format!("Invalid --size '{s}', expected WxH (e.g. 1600x900)"))?;
    let w = a
        .parse::<u32>()
        .map_err(|_| format!("Invalid width in --size '{s}'"))?;
    let h = b
        .parse::<u32>()
        .map_err(|_| format!("Invalid height in --size '{s}'"))?;
    Ok((w.clamp(240, 8192), h.clamp(180, 8192)))
}

fn print_presets_table() {
    println!("Available LightLab Scientific Presets:");
    println!(
        "  {:<3} {:<26} {:<29} Summary",
        "#", "ID", "Category"
    );
    println!("  {}", "-".repeat(98));
    for (idx, p) in PRESETS.iter().enumerate() {
        println!(
            "  {:<3} {:<26} {:<29} {}",
            idx + 1,
            p.id,
            p.category,
            p.summary
        );
    }
}

fn print_glasses_table() {
    println!(
        "{:<10} {:<22} {:>10} {:>10} {:>10} {:>9} {:>11} {:>11}",
        "Slug", "Material", "n_F(486)", "n_d(588)", "n_C(656)", "Abbe V_d", "Brewster°", "TIR Crit°"
    );
    println!("{}", "-".repeat(99));
    for &m in Material::PRESETS {
        let nf = m.refractive_index(LAMBDA_F);
        let nd = m.refractive_index(LAMBDA_D);
        let nc = m.refractive_index(LAMBDA_C);
        let vd = m
            .abbe_vd()
            .map(|v| format!("{v:9.2}"))
            .unwrap_or_else(|| "      inf".into());
        let brew = brewster_angle_rad(1.0, nd).to_degrees();
        let crit = critical_angle_rad(nd, 1.0)
            .map(|c| format!("{:10.3}°", c.to_degrees()))
            .unwrap_or_else(|| "         — ".into());
        println!(
            "{:<10} {:<22} {:10.6} {:10.6} {:10.6} {} {:10.3}° {}",
            m.slug(),
            m.name(),
            nf,
            nd,
            nc,
            vd,
            brew,
            crit
        );
    }
}

fn print_glass_details(query: &str, lambda_nm: f64) -> Result<(), String> {
    let mat = Material::from_slug(query)
        .ok_or_else(|| format!("Unknown glass '{query}'. Run 'lightlab --list-glasses'."))?;
    let n = mat.refractive_index(lambda_nm);
    let ng = mat.group_index(lambda_nm);
    let r0 = ((1.0 - n) / (1.0 + n)).powi(2) * 100.0;
    println!("=== {} ({}) ===", mat.name(), mat.slug());
    println!(
        "At λ = {:.3} nm:  n = {:.7}  |  Group index n_g = {:.7}  |  Normal Fresnel R0 = {:.4}%",
        lambda_nm, n, ng, r0
    );
    if let Some(vd) = mat.abbe_vd() {
        println!("Abbe Number V_d = {:.4}", vd);
    }
    println!(
        "Brewster Angle (Air->Glass): {:.4}°  |  Critical TIR Angle (Glass->Air): {}",
        brewster_angle_rad(1.0, n).to_degrees(),
        critical_angle_rad(n, 1.0)
            .map(|c| format!("{:.4}°", c.to_degrees()))
            .unwrap_or_else(|| "None".into())
    );
    println!("\nFraunhofer & Laser Reference Table:");
    for (name, w) in [
        ("UV i-line", 365.015),
        ("Hg g-line", LAMBDA_G),
        ("H  F-line", LAMBDA_F),
        ("Nd:YAG 2ω", 532.0),
        ("Hg e-line", LAMBDA_E),
        ("He d-line", LAMBDA_D),
        ("He-Ne    ", 632.8),
        ("H  C-line", LAMBDA_C),
        ("Ti:Sapph ", 800.0),
        ("Telecom  ", 1550.0),
    ] {
        println!(
            "  {} ({:8.3} nm):  n = {:.7}   n_g = {:.7}",
            name,
            w,
            mat.refractive_index(w),
            mat.group_index(w)
        );
    }
    Ok(())
}

fn run_benchmark() {
    let mut scene = build_preset("achromatic_doublet");
    if let Some(src) = scene.sources.first_mut() {
        src.kind = SourceKind::Collimated {
            beam_width: 34.0,
            ray_count: 201,
        };
        src.spectrum = SpectrumMode::Visible7;
    }
    scene.settings.trace_fresnel_ghosts = true;

    // Warmup
    let warm = trace_scene(&scene);
    let _ = analyze_optics(&scene, &warm);

    let iters = 50;
    let t0 = Instant::now();
    let mut total_segs = 0usize;
    for _ in 0..iters {
        let tr = trace_scene(&scene);
        let an = analyze_optics(&scene, &tr);
        total_segs += an.segment_count;
    }
    let dt = t0.elapsed().as_secs_f64();
    let segs_per_sec = (total_segs as f64) / dt;
    println!(
        "LightLab f64 Mueller-Stokes Ray Tracer Benchmark ({} iterations, 1407 polychromatic input rays + ghosts):",
        iters
    );
    println!(
        "  Traced {} segments in {:.3} ms ({:.2} million ray-segments/sec, {:.3} ms/solve)",
        total_segs,
        dt * 1000.0,
        segs_per_sec * 1e-6,
        (dt * 1000.0) / (iters as f64)
    );
}
