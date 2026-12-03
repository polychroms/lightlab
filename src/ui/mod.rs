pub mod canvas;
pub mod plots;
pub mod theme;
pub mod viewport3d;

use std::fs;

use eframe::egui::{
    self, Color32, ColorImage, Key, Pos2, Rect, RichText, Sense, TextureHandle, TextureOptions,
    Vec2 as EguiVec2,
};

use crate::export::{render_scene_png, render_scene_svg};
use crate::optics::analysis::{
    analyze_optics, export_detector_csv, format_scientific_report, OpticalAnalysis,
};
use crate::optics::elements::{
    Coating, ElementKind, GratingMode, LightSource, OpticalElement, PolarizationMode,
    PolarizerKind, Scene, SourceKind, SpectrumMode,
};
use crate::optics::material::{brewster_angle_rad, critical_angle_rad, Material};
use crate::optics::optimizer::{optimize_scene, OptimizationKind};
use crate::optics::paraxial::element_paraxial;
use crate::optics::tracer::{trace_scene, TraceResult};
use crate::optics::tracer3d::{
    analyze_optics_3d, format_scientific_report_3d, trace_scene_3d, Analysis3D, TraceResult3D,
};
use crate::optics::{Vec2, LAMBDA_C, LAMBDA_D, LAMBDA_F};
use crate::presets::{build_preset, PRESETS};
use crate::render3d::{render_scene_3d_png, RaytraceWorld3D, Render3DSettings};
use crate::ui::canvas::{
    draw_optical_canvas, get_item_position, set_item_angle, set_item_position, BenchTool,
    CanvasInteraction, CanvasView, SelectedItem,
};
use crate::ui::plots::{
    draw_detector_irradiance, draw_dispersion_plot, draw_fresnel_plot, draw_opd_plot,
    draw_ray_fan_plot, draw_spot_diagram_3d,
};
use crate::ui::theme::{
    configure_obsidian_theme, keycap_badge, pill_badge, studio_card, ACCENT_AMBER, ACCENT_CYAN,
    ACCENT_EMERALD, ACCENT_ROSE, ACCENT_VIOLET, TEXT_MUTED, TEXT_PRIMARY, TEXT_SECONDARY,
};
use crate::ui::viewport3d::{draw_viewport_3d, Viewport3DState};

const MAX_UNDO_HISTORY: usize = 64;
const TUTORIAL_URL: &str = "https://youtu.be/pj4tZ_srBxA";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ViewMode {
    Mode2D,
    Mode3D,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AnalysisTab {
    ParaxialFocus,
    Plots,
    MaterialFresnel,
    Detector,
}

pub struct LightLabApp {
    scene: Scene,
    active_preset_id: String,
    view_mode: ViewMode,
    trace: TraceResult,
    analysis: OpticalAnalysis,
    trace3d: TraceResult3D,
    analysis3d: Analysis3D,
    world3d: Option<RaytraceWorld3D>,
    viewport3d: Viewport3DState,
    dirty_3d: bool,
    scene_rev: u64,
    view: CanvasView,
    selected: Option<SelectedItem>,
    interaction: CanvasInteraction,
    analysis_tab: AnalysisTab,
    undo_stack: Vec<Scene>,
    redo_stack: Vec<Scene>,
    dirty: bool,
    needs_fit: bool,
    status_msg: Option<String>,
    show_json_modal: bool,
    json_buffer: String,
    show_export_modal: bool,
    export_path_stem: String,
    export_size: [u32; 2],
    logo_tex: Option<TextureHandle>,
    show_about_modal: bool,
}

impl LightLabApp {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        initial_scene: Option<(Scene, String, Option<String>, bool)>,
    ) -> Self {
        configure_obsidian_theme(&cc.egui_ctx);
        let logo_tex = load_logo_texture(&cc.egui_ctx);

        let (scene, preset_id, status_msg, start_3d) = match initial_scene {
            Some((sc, pid, note, is_3d)) => (sc, pid, note, is_3d),
            None => {
                let pid = PRESETS[0].id.to_string();
                (build_preset(&pid), pid, None, false)
            }
        };

        let trace = trace_scene(&scene);
        let analysis = analyze_optics(&scene, &trace);
        let selected = scene
            .elements
            .first()
            .map(|e| SelectedItem::Element(e.id));

        let mut viewport3d = Viewport3DState::default();
        if preset_id == "studio_prism_caustic" {
            viewport3d.render_settings = Render3DSettings::studio_photo();
        }

        Self {
            scene,
            active_preset_id: preset_id,
            view_mode: if start_3d {
                ViewMode::Mode3D
            } else {
                ViewMode::Mode2D
            },
            trace,
            analysis,
            trace3d: TraceResult3D::default(),
            analysis3d: Analysis3D::default(),
            world3d: None,
            viewport3d,
            dirty_3d: true,
            scene_rev: 1,
            view: CanvasView::default(),
            selected,
            interaction: CanvasInteraction::default(),
            analysis_tab: AnalysisTab::ParaxialFocus,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            dirty: false,
            needs_fit: true,
            status_msg,
            show_json_modal: false,
            json_buffer: String::new(),
            show_export_modal: false,
            export_path_stem: String::from("lightlab_bench"),
            export_size: [1600, 900],
            logo_tex,
            show_about_modal: false,
        }
    }

    fn push_undo(&mut self) {
        if self.undo_stack.len() >= MAX_UNDO_HISTORY {
            self.undo_stack.remove(0);
        }
        self.undo_stack.push(self.scene.clone());
        self.redo_stack.clear();
    }

    fn undo(&mut self) {
        if let Some(prev) = self.undo_stack.pop() {
            self.redo_stack.push(self.scene.clone());
            self.scene = prev;
            self.recompute();
            self.status_msg = Some("Undid last change.".into());
        }
    }

    fn redo(&mut self) {
        if let Some(next) = self.redo_stack.pop() {
            self.undo_stack.push(self.scene.clone());
            self.scene = next;
            self.recompute();
            self.status_msg = Some("Redid change.".into());
        }
    }

    fn recompute(&mut self) {
        self.trace = trace_scene(&self.scene);
        self.analysis = analyze_optics(&self.scene, &self.trace);
        self.dirty = false;
        self.dirty_3d = true;
    }

    fn recompute_3d(&mut self) {
        self.trace3d = trace_scene_3d(&self.scene, self.viewport3d.trace_cfg);
        self.analysis3d = analyze_optics_3d(&self.scene, &self.trace3d);
        self.world3d = Some(RaytraceWorld3D::build_with_settings(
            &self.scene,
            &self.trace3d,
            &self.viewport3d.render_settings,
        ));
        self.scene_rev = self.scene_rev.wrapping_add(1);
        self.dirty_3d = false;
    }

    fn load_preset(&mut self, id: &str) {
        self.push_undo();
        self.active_preset_id = id.to_string();
        self.scene = build_preset(id);
        self.selected = self
            .scene
            .elements
            .first()
            .map(|e| SelectedItem::Element(e.id));
        self.view.ruler_pts = None;
        if id == "studio_prism_caustic" {
            self.view_mode = ViewMode::Mode3D;
            self.viewport3d.render_settings = Render3DSettings::studio_photo();
        } else if self.scene.has_3d_offsets() {
            self.view_mode = ViewMode::Mode3D;
            if self.viewport3d.render_settings.gobo_shadow {
                self.viewport3d.render_settings = Render3DSettings::default();
            }
        } else if self.viewport3d.render_settings.gobo_shadow {
            self.viewport3d.render_settings = Render3DSettings::default();
        }
        self.recompute();
        self.needs_fit = true;
        self.viewport3d.needs_fit = true;
        self.status_msg = None;
    }

    fn add_source(&mut self, name: &str, kind: SourceKind) {
        self.push_undo();
        let id = self.scene.alloc_id();
        self.scene.sources.push(LightSource {
            id,
            name: name.into(),
            enabled: true,
            position: Vec2::new(-100.0, 0.0),
            angle_deg: 0.0,
            kind,
            spectrum: SpectrumMode::Monochromatic {
                lambda_nm: LAMBDA_D,
            },
            polarization: PolarizationMode::Unpolarized,
            power_mw: 10.0,
        });
        self.selected = Some(SelectedItem::Source(id));
        self.dirty = true;
    }

    fn add_element(&mut self, name: &str, kind: ElementKind, pos: Vec2, angle_deg: f64) {
        self.push_undo();
        let id = self.scene.alloc_id();
        self.scene.elements.push(OpticalElement {
            id,
            name: name.into(),
            enabled: true,
            position: pos,
            angle_deg,
            kind,
        });
        self.selected = Some(SelectedItem::Element(id));
        self.dirty = true;
    }

    fn duplicate_selected(&mut self) {
        let Some(sel) = self.selected else { return };
        self.push_undo();
        let new_id = self.scene.alloc_id();
        match sel {
            SelectedItem::Source(id) => {
                if let Some(s) = self.scene.sources.iter().find(|s| s.id == id).cloned() {
                    let mut copy = s;
                    copy.id = new_id;
                    copy.name = format!("{} Copy", copy.name);
                    copy.position = copy.position + Vec2::new(10.0, -12.0);
                    self.scene.sources.push(copy);
                    let t3 = self.scene.transform_3d(id);
                    self.scene.set_transform_3d(new_id, t3);
                    self.selected = Some(SelectedItem::Source(new_id));
                    self.dirty = true;
                }
            }
            SelectedItem::Element(id) => {
                if let Some(e) = self.scene.elements.iter().find(|e| e.id == id).cloned() {
                    let mut copy = e;
                    copy.id = new_id;
                    copy.name = format!("{} Copy", copy.name);
                    copy.position = copy.position + Vec2::new(15.0, -12.0);
                    self.scene.elements.push(copy);
                    let t3 = self.scene.transform_3d(id);
                    self.scene.set_transform_3d(new_id, t3);
                    self.selected = Some(SelectedItem::Element(new_id));
                    self.dirty = true;
                }
            }
        }
    }

    fn delete_selected(&mut self) {
        let Some(sel) = self.selected else { return };
        self.push_undo();
        match sel {
            SelectedItem::Source(id) => {
                self.scene.sources.retain(|s| s.id != id);
                self.scene.transforms_3d.remove(&id);
            }
            SelectedItem::Element(id) => {
                self.scene.elements.retain(|e| e.id != id);
                self.scene.transforms_3d.remove(&id);
            }
        }
        self.selected = None;
        self.dirty = true;
    }

    fn trigger_optimization(&mut self, kind: OptimizationKind) {
        self.push_undo();
        let target_id = match self.selected {
            Some(SelectedItem::Element(id)) => Some(id),
            _ => None,
        };
        match optimize_scene(&mut self.scene, kind, target_id) {
            Ok(summary) => {
                self.recompute();
                self.status_msg = Some(summary.message);
            }
            Err(err) => {
                self.undo_stack.pop();
                self.status_msg = Some(err);
            }
        }
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        if ctx.wants_keyboard_input() {
            return;
        }

        let mut do_undo = false;
        let mut do_redo = false;
        let mut do_dup = false;
        let mut do_del = false;
        let mut nudge = Vec2::ZERO;
        let mut rot_delta = 0.0_f64;

        ctx.input(|i| {
            let cmd = i.modifiers.command || i.modifiers.ctrl;
            let shift = i.modifiers.shift;
            if cmd && i.key_pressed(Key::Z) {
                if shift {
                    do_redo = true;
                } else {
                    do_undo = true;
                }
            }
            if cmd && i.key_pressed(Key::Y) {
                do_redo = true;
            }
            if cmd && i.key_pressed(Key::D) {
                do_dup = true;
            }
            if i.key_pressed(Key::Delete) || i.key_pressed(Key::Backspace) {
                do_del = true;
            }
            if i.key_pressed(Key::Num3) {
                self.view_mode = match self.view_mode {
                    ViewMode::Mode2D => ViewMode::Mode3D,
                    ViewMode::Mode3D => ViewMode::Mode2D,
                };
            }
            if i.key_pressed(Key::Q) {
                self.view.tool = BenchTool::SelectMove;
            }
            if i.key_pressed(Key::M) {
                self.view.tool = BenchTool::RulerProtractor;
            }
            if i.key_pressed(Key::F) || i.key_pressed(Key::Home) {
                self.needs_fit = true;
                self.viewport3d.needs_fit = true;
            }
            if i.key_pressed(Key::G) {
                self.view.show_grid = !self.view.show_grid;
            }
            if i.key_pressed(Key::W) {
                self.view.show_wavefronts = !self.view.show_wavefronts;
            }
            if i.key_pressed(Key::Escape) {
                self.view.ruler_pts = None;
                self.view.tool = BenchTool::SelectMove;
            }

            let step = if shift { 0.05 } else { 0.5 };
            if i.key_pressed(Key::ArrowLeft) {
                nudge.x -= step;
            }
            if i.key_pressed(Key::ArrowRight) {
                nudge.x += step;
            }
            if i.key_pressed(Key::ArrowUp) {
                nudge.y += step;
            }
            if i.key_pressed(Key::ArrowDown) {
                nudge.y -= step;
            }

            let rstep = if shift { 15.0 } else { 1.0 };
            if i.key_pressed(Key::OpenBracket) {
                rot_delta += rstep;
            }
            if i.key_pressed(Key::CloseBracket) {
                rot_delta -= rstep;
            }
        });

        if do_undo {
            self.undo();
        } else if do_redo {
            self.redo();
        } else if do_dup {
            self.duplicate_selected();
        } else if do_del {
            self.delete_selected();
        }

        if let Some(sel) = self.selected {
            if nudge.norm_sq() > 0.0 {
                if let Some(pos) = get_item_position(&self.scene, sel) {
                    self.push_undo();
                    set_item_position(&mut self.scene, sel, pos + nudge);
                    self.dirty = true;
                }
            }
            if rot_delta.abs() > 0.0 {
                self.push_undo();
                let cur = match sel {
                    SelectedItem::Source(id) => self
                        .scene
                        .sources
                        .iter()
                        .find(|s| s.id == id)
                        .map(|s| s.angle_deg),
                    SelectedItem::Element(id) => self
                        .scene
                        .elements
                        .iter()
                        .find(|e| e.id == id)
                        .map(|e| e.angle_deg),
                };
                if let Some(a) = cur {
                    set_item_angle(&mut self.scene, sel, a + rot_delta);
                    self.dirty = true;
                }
            }
        }
    }
}

impl eframe::App for LightLabApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.handle_shortcuts(ctx);
        if self.dirty {
            self.recompute();
        }

        // Top Obsidian Studio Header
        egui::TopBottomPanel::top("top_bar")
            .exact_height(44.0)
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    if let Some(tex) = &self.logo_tex {
                        let (logo_rect, logo_resp) =
                            ui.allocate_exact_size(EguiVec2::splat(27.0), Sense::click());
                        ui.painter().image(
                            tex.id(),
                            logo_rect,
                            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                            Color32::WHITE,
                        );
                        if logo_resp.on_hover_text("About LightLab").clicked() {
                            self.show_about_modal = !self.show_about_modal;
                        }
                    }
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new("LightLab")
                                    .strong()
                                    .size(16.5)
                                    .color(ACCENT_CYAN),
                            )
                            .frame(false),
                        )
                        .on_hover_text("About LightLab")
                        .clicked()
                    {
                        self.show_about_modal = !self.show_about_modal;
                    }
                    pill_badge(
                        ui,
                        &format!("v{}", env!("CARGO_PKG_VERSION")),
                        ACCENT_CYAN,
                        Color32::from_rgb(16, 40, 62),
                    );
                    ui.separator();

                    // 2D / 3D Real Raytracing Mode Switcher
                    ui.selectable_value(&mut self.view_mode, ViewMode::Mode2D, "2D Bench")
                        .on_hover_text("2D analytical optical bench [3]");
                    ui.selectable_value(&mut self.view_mode, ViewMode::Mode3D, "✦ 3D Raytrace")
                        .on_hover_text("Real 3D skew-ray tracing + per-pixel Fresnel glass & mirror raytracer [3]");
                    ui.separator();

                    // Categorized Preset Selector
                    let current_label = PRESETS
                        .iter()
                        .find(|p| p.id == self.active_preset_id)
                        .map(|p| p.name)
                        .unwrap_or("Custom Optical Bench");

                    egui::ComboBox::from_id_salt("preset_selector")
                        .selected_text(current_label)
                        .width(235.0)
                        .show_ui(ui, |ui| {
                            let mut last_cat = "";
                            for p in PRESETS {
                                if p.category != last_cat {
                                    if !last_cat.is_empty() {
                                        ui.separator();
                                    }
                                    ui.label(
                                        RichText::new(p.category)
                                            .size(10.5)
                                            .strong()
                                            .color(ACCENT_AMBER),
                                    );
                                    last_cat = p.category;
                                }
                                if ui
                                    .selectable_label(self.active_preset_id == p.id, p.name)
                                    .on_hover_text(p.summary)
                                    .clicked()
                                {
                                    self.load_preset(p.id);
                                }
                            }
                        });

                    ui.separator();

                    // Undo / Redo
                    if ui
                        .add_enabled(!self.undo_stack.is_empty(), egui::Button::new("↶"))
                        .on_hover_text("Undo (Ctrl+Z)")
                        .clicked()
                    {
                        self.undo();
                    }
                    if ui
                        .add_enabled(!self.redo_stack.is_empty(), egui::Button::new("↷"))
                        .on_hover_text("Redo (Ctrl+Y)")
                        .clicked()
                    {
                        self.redo();
                    }

                    ui.separator();

                    // Tool Mode Switcher (2D bench tools)
                    if self.view_mode == ViewMode::Mode2D {
                        ui.selectable_value(
                            &mut self.view.tool,
                            BenchTool::SelectMove,
                            "⌖ Select (Q)",
                        )
                        .on_hover_text("Select, move & rotate components [Q]");
                        ui.selectable_value(
                            &mut self.view.tool,
                            BenchTool::RulerProtractor,
                            "📏 Measure (M)",
                        )
                        .on_hover_text("Drag to measure distance & angle on bench [M]");
                        ui.separator();
                    }

                    // Optical Optimization & Actions
                    if ui
                        .button("🎯 Autofocus")
                        .on_hover_text("Place or snap Detector to exact ray-traced Best Focus")
                        .clicked()
                    {
                        self.trigger_optimization(OptimizationKind::Autofocus);
                    }

                    ui.menu_button("✨ Optimize", |ui| {
                        if ui
                            .button("Optimize Lens Bending (Coddington R1/R2)")
                            .on_hover_text("Minimize RMS spot while preserving paraxial EFL")
                            .clicked()
                        {
                            self.trigger_optimization(OptimizationKind::LensBending);
                            ui.close_menu();
                        }
                        if ui
                            .button("Optimize Asphere (Conic K1 + A4, A6)")
                            .on_hover_text("Eliminate monochromatic spherical aberration")
                            .clicked()
                        {
                            self.trigger_optimization(OptimizationKind::LensAsphere);
                            ui.close_menu();
                        }
                        if ui.button("Autofocus Detector").clicked() {
                            self.trigger_optimization(OptimizationKind::Autofocus);
                            ui.close_menu();
                        }
                    });

                    if ui
                        .button("📷 Export")
                        .on_hover_text("Export SVG diagram, PNG render, CSV hits, or Scientific Report")
                        .clicked()
                    {
                        self.show_export_modal = true;
                    }

                    if ui.button("Scene JSON").clicked() {
                        self.json_buffer =
                            serde_json::to_string_pretty(&self.scene).unwrap_or_default();
                        self.show_json_modal = true;
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.hyperlink_to(
                            RichText::new("▶ Tutorial")
                                .strong()
                                .color(ACCENT_AMBER),
                            TUTORIAL_URL,
                        )
                        .on_hover_text(format!("Watch LightLab tutorial ({TUTORIAL_URL})"));
                    });
                });
            });

        // Bottom Studio Status Bar
        egui::TopBottomPanel::bottom("status_bar")
            .exact_height(25.0)
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    let msg = self
                        .status_msg
                        .as_deref()
                        .unwrap_or(&self.scene.description);
                    ui.label(RichText::new(msg).size(11.0).color(TEXT_SECONDARY));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let summary = match self.view_mode {
                            ViewMode::Mode2D => {
                                let trunc = if self.analysis.truncated {
                                    " [CAPPED]"
                                } else {
                                    ""
                                };
                                format!(
                                    "Segs: {}{} · Ambient: {} · Zoom: {:.2} px/mm",
                                    self.analysis.segment_count,
                                    trunc,
                                    self.scene.settings.ambient.name(),
                                    self.view.px_per_mm
                                )
                            }
                            ViewMode::Mode3D => {
                                let trunc = if self.analysis3d.truncated {
                                    " [CAPPED]"
                                } else {
                                    ""
                                };
                                format!(
                                    "3D Segs: {}{} · Ambient: {} · Cam Dist: {:.0} mm",
                                    self.analysis3d.segment_count,
                                    trunc,
                                    self.scene.settings.ambient.name(),
                                    self.viewport3d.camera.distance
                                )
                            }
                        };
                        ui.label(
                            RichText::new(summary)
                                .monospace()
                                .size(10.5)
                                .color(TEXT_MUTED),
                        );
                    });
                });
            });

        // Left Studio Palette & Hierarchy
        egui::SidePanel::left("left_panel")
            .default_width(242.0)
            .resizable(true)
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    ui.add_space(4.0);
                    self.ui_left_panel(ui);
                });
            });

        // Right Inspector & Scientific Telemetry
        egui::SidePanel::right("right_panel")
            .default_width(358.0)
            .resizable(true)
            .show(ctx, |ui| {
                ui.add_space(4.0);
                self.ui_right_panel(ui);
            });

        // Central Interactive Bench (2D Canvas or Real 3D Raytraced Studio Viewport)
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ctx, |ui| match self.view_mode {
                ViewMode::Mode2D => {
                    if self.needs_fit {
                        let rect = ui.max_rect();
                        self.view.fit_scene(&self.scene, &self.analysis, rect);
                        self.needs_fit = false;
                    }
                    let snapshot_before = self.scene.clone();
                    let out = draw_optical_canvas(
                        ui,
                        &mut self.scene,
                        &self.trace,
                        &self.analysis,
                        &mut self.view,
                        &mut self.selected,
                        &mut self.interaction,
                    );
                    if out.push_undo_before_drag {
                        if self.undo_stack.len() >= MAX_UNDO_HISTORY {
                            self.undo_stack.remove(0);
                        }
                        self.undo_stack.push(snapshot_before);
                        self.redo_stack.clear();
                    }
                    if out.fit_requested {
                        self.needs_fit = true;
                    }
                    if out.mutated {
                        self.dirty = true;
                    }
                }
                ViewMode::Mode3D => {
                    if self.dirty_3d || self.world3d.is_none() {
                        self.recompute_3d();
                    }
                    if let Some(world3d) = self.world3d.as_ref() {
                        let out = draw_viewport_3d(
                            ui,
                            &self.scene,
                            &self.trace3d,
                            &self.analysis3d,
                            world3d,
                            self.scene_rev,
                            &mut self.viewport3d,
                            &mut self.selected,
                        );
                        if out.trace_cfg_changed || out.world_rebuild_needed {
                            self.dirty_3d = true;
                        }
                    }
                }
            });

        self.ui_modals(ctx);
    }
}

impl LightLabApp {
    fn ui_left_panel(&mut self, ui: &mut egui::Ui) {
        studio_card(ui, "ADD OPTICAL COMPONENT", ACCENT_CYAN, |ui| {
            egui::Grid::new("add_grid")
                .num_columns(2)
                .spacing([5.0, 5.0])
                .show(ui, |ui| {
                    let w = ((ui.available_width() - 6.0) * 0.5).max(80.0);
                    if ui.add_sized([w, 24.0], egui::Button::new("+ Beam")).clicked() {
                        self.add_source(
                            "Collimated Beam",
                            SourceKind::Collimated {
                                beam_width: 30.0,
                                ray_count: 13,
                            },
                        );
                    }
                    if ui.add_sized([w, 24.0], egui::Button::new("+ Point")).clicked() {
                        self.add_source(
                            "Point Source",
                            SourceKind::PointFan {
                                half_angle_deg: 18.0,
                                ray_count: 15,
                            },
                        );
                    }
                    ui.end_row();

                    if ui.add_sized([w, 24.0], egui::Button::new("+ Laser")).clicked() {
                        self.add_source("Laser Ray", SourceKind::SingleRay);
                    }
                    if ui.add_sized([w, 24.0], egui::Button::new("+ Thick Lens")).clicked() {
                        self.add_element(
                            "Thick Lens",
                            ElementKind::ThickLens {
                                r1: 100.0,
                                k1: 0.0,
                                r2: -100.0,
                                k2: 0.0,
                                thickness: 8.0,
                                half_height: 24.0,
                                material: Material::NBk7,
                                coating: Coating::IdealAR,
                                a4_front: 0.0,
                                a6_front: 0.0,
                                a4_back: 0.0,
                                a6_back: 0.0,
                            },
                            Vec2::new(20.0, 0.0),
                            0.0,
                        );
                    }
                    ui.end_row();

                    if ui.add_sized([w, 24.0], egui::Button::new("+ Doublet")).clicked() {
                        self.add_element(
                            "Achromat Doublet",
                            ElementKind::DoubletLens {
                                r1: 61.5,
                                r2: -33.50,
                                r3: -129.71,
                                t1: 6.5,
                                t2: 2.5,
                                half_height: 20.0,
                                mat1: Material::NBk7,
                                mat2: Material::NF2,
                                coating: Coating::IdealAR,
                            },
                            Vec2::new(20.0, 0.0),
                            0.0,
                        );
                    }
                    if ui.add_sized([w, 24.0], egui::Button::new("+ Flat Mirror")).clicked() {
                        self.add_element(
                            "Flat Mirror",
                            ElementKind::Mirror {
                                radius: 0.0,
                                conic: 0.0,
                                half_height: 28.0,
                                reflectivity: 0.99,
                                hole_half_height: 0.0,
                            },
                            Vec2::new(50.0, 0.0),
                            45.0,
                        );
                    }
                    ui.end_row();

                    if ui.add_sized([w, 24.0], egui::Button::new("+ Conic Mirror")).clicked() {
                        self.add_element(
                            "Parabolic Mirror",
                            ElementKind::Mirror {
                                radius: -200.0,
                                conic: -1.0,
                                half_height: 40.0,
                                reflectivity: 0.99,
                                hole_half_height: 0.0,
                            },
                            Vec2::new(80.0, 0.0),
                            0.0,
                        );
                    }
                    if ui.add_sized([w, 24.0], egui::Button::new("+ Prism")).clicked() {
                        self.add_element(
                            "60° Prism",
                            ElementKind::Prism {
                                apex_deg: 60.0,
                                side_length: 60.0,
                                material: Material::NSf11,
                                coating: Coating::Uncoated,
                            },
                            Vec2::new(20.0, 0.0),
                            0.0,
                        );
                    }
                    ui.end_row();

                    if ui.add_sized([w, 24.0], egui::Button::new("+ Beam Split")).clicked() {
                        self.add_element(
                            "50/50 Splitter",
                            ElementKind::BeamSplitter {
                                half_height: 26.0,
                                reflectivity: 0.5,
                            },
                            Vec2::new(30.0, 0.0),
                            -45.0,
                        );
                    }
                    if ui.add_sized([w, 24.0], egui::Button::new("+ Aperture")).clicked() {
                        self.add_element(
                            "Aperture Stop",
                            ElementKind::Aperture {
                                opening_half_height: 12.0,
                                outer_half_height: 36.0,
                            },
                            Vec2::new(-30.0, 0.0),
                            0.0,
                        );
                    }
                    ui.end_row();

                    if ui.add_sized([w, 24.0], egui::Button::new("+ Grating")).clicked() {
                        self.add_element(
                            "600 l/mm Grating",
                            ElementKind::Grating {
                                half_height: 28.0,
                                lines_per_mm: 600.0,
                                max_order: 2,
                                mode: GratingMode::Transmission,
                            },
                            Vec2::new(0.0, 0.0),
                            0.0,
                        );
                    }
                    if ui.add_sized([w, 24.0], egui::Button::new("+ Polarizer")).clicked() {
                        self.add_element(
                            "Linear Polarizer",
                            ElementKind::Waveplate {
                                half_height: 22.0,
                                kind: PolarizerKind::LinearPolarizer,
                                axis_deg: 0.0,
                            },
                            Vec2::new(15.0, 0.0),
                            0.0,
                        );
                    }
                    ui.end_row();

                    if ui.add_sized([w, 24.0], egui::Button::new("+ λ/4 Plate")).clicked() {
                        self.add_element(
                            "λ/4 Waveplate",
                            ElementKind::Waveplate {
                                half_height: 22.0,
                                kind: PolarizerKind::QuarterWavePlate,
                                axis_deg: 45.0,
                            },
                            Vec2::new(35.0, 0.0),
                            0.0,
                        );
                    }
                    if ui.add_sized([w, 24.0], egui::Button::new("+ Detector")).clicked() {
                        self.add_element(
                            "Detector",
                            ElementKind::Detector { half_height: 25.0 },
                            Vec2::new(110.0, 0.0),
                            0.0,
                        );
                    }
                    ui.end_row();
                });
        });

        studio_card(ui, "LIGHT SOURCES", ACCENT_AMBER, |ui| {
            let mut del_src: Option<u64> = None;
            for src in &mut self.scene.sources {
                let is_sel = self.selected == Some(SelectedItem::Source(src.id));
                ui.horizontal(|ui| {
                    if ui.checkbox(&mut src.enabled, "").changed() {
                        self.dirty = true;
                    }
                    if ui.selectable_label(is_sel, &src.name).clicked() {
                        self.selected = Some(SelectedItem::Source(src.id));
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("×").on_hover_text("Delete").clicked() {
                            del_src = Some(src.id);
                        }
                    });
                });
            }
            if let Some(id) = del_src {
                self.push_undo();
                self.scene.sources.retain(|s| s.id != id);
                if self.selected == Some(SelectedItem::Source(id)) {
                    self.selected = None;
                }
                self.dirty = true;
            }
        });

        studio_card(ui, "OPTICAL BENCH ELEMENTS", ACCENT_EMERALD, |ui| {
            let mut del_el: Option<u64> = None;
            for el in &mut self.scene.elements {
                let is_sel = self.selected == Some(SelectedItem::Element(el.id));
                ui.horizontal(|ui| {
                    if ui.checkbox(&mut el.enabled, "").changed() {
                        self.dirty = true;
                    }
                    if ui.selectable_label(is_sel, &el.name).clicked() {
                        self.selected = Some(SelectedItem::Element(el.id));
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("×").on_hover_text("Delete").clicked() {
                            del_el = Some(el.id);
                        }
                    });
                });
            }
            if let Some(id) = del_el {
                self.push_undo();
                self.scene.elements.retain(|e| e.id != id);
                if self.selected == Some(SelectedItem::Element(id)) {
                    self.selected = None;
                }
                self.dirty = true;
            }
            if self.selected.is_some() {
                ui.separator();
                ui.horizontal(|ui| {
                    if ui
                        .small_button("⧉ Duplicate (Ctrl+D)")
                        .clicked()
                    {
                        self.duplicate_selected();
                    }
                    if ui.small_button("🗑 Delete").clicked() {
                        self.delete_selected();
                    }
                });
            }
        });

        studio_card(ui, "ENVIRONMENT & HOTKEYS", ACCENT_VIOLET, |ui| {
            ui.horizontal(|ui| {
                ui.label("Ambient:");
                let amb_options = [Material::Vacuum, Material::Air, Material::Water];
                egui::ComboBox::from_id_salt("ambient_combo")
                    .selected_text(self.scene.settings.ambient.name())
                    .show_ui(ui, |ui| {
                        for m in amb_options {
                            if ui
                                .selectable_label(self.scene.settings.ambient == m, m.name())
                                .clicked()
                            {
                                self.scene.settings.ambient = m;
                                self.dirty = true;
                            }
                        }
                    });
            });
            ui.horizontal(|ui| {
                ui.label("Max Bounces:");
                if ui
                    .add(egui::DragValue::new(&mut self.scene.settings.max_bounces).range(1..=64))
                    .changed()
                {
                    self.dirty = true;
                }
            });
            ui.add_space(3.0);
            ui.horizontal_wrapped(|ui| {
                keycap_badge(ui, "3");
                ui.label(RichText::new("2D/3D").size(10.5).color(TEXT_MUTED));
                keycap_badge(ui, "Q/M");
                ui.label(RichText::new("Tools").size(10.5).color(TEXT_MUTED));
                keycap_badge(ui, "Arrows");
                ui.label(RichText::new("Nudge").size(10.5).color(TEXT_MUTED));
                keycap_badge(ui, "[ / ]");
                ui.label(RichText::new("Rotate").size(10.5).color(TEXT_MUTED));
            });
        });
    }

    fn ui_right_panel(&mut self, ui: &mut egui::Ui) {
        egui::ScrollArea::vertical().show(ui, |ui| {
            match self.selected {
                Some(SelectedItem::Source(id)) => self.ui_source_inspector(ui, id),
                Some(SelectedItem::Element(id)) => self.ui_element_inspector(ui, id),
                None => {
                    studio_card(ui, "COMPONENT INSPECTOR", ACCENT_CYAN, |ui| {
                        ui.label(
                            RichText::new(
                                "Click any optical element or light source on the bench to edit exact parameters.",
                            )
                            .color(TEXT_MUTED)
                            .size(11.5),
                        );
                    });
                }
            }

            // 4 Scientific Telemetry Tabs
            ui.horizontal_wrapped(|ui| {
                ui.selectable_value(
                    &mut self.analysis_tab,
                    AnalysisTab::ParaxialFocus,
                    "Paraxial & Focus",
                );
                ui.selectable_value(&mut self.analysis_tab, AnalysisTab::Plots, "Aberration Plots");
                ui.selectable_value(
                    &mut self.analysis_tab,
                    AnalysisTab::MaterialFresnel,
                    "Glass & Fresnel",
                );
                ui.selectable_value(
                    &mut self.analysis_tab,
                    AnalysisTab::Detector,
                    "Detector & Wave",
                );
            });
            ui.separator();

            match self.analysis_tab {
                AnalysisTab::ParaxialFocus => self.ui_paraxial_focus_tab(ui),
                AnalysisTab::Plots => self.ui_plots_tab(ui),
                AnalysisTab::MaterialFresnel => self.ui_material_fresnel_tab(ui),
                AnalysisTab::Detector => self.ui_detector_tab(ui),
            }
        });
    }

    fn ui_source_inspector(&mut self, ui: &mut egui::Ui, id: u64) {
        let mut changed = false;
        let mut t3 = self.scene.transform_3d(id);
        let mut t3_changed = false;
        let show_3d_fields = self.view_mode == ViewMode::Mode3D || !t3.is_zero();

        studio_card(ui, "LIGHT SOURCE INSPECTOR", ACCENT_AMBER, |ui| {
            let Some(src) = self.scene.sources.iter_mut().find(|s| s.id == id) else {
                return;
            };

            ui.horizontal(|ui| {
                ui.label("Name:");
                changed |= ui.text_edit_singleline(&mut src.name).changed();
            });
            ui.horizontal(|ui| {
                ui.label("x (mm):");
                changed |= ui
                    .add(egui::DragValue::new(&mut src.position.x).speed(0.5))
                    .changed();
                ui.label("y:");
                changed |= ui
                    .add(egui::DragValue::new(&mut src.position.y).speed(0.5))
                    .changed();
            });
            if show_3d_fields {
                ui.horizontal(|ui| {
                    ui.label("z (3D mm):");
                    t3_changed |= ui
                        .add(
                            egui::DragValue::new(&mut t3.z_mm)
                                .speed(0.5)
                                .fixed_decimals(2),
                        )
                        .changed();
                    ui.label("Pitch (°):");
                    t3_changed |= ui
                        .add(
                            egui::DragValue::new(&mut t3.pitch_deg)
                                .range(-89.0..=89.0)
                                .speed(0.25)
                                .fixed_decimals(2),
                        )
                        .changed();
                });
            }
            ui.horizontal(|ui| {
                ui.label("Angle (°):");
                changed |= ui
                    .add(
                        egui::DragValue::new(&mut src.angle_deg)
                            .speed(0.2)
                            .fixed_decimals(3),
                    )
                    .changed();
                ui.label("Power (mW):");
                changed |= ui
                    .add(
                        egui::DragValue::new(&mut src.power_mw)
                            .range(0.01..=10000.0)
                            .speed(0.2),
                    )
                    .changed();
            });

            ui.horizontal(|ui| {
                ui.label("Spectrum:");
                egui::ComboBox::from_id_salt("spec_mode")
                    .selected_text(src.spectrum.label())
                    .show_ui(ui, |ui| {
                        if ui
                            .selectable_label(
                                matches!(src.spectrum, SpectrumMode::Monochromatic { .. }),
                                "Monochromatic",
                            )
                            .clicked()
                        {
                            src.spectrum = SpectrumMode::Monochromatic {
                                lambda_nm: LAMBDA_D,
                            };
                            changed = true;
                        }
                        if ui
                            .selectable_label(
                                matches!(src.spectrum, SpectrumMode::FraunhoferFDC),
                                "Fraunhofer F-d-C (3λ)",
                            )
                            .clicked()
                        {
                            src.spectrum = SpectrumMode::FraunhoferFDC;
                            changed = true;
                        }
                        if ui
                            .selectable_label(
                                matches!(src.spectrum, SpectrumMode::Visible7),
                                "Visible Spectrum (7λ)",
                            )
                            .clicked()
                        {
                            src.spectrum = SpectrumMode::Visible7;
                            changed = true;
                        }
                    });
            });

            if let SpectrumMode::Monochromatic { lambda_nm } = &mut src.spectrum {
                ui.horizontal(|ui| {
                    ui.label("λ (nm):");
                    changed |= ui
                        .add(
                            egui::DragValue::new(lambda_nm)
                                .range(250.0..=1600.0)
                                .speed(0.5)
                                .fixed_decimals(2),
                        )
                        .changed();
                    if ui.small_button("F").on_hover_text("486.13 nm").clicked() {
                        *lambda_nm = LAMBDA_F;
                        changed = true;
                    }
                    if ui.small_button("d").on_hover_text("587.56 nm").clicked() {
                        *lambda_nm = LAMBDA_D;
                        changed = true;
                    }
                    if ui.small_button("C").on_hover_text("656.27 nm").clicked() {
                        *lambda_nm = LAMBDA_C;
                        changed = true;
                    }
                });
            }

            ui.horizontal(|ui| {
                ui.label("Polarization:");
                egui::ComboBox::from_id_salt("pol_mode")
                    .selected_text(src.polarization.label())
                    .show_ui(ui, |ui| {
                        for mode in [
                            PolarizationMode::Unpolarized,
                            PolarizationMode::PPolarized,
                            PolarizationMode::SPolarized,
                            PolarizationMode::LinearAngle { deg: 45.0 },
                            PolarizationMode::CircularRight,
                            PolarizationMode::CircularLeft,
                        ] {
                            if ui
                                .selectable_label(
                                    std::mem::discriminant(&src.polarization)
                                        == std::mem::discriminant(&mode),
                                    mode.label(),
                                )
                                .clicked()
                            {
                                src.polarization = mode;
                                changed = true;
                            }
                        }
                    });
            });
            if let PolarizationMode::LinearAngle { deg } = &mut src.polarization {
                ui.horizontal(|ui| {
                    ui.label("Pol Angle (°):");
                    changed |= ui
                        .add(egui::DragValue::new(deg).range(-180.0..=180.0).speed(0.5))
                        .changed();
                });
            }

            match &mut src.kind {
                SourceKind::Collimated {
                    beam_width,
                    ray_count,
                } => {
                    ui.horizontal(|ui| {
                        ui.label("Width (mm):");
                        changed |= ui
                            .add(
                                egui::DragValue::new(beam_width)
                                    .range(0.5..=250.0)
                                    .speed(0.4),
                            )
                            .changed();
                        ui.label("Rays:");
                        changed |= ui
                            .add(egui::DragValue::new(ray_count).range(1..=151))
                            .changed();
                    });
                }
                SourceKind::PointFan {
                    half_angle_deg,
                    ray_count,
                } => {
                    ui.horizontal(|ui| {
                        ui.label("Half Cone (°):");
                        changed |= ui
                            .add(
                                egui::DragValue::new(half_angle_deg)
                                    .range(0.2..=85.0)
                                    .speed(0.2),
                            )
                            .changed();
                        ui.label("Rays:");
                        changed |= ui
                            .add(egui::DragValue::new(ray_count).range(1..=151))
                            .changed();
                    });
                }
                SourceKind::SingleRay => {}
            }
        });

        if t3_changed {
            self.scene.set_transform_3d(id, t3);
            changed = true;
        }
        if changed {
            self.dirty = true;
        }
    }

    fn ui_element_inspector(&mut self, ui: &mut egui::Ui, id: u64) {
        let ambient = self.scene.settings.ambient;
        let primary_lam = self.analysis.primary_lambda_nm;
        let mut changed = false;
        let mut opt_action: Option<OptimizationKind> = None;
        let mut t3 = self.scene.transform_3d(id);
        let mut t3_changed = false;
        let show_3d_fields = self.view_mode == ViewMode::Mode3D || !t3.is_zero();

        studio_card(ui, "OPTICAL ELEMENT INSPECTOR", ACCENT_CYAN, |ui| {
            let Some(el) = self.scene.elements.iter_mut().find(|e| e.id == id) else {
                return;
            };

            ui.horizontal(|ui| {
                ui.label("Name:");
                changed |= ui.text_edit_singleline(&mut el.name).changed();
            });
            ui.horizontal(|ui| {
                ui.label("x (mm):");
                changed |= ui
                    .add(
                        egui::DragValue::new(&mut el.position.x)
                            .speed(0.5)
                            .fixed_decimals(3),
                    )
                    .changed();
                ui.label("y:");
                changed |= ui
                    .add(
                        egui::DragValue::new(&mut el.position.y)
                            .speed(0.5)
                            .fixed_decimals(3),
                    )
                    .changed();
            });
            if show_3d_fields {
                ui.horizontal(|ui| {
                    ui.label("z (3D mm):");
                    t3_changed |= ui
                        .add(
                            egui::DragValue::new(&mut t3.z_mm)
                                .speed(0.5)
                                .fixed_decimals(2),
                        )
                        .changed();
                    ui.label("Pitch (°):");
                    t3_changed |= ui
                        .add(
                            egui::DragValue::new(&mut t3.pitch_deg)
                                .range(-89.0..=89.0)
                                .speed(0.25)
                                .fixed_decimals(2),
                        )
                        .changed();
                    for (lbl, p) in [("0°", 0.0), ("-45°", -45.0), ("45°", 45.0)] {
                        if ui.small_button(lbl).clicked() {
                            t3.pitch_deg = p;
                            t3_changed = true;
                        }
                    }
                });
            }
            ui.horizontal(|ui| {
                ui.label("Rotation (°):");
                changed |= ui
                    .add(
                        egui::DragValue::new(&mut el.angle_deg)
                            .speed(0.2)
                            .fixed_decimals(3),
                    )
                    .changed();
                for (lbl, deg) in [("0°", 0.0), ("45°", 45.0), ("-45°", -45.0), ("90°", 90.0)] {
                    if ui.small_button(lbl).clicked() {
                        el.angle_deg = deg;
                        changed = true;
                    }
                }
            });

            match &mut el.kind {
                ElementKind::Mirror {
                    radius,
                    conic,
                    half_height,
                    reflectivity,
                    hole_half_height,
                } => {
                    changed |= radius_editor(ui, "Radius R (mm)", radius, "mirror_r");
                    ui.horizontal(|ui| {
                        ui.label("Conic K:");
                        changed |= ui
                            .add(
                                egui::DragValue::new(conic)
                                    .range(-12.0..=5.0)
                                    .speed(0.02)
                                    .fixed_decimals(3),
                            )
                            .changed();
                        if ui.small_button("Sph").on_hover_text("K = 0").clicked() {
                            *conic = 0.0;
                            changed = true;
                        }
                        if ui.small_button("Par").on_hover_text("K = -1").clicked() {
                            *conic = -1.0;
                            changed = true;
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label("Semi-Ap:");
                        changed |= ui
                            .add(
                                egui::DragValue::new(half_height)
                                    .range(1.0..=200.0)
                                    .speed(0.4),
                            )
                            .changed();
                        ui.label("Hole:");
                        changed |= ui
                            .add(
                                egui::DragValue::new(hole_half_height)
                                    .range(0.0..=150.0)
                                    .speed(0.2),
                            )
                            .on_hover_text("Central bore semi-radius (for Cassegrain mirrors)")
                            .changed();
                        ui.label("R:");
                        changed |= ui
                            .add(
                                egui::DragValue::new(reflectivity)
                                    .range(0.0..=1.0)
                                    .speed(0.005)
                                    .fixed_decimals(3),
                            )
                            .changed();
                    });
                }

                ElementKind::ThickLens {
                    r1,
                    k1,
                    r2,
                    k2,
                    thickness,
                    half_height,
                    material,
                    coating,
                    a4_front,
                    a6_front,
                    a4_back,
                    a6_back,
                } => {
                    changed |= radius_editor(ui, "Front R1 (mm)", r1, "lens_r1");
                    changed |= radius_editor(ui, "Back R2 (mm)", r2, "lens_r2");
                    ui.horizontal(|ui| {
                        ui.label("Conic K1:");
                        changed |= ui
                            .add(
                                egui::DragValue::new(k1)
                                    .range(-8.0..=4.0)
                                    .speed(0.02)
                                    .fixed_decimals(4),
                            )
                            .changed();
                        ui.label("K2:");
                        changed |= ui
                            .add(
                                egui::DragValue::new(k2)
                                    .range(-8.0..=4.0)
                                    .speed(0.02)
                                    .fixed_decimals(4),
                            )
                            .changed();
                    });
                    ui.horizontal(|ui| {
                        ui.label("Thick t (mm):");
                        changed |= ui
                            .add(
                                egui::DragValue::new(thickness)
                                    .range(0.5..=120.0)
                                    .speed(0.2),
                            )
                            .changed();
                        ui.label("Semi-Ap:");
                        changed |= ui
                            .add(
                                egui::DragValue::new(half_height)
                                    .range(1.0..=150.0)
                                    .speed(0.4),
                            )
                            .changed();
                    });
                    egui::CollapsingHeader::new("Even-Asphere Terms (A4, A6)")
                        .default_open(
                            a4_front.abs() > 1e-20
                                || a6_front.abs() > 1e-24
                                || a4_back.abs() > 1e-20
                                || a6_back.abs() > 1e-24,
                        )
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label("Front A4:");
                                changed |= ui
                                    .add(egui::DragValue::new(a4_front).speed(1e-8))
                                    .changed();
                                ui.label("A6:");
                                changed |= ui
                                    .add(egui::DragValue::new(a6_front).speed(1e-12))
                                    .changed();
                            });
                            ui.horizontal(|ui| {
                                ui.label("Back A4:");
                                changed |= ui
                                    .add(egui::DragValue::new(a4_back).speed(1e-8))
                                    .changed();
                                ui.label("A6:");
                                changed |= ui
                                    .add(egui::DragValue::new(a6_back).speed(1e-12))
                                    .changed();
                            });
                        });
                    changed |= material_picker(ui, "Glass", material, "lens_mat");
                    changed |= coating_picker(ui, coating, "lens_coat");

                    ui.add_space(3.0);
                    ui.horizontal(|ui| {
                        if ui
                            .small_button("✨ Optimize Bending")
                            .on_hover_text("Solve Coddington R1/R2 at fixed EFL for minimum spot")
                            .clicked()
                        {
                            opt_action = Some(OptimizationKind::LensBending);
                        }
                        if ui
                            .small_button("✨ Optimize Asphere")
                            .on_hover_text("Solve K1 + A4, A6 to eliminate spherical aberration")
                            .clicked()
                        {
                            opt_action = Some(OptimizationKind::LensAsphere);
                        }
                    });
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
                    coating,
                } => {
                    changed |= radius_editor(ui, "Front R1 (mm)", r1, "dbl_r1");
                    changed |= radius_editor(ui, "Mid R2 (mm)", r2, "dbl_r2");
                    changed |= radius_editor(ui, "Back R3 (mm)", r3, "dbl_r3");
                    ui.horizontal(|ui| {
                        ui.label("t1:");
                        changed |= ui
                            .add(egui::DragValue::new(t1).range(0.5..=60.0).speed(0.1))
                            .changed();
                        ui.label("t2:");
                        changed |= ui
                            .add(egui::DragValue::new(t2).range(0.5..=60.0).speed(0.1))
                            .changed();
                        ui.label("Ap:");
                        changed |= ui
                            .add(
                                egui::DragValue::new(half_height)
                                    .range(1.0..=120.0)
                                    .speed(0.4),
                            )
                            .changed();
                    });
                    changed |= material_picker(ui, "Glass 1", mat1, "dbl_mat1");
                    changed |= material_picker(ui, "Glass 2", mat2, "dbl_mat2");
                    changed |= coating_picker(ui, coating, "dbl_coat");
                }

                ElementKind::Prism {
                    apex_deg,
                    side_length,
                    material,
                    coating,
                } => {
                    ui.horizontal(|ui| {
                        ui.label("Apex (°):");
                        changed |= ui
                            .add(
                                egui::DragValue::new(apex_deg)
                                    .range(10.0..=140.0)
                                    .speed(0.2),
                            )
                            .changed();
                        ui.label("Side (mm):");
                        changed |= ui
                            .add(
                                egui::DragValue::new(side_length)
                                    .range(5.0..=200.0)
                                    .speed(0.5),
                            )
                            .changed();
                    });
                    changed |= material_picker(ui, "Glass", material, "prism_mat");
                    changed |= coating_picker(ui, coating, "prism_coat");
                }

                ElementKind::BeamSplitter {
                    half_height,
                    reflectivity,
                } => {
                    ui.horizontal(|ui| {
                        ui.label("Semi-H (mm):");
                        changed |= ui
                            .add(
                                egui::DragValue::new(half_height)
                                    .range(2.0..=150.0)
                                    .speed(0.4),
                            )
                            .changed();
                        ui.label("Reflect R:");
                        changed |= ui
                            .add(
                                egui::DragValue::new(reflectivity)
                                    .range(0.0..=1.0)
                                    .speed(0.01)
                                    .fixed_decimals(3),
                            )
                            .changed();
                    });
                }

                ElementKind::Aperture {
                    opening_half_height,
                    outer_half_height,
                } => {
                    ui.horizontal(|ui| {
                        ui.label("Clear Semi-Ap:");
                        changed |= ui
                            .add(
                                egui::DragValue::new(opening_half_height)
                                    .range(0.2..=150.0)
                                    .speed(0.2),
                            )
                            .changed();
                        ui.label("Outer:");
                        changed |= ui
                            .add(
                                egui::DragValue::new(outer_half_height)
                                    .range(2.0..=200.0)
                                    .speed(0.5),
                            )
                            .changed();
                    });
                }

                ElementKind::Grating {
                    half_height,
                    lines_per_mm,
                    max_order,
                    mode,
                } => {
                    ui.horizontal(|ui| {
                        ui.label("Grooves (l/mm):");
                        changed |= ui
                            .add(
                                egui::DragValue::new(lines_per_mm)
                                    .range(10.0..=3600.0)
                                    .speed(5.0),
                            )
                            .changed();
                        ui.label("±m:");
                        changed |= ui
                            .add(egui::DragValue::new(max_order).range(0..=4))
                            .changed();
                    });
                    ui.horizontal(|ui| {
                        ui.label("Semi-H:");
                        changed |= ui
                            .add(
                                egui::DragValue::new(half_height)
                                    .range(2.0..=120.0)
                                    .speed(0.4),
                            )
                            .changed();
                        changed |= ui
                            .radio_value(mode, GratingMode::Transmission, "Trans")
                            .changed();
                        changed |= ui
                            .radio_value(mode, GratingMode::Reflection, "Refl")
                            .changed();
                    });
                }

                ElementKind::Waveplate {
                    half_height,
                    kind,
                    axis_deg,
                } => {
                    ui.horizontal(|ui| {
                        ui.label("Type:");
                        egui::ComboBox::from_id_salt("wp_kind")
                            .selected_text(kind.label())
                            .show_ui(ui, |ui| {
                                for k in [
                                    PolarizerKind::LinearPolarizer,
                                    PolarizerKind::QuarterWavePlate,
                                    PolarizerKind::HalfWavePlate,
                                ] {
                                    if ui.selectable_label(*kind == k, k.label()).clicked() {
                                        *kind = k;
                                        changed = true;
                                    }
                                }
                            });
                    });
                    ui.horizontal(|ui| {
                        ui.label("Axis (°):");
                        changed |= ui
                            .add(
                                egui::DragValue::new(axis_deg)
                                    .range(-180.0..=180.0)
                                    .speed(0.5)
                                    .fixed_decimals(2),
                            )
                            .changed();
                        for (lbl, a) in [("0°", 0.0), ("45°", 45.0), ("90°", 90.0)] {
                            if ui.small_button(lbl).clicked() {
                                *axis_deg = a;
                                changed = true;
                            }
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label("Semi-H (mm):");
                        changed |= ui
                            .add(
                                egui::DragValue::new(half_height)
                                    .range(2.0..=120.0)
                                    .speed(0.4),
                            )
                            .changed();
                    });
                }

                ElementKind::Detector { half_height } => {
                    ui.horizontal(|ui| {
                        ui.label("Sensor Semi-H (mm):");
                        changed |= ui
                            .add(
                                egui::DragValue::new(half_height)
                                    .range(1.0..=250.0)
                                    .speed(0.5),
                            )
                            .changed();
                        if ui.small_button("🎯 Snap Focus").clicked() {
                            opt_action = Some(OptimizationKind::Autofocus);
                        }
                    });
                }
            }

            ui.separator();
            let el_snapshot = el.clone();
            draw_element_specs_inline(ui, &el_snapshot, ambient, primary_lam);
        });

        if t3_changed {
            self.scene.set_transform_3d(id, t3);
            changed = true;
        }
        if changed {
            self.dirty = true;
        }
        if let Some(kind) = opt_action {
            self.trigger_optimization(kind);
        }
    }

    fn ui_paraxial_focus_tab(&self, ui: &mut egui::Ui) {
        if let Some(p) = &self.analysis.paraxial {
            studio_card(
                ui,
                &format!(
                    "PARAXIAL ABCD MATRIX (λ = {:.1} nm · {} el)",
                    p.lambda_nm, p.element_count
                ),
                ACCENT_CYAN,
                |ui| {
                    ui.label(
                        RichText::new(format!(
                            "┌ {:+.6}   {:+.5} mm ┐\n└ {:+.6}   {:+.6}    ┘  det = {:.9}",
                            p.abcd.a,
                            p.abcd.b,
                            p.abcd.c,
                            p.abcd.d,
                            p.abcd.det()
                        ))
                        .monospace()
                        .size(11.0)
                        .color(TEXT_PRIMARY),
                    );
                    ui.add_space(4.0);
                    egui::Grid::new("paraxial_kv")
                        .num_columns(2)
                        .spacing([12.0, 3.0])
                        .show(ui, |ui| {
                            if let Some(efl) = p.efl_mm {
                                kv_row(ui, "Effective Focal Length (EFL)", &format!("{:.4} mm", efl));
                            }
                            if let Some(bfl) = p.bfl_mm {
                                kv_row(ui, "Back Focal Length (BFL)", &format!("{:.4} mm", bfl));
                            }
                            if let Some(ffl) = p.ffl_mm {
                                kv_row(ui, "Front Focal Length (FFL)", &format!("{:.4} mm", ffl));
                            }
                            if let (Some(h1), Some(h2)) = (p.h1_world_x, p.h2_world_x) {
                                kv_row(
                                    ui,
                                    "Principal Planes H1 / H2",
                                    &format!("{:.3} / {:.3} mm", h1, h2),
                                );
                            }
                            if let Some(f2) = p.f2_world_x {
                                kv_row(ui, "Paraxial Back Focus F2", &format!("{:.4} mm", f2));
                            }
                            if let Some(mag) = p.afocal_angular_mag {
                                kv_row(ui, "Afocal Angular Mag (D)", &format!("{:+.4}×", mag));
                            }
                            if let Some(lca) = p.paraxial_lca_fc_mm {
                                kv_row(
                                    ui,
                                    "Paraxial LCA (F2_C − F2_F)",
                                    &format!("{:+.4} mm", lca),
                                );
                            }
                            if let Some((ef, ed, ec)) = p.efl_f_d_c {
                                kv_row(
                                    ui,
                                    "EFL (F / d / C)",
                                    &format!("{:.2} / {:.2} / {:.2}", ef, ed, ec),
                                );
                            }
                        });
                },
            );
        } else {
            studio_card(ui, "PARAXIAL GAUSSIAN OPTICS", ACCENT_CYAN, |ui| {
                ui.label(
                    RichText::new("No coaxial lens/doublet/curved mirror on optical axis.")
                        .color(TEXT_MUTED)
                        .size(11.5),
                );
            });
        }

        if let Some(f) = &self.analysis.focus {
            studio_card(
                ui,
                &format!("EXACT FOCUS & WAVEFRONT ({} RAYS)", f.ray_count),
                ACCENT_AMBER,
                |ui| {
                    if let Some(dl) = f.diffraction_limited {
                        ui.horizontal(|ui| {
                            if dl {
                                pill_badge(
                                    ui,
                                    "DIFFRACTION-LIMITED",
                                    ACCENT_EMERALD,
                                    Color32::from_rgb(13, 46, 36),
                                );
                            } else {
                                pill_badge(
                                    ui,
                                    "ABERRATION-LIMITED",
                                    ACCENT_AMBER,
                                    Color32::from_rgb(52, 38, 12),
                                );
                            }
                            if let Some(st) = f.strehl_ratio {
                                pill_badge(
                                    ui,
                                    &format!("STREHL {:.4}", st),
                                    ACCENT_CYAN,
                                    Color32::from_rgb(16, 40, 62),
                                );
                            }
                        });
                        ui.add_space(3.0);
                    }
                    egui::Grid::new("focus_kv")
                        .num_columns(2)
                        .spacing([12.0, 3.0])
                        .show(ui, |ui| {
                            kv_row(
                                ui,
                                "Best Focus (x, y)",
                                &format!(
                                    "({:.4}, {:.4}) mm",
                                    f.best_focus_pos.x, f.best_focus_pos.y
                                ),
                            );
                            kv_row(
                                ui,
                                "RMS Spot Radius",
                                &format!("{:.3} μm", f.rms_spot_radius_um),
                            );
                            kv_row(
                                ui,
                                "GEO Max Spot Radius",
                                &format!("{:.3} μm", f.geo_spot_radius_um),
                            );
                            if let Some(fno) = f.f_number {
                                kv_row(
                                    ui,
                                    "Working f/# & NA",
                                    &format!("f/{:.2}  (NA {:.4})", fno, f.marginal_na),
                                );
                            }
                            if let Some(airy) = f.airy_radius_um {
                                kv_row(
                                    ui,
                                    "Airy Disk Radius (1.22λf/#)",
                                    &format!("{:.3} μm", airy),
                                );
                            }
                            if let Some(lsa) = f.lsa_mm {
                                kv_row(
                                    ui,
                                    "Longitudinal Spherical (LSA)",
                                    &format!("{:+.4} mm", lsa),
                                );
                            }
                            if let Some(tsa) = f.tsa_um {
                                kv_row(
                                    ui,
                                    "Transverse Spherical (TSA)",
                                    &format!("{:.2} μm", tsa),
                                );
                            }
                            if let Some(lca) = f.ray_lca_fc_mm {
                                kv_row(ui, "Ray Chromatic LCA (C−F)", &format!("{:+.4} mm", lca));
                            }
                            if let (Some(pv), Some(rms)) = (f.opd_pv_waves, f.opd_rms_waves) {
                                kv_row(
                                    ui,
                                    "Wavefront OPD (PV / RMS)",
                                    &format!("{:.4} / {:.4} λ", pv, rms),
                                );
                            }
                        });
                },
            );
        }
    }

    fn ui_plots_tab(&self, ui: &mut egui::Ui) {
        draw_ray_fan_plot(ui, &self.analysis.ray_fan);
        ui.add_space(6.0);
        draw_opd_plot(ui, &self.analysis.ray_fan);
        if let Some(det) = &self.analysis.detector {
            ui.add_space(6.0);
            draw_detector_irradiance(ui, det);
        }
    }

    fn ui_material_fresnel_tab(&self, ui: &mut egui::Ui) {
        let lam = self.analysis.primary_lambda_nm;
        let mat = self
            .selected
            .and_then(|sel| match sel {
                SelectedItem::Element(id) => self.scene.elements.iter().find(|e| e.id == id),
                _ => None,
            })
            .and_then(|e| match e.kind {
                ElementKind::ThickLens { material, .. } | ElementKind::Prism { material, .. } => {
                    Some(material)
                }
                ElementKind::DoubletLens { mat1, .. } => Some(mat1),
                _ => None,
            })
            .unwrap_or(Material::NBk7);

        let n_amb = self.scene.settings.ambient.refractive_index(lam);
        let n_mat = mat.refractive_index(lam);

        draw_dispersion_plot(ui, mat, lam);
        ui.add_space(6.0);
        draw_fresnel_plot(
            ui,
            n_amb,
            n_mat,
            &format!("{} → {}", self.scene.settings.ambient.slug(), mat.slug()),
        );
        ui.add_space(6.0);
        draw_fresnel_plot(
            ui,
            n_mat,
            n_amb,
            &format!("{} → {} (Internal / TIR)", mat.slug(), self.scene.settings.ambient.slug()),
        );
    }

    fn ui_detector_tab(&self, ui: &mut egui::Ui) {
        if self.view_mode == ViewMode::Mode3D {
            if let Some(det3) = &self.analysis3d.detector {
                studio_card(
                    ui,
                    &format!("3D SKEW-RAY SENSOR — {}", det3.detector_name),
                    ACCENT_CYAN,
                    |ui| {
                        egui::Grid::new("det3d_kv")
                            .num_columns(2)
                            .spacing([12.0, 3.0])
                            .show(ui, |ui| {
                                kv_row(ui, "3D Ray Hits", &format!("{}", det3.hit_count));
                                kv_row(
                                    ui,
                                    "3D Power / Throughput",
                                    &format!(
                                        "{:.4} mW ({:.2}%)",
                                        det3.total_power_mw, det3.throughput_pct
                                    ),
                                );
                                kv_row(
                                    ui,
                                    "Centroid (y, z)",
                                    &format!(
                                        "({:+.4}, {:+.4}) mm",
                                        det3.centroid_y_mm, det3.centroid_z_mm
                                    ),
                                );
                                kv_row(
                                    ui,
                                    "3D RMS / GEO Spot",
                                    &format!(
                                        "{:.2} / {:.2} μm",
                                        det3.rms_spot_radius_um, det3.geo_spot_radius_um
                                    ),
                                );
                                kv_row(ui, "3D OPL Spread", &format!("{:.3} μm", det3.opl_spread_um));
                            });
                    },
                );
                draw_spot_diagram_3d(ui, det3);
                ui.add_space(6.0);
            }
        }

        let Some(det) = &self.analysis.detector else {
            studio_card(ui, "DETECTOR TELEMETRY", ACCENT_EMERALD, |ui| {
                ui.label(
                    RichText::new(
                        "No active Detector in scene. Click '+ Detector' or '🎯 Autofocus' to measure Stokes polarization, coherent fringes, and OPL.",
                    )
                    .color(TEXT_MUTED)
                    .size(11.5),
                );
            });
            return;
        };

        studio_card(ui, &format!("SENSOR — {}", det.detector_name), ACCENT_EMERALD, |ui| {
            egui::Grid::new("det_kv")
                .num_columns(2)
                .spacing([12.0, 3.0])
                .show(ui, |ui| {
                    kv_row(ui, "Ray Hits", &format!("{}", det.hit_count));
                    kv_row(
                        ui,
                        "Incoherent Power",
                        &format!("{:.4} mW ({:.2}%)", det.total_power_mw, det.throughput_pct),
                    );
                    kv_row(
                        ui,
                        "Coherent Phasor Power",
                        &format!("{:.4} mW", det.coherent_power_mw),
                    );
                    if let Some(vis) = det.fringe_visibility {
                        kv_row(ui, "Fringe Visibility V", &format!("{:.4}", vis));
                    }
                    kv_row(
                        ui,
                        "Stokes [S0, S1, S2, S3]",
                        &format!(
                            "[{:.2}, {:+.2}, {:+.2}, {:+.2}]",
                            det.stokes.0[0], det.stokes.0[1], det.stokes.0[2], det.stokes.0[3]
                        ),
                    );
                    kv_row(
                        ui,
                        "DoP / DoLP / DoCP",
                        &format!("{:.3} / {:.3} / {:+.3}", det.dop, det.dolp, det.docp),
                    );
                    kv_row(ui, "Centroid y", &format!("{:+.5} mm", det.centroid_y_mm));
                    kv_row(ui, "RMS / GEO Spot", &format!("{:.2} / {:.2} μm", det.rms_spot_radius_um, det.geo_spot_radius_um));
                    kv_row(ui, "OPL Spread (ΔOPL)", &format!("{:.3} μm", det.opl_spread_um));
                });
        });

        draw_detector_irradiance(ui, det);
    }

    fn ui_modals(&mut self, ctx: &egui::Context) {
        if self.show_about_modal {
            let mut open = true;
            egui::Window::new("About LightLab")
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .default_width(395.0)
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        if let Some(tex) = &self.logo_tex {
                            let (rect, _) =
                                ui.allocate_exact_size(EguiVec2::splat(76.0), Sense::hover());
                            ui.painter().image(
                                tex.id(),
                                rect,
                                Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                                Color32::WHITE,
                            );
                        }
                        ui.add_space(6.0);
                        ui.vertical(|ui| {
                            ui.label(
                                RichText::new(format!("LightLab v{}", env!("CARGO_PKG_VERSION")))
                                    .strong()
                                    .size(18.5)
                                    .color(ACCENT_CYAN),
                            );
                            ui.label("Precision 2D Scientific Optics Studio & CLI");
                            ui.label(
                                RichText::new("by PolyChroms · MIT License")
                                    .size(11.0)
                                    .color(TEXT_MUTED),
                            );
                        });
                    });
                    ui.separator();
                    ui.label("• Exact Sellmeier / Ciddor dispersion & group index n_g(λ)");
                    ui.label("• Double-precision (f64) conics, even aspheres, Cassegrain mirrors & doublets");
                    ui.label("• Full 4×4 Mueller-Stokes polarization (Malus, Brewster, TIR rhomb, λ/4, λ/2)");
                    ui.label("• Real 3D Skew-Ray Tracer & Per-Pixel Physically-Based 3D Raytraced Viewport");
                    ui.label("• Cascaded ABCD paraxial solver, Wavefront OPD, Strehl & Coherent Phasor Interferometry");
                    ui.label("• Built-in Coddington Bending & Aspheric Optimizer + Full Headless CLI");
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.hyperlink_to("▶ Video Tutorial", TUTORIAL_URL)
                            .on_hover_text(TUTORIAL_URL);
                        ui.separator();
                        ui.hyperlink_to(
                            "GitHub: polychroms/lightlab",
                            "https://github.com/polychroms/lightlab",
                        );
                    });
                });
            if !open {
                self.show_about_modal = false;
            }
        }

        if self.show_export_modal {
            let mut open = true;
            egui::Window::new("Export Diagram & Scientific Telemetry")
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .default_width(420.0)
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        ui.label("File Base Path:");
                        ui.text_edit_singleline(&mut self.export_path_stem);
                    });
                    ui.horizontal(|ui| {
                        ui.label("Image Size (px):");
                        ui.add(
                            egui::DragValue::new(&mut self.export_size[0])
                                .range(320..=7680)
                                .speed(10),
                        );
                        ui.label("×");
                        ui.add(
                            egui::DragValue::new(&mut self.export_size[1])
                                .range(240..=4320)
                                .speed(10),
                        );
                    });
                    ui.separator();
                    ui.label(RichText::new("Save Directly to Disk").strong().size(11.5));
                    ui.horizontal_wrapped(|ui| {
                        if ui.button("💾 Save Vector .SVG").clicked() {
                            let path = format!("{}.svg", self.export_path_stem);
                            let svg = render_scene_svg(
                                &self.scene,
                                &self.trace,
                                &self.analysis,
                                self.export_size[0],
                                self.export_size[1],
                            );
                            self.status_msg = Some(match fs::write(&path, svg) {
                                Ok(()) => format!("Saved vector diagram to '{path}'"),
                                Err(e) => format!("SVG save error: {e}"),
                            });
                        }
                        let png_label = if self.view_mode == ViewMode::Mode3D {
                            "💾 Save 3D Raytraced .PNG"
                        } else {
                            "💾 Save Raster .PNG"
                        };
                        if ui.button(png_label).clicked() {
                            let path = format!("{}.png", self.export_path_stem);
                            let res = if self.view_mode == ViewMode::Mode3D {
                                if self.dirty_3d || self.world3d.is_none() {
                                    self.recompute_3d();
                                }
                                render_scene_3d_png(
                                    &self.scene,
                                    &self.trace3d,
                                    &self.viewport3d.camera,
                                    &self.viewport3d.render_settings,
                                    self.export_size[0],
                                    self.export_size[1],
                                )
                            } else {
                                render_scene_png(
                                    &self.scene,
                                    &self.trace,
                                    &self.analysis,
                                    self.export_size[0],
                                    self.export_size[1],
                                )
                            };
                            self.status_msg = Some(
                                match res.and_then(|b| fs::write(&path, b).map_err(|e| e.to_string()))
                                {
                                    Ok(()) => format!("Saved PNG render to '{path}'"),
                                    Err(e) => format!("PNG save error: {e}"),
                                },
                            );
                        }
                        if ui.button("💾 Save Hits .CSV").clicked() {
                            let path = format!("{}_hits.csv", self.export_path_stem);
                            let csv = export_detector_csv(&self.trace);
                            self.status_msg = Some(match fs::write(&path, csv) {
                                Ok(()) => format!("Saved detector CSV to '{path}'"),
                                Err(e) => format!("CSV save error: {e}"),
                            });
                        }
                        if ui.button("💾 Save Report .TXT").clicked() {
                            let path = format!("{}_report.txt", self.export_path_stem);
                            let rep = if self.view_mode == ViewMode::Mode3D {
                                format_scientific_report_3d(&self.scene, &self.analysis3d)
                            } else {
                                format_scientific_report(&self.scene, &self.analysis)
                            };
                            self.status_msg = Some(match fs::write(&path, rep) {
                                Ok(()) => format!("Saved scientific report to '{path}'"),
                                Err(e) => format!("Report save error: {e}"),
                            });
                        }
                    });
                    ui.separator();
                    ui.label(RichText::new("Copy to Clipboard").strong().size(11.5));
                    ui.horizontal(|ui| {
                        if ui.button("📋 Copy Scientific Report").clicked() {
                            ctx.copy_text(format_scientific_report(&self.scene, &self.analysis));
                            self.status_msg = Some("Copied scientific report to clipboard.".into());
                        }
                        if ui.button("📋 Copy Detector CSV").clicked() {
                            ctx.copy_text(export_detector_csv(&self.trace));
                            self.status_msg = Some("Copied detector CSV to clipboard.".into());
                        }
                        if ui.button("📋 Copy SVG XML").clicked() {
                            ctx.copy_text(render_scene_svg(
                                &self.scene,
                                &self.trace,
                                &self.analysis,
                                self.export_size[0],
                                self.export_size[1],
                            ));
                            self.status_msg = Some("Copied SVG markup to clipboard.".into());
                        }
                    });
                });
            if !open {
                self.show_export_modal = false;
            }
        }

        if self.show_json_modal {
            egui::Window::new("Scene JSON (Save / Load)")
                .collapsible(false)
                .default_size([540.0, 420.0])
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        if ui.button("Copy JSON").clicked() {
                            ctx.copy_text(self.json_buffer.clone());
                            self.status_msg = Some("Copied scene JSON to clipboard.".into());
                        }
                        if ui.button("Apply / Load JSON").clicked() {
                            match serde_json::from_str::<Scene>(&self.json_buffer) {
                                Ok(loaded) => {
                                    self.push_undo();
                                    self.scene = loaded;
                                    self.active_preset_id = "custom".into();
                                    self.selected = None;
                                    self.recompute();
                                    self.needs_fit = true;
                                    self.status_msg = Some("Loaded scene from JSON.".into());
                                    self.show_json_modal = false;
                                }
                                Err(err) => {
                                    self.status_msg = Some(format!("Invalid JSON: {err}"));
                                }
                            }
                        }
                        if ui.button("Close").clicked() {
                            self.show_json_modal = false;
                        }
                    });
                    ui.separator();
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        ui.add(
                            egui::TextEdit::multiline(&mut self.json_buffer)
                                .code_editor()
                                .desired_width(f32::INFINITY)
                                .desired_rows(20),
                        );
                    });
                });
        }
    }
}

fn draw_element_specs_inline(
    ui: &mut egui::Ui,
    el: &OpticalElement,
    ambient: Material,
    lambda_nm: f64,
) {
    let n0 = ambient.refractive_index(lambda_nm);
    ui.label(
        RichText::new(format!("{} — Live Physics", el.kind_name()))
            .size(10.5)
            .strong()
            .color(ACCENT_CYAN),
    );

    if let Some(p) = element_paraxial(el, ambient, lambda_nm) {
        if let Some(efl) = p.efl_mm {
            ui.label(
                RichText::new(format!(
                    "EFL {:.3} mm · BFL {:.3} mm · FFL {:.3} mm",
                    efl,
                    p.bfl_mm.unwrap_or(0.0),
                    p.ffl_mm.unwrap_or(0.0)
                ))
                .monospace()
                .size(10.0),
            );
        }
        if let Some(lca) = p.paraxial_lca_fc_mm {
            ui.label(
                RichText::new(format!("Element LCA (C−F): {:+.4} mm", lca))
                    .monospace()
                    .size(10.0),
            );
        }
    }

    let show_glass = |ui: &mut egui::Ui, label: &str, mat: Material| {
        let n_cur = mat.refractive_index(lambda_nm);
        let ng = mat.group_index(lambda_nm);
        let vd = mat
            .abbe_vd()
            .map(|v| format!("{:.2}", v))
            .unwrap_or_else(|| "∞".into());
        let th_b = brewster_angle_rad(n0, n_cur).to_degrees();
        let th_c = critical_angle_rad(n_cur, n0)
            .map(|r| format!("{:.2}°", r.to_degrees()))
            .unwrap_or_else(|| "—".into());
        ui.label(
            RichText::new(format!(
                "{label}: n={n_cur:.5}  n_g={ng:.5}  V_d={vd}"
            ))
            .monospace()
            .size(10.0),
        );
        ui.label(
            RichText::new(format!("Brewster θB={th_b:.2}° · TIR θc={th_c}"))
                .monospace()
                .size(10.0)
                .color(TEXT_MUTED),
        );
    };

    match el.kind {
        ElementKind::ThickLens { material, .. } => show_glass(ui, "Glass", material),
        ElementKind::DoubletLens { mat1, mat2, .. } => {
            show_glass(ui, "G1", mat1);
            show_glass(ui, "G2", mat2);
        }
        ElementKind::Prism {
            apex_deg, material, ..
        } => {
            show_glass(ui, "Prism", material);
            let n = material.refractive_index(lambda_nm) / n0;
            let arg = n * (apex_deg * 0.5).to_radians().sin();
            if arg < 1.0 {
                let delta_min = (2.0 * arg.asin() - apex_deg.to_radians()).to_degrees();
                ui.label(
                    RichText::new(format!("Min Deviation δ_min = {:.4}°", delta_min))
                        .monospace()
                        .size(10.0)
                        .color(ACCENT_AMBER),
                );
            } else {
                ui.label(
                    RichText::new("Apex exceeds TIR symmetric transmission")
                        .monospace()
                        .size(10.0)
                        .color(ACCENT_ROSE),
                );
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
            ui.label(
                RichText::new(format!("Pitch d={pitch_um:.3} μm · m=+1 @ {th1}"))
                    .monospace()
                    .size(10.0),
            );
        }
        _ => {}
    }
}

fn radius_editor(ui: &mut egui::Ui, label: &str, radius: &mut f64, id_salt: &str) -> bool {
    let mut changed = false;
    let mut is_flat = radius.abs() < 1e-6 || radius.abs() >= 1e7;
    ui.horizontal(|ui| {
        ui.label(label);
        if ui.checkbox(&mut is_flat, "Flat").changed() {
            *radius = if is_flat { 0.0 } else { 100.0 };
            changed = true;
        }
        if !is_flat {
            changed |= ui
                .push_id(id_salt, |ui| {
                    ui.add(
                        egui::DragValue::new(radius)
                            .range(-5000.0..=5000.0)
                            .speed(0.5)
                            .fixed_decimals(2),
                    )
                })
                .inner
                .changed();
            if radius.abs() < 2.0 {
                *radius = if *radius < 0.0 { -2.0 } else { 2.0 };
            }
        }
    });
    changed
}

fn material_picker(ui: &mut egui::Ui, label: &str, mat: &mut Material, id_salt: &str) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.label(format!("{label}:"));
        egui::ComboBox::from_id_salt(id_salt)
            .selected_text(mat.name())
            .show_ui(ui, |ui| {
                for &m in Material::PRESETS {
                    if ui.selectable_label(*mat == m, m.name()).clicked() {
                        *mat = m;
                        changed = true;
                    }
                }
                if ui
                    .selectable_label(matches!(mat, Material::Custom { .. }), "Custom Glass")
                    .clicked()
                {
                    *mat = Material::Custom {
                        nd: mat.nd(),
                        abbe_vd: mat.abbe_vd().unwrap_or(50.0),
                    };
                    changed = true;
                }
            });
    });
    if let Material::Custom { nd, abbe_vd } = mat {
        ui.horizontal(|ui| {
            ui.label("n_d:");
            changed |= ui
                .add(
                    egui::DragValue::new(nd)
                        .range(1.0..=4.0)
                        .speed(0.002)
                        .fixed_decimals(4),
                )
                .changed();
            ui.label("V_d:");
            changed |= ui
                .add(
                    egui::DragValue::new(abbe_vd)
                        .range(10.0..=200.0)
                        .speed(0.5)
                        .fixed_decimals(2),
                )
                .changed();
        });
    }
    changed
}

fn coating_picker(ui: &mut egui::Ui, coating: &mut Coating, id_salt: &str) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.label("Coating:");
        egui::ComboBox::from_id_salt(id_salt)
            .selected_text(coating.label())
            .show_ui(ui, |ui| {
                if ui
                    .selectable_label(
                        matches!(coating, Coating::Uncoated),
                        "Uncoated (Exact Fresnel)",
                    )
                    .clicked()
                {
                    *coating = Coating::Uncoated;
                    changed = true;
                }
                if ui
                    .selectable_label(matches!(coating, Coating::IdealAR), "Ideal AR (0% R)")
                    .clicked()
                {
                    *coating = Coating::IdealAR;
                    changed = true;
                }
                if ui
                    .selectable_label(
                        matches!(coating, Coating::ResidualAR { .. }),
                        "AR Coated (0.5% R)",
                    )
                    .clicked()
                {
                    *coating = Coating::ResidualAR { reflectance: 0.005 };
                    changed = true;
                }
            });
    });
    if let Coating::ResidualAR { reflectance } = coating {
        ui.horizontal(|ui| {
            ui.label("Residual R:");
            let mut pct = *reflectance * 100.0;
            if ui
                .add(
                    egui::DragValue::new(&mut pct)
                        .range(0.0..=50.0)
                        .speed(0.05)
                        .fixed_decimals(2)
                        .suffix("%"),
                )
                .changed()
            {
                *reflectance = (pct * 0.01).clamp(0.0, 1.0);
                changed = true;
            }
        });
    }
    changed
}

fn kv_row(ui: &mut egui::Ui, k: &str, v: &str) {
    ui.label(RichText::new(k).size(11.0).color(TEXT_SECONDARY));
    ui.label(RichText::new(v).monospace().size(11.0).color(TEXT_PRIMARY));
    ui.end_row();
}

fn load_logo_texture(ctx: &egui::Context) -> Option<TextureHandle> {
    let bytes = include_bytes!("../../assets/lightlab.png");
    let img = image::load_from_memory(bytes).ok()?.to_rgba8();
    let size = [img.width() as usize, img.height() as usize];
    let color_image = ColorImage::from_rgba_unmultiplied(size, img.as_raw());
    Some(ctx.load_texture("lightlab_logo", color_image, TextureOptions::LINEAR))
}
