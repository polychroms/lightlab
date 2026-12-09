use std::fs;
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use serde::{Deserialize, Serialize};
use tauri::ipc::Response;

use crate::export::{render_scene_png, render_scene_svg};
use crate::optics::analysis::{
    analyze_optics, export_detector_csv, format_scientific_report, OpticalAnalysis,
};
use crate::optics::elements::{ElementKind, OpticalElement, Scene};
use crate::optics::geometry::{
    conic_sag, effective_lens_half_height, effective_lens_half_height_asph, prism_vertices_local,
    sample_conic_arc, sample_surface_arc, Asphere,
};
use crate::optics::material::{brewster_angle_rad, critical_angle_rad, fresnel_reflectance, Material};
use crate::optics::optimizer::{optimize_scene, OptimizationKind};
use crate::optics::paraxial::element_paraxial;
use crate::optics::tracer::{trace_scene, TraceResult};
use crate::optics::tracer3d::{
    analyze_optics_3d, format_scientific_report_3d, trace_scene_3d, Analysis3D, Trace3DConfig,
    TraceResult3D,
};
use crate::optics::{wavelength_to_rgb, Vec2, Vec3, LAMBDA_C, LAMBDA_D, LAMBDA_F};
use crate::presets::{build_preset, PRESETS};
use crate::render3d::{
    accumulate_raytrace_pass, render_scene_3d_png, resolve_hdr_to_rgba,
    sample_element_wireframe_3d, Camera3D, CameraPreset3D, Picked3D, RaytraceWorld3D,
    Render3DSettings, RenderKey3D, StudioBackdrop,
};
use crate::ui::canvas::element_visual_radius;

const MAX_UNDO_HISTORY: usize = 64;
pub const TUTORIAL_URL: &str = "https://youtu.be/pj4tZ_srBxA";
pub const GITHUB_URL: &str = "https://github.com/polychroms/lightlab";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SelectedDto {
    pub kind: String,
    pub id: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct PresetDto {
    pub id: &'static str,
    pub category: &'static str,
    pub name: &'static str,
    pub summary: &'static str,
}

#[derive(Debug, Clone, Serialize)]
pub struct MaterialDto {
    pub name: &'static str,
    pub slug: &'static str,
    pub nd: f64,
    pub vd: Option<f64>,
    pub tint: [u8; 4],
    pub variant: Material,
}

#[derive(Debug, Clone, Serialize)]
pub struct ElementPolyDto {
    pub pts: Vec<[f64; 2]>,
    pub tint: [u8; 4],
}

#[derive(Debug, Clone, Serialize)]
pub struct ElementLineDto {
    pub a: [f64; 2],
    pub b: [f64; 2],
}

#[derive(Debug, Clone, Serialize)]
pub struct ElementShapeDto {
    pub id: u64,
    pub kind_tag: &'static str,
    pub kind_name: &'static str,
    pub visual_radius: f64,
    pub polys: Vec<ElementPolyDto>,
    pub polylines: Vec<Vec<[f64; 2]>>,
    pub ticks: Vec<ElementLineDto>,
    pub accent: [u8; 3],
    pub specs_lines: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct RaySegDto {
    pub x0: f64,
    pub y0: f64,
    pub x1: f64,
    pub y1: f64,
    pub rgb: [u8; 3],
    pub power_mw: f64,
    pub is_ghost: bool,
    pub lambda_nm: f64,
    pub n_medium: f64,
    pub opl_start_mm: f64,
    pub opl_end_mm: f64,
    pub dop: f64,
    pub docp: f64,
    pub bounce: u32,
}

#[derive(Debug, Clone, Serialize)]
pub struct DetectorHitDto {
    pub x: f64,
    pub y: f64,
    pub rgb: [u8; 3],
}

#[derive(Debug, Clone, Serialize)]
pub struct NormalMarkDto {
    pub x: f64,
    pub y: f64,
    pub nx: f64,
    pub ny: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct DispersionPlotDto {
    pub material_name: String,
    pub active_lambda_nm: f64,
    pub n_min: f64,
    pub n_max: f64,
    pub points: Vec<[f64; 2]>,
    pub fdc_markers: Vec<(&'static str, f64, f64, [u8; 3])>,
}

#[derive(Debug, Clone, Serialize)]
pub struct FresnelPlotDto {
    pub title: String,
    pub rs: Vec<[f64; 2]>,
    pub rp: Vec<[f64; 2]>,
    pub brewster_deg: f64,
    pub critical_deg: Option<f64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct StudioSnapshot {
    pub version: &'static str,
    pub tutorial_url: &'static str,
    pub github_url: &'static str,
    pub active_preset_id: String,
    pub start_3d: bool,
    pub scene: Scene,
    pub scene_rev: u64,
    pub selected: Option<SelectedDto>,
    pub can_undo: bool,
    pub can_redo: bool,
    pub status_msg: Option<String>,
    pub element_shapes: Vec<ElementShapeDto>,
    pub rays: Vec<RaySegDto>,
    pub detector_hits: Vec<DetectorHitDto>,
    pub normals: Vec<NormalMarkDto>,
    pub analysis: OpticalAnalysis,
    pub analysis3d: Analysis3D,
    pub render3d_settings: Render3DSettings,
    pub trace3d_cfg: Trace3DConfig,
    pub camera3d: Camera3D,
    pub caustic_hits: usize,
    pub dispersion_plot: DispersionPlotDto,
    pub fresnel_ext: FresnelPlotDto,
    pub fresnel_int: FresnelPlotDto,
    pub presets: Vec<PresetDto>,
    pub materials: Vec<MaterialDto>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ExportOutcomeDto {
    pub message: String,
    pub text: Option<String>,
}

pub type AxisTriadEntry = (&'static str, [f64; 2], [u8; 3]);
pub type WireElement3D = (bool, [u8; 3], Vec<Vec<[f64; 2]>>);
pub type Ray3DOverlay = ([f64; 2], [f64; 2], [u8; 3], bool, f64);

#[derive(Debug, Clone, Serialize)]
pub struct Overlay3DDto {
    pub axis_triad: Vec<AxisTriadEntry>,
    pub best_focus_uv: Option<[f64; 2]>,
    pub element_wires: Vec<WireElement3D>,
    pub selected_source_uv: Option<[f64; 2]>,
    pub rays3d: Vec<Ray3DOverlay>,
    pub analysis3d: Analysis3D,
    pub caustic_hits: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct State3DDto {
    pub render3d_settings: Render3DSettings,
    pub trace3d_cfg: Trace3DConfig,
    pub camera3d: Camera3D,
    pub analysis3d: Analysis3D,
    pub caustic_hits: usize,
    pub selected: Option<SelectedDto>,
}

pub struct TauriSession {
    pub scene: Scene,
    pub active_preset_id: String,
    pub scene_rev: u64,
    pub trace: TraceResult,
    pub analysis: OpticalAnalysis,
    pub trace3d: TraceResult3D,
    pub analysis3d: Analysis3D,
    pub world3d: Option<RaytraceWorld3D>,
    pub dirty_3d: bool,
    pub trace3d_cfg: Trace3DConfig,
    pub camera3d: Camera3D,
    pub render3d_settings: Render3DSettings,
    pub start_3d: bool,
    pub accum_hdr: Vec<[f32; 3]>,
    pub accum_samples: u32,
    pub last_key_3d: Option<RenderKey3D>,
    pub last_was_hq: bool,
    pub last_render_ms: f32,
    pub last_dims: (u32, u32),
    pub undo_stack: Vec<Scene>,
    pub redo_stack: Vec<Scene>,
    pub selected: Option<SelectedDto>,
    pub status_msg: Option<String>,
}

impl TauriSession {
    pub fn new(initial: Option<(Scene, String, Option<String>, bool)>) -> Self {
        let (scene, preset_id, status_msg, start_3d) = match initial {
            Some((sc, pid, note, is_3d)) => (sc, pid, note, is_3d),
            None => {
                let pid = PRESETS[0].id.to_string();
                (build_preset(&pid), pid, None, false)
            }
        };

        let trace = trace_scene(&scene);
        let analysis = analyze_optics(&scene, &trace);
        let selected = scene.elements.first().map(|e| SelectedDto {
            kind: "element".into(),
            id: e.id,
        });

        let mut render3d_settings = Render3DSettings::default();
        let mut camera3d = Camera3D::default();
        if preset_id == "studio_prism_caustic" {
            render3d_settings = Render3DSettings::studio_photo();
            camera3d.fit_studio_hero(&scene);
        } else {
            camera3d.fit_scene(&scene);
        }

        Self {
            scene,
            active_preset_id: preset_id,
            scene_rev: 1,
            trace,
            analysis,
            trace3d: TraceResult3D::default(),
            analysis3d: Analysis3D::default(),
            world3d: None,
            dirty_3d: true,
            trace3d_cfg: Trace3DConfig::default(),
            camera3d,
            render3d_settings,
            start_3d,
            accum_hdr: Vec::new(),
            accum_samples: 0,
            last_key_3d: None,
            last_was_hq: false,
            last_render_ms: 0.0,
            last_dims: (0, 0),
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            selected,
            status_msg,
        }
    }

    pub fn push_undo(&mut self) {
        if self.undo_stack.len() >= MAX_UNDO_HISTORY {
            self.undo_stack.remove(0);
        }
        self.undo_stack.push(self.scene.clone());
        self.redo_stack.clear();
    }

    pub fn recompute(&mut self) {
        self.trace = trace_scene(&self.scene);
        self.analysis = analyze_optics(&self.scene, &self.trace);
        self.dirty_3d = true;
        self.scene_rev = self.scene_rev.wrapping_add(1);
    }

    pub fn ensure_3d_built(&mut self) {
        if self.dirty_3d || self.world3d.is_none() {
            self.trace3d = trace_scene_3d(&self.scene, self.trace3d_cfg);
            self.analysis3d = analyze_optics_3d(&self.scene, &self.trace3d);
            self.world3d = Some(RaytraceWorld3D::build_with_settings(
                &self.scene,
                &self.trace3d,
                &self.render3d_settings,
            ));
            self.dirty_3d = false;
            self.last_key_3d = None;
            self.accum_samples = 0;
        }
    }

    pub fn load_preset_id(&mut self, id: &str) {
        self.push_undo();
        self.scene = build_preset(id);
        self.active_preset_id = id.to_string();
        if id == "studio_prism_caustic" {
            self.render3d_settings = Render3DSettings::studio_photo();
            self.start_3d = true;
            self.camera3d.fit_studio_hero(&self.scene);
        } else {
            if self.render3d_settings.backdrop == StudioBackdrop::BrightStudio
                && self.render3d_settings.gobo_shadow
            {
                self.render3d_settings = Render3DSettings::default();
            }
            self.camera3d.fit_scene(&self.scene);
        }
        self.selected = self.scene.elements.first().map(|e| SelectedDto {
            kind: "element".into(),
            id: e.id,
        });
        self.status_msg = Some(format!("Loaded preset '{}'", self.scene.name));
        self.recompute();
    }

    pub fn undo(&mut self) {
        if let Some(prev) = self.undo_stack.pop() {
            self.redo_stack.push(self.scene.clone());
            self.scene = prev;
            self.recompute();
            self.status_msg = Some("Undid last change.".into());
        }
    }

    pub fn redo(&mut self) {
        if let Some(next) = self.redo_stack.pop() {
            self.undo_stack.push(self.scene.clone());
            self.scene = next;
            self.recompute();
            self.status_msg = Some("Redid change.".into());
        }
    }

    pub fn optimize(&mut self, kind_str: &str) -> Result<(), String> {
        let kind = match kind_str {
            "autofocus" => OptimizationKind::Autofocus,
            "bending" => OptimizationKind::LensBending,
            "asphere" => OptimizationKind::LensAsphere,
            other => return Err(format!("Unknown optimization kind '{other}'")),
        };
        let target_id = match (&self.selected, kind) {
            (Some(sel), OptimizationKind::LensBending | OptimizationKind::LensAsphere)
                if sel.kind == "element" =>
            {
                Some(sel.id)
            }
            _ => None,
        };
        self.push_undo();
        match optimize_scene(&mut self.scene, kind, target_id) {
            Ok(summary) => {
                self.recompute();
                if kind == OptimizationKind::Autofocus {
                    if let Some(det) = self
                        .scene
                        .elements
                        .iter()
                        .find(|e| matches!(e.kind, ElementKind::Detector { .. }))
                    {
                        self.selected = Some(SelectedDto {
                            kind: "element".into(),
                            id: det.id,
                        });
                    }
                }
                self.status_msg = Some(summary.message);
                Ok(())
            }
            Err(err) => {
                self.undo_stack.pop();
                self.status_msg = Some(err.clone());
                Err(err)
            }
        }
    }

    pub fn snapshot(&self, include_catalog: bool) -> StudioSnapshot {
        let primary_lam = self.analysis.primary_lambda_nm;
        let ambient = self.scene.settings.ambient;
        let element_shapes = self
            .scene
            .elements
            .iter()
            .map(|el| build_element_shape(el, ambient, primary_lam))
            .collect();

        let rays = self
            .trace
            .segments
            .iter()
            .map(|s| RaySegDto {
                x0: s.start.x,
                y0: s.start.y,
                x1: s.end.x,
                y1: s.end.y,
                rgb: wavelength_to_rgb(s.lambda_nm),
                power_mw: s.total_power_mw(),
                is_ghost: s.is_ghost,
                lambda_nm: s.lambda_nm,
                n_medium: s.n_medium,
                opl_start_mm: s.opl_start_mm,
                opl_end_mm: s.opl_end_mm,
                dop: s.stokes.dop(),
                docp: s.stokes.docp(),
                bounce: s.bounce,
            })
            .collect();

        let detector_hits = self
            .trace
            .detector_hits
            .iter()
            .map(|h| DetectorHitDto {
                x: h.world_pos.x,
                y: h.world_pos.y,
                rgb: wavelength_to_rgb(h.lambda_nm),
            })
            .collect();

        let normals = self
            .trace
            .normals
            .iter()
            .map(|n| NormalMarkDto {
                x: n.pos.x,
                y: n.pos.y,
                nx: n.normal.x,
                ny: n.normal.y,
            })
            .collect();

        let sel_mat = self
            .selected
            .as_ref()
            .filter(|s| s.kind == "element")
            .and_then(|s| self.scene.elements.iter().find(|e| e.id == s.id))
            .and_then(|e| match e.kind {
                ElementKind::ThickLens { material, .. } | ElementKind::Prism { material, .. } => {
                    Some(material)
                }
                ElementKind::DoubletLens { mat1, .. } => Some(mat1),
                _ => None,
            })
            .unwrap_or(Material::NBk7);

        let dispersion_plot = build_dispersion_plot(sel_mat, primary_lam);
        let n_amb = ambient.refractive_index(primary_lam);
        let n_mat = sel_mat.refractive_index(primary_lam);
        let fresnel_ext = build_fresnel_plot(
            n_amb,
            n_mat,
            format!("{} -> {}", ambient.slug(), sel_mat.slug()),
        );
        let fresnel_int = build_fresnel_plot(
            n_mat,
            n_amb,
            format!("{} -> {} (Internal / TIR)", sel_mat.slug(), ambient.slug()),
        );

        let presets = if include_catalog {
            PRESETS
                .iter()
                .map(|p| PresetDto {
                    id: p.id,
                    category: p.category,
                    name: p.name,
                    summary: p.summary,
                })
                .collect()
        } else {
            Vec::new()
        };

        let materials = if include_catalog {
            Material::PRESETS
                .iter()
                .map(|&m| MaterialDto {
                    name: m.name(),
                    slug: m.slug(),
                    nd: m.nd(),
                    vd: m.abbe_vd(),
                    tint: m.display_tint(),
                    variant: m,
                })
                .collect()
        } else {
            Vec::new()
        };

        let caustic_hits = self
            .world3d
            .as_ref()
            .map(|w| w.caustic_map.photon_hits)
            .unwrap_or(0);

        StudioSnapshot {
            version: env!("CARGO_PKG_VERSION"),
            tutorial_url: TUTORIAL_URL,
            github_url: GITHUB_URL,
            active_preset_id: self.active_preset_id.clone(),
            start_3d: self.start_3d,
            scene: self.scene.clone(),
            scene_rev: self.scene_rev,
            selected: self.selected.clone(),
            can_undo: !self.undo_stack.is_empty(),
            can_redo: !self.redo_stack.is_empty(),
            status_msg: self.status_msg.clone(),
            element_shapes,
            rays,
            detector_hits,
            normals,
            analysis: self.analysis.clone(),
            analysis3d: self.analysis3d.clone(),
            render3d_settings: self.render3d_settings,
            trace3d_cfg: self.trace3d_cfg,
            camera3d: self.camera3d,
            caustic_hits,
            dispersion_plot,
            fresnel_ext,
            fresnel_int,
            presets,
            materials,
        }
    }

    pub fn render_3d_packet(&mut self, width: u32, height: u32, hq: bool) -> Vec<u8> {
        self.ensure_3d_built();
        let rw = width.clamp(96, 1280);
        let rh = height.clamp(64, 900);
        let key = RenderKey3D::from_state(
            self.scene_rev,
            rw,
            rh,
            &self.camera3d,
            &self.render3d_settings,
            hq,
        );
        let target_spp = if hq {
            self.render3d_settings.target_spp.clamp(1, 256)
        } else {
            1
        };

        let key_changed = self.last_key_3d != Some(key);
        let need_more_spp = hq && self.accum_samples < target_spp;

        if key_changed {
            self.accum_hdr.resize((rw as usize) * (rh as usize), [0.0; 3]);
            self.accum_samples = 0;
            self.last_key_3d = Some(key);
        }

        if let Some(world3d) = self.world3d.as_ref() {
            if key_changed || need_more_spp {
                let t0 = Instant::now();
                accumulate_raytrace_pass(
                    world3d,
                    &self.camera3d,
                    &self.render3d_settings,
                    rw,
                    rh,
                    self.accum_samples,
                    hq,
                    &mut self.accum_hdr,
                );
                self.accum_samples += 1;
                self.last_render_ms = t0.elapsed().as_secs_f32() * 1000.0;
                self.last_dims = (rw, rh);
                self.last_was_hq = hq;
            }
        }

        self.build_3d_packet(rw, rh, target_spp)
    }

    pub fn retonemap_3d_packet(&mut self, bloom_strength: f32, exposure: f32) -> Vec<u8> {
        self.render3d_settings.bloom_strength = bloom_strength.clamp(0.0, 1.5);
        self.render3d_settings.exposure = exposure.clamp(0.2, 4.0);
        let (rw, rh) = self.last_dims;
        if rw == 0 || rh == 0 || self.accum_samples == 0 || self.accum_hdr.is_empty() {
            return Vec::new();
        }
        let target_spp = self.render3d_settings.target_spp.clamp(1, 256);
        self.build_3d_packet(rw, rh, target_spp)
    }

    fn build_3d_packet(&self, rw: u32, rh: u32, target_spp: u32) -> Vec<u8> {
        let spp = self.accum_samples.max(1);
        let rgba = resolve_hdr_to_rgba(&self.accum_hdr, rw, rh, spp, &self.render3d_settings);
        let caustic_hits = self
            .world3d
            .as_ref()
            .map(|w| w.caustic_map.photon_hits as u32)
            .unwrap_or(0);
        let rays3d = self.analysis3d.segment_count as u32;
        let was_hq = u32::from(self.last_was_hq);

        let mut packet = Vec::with_capacity(32 + rgba.len());
        packet.extend_from_slice(&rw.to_le_bytes());
        packet.extend_from_slice(&rh.to_le_bytes());
        packet.extend_from_slice(&self.accum_samples.to_le_bytes());
        packet.extend_from_slice(&target_spp.to_le_bytes());
        packet.extend_from_slice(&self.last_render_ms.to_bits().to_le_bytes());
        packet.extend_from_slice(&caustic_hits.to_le_bytes());
        packet.extend_from_slice(&rays3d.to_le_bytes());
        packet.extend_from_slice(&was_hq.to_le_bytes());
        packet.extend_from_slice(&rgba);
        packet
    }

    pub fn build_overlay_3d(&mut self, width: u32, height: u32) -> Overlay3DDto {
        self.ensure_3d_built();
        let aspect = (width.max(1) as f64) / (height.max(1) as f64);
        let (_, _, right, up) = self.camera3d.basis();
        let axis_triad = [
            (
                "X",
                [Vec3::X.dot(right), -Vec3::X.dot(up)],
                [248, 113, 113],
            ),
            (
                "Y",
                [Vec3::Y.dot(right), -Vec3::Y.dot(up)],
                [52, 211, 153],
            ),
            (
                "Z",
                [Vec3::Z.dot(right), -Vec3::Z.dot(up)],
                [56, 189, 248],
            ),
        ]
        .to_vec();

        let best_focus_uv = self.analysis3d.focus.as_ref().and_then(|f| {
            if f.marginal_na > 0.02 {
                self.camera3d
                    .project_to_uv(f.best_focus_pos, aspect)
                    .filter(|(u, v, _)| (0.0..=1.0).contains(u) && (0.0..=1.0).contains(v))
                    .map(|(u, v, _)| [u, v])
            } else {
                None
            }
        });

        let mut element_wires = Vec::new();
        let want_all = self.render3d_settings.wireframe_only || self.render3d_settings.wireframe_overlay;
        for el in &self.scene.elements {
            if !el.enabled {
                continue;
            }
            let is_sel = self.selected.as_ref()
                == Some(&SelectedDto {
                    kind: "element".into(),
                    id: el.id,
                });
            if !want_all && !is_sel {
                continue;
            }
            let col = if is_sel {
                [251, 191, 36]
            } else {
                match el.kind {
                    ElementKind::ThickLens { .. }
                    | ElementKind::DoubletLens { .. }
                    | ElementKind::Prism { .. } => [56, 189, 248],
                    ElementKind::Mirror { .. } => [215, 228, 244],
                    ElementKind::Detector { .. } => [52, 211, 153],
                    ElementKind::Grating { .. } | ElementKind::Waveplate { .. } => [167, 139, 250],
                    _ => [168, 184, 208],
                }
            };
            let polys = sample_element_wireframe_3d(&self.scene, el)
                .into_iter()
                .filter_map(|poly| {
                    let pts: Vec<[f64; 2]> = poly
                        .into_iter()
                        .filter_map(|p| self.camera3d.project_to_uv(p, aspect).map(|(u, v, _)| [u, v]))
                        .collect();
                    (pts.len() >= 2).then_some(pts)
                })
                .collect();
            element_wires.push((is_sel, col, polys));
        }

        let selected_source_uv = self
            .selected
            .as_ref()
            .filter(|s| s.kind == "source")
            .and_then(|s| self.scene.sources.iter().find(|src| src.id == s.id && src.enabled))
            .and_then(|src| {
                let f = self.scene.source_frame_3d(src);
                self.camera3d
                    .project_to_uv(f.origin, aspect)
                    .map(|(u, v, _)| [u, v])
            });

        let mut rays3d = Vec::new();
        if self.render3d_settings.wireframe_only {
            let max_p = self
                .trace3d
                .segments
                .iter()
                .map(|s| s.total_power_mw())
                .fold(0.0_f64, f64::max)
                .max(1e-6);
            for seg in &self.trace3d.segments {
                if let (Some((u0, v0, _)), Some((u1, v1, _))) = (
                    self.camera3d.project_to_uv(seg.start, aspect),
                    self.camera3d.project_to_uv(seg.end, aspect),
                ) {
                    let rel = (seg.total_power_mw() / max_p).sqrt().clamp(0.15, 1.0);
                    rays3d.push((
                        [u0, v0],
                        [u1, v1],
                        wavelength_to_rgb(seg.lambda_nm),
                        seg.is_ghost,
                        rel,
                    ));
                }
            }
        }

        Overlay3DDto {
            axis_triad,
            best_focus_uv,
            element_wires,
            selected_source_uv,
            rays3d,
            analysis3d: self.analysis3d.clone(),
            caustic_hits: self
                .world3d
                .as_ref()
                .map(|w| w.caustic_map.photon_hits)
                .unwrap_or(0),
        }
    }
}

fn build_element_shape(
    el: &OpticalElement,
    ambient: Material,
    lambda_nm: f64,
) -> ElementShapeDto {
    let to_world = |local: Vec2| -> [f64; 2] {
        let p = el.local_to_world(local);
        [p.x, p.y]
    };

    let mut polys = Vec::new();
    let mut polylines = Vec::new();
    let mut ticks = Vec::new();
    let (kind_tag, accent) = match el.kind {
        ElementKind::Mirror {
            radius,
            conic,
            half_height,
            hole_half_height,
            ..
        } => {
            let h = half_height.max(0.5);
            let hole = hole_half_height.clamp(0.0, h);
            let arcs = if hole > 0.05 {
                vec![(-h, -hole), (hole, h)]
            } else {
                vec![(-h, h)]
            };
            let tick_mm = 3.5;
            for (y0, y1) in arcs {
                let arc = sample_conic_arc(0.0, radius, conic, y0, y1, 36);
                let step = (arc.len() / 6).max(1);
                for (i, pt) in arc.iter().enumerate() {
                    if i % step == 0 {
                        let z = conic_sag(pt.y, radius, conic).unwrap_or(pt.x);
                        ticks.push(ElementLineDto {
                            a: to_world(Vec2::new(z, pt.y)),
                            b: to_world(Vec2::new(z + tick_mm, pt.y - tick_mm * 0.5)),
                        });
                    }
                }
                polylines.push(arc.into_iter().map(to_world).collect());
            }
            ("mirror", [218, 235, 252])
        }
        ElementKind::ThickLens {
            r1,
            k1,
            r2,
            k2,
            thickness,
            half_height,
            material,
            a4_front,
            a6_front,
            a4_back,
            a6_back,
            ..
        } => {
            let tc = thickness.max(0.2);
            let asph1 = Asphere {
                a4: a4_front,
                a6: a6_front,
            };
            let asph2 = Asphere {
                a4: a4_back,
                a6: a6_back,
            };
            let h = effective_lens_half_height_asph(half_height, r1, k1, asph1, r2, k2, asph2, tc);
            let mut pts = sample_surface_arc(-0.5 * tc, r1, k1, asph1, -h, h, 36);
            pts.extend(sample_surface_arc(0.5 * tc, r2, k2, asph2, h, -h, 36));
            polys.push(ElementPolyDto {
                pts: pts.into_iter().map(to_world).collect(),
                tint: material.display_tint(),
            });
            ("lens", [125, 200, 248])
        }
        ElementKind::DoubletLens {
            r1,
            r2,
            r3,
            t1,
            t2,
            half_height,
            mat1,
            mat2,
            ..
        } => {
            let t1 = t1.max(0.2);
            let t2 = t2.max(0.2);
            let h = effective_lens_half_height(half_height, r1, 0.0, r2, 0.0, t1)
                .min(effective_lens_half_height(half_height, r2, 0.0, r3, 0.0, t2));
            let x1 = -0.5 * (t1 + t2);
            let x2 = x1 + t1;
            let x3 = x2 + t2;

            let mut p1 = sample_conic_arc(x1, r1, 0.0, -h, h, 30);
            p1.extend(sample_conic_arc(x2, r2, 0.0, h, -h, 30));
            polys.push(ElementPolyDto {
                pts: p1.into_iter().map(to_world).collect(),
                tint: mat1.display_tint(),
            });

            let mut p2 = sample_conic_arc(x2, r2, 0.0, -h, h, 30);
            p2.extend(sample_conic_arc(x3, r3, 0.0, h, -h, 30));
            polys.push(ElementPolyDto {
                pts: p2.into_iter().map(to_world).collect(),
                tint: mat2.display_tint(),
            });
            ("doublet", [125, 200, 248])
        }
        ElementKind::Prism {
            apex_deg,
            side_length,
            material,
            ..
        } => {
            let verts = prism_vertices_local(apex_deg, side_length.max(2.0));
            polys.push(ElementPolyDto {
                pts: verts.into_iter().map(to_world).collect(),
                tint: material.display_tint(),
            });
            ("prism", [125, 200, 248])
        }
        ElementKind::BeamSplitter { half_height, .. } => {
            let h = half_height.max(0.5);
            polylines.push(vec![
                to_world(Vec2::new(0.0, -h)),
                to_world(Vec2::new(0.0, h)),
            ]);
            ("splitter", [56, 189, 248])
        }
        ElementKind::Aperture {
            opening_half_height,
            outer_half_height,
        } => {
            let inner = opening_half_height.max(0.0);
            let outer = outer_half_height.max(inner + 0.5);
            polylines.push(vec![
                to_world(Vec2::new(0.0, inner)),
                to_world(Vec2::new(0.0, outer)),
            ]);
            polylines.push(vec![
                to_world(Vec2::new(0.0, -inner)),
                to_world(Vec2::new(0.0, -outer)),
            ]);
            ("aperture", [188, 200, 218])
        }
        ElementKind::Grating { half_height, .. } => {
            let h = half_height.max(0.5);
            polylines.push(vec![
                to_world(Vec2::new(0.0, -h)),
                to_world(Vec2::new(0.0, h)),
            ]);
            for i in 0..=14 {
                let y = -h + 2.0 * h * (i as f64 / 14.0);
                ticks.push(ElementLineDto {
                    a: to_world(Vec2::new(-1.8, y)),
                    b: to_world(Vec2::new(1.8, y)),
                });
            }
            ("grating", [167, 139, 250])
        }
        ElementKind::Waveplate {
            half_height, kind, ..
        } => {
            let h = half_height.max(0.5);
            polylines.push(vec![
                to_world(Vec2::new(0.0, -h)),
                to_world(Vec2::new(0.0, h)),
            ]);
            let col = match kind {
                crate::optics::elements::PolarizerKind::LinearPolarizer => [245, 158, 11],
                crate::optics::elements::PolarizerKind::QuarterWavePlate => [236, 72, 153],
                crate::optics::elements::PolarizerKind::HalfWavePlate => [168, 85, 247],
            };
            ("waveplate", col)
        }
        ElementKind::Detector { half_height } => {
            let h = half_height.max(0.5);
            polylines.push(vec![
                to_world(Vec2::new(0.0, -h)),
                to_world(Vec2::new(0.0, h)),
            ]);
            ("detector", [52, 211, 153])
        }
    };

    let specs_lines = compute_element_specs_lines(el, ambient, lambda_nm);

    ElementShapeDto {
        id: el.id,
        kind_tag,
        kind_name: el.kind_name(),
        visual_radius: element_visual_radius(el),
        polys,
        polylines,
        ticks,
        accent,
        specs_lines,
    }
}

fn compute_element_specs_lines(
    el: &OpticalElement,
    ambient: Material,
    lambda_nm: f64,
) -> Vec<String> {
    let mut lines = Vec::new();
    let n0 = ambient.refractive_index(lambda_nm);

    if let Some(p) = element_paraxial(el, ambient, lambda_nm) {
        if let Some(efl) = p.efl_mm {
            lines.push(format!(
                "EFL {:.3} mm · BFL {:.3} mm · FFL {:.3} mm",
                efl,
                p.bfl_mm.unwrap_or(0.0),
                p.ffl_mm.unwrap_or(0.0)
            ));
        }
        if let Some(lca) = p.paraxial_lca_fc_mm {
            lines.push(format!("Element LCA (C−F): {:+.4} mm", lca));
        }
    }

    let push_glass = |out: &mut Vec<String>, label: &str, mat: Material| {
        let n_cur = mat.refractive_index(lambda_nm);
        let ng = mat.group_index(lambda_nm);
        let vd = mat
            .abbe_vd()
            .map(|v| format!("{v:.2}"))
            .unwrap_or_else(|| "∞".into());
        let th_b = brewster_angle_rad(n0, n_cur).to_degrees();
        let th_c = critical_angle_rad(n_cur, n0)
            .map(|r| format!("{:.2}°", r.to_degrees()))
            .unwrap_or_else(|| "—".into());
        out.push(format!("{label}: n={n_cur:.5}  n_g={ng:.5}  V_d={vd}"));
        out.push(format!("Brewster θB={th_b:.2}° · TIR θc={th_c}"));
    };

    match el.kind {
        ElementKind::ThickLens { material, .. } => push_glass(&mut lines, "Glass", material),
        ElementKind::DoubletLens { mat1, mat2, .. } => {
            push_glass(&mut lines, "G1", mat1);
            push_glass(&mut lines, "G2", mat2);
        }
        ElementKind::Prism {
            apex_deg, material, ..
        } => {
            push_glass(&mut lines, "Prism", material);
            let n = material.refractive_index(lambda_nm) / n0;
            let arg = n * (apex_deg * 0.5).to_radians().sin();
            if arg < 1.0 {
                let delta_min = (2.0 * arg.asin() - apex_deg.to_radians()).to_degrees();
                lines.push(format!("Min Deviation δ_min = {delta_min:.4}°"));
            } else {
                lines.push("Apex exceeds TIR symmetric transmission".into());
            }
        }
        ElementKind::Grating { lines_per_mm, .. } => {
            let pitch_um = if lines_per_mm > 0.0 {
                1000.0 / lines_per_mm
            } else {
                0.0
            };
            let sin1 = (lambda_nm * 1e-6 * lines_per_mm) / n0;
            let th1 = if sin1.abs() < 1.0 {
                format!("{:.3}°", sin1.asin().to_degrees())
            } else {
                "evanescent".into()
            };
            lines.push(format!("Pitch d={pitch_um:.3} μm · m=+1 @ {th1}"));
        }
        _ => {}
    }

    lines
}

fn build_dispersion_plot(mat: Material, active_lambda_nm: f64) -> DispersionPlotDto {
    let raw = mat.sample_dispersion(380.0, 780.0, 80);
    let mut n_min = raw.iter().map(|p| p.1).fold(f64::INFINITY, f64::min);
    let mut n_max = raw.iter().map(|p| p.1).fold(f64::NEG_INFINITY, f64::max);
    if (n_max - n_min).abs() < 1e-6 {
        n_min -= 0.01;
        n_max += 0.01;
    } else {
        let pad = (n_max - n_min) * 0.12;
        n_min -= pad;
        n_max += pad;
    }
    let fdc_markers = [("F", LAMBDA_F), ("d", LAMBDA_D), ("C", LAMBDA_C)]
        .into_iter()
        .map(|(lbl, w)| (lbl, w, mat.refractive_index(w), wavelength_to_rgb(w)))
        .collect();

    DispersionPlotDto {
        material_name: mat.name().to_string(),
        active_lambda_nm,
        n_min,
        n_max,
        points: raw.into_iter().map(|(l, n)| [l, n]).collect(),
        fdc_markers,
    }
}

fn build_fresnel_plot(n1: f64, n2: f64, title: String) -> FresnelPlotDto {
    let steps = 90usize;
    let mut rs = Vec::with_capacity(steps + 1);
    let mut rp = Vec::with_capacity(steps + 1);
    for i in 0..=steps {
        let deg = (i as f64 / steps as f64) * 89.95;
        let (r_s, r_p, _) = fresnel_reflectance(n1, n2, deg.to_radians().cos());
        rs.push([deg, r_s]);
        rp.push([deg, r_p]);
    }
    FresnelPlotDto {
        title,
        rs,
        rp,
        brewster_deg: brewster_angle_rad(n1, n2).to_degrees(),
        critical_deg: critical_angle_rad(n1, n2).map(|r| r.to_degrees()),
    }
}

pub struct ManagedTauriState(pub Arc<Mutex<TauriSession>>);

async fn run_blocking<T, F>(state: &tauri::State<'_, ManagedTauriState>, f: F) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce(&mut TauriSession) -> T + Send + 'static,
{
    let arc = Arc::clone(&state.0);
    tauri::async_runtime::spawn_blocking(move || {
        let mut s = arc.lock().expect("session lock");
        f(&mut s)
    })
    .await
    .map_err(|e| format!("Worker task error: {e}"))
}

#[tauri::command]
fn init_studio(state: tauri::State<'_, ManagedTauriState>) -> StudioSnapshot {
    let s = state.0.lock().expect("session lock");
    s.snapshot(true)
}

#[tauri::command]
async fn load_preset_cmd(
    preset_id: String,
    state: tauri::State<'_, ManagedTauriState>,
) -> Result<StudioSnapshot, String> {
    run_blocking(&state, move |s| {
        s.load_preset_id(&preset_id);
        s.snapshot(false)
    })
    .await
}

#[tauri::command]
fn update_scene_cmd(
    scene: Scene,
    push_undo: bool,
    status_msg: Option<String>,
    selected: Option<SelectedDto>,
    state: tauri::State<'_, ManagedTauriState>,
) -> StudioSnapshot {
    let mut s = state.0.lock().expect("session lock");
    if push_undo {
        s.push_undo();
    }
    s.scene = scene;
    if selected.is_some() {
        s.selected = selected;
    }
    if status_msg.is_some() {
        s.status_msg = status_msg;
    }
    s.recompute();
    s.snapshot(false)
}

#[tauri::command]
fn set_selected_cmd(
    selected: Option<SelectedDto>,
    state: tauri::State<'_, ManagedTauriState>,
) -> StudioSnapshot {
    let mut s = state.0.lock().expect("session lock");
    s.selected = selected;
    s.snapshot(false)
}

#[tauri::command]
fn undo_cmd(state: tauri::State<'_, ManagedTauriState>) -> StudioSnapshot {
    let mut s = state.0.lock().expect("session lock");
    s.undo();
    s.snapshot(false)
}

#[tauri::command]
fn redo_cmd(state: tauri::State<'_, ManagedTauriState>) -> StudioSnapshot {
    let mut s = state.0.lock().expect("session lock");
    s.redo();
    s.snapshot(false)
}

#[tauri::command]
async fn optimize_cmd(
    kind: String,
    state: tauri::State<'_, ManagedTauriState>,
) -> Result<StudioSnapshot, String> {
    run_blocking(&state, move |s| {
        s.optimize(&kind)?;
        Ok(s.snapshot(false))
    })
    .await?
}

#[tauri::command]
fn load_json_cmd(
    json_str: String,
    state: tauri::State<'_, ManagedTauriState>,
) -> Result<StudioSnapshot, String> {
    let loaded =
        serde_json::from_str::<Scene>(&json_str).map_err(|e| format!("Invalid JSON: {e}"))?;
    let mut s = state.0.lock().expect("session lock");
    s.push_undo();
    s.scene = loaded;
    s.active_preset_id = "custom".into();
    s.selected = None;
    s.status_msg = Some("Loaded scene from JSON.".into());
    s.recompute();
    Ok(s.snapshot(false))
}

#[tauri::command]
async fn set_3d_config_cmd(
    render3d_settings: Option<Render3DSettings>,
    trace3d_cfg: Option<Trace3DConfig>,
    rebuild_world: bool,
    state: tauri::State<'_, ManagedTauriState>,
) -> Result<State3DDto, String> {
    run_blocking(&state, move |s| {
        if let Some(cfg) = trace3d_cfg {
            if cfg != s.trace3d_cfg {
                s.trace3d_cfg = cfg;
                s.dirty_3d = true;
            }
        }
        if let Some(rset) = render3d_settings {
            let backdrop_changed = rset.backdrop != s.render3d_settings.backdrop
                || rset.caustics_enabled != s.render3d_settings.caustics_enabled
                || rset.caustic_photons != s.render3d_settings.caustic_photons;
            s.render3d_settings = rset;
            if rebuild_world || backdrop_changed {
                s.dirty_3d = true;
            }
        } else if rebuild_world {
            s.dirty_3d = true;
        }
        s.ensure_3d_built();
        State3DDto {
            render3d_settings: s.render3d_settings,
            trace3d_cfg: s.trace3d_cfg,
            camera3d: s.camera3d,
            analysis3d: s.analysis3d.clone(),
            caustic_hits: s
                .world3d
                .as_ref()
                .map(|w| w.caustic_map.photon_hits)
                .unwrap_or(0),
            selected: s.selected.clone(),
        }
    })
    .await
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
fn camera_3d_cmd(
    action: String,
    dx: Option<f64>,
    dy: Option<f64>,
    scroll: Option<f64>,
    vp_h: Option<f64>,
    preset: Option<String>,
    u: Option<f64>,
    v: Option<f64>,
    aspect: Option<f64>,
    state: tauri::State<'_, ManagedTauriState>,
) -> State3DDto {
    let mut guard = state.0.lock().expect("session lock");
    let s = &mut *guard;
    match action.as_str() {
        "orbit" => s.camera3d.orbit(dx.unwrap_or(0.0), dy.unwrap_or(0.0)),
        "pan" => s
            .camera3d
            .pan(dx.unwrap_or(0.0), dy.unwrap_or(0.0), vp_h.unwrap_or(600.0)),
        "zoom" => s.camera3d.zoom(scroll.unwrap_or(0.0)),
        "fit" => {
            if s.render3d_settings.backdrop == StudioBackdrop::BrightStudio
                && s.render3d_settings.gobo_shadow
            {
                s.camera3d.fit_studio_hero(&s.scene);
            } else {
                s.camera3d.fit_scene(&s.scene);
            }
        }
        "preset" => match preset.as_deref() {
            Some("hero") => s.camera3d.fit_studio_hero(&s.scene),
            Some("top") => {
                s.camera3d.set_preset(CameraPreset3D::TopDown);
                s.camera3d.fit_scene(&s.scene);
            }
            Some("side") => {
                s.camera3d.set_preset(CameraPreset3D::SideXZ);
                s.camera3d.fit_scene(&s.scene);
            }
            _ => {
                s.camera3d.set_preset(CameraPreset3D::Isometric);
                s.camera3d.fit_scene(&s.scene);
            }
        },
        "pick" => {
            s.ensure_3d_built();
            if let Some(world3d) = s.world3d.as_ref() {
                if let Some(picked) =
                    world3d.pick(&s.camera3d, u.unwrap_or(0.5), v.unwrap_or(0.5), aspect.unwrap_or(1.5))
                {
                    s.selected = Some(match picked {
                        Picked3D::Source(id) => SelectedDto {
                            kind: "source".into(),
                            id,
                        },
                        Picked3D::Element(id) => SelectedDto {
                            kind: "element".into(),
                            id,
                        },
                    });
                }
            }
        }
        _ => {}
    }

    State3DDto {
        render3d_settings: s.render3d_settings,
        trace3d_cfg: s.trace3d_cfg,
        camera3d: s.camera3d,
        analysis3d: s.analysis3d.clone(),
        caustic_hits: s
            .world3d
            .as_ref()
            .map(|w| w.caustic_map.photon_hits)
            .unwrap_or(0),
        selected: s.selected.clone(),
    }
}

#[tauri::command]
async fn render_3d_frame_cmd(
    width: u32,
    height: u32,
    hq: bool,
    state: tauri::State<'_, ManagedTauriState>,
) -> Result<Response, String> {
    let packet = run_blocking(&state, move |s| s.render_3d_packet(width, height, hq)).await?;
    Ok(Response::new(packet))
}

#[tauri::command]
async fn retonemap_3d_frame_cmd(
    bloom_strength: f32,
    exposure: f32,
    state: tauri::State<'_, ManagedTauriState>,
) -> Result<Response, String> {
    let packet = run_blocking(&state, move |s| s.retonemap_3d_packet(bloom_strength, exposure)).await?;
    Ok(Response::new(packet))
}

#[tauri::command]
fn get_3d_overlay_cmd(
    width: u32,
    height: u32,
    state: tauri::State<'_, ManagedTauriState>,
) -> Overlay3DDto {
    let mut s = state.0.lock().expect("session lock");
    s.build_overlay_3d(width, height)
}

#[tauri::command]
async fn export_cmd(
    kind: String,
    path_stem: Option<String>,
    width: u32,
    height: u32,
    is_3d: bool,
    write_to_disk: bool,
    state: tauri::State<'_, ManagedTauriState>,
) -> Result<ExportOutcomeDto, String> {
    run_blocking(&state, move |s| {
        let stem = path_stem
            .as_deref()
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .unwrap_or("lightlab_bench");

        match kind.as_str() {
            "svg" => {
                let svg = render_scene_svg(&s.scene, &s.trace, &s.analysis, width, height);
                if write_to_disk {
                    let path = format!("{stem}.svg");
                    fs::write(&path, &svg).map_err(|e| format!("SVG save error: {e}"))?;
                    let msg = format!("Saved vector diagram to '{path}'");
                    s.status_msg = Some(msg.clone());
                    Ok(ExportOutcomeDto {
                        message: msg,
                        text: None,
                    })
                } else {
                    Ok(ExportOutcomeDto {
                        message: "Copied SVG markup to clipboard.".into(),
                        text: Some(svg),
                    })
                }
            }
            "png" => {
                let bytes = if is_3d {
                    s.ensure_3d_built();
                    render_scene_3d_png(
                        &s.scene,
                        &s.trace3d,
                        &s.camera3d,
                        &s.render3d_settings,
                        width,
                        height,
                    )?
                } else {
                    render_scene_png(&s.scene, &s.trace, &s.analysis, width, height)?
                };
                let path = format!("{stem}.png");
                fs::write(&path, bytes).map_err(|e| format!("PNG save error: {e}"))?;
                let msg = format!("Saved PNG render to '{path}'");
                s.status_msg = Some(msg.clone());
                Ok(ExportOutcomeDto {
                    message: msg,
                    text: None,
                })
            }
            "csv" => {
                let csv = export_detector_csv(&s.trace);
                if write_to_disk {
                    let path = format!("{stem}_hits.csv");
                    fs::write(&path, &csv).map_err(|e| format!("CSV save error: {e}"))?;
                    let msg = format!("Saved detector CSV to '{path}'");
                    s.status_msg = Some(msg.clone());
                    Ok(ExportOutcomeDto {
                        message: msg,
                        text: None,
                    })
                } else {
                    Ok(ExportOutcomeDto {
                        message: "Copied detector CSV to clipboard.".into(),
                        text: Some(csv),
                    })
                }
            }
            "report" => {
                let rep = if is_3d {
                    s.ensure_3d_built();
                    format_scientific_report_3d(&s.scene, &s.analysis3d)
                } else {
                    format_scientific_report(&s.scene, &s.analysis)
                };
                if write_to_disk {
                    let path = format!("{stem}_report.txt");
                    fs::write(&path, &rep).map_err(|e| format!("Report save error: {e}"))?;
                    let msg = format!("Saved scientific report to '{path}'");
                    s.status_msg = Some(msg.clone());
                    Ok(ExportOutcomeDto {
                        message: msg,
                        text: None,
                    })
                } else {
                    Ok(ExportOutcomeDto {
                        message: "Copied scientific report to clipboard.".into(),
                        text: Some(rep),
                    })
                }
            }
            other => Err(format!("Unknown export kind '{other}'")),
        }
    })
    .await?
}

#[tauri::command]
fn open_external_url_cmd(url: String) -> Result<(), String> {
    if !url.starts_with("https://") {
        return Err("Only https:// URLs are allowed".into());
    }
    #[cfg(target_os = "linux")]
    let status = Command::new("xdg-open").arg(&url).spawn();
    #[cfg(target_os = "macos")]
    let status = Command::new("open").arg(&url).spawn();
    #[cfg(target_os = "windows")]
    let status = Command::new("cmd").args(["/C", "start", "", &url]).spawn();

    status
        .map(|_| ())
        .map_err(|e| format!("Failed to open browser: {e}"))
}

pub fn run_tauri_gui(
    initial: Option<(Scene, String, Option<String>, bool)>,
) -> Result<(), String> {
    let session = TauriSession::new(initial);
    tauri::Builder::default()
        .manage(ManagedTauriState(Arc::new(Mutex::new(session))))
        .invoke_handler(tauri::generate_handler![
            init_studio,
            load_preset_cmd,
            update_scene_cmd,
            set_selected_cmd,
            undo_cmd,
            redo_cmd,
            optimize_cmd,
            load_json_cmd,
            set_3d_config_cmd,
            camera_3d_cmd,
            render_3d_frame_cmd,
            retonemap_3d_frame_cmd,
            get_3d_overlay_cmd,
            export_cmd,
            open_external_url_cmd,
        ])
        .run(tauri::generate_context!())
        .map_err(|e| format!("Tauri runtime error: {e}"))
}
