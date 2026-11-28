pub mod canvas;
pub mod plots;

use eframe::egui::{self, Color32, ColorImage, Pos2, Rect, RichText, Sense, TextureHandle, TextureOptions, Vec2 as EguiVec2};

use crate::optics::analysis::{
    analyze_optics, export_detector_csv, format_scientific_report, OpticalAnalysis,
};
use crate::optics::elements::{
    Coating, ElementKind, GratingMode, LightSource, OpticalElement, PolarizationMode, Scene,
    SourceKind, SpectrumMode,
};
use crate::optics::material::{brewster_angle_rad, critical_angle_rad, Material};
use crate::optics::paraxial::element_paraxial;
use crate::optics::tracer::{trace_scene, TraceResult};
use crate::optics::{Vec2, LAMBDA_C, LAMBDA_D, LAMBDA_F};
use crate::presets::{build_preset, PRESETS};
use crate::ui::canvas::{draw_optical_canvas, CanvasInteraction, CanvasView, SelectedItem};
use crate::ui::plots::{draw_detector_irradiance, draw_opd_plot, draw_ray_fan_plot};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AnalysisTab {
    ParaxialFocus,
    Plots,
    Detector,
}

pub struct LightLabApp {
    scene: Scene,
    active_preset_id: String,
    trace: TraceResult,
    analysis: OpticalAnalysis,
    view: CanvasView,
    selected: Option<SelectedItem>,
    interaction: CanvasInteraction,
    analysis_tab: AnalysisTab,
    dirty: bool,
    needs_fit: bool,
    status_msg: Option<String>,
    show_json_modal: bool,
    json_buffer: String,
    logo_tex: Option<TextureHandle>,
    show_about_modal: bool,
}

impl LightLabApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        configure_dark_theme(&cc.egui_ctx);
        let logo_tex = load_logo_texture(&cc.egui_ctx);
        let preset_id = PRESETS[0].id.to_string();
        let scene = build_preset(&preset_id);
        let trace = trace_scene(&scene);
        let analysis = analyze_optics(&scene, &trace);
        let selected = scene
            .elements
            .first()
            .map(|e| SelectedItem::Element(e.id));

        Self {
            scene,
            active_preset_id: preset_id,
            trace,
            analysis,
            view: CanvasView::default(),
            selected,
            interaction: CanvasInteraction::default(),
            analysis_tab: AnalysisTab::ParaxialFocus,
            dirty: false,
            needs_fit: true,
            status_msg: None,
            show_json_modal: false,
            json_buffer: String::new(),
            logo_tex,
            show_about_modal: false,
        }
    }

    fn recompute(&mut self) {
        self.trace = trace_scene(&self.scene);
        self.analysis = analyze_optics(&self.scene, &self.trace);
        self.dirty = false;
    }

    fn load_preset(&mut self, id: &str) {
        self.active_preset_id = id.to_string();
        self.scene = build_preset(id);
        self.selected = self
            .scene
            .elements
            .first()
            .map(|e| SelectedItem::Element(e.id));
        self.recompute();
        self.needs_fit = true;
        self.status_msg = None;
    }

    fn add_source(&mut self, name: &str, kind: SourceKind) {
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

    fn snap_detector_to_best_focus(&mut self) {
        let Some(focus) = &self.analysis.focus else {
            self.status_msg = Some("No focusing beam found to snap detector.".into());
            return;
        };
        let target = focus.best_focus_pos;
        if let Some(det) = self
            .scene
            .elements
            .iter_mut()
            .find(|e| e.enabled && matches!(e.kind, ElementKind::Detector { .. }))
        {
            det.position = target;
            self.dirty = true;
            self.status_msg = Some(format!(
                "Snapped '{}' to best focus ({:.4}, {:.4}) mm",
                det.name, target.x, target.y
            ));
        } else {
            self.add_element(
                "Best Focus Sensor",
                ElementKind::Detector { half_height: 20.0 },
                target,
                0.0,
            );
            self.status_msg = Some(format!(
                "Placed new Detector at best focus ({:.4}, {:.4}) mm",
                target.x, target.y
            ));
        }
    }
}

impl eframe::App for LightLabApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.dirty {
            self.recompute();
        }

        // Top toolbar
        egui::TopBottomPanel::top("top_bar")
            .exact_height(38.0)
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    if let Some(tex) = &self.logo_tex {
                        let (logo_rect, logo_resp) =
                            ui.allocate_exact_size(EguiVec2::splat(24.0), Sense::click());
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
                                    .size(16.0)
                                    .color(Color32::from_rgb(120, 210, 255)),
                            )
                            .frame(false),
                        )
                        .on_hover_text("About LightLab")
                        .clicked()
                    {
                        self.show_about_modal = !self.show_about_modal;
                    }
                    ui.separator();

                    let current_label = PRESETS
                        .iter()
                        .find(|p| p.id == self.active_preset_id)
                        .map(|p| p.name)
                        .unwrap_or("Custom Bench");

                    egui::ComboBox::from_id_salt("preset_selector")
                        .selected_text(current_label)
                        .width(265.0)
                        .show_ui(ui, |ui| {
                            for p in PRESETS {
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
                    ui.toggle_value(&mut self.view.show_grid, "Grid");
                    ui.toggle_value(&mut self.view.show_cardinal, "H/F Markers");
                    ui.toggle_value(&mut self.view.show_normals, "Normals");
                    if ui
                        .toggle_value(&mut self.scene.settings.trace_fresnel_ghosts, "Ghosts")
                        .on_hover_text("Trace secondary Fresnel reflections on dielectric surfaces")
                        .changed()
                    {
                        self.dirty = true;
                    }
                    ui.toggle_value(&mut self.view.snap_grid, "Snap 0.5mm");

                    ui.separator();
                    if ui.button("Fit View").clicked() {
                        self.needs_fit = true;
                    }
                    if ui
                        .button("Focus Detector")
                        .on_hover_text("Move (or add) Detector exactly to computed Best Focus")
                        .clicked()
                    {
                        self.snap_detector_to_best_focus();
                    }
                    if ui
                        .button("Copy Report")
                        .on_hover_text("Copy precision scientific report to clipboard")
                        .clicked()
                    {
                        let rep = format_scientific_report(&self.scene, &self.analysis);
                        ctx.copy_text(rep);
                        self.status_msg = Some("Copied scientific report to clipboard.".into());
                    }
                    if ui
                        .button("CSV")
                        .on_hover_text("Copy detector hit table as CSV to clipboard")
                        .clicked()
                    {
                        let csv = export_detector_csv(&self.trace);
                        ctx.copy_text(csv);
                        self.status_msg = Some(format!(
                            "Copied {} detector hit rows as CSV to clipboard.",
                            self.trace.detector_hits.len()
                        ));
                    }
                    if ui.button("Scene JSON").clicked() {
                        self.json_buffer =
                            serde_json::to_string_pretty(&self.scene).unwrap_or_default();
                        self.show_json_modal = true;
                    }
                });
            });

        // Bottom status bar
        egui::TopBottomPanel::bottom("status_bar")
            .exact_height(24.0)
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    let msg = self
                        .status_msg
                        .as_deref()
                        .unwrap_or(&self.scene.description);
                    ui.label(
                        RichText::new(msg)
                            .size(11.0)
                            .color(Color32::from_rgb(160, 178, 200)),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let trunc = if self.analysis.truncated {
                            " [CAPPED]"
                        } else {
                            ""
                        };
                        ui.label(
                            RichText::new(format!(
                                "Segments: {}{} | Ambient: {} | Drag: Move/Pan | Wheel: Zoom | Dbl-Click: Fit",
                                self.analysis.segment_count,
                                trunc,
                                self.scene.settings.ambient.name()
                            ))
                            .monospace()
                            .size(10.5)
                            .color(Color32::from_rgb(130, 145, 165)),
                        );
                    });
                });
            });

        // Left panel: Add palette + Scene hierarchy + Simulation settings
        egui::SidePanel::left("left_panel")
            .default_width(222.0)
            .resizable(true)
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    self.ui_left_panel(ui);
                });
            });

        // Right panel: Selected Inspector + Scientific Analysis
        egui::SidePanel::right("right_panel")
            .default_width(335.0)
            .resizable(true)
            .show(ctx, |ui| {
                self.ui_right_panel(ui);
            });

        // Center optical bench canvas
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ctx, |ui| {
                if self.needs_fit {
                    let rect = ui.max_rect();
                    self.view.fit_scene(&self.scene, &self.analysis, rect);
                    self.needs_fit = false;
                }
                if draw_optical_canvas(
                    ui,
                    &mut self.scene,
                    &self.trace,
                    &self.analysis,
                    &mut self.view,
                    &mut self.selected,
                    &mut self.interaction,
                ) {
                    self.dirty = true;
                }
            });

        // About modal showcasing the LightLab logo & physics engine specs
        if self.show_about_modal {
            let mut open = true;
            egui::Window::new("About LightLab")
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .default_width(380.0)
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
                                    .size(18.0)
                                    .color(Color32::from_rgb(130, 215, 255)),
                            );
                            ui.label("Precision 2D Scientific Optics Simulator");
                            ui.label(
                                RichText::new("by PolyChroms · MIT License")
                                    .size(11.0)
                                    .color(Color32::from_rgb(150, 168, 190)),
                            );
                        });
                    });
                    ui.separator();
                    ui.label("• Exact Sellmeier / Ciddor dispersion (N-BK7, N-SF11, N-F2, SiO2, CaF2)");
                    ui.label("• Double-precision (f64) conic surfaces, thick lenses & doublets");
                    ui.label("• Vector Snell refraction, TIR & polarized Fresnel Rs / Rp");
                    ui.label("• Cascaded 2×2 ABCD paraxial solver, Wavefront OPD & Strehl");
                    ui.add_space(4.0);
                    ui.hyperlink_to("GitHub: polychroms/lightlab", "https://github.com/polychroms/lightlab");
                });
            if !open {
                self.show_about_modal = false;
            }
        }

        // Scene JSON save/load modal
        if self.show_json_modal {
            egui::Window::new("Scene JSON (Save / Load)")
                .collapsible(false)
                .default_size([520.0, 420.0])
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        if ui.button("Copy JSON").clicked() {
                            ctx.copy_text(self.json_buffer.clone());
                            self.status_msg = Some("Copied scene JSON to clipboard.".into());
                        }
                        if ui.button("Apply / Load JSON").clicked() {
                            match serde_json::from_str::<Scene>(&self.json_buffer) {
                                Ok(loaded) => {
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

impl LightLabApp {
    fn ui_left_panel(&mut self, ui: &mut egui::Ui) {
        ui.heading(RichText::new("Add Optical Component").size(13.0));
        ui.add_space(3.0);

        egui::Grid::new("add_grid")
            .num_columns(2)
            .spacing([4.0, 4.0])
            .show(ui, |ui| {
                let w = ((ui.available_width() - 6.0) * 0.5).max(75.0);
                if ui.add_sized([w, 24.0], egui::Button::new("+ Beam")).clicked() {
                    self.add_source(
                        "Collimated Beam",
                        SourceKind::Collimated {
                            beam_width: 30.0,
                            ray_count: 11,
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
                        45.0,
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

        ui.separator();
        ui.heading(RichText::new("Light Sources").size(13.0));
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
            self.scene.sources.retain(|s| s.id != id);
            if self.selected == Some(SelectedItem::Source(id)) {
                self.selected = None;
            }
            self.dirty = true;
        }

        ui.separator();
        ui.heading(RichText::new("Optical Elements").size(13.0));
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
            self.scene.elements.retain(|e| e.id != id);
            if self.selected == Some(SelectedItem::Element(id)) {
                self.selected = None;
            }
            self.dirty = true;
        }

        ui.separator();
        egui::CollapsingHeader::new("Bench Settings")
            .default_open(false)
            .show(ui, |ui| {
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
                        .add(
                            egui::DragValue::new(&mut self.scene.settings.max_bounces)
                                .range(1..=64),
                        )
                        .changed()
                    {
                        self.dirty = true;
                    }
                });
                ui.horizontal(|ui| {
                    ui.label("Max Ray mm:");
                    if ui
                        .add(
                            egui::DragValue::new(&mut self.scene.settings.max_ray_length_mm)
                                .range(50.0..=3000.0)
                                .speed(5.0),
                        )
                        .changed()
                    {
                        self.dirty = true;
                    }
                });
            });
    }

    fn ui_right_panel(&mut self, ui: &mut egui::Ui) {
        egui::ScrollArea::vertical().show(ui, |ui| {
            // 1. Selected Item Inspector
            ui.heading(RichText::new("Inspector").size(13.5));
            ui.add_space(2.0);
            match self.selected {
                Some(SelectedItem::Source(id)) => self.ui_source_inspector(ui, id),
                Some(SelectedItem::Element(id)) => self.ui_element_inspector(ui, id),
                None => {
                    ui.label(
                        RichText::new("Click any optical element or light source on the bench to edit exact parameters.")
                            .color(Color32::from_rgb(135, 148, 165))
                            .size(11.5),
                    );
                }
            }

            ui.add_space(6.0);
            ui.separator();

            // 2. Scientific Analysis Tabs
            ui.horizontal(|ui| {
                ui.selectable_value(
                    &mut self.analysis_tab,
                    AnalysisTab::ParaxialFocus,
                    "Paraxial & Focus",
                );
                ui.selectable_value(&mut self.analysis_tab, AnalysisTab::Plots, "Plots");
                ui.selectable_value(&mut self.analysis_tab, AnalysisTab::Detector, "Detector");
            });
            ui.separator();

            match self.analysis_tab {
                AnalysisTab::ParaxialFocus => self.ui_paraxial_focus_tab(ui),
                AnalysisTab::Plots => self.ui_plots_tab(ui),
                AnalysisTab::Detector => self.ui_detector_tab(ui),
            }
        });
    }

    fn ui_source_inspector(&mut self, ui: &mut egui::Ui, id: u64) {
        let Some(src) = self.scene.sources.iter_mut().find(|s| s.id == id) else {
            return;
        };
        let mut changed = false;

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

        // Spectrum mode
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

        // Polarization
        ui.horizontal(|ui| {
            ui.label("Polarization:");
            egui::ComboBox::from_id_salt("pol_mode")
                .selected_text(src.polarization.label())
                .show_ui(ui, |ui| {
                    for mode in [
                        PolarizationMode::Unpolarized,
                        PolarizationMode::SPolarized,
                        PolarizationMode::PPolarized,
                    ] {
                        if ui
                            .selectable_label(src.polarization == mode, mode.label())
                            .clicked()
                        {
                            src.polarization = mode;
                            changed = true;
                        }
                    }
                });
        });

        match &mut src.kind {
            SourceKind::Collimated {
                beam_width,
                ray_count,
            } => {
                ui.horizontal(|ui| {
                    ui.label("Beam Width (mm):");
                    changed |= ui
                        .add(
                            egui::DragValue::new(beam_width)
                                .range(0.5..=250.0)
                                .speed(0.4),
                        )
                        .changed();
                });
                ui.horizontal(|ui| {
                    ui.label("Rays:");
                    changed |= ui
                        .add(egui::DragValue::new(ray_count).range(1..=101))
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
                });
                ui.horizontal(|ui| {
                    ui.label("Rays:");
                    changed |= ui
                        .add(egui::DragValue::new(ray_count).range(1..=101))
                        .changed();
                });
            }
            SourceKind::SingleRay => {}
        }

        if changed {
            self.dirty = true;
        }
    }

    fn ui_element_inspector(&mut self, ui: &mut egui::Ui, id: u64) {
        let ambient = self.scene.settings.ambient;
        let primary_lam = self.analysis.primary_lambda_nm;
        let Some(el) = self.scene.elements.iter_mut().find(|e| e.id == id) else {
            return;
        };
        let mut changed = false;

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
        ui.horizontal(|ui| {
            ui.label("Rotation (°):");
            changed |= ui
                .add(
                    egui::DragValue::new(&mut el.angle_deg)
                        .speed(0.2)
                        .fixed_decimals(3),
                )
                .changed();
            if ui.small_button("0°").clicked() {
                el.angle_deg = 0.0;
                changed = true;
            }
            if ui.small_button("45°").clicked() {
                el.angle_deg = 45.0;
                changed = true;
            }
        });

        match &mut el.kind {
            ElementKind::Mirror {
                radius,
                conic,
                half_height,
                reflectivity,
            } => {
                changed |= radius_editor(ui, "Radius R (mm)", radius, "mirror_r");
                ui.horizontal(|ui| {
                    ui.label("Conic K:");
                    changed |= ui
                        .add(
                            egui::DragValue::new(conic)
                                .range(-10.0..=5.0)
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
                    ui.label("Semi-Ap (mm):");
                    changed |= ui
                        .add(
                            egui::DragValue::new(half_height)
                                .range(1.0..=200.0)
                                .speed(0.4),
                        )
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
            } => {
                changed |= radius_editor(ui, "Front R1 (mm)", r1, "lens_r1");
                changed |= radius_editor(ui, "Back R2 (mm)", r2, "lens_r2");
                ui.horizontal(|ui| {
                    ui.label("Conic K1:");
                    changed |= ui
                        .add(egui::DragValue::new(k1).range(-8.0..=4.0).speed(0.02))
                        .changed();
                    ui.label("K2:");
                    changed |= ui
                        .add(egui::DragValue::new(k2).range(-8.0..=4.0).speed(0.02))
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
                changed |= material_picker(ui, "Glass", material, "lens_mat");
                changed |= coating_picker(ui, coating, "lens_coat");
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
                        .add(egui::DragValue::new(half_height).range(2.0..=150.0).speed(0.4))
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
                });
                ui.horizontal(|ui| {
                    ui.label("Outer Semi-H:");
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
                });
                ui.horizontal(|ui| {
                    ui.label("Max Order ±m:");
                    changed |= ui
                        .add(egui::DragValue::new(max_order).range(0..=4))
                        .changed();
                    ui.label("Semi-H:");
                    changed |= ui
                        .add(egui::DragValue::new(half_height).range(2.0..=120.0).speed(0.4))
                        .changed();
                });
                ui.horizontal(|ui| {
                    ui.label("Mode:");
                    changed |= ui
                        .radio_value(mode, GratingMode::Transmission, "Transmission")
                        .changed();
                    changed |= ui
                        .radio_value(mode, GratingMode::Reflection, "Reflection")
                        .changed();
                });
            }

            ElementKind::Detector { half_height } => {
                ui.horizontal(|ui| {
                    ui.label("Sensor Semi-Height (mm):");
                    changed |= ui
                        .add(
                            egui::DragValue::new(half_height)
                                .range(1.0..=250.0)
                                .speed(0.5),
                        )
                        .changed();
                });
            }
        }

        // Exact Element Optical Specs card (Sellmeier indices, Brewster/TIR, single-element Lensmaker EFL/BFL/LCA)
        ui.add_space(4.0);
        let el_snapshot = el.clone();
        draw_element_specs_card(ui, &el_snapshot, ambient, primary_lam);

        if changed {
            self.dirty = true;
        }
    }

    fn ui_paraxial_focus_tab(&self, ui: &mut egui::Ui) {
        if let Some(p) = &self.analysis.paraxial {
            egui::Frame::group(ui.style())
                .fill(Color32::from_rgb(15, 20, 28))
                .show(ui, |ui| {
                    ui.label(
                        RichText::new(format!(
                            "Paraxial ABCD Matrix (λ = {:.2} nm, {} el.)",
                            p.lambda_nm, p.element_count
                        ))
                        .strong()
                        .color(Color32::from_rgb(130, 195, 255)),
                    );
                    ui.label(
                        RichText::new(format!(
                            "[ {:+.6}   {:+.5} mm   ]\n[ {:+.6}   {:+.6}      ]   det = {:.9}",
                            p.abcd.a,
                            p.abcd.b,
                            p.abcd.c,
                            p.abcd.d,
                            p.abcd.det()
                        ))
                        .monospace()
                        .size(11.0),
                    );
                    ui.add_space(3.0);
                    egui::Grid::new("paraxial_kv")
                        .num_columns(2)
                        .spacing([12.0, 2.0])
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
                                kv_row(
                                    ui,
                                    "Afocal Angular Mag (D)",
                                    &format!("{:+.4}×", mag),
                                );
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
                });
        } else {
            ui.label(
                RichText::new("No on-axis lens/doublet/curved mirror for ABCD matrix.")
                    .color(Color32::from_rgb(130, 145, 165))
                    .size(11.5),
            );
        }

        ui.add_space(6.0);

        if let Some(f) = &self.analysis.focus {
            egui::Frame::group(ui.style())
                .fill(Color32::from_rgb(15, 20, 28))
                .show(ui, |ui| {
                    ui.label(
                        RichText::new(format!(
                            "Exact Ray-Traced Focus & Wavefront ({} rays)",
                            f.ray_count
                        ))
                        .strong()
                        .color(Color32::from_rgb(255, 205, 85)),
                    );
                    egui::Grid::new("focus_kv")
                        .num_columns(2)
                        .spacing([12.0, 2.0])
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
                                let tag = if f.diffraction_limited.unwrap_or(false) {
                                    " [Diffraction-Limited]"
                                } else {
                                    " [Aberration-Limited]"
                                };
                                kv_row(
                                    ui,
                                    "Airy Disk Radius (1.22λf/#)",
                                    &format!("{:.3} μm{}", airy, tag),
                                );
                            }
                            if let Some(lsa) = f.lsa_mm {
                                kv_row(ui, "Longitudinal Spherical (LSA)", &format!("{:+.4} mm", lsa));
                            }
                            if let Some(tsa) = f.tsa_um {
                                kv_row(ui, "Transverse Spherical (TSA)", &format!("{:.2} μm", tsa));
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
                            if let Some(strehl) = f.strehl_ratio {
                                kv_row(ui, "Maréchal Strehl Ratio", &format!("{:.4}", strehl));
                            }
                        });
                });
        } else {
            ui.label(
                RichText::new("No converging image bundle detected (beam may be collimated/afocal or single-ray).")
                    .color(Color32::from_rgb(130, 145, 165))
                    .size(11.5),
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

    fn ui_detector_tab(&self, ui: &mut egui::Ui) {
        let Some(det) = &self.analysis.detector else {
            ui.label(
                RichText::new("No active Detector in scene. Click '+ Detector' or 'Focus Detector' to measure irradiance, OPL, and polarization.")
                    .color(Color32::from_rgb(135, 148, 165))
                    .size(11.5),
            );
            return;
        };

        egui::Frame::group(ui.style())
            .fill(Color32::from_rgb(15, 20, 28))
            .show(ui, |ui| {
                ui.label(
                    RichText::new(format!("Sensor: {}", det.detector_name))
                        .strong()
                        .color(Color32::from_rgb(90, 225, 145)),
                );
                egui::Grid::new("det_kv")
                    .num_columns(2)
                    .spacing([12.0, 2.0])
                    .show(ui, |ui| {
                        kv_row(ui, "Ray Hits", &format!("{}", det.hit_count));
                        kv_row(
                            ui,
                            "Incident Power",
                            &format!("{:.4} mW ({:.2}%)", det.total_power_mw, det.throughput_pct),
                        );
                        kv_row(
                            ui,
                            "Polarization (s / p)",
                            &format!(
                                "{:.3} / {:.3} mW (DoP {:.3})",
                                det.power_s_mw, det.power_p_mw, det.dop
                            ),
                        );
                        kv_row(ui, "Centroid y", &format!("{:+.5} mm", det.centroid_y_mm));
                        kv_row(ui, "RMS Spot Radius", &format!("{:.3} μm", det.rms_spot_radius_um));
                        kv_row(ui, "GEO Spot Radius", &format!("{:.3} μm", det.geo_spot_radius_um));
                        kv_row(ui, "Mean Incidence", &format!("{:.3}°", det.mean_angle_deg));
                        kv_row(
                            ui,
                            "OPL Range",
                            &format!("[{:.4}, {:.4}] mm", det.opl_min_mm, det.opl_max_mm),
                        );
                        kv_row(ui, "OPL Spread (ΔOPL)", &format!("{:.3} μm", det.opl_spread_um));
                    });
            });

        ui.add_space(6.0);
        draw_detector_irradiance(ui, det);

        // Compact sample table of first 12 hits on this detector
        let det_hits: Vec<_> = self
            .trace
            .detector_hits
            .iter()
            .filter(|h| h.detector_id == det.detector_id)
            .take(12)
            .collect();
        if !det_hits.is_empty() {
            ui.add_space(6.0);
            ui.label(RichText::new("Sample Hits (copy full table with 'CSV')").size(11.0).strong());
            egui::Grid::new("det_hits_tbl")
                .striped(true)
                .spacing([8.0, 2.0])
                .show(ui, |ui| {
                    ui.label(RichText::new("λ nm").monospace().size(10.0));
                    ui.label(RichText::new("y mm").monospace().size(10.0));
                    ui.label(RichText::new("P mW").monospace().size(10.0));
                    ui.label(RichText::new("OPL mm").monospace().size(10.0));
                    ui.end_row();
                    for h in det_hits {
                        ui.label(RichText::new(format!("{:.1}", h.lambda_nm)).monospace().size(10.0));
                        ui.label(RichText::new(format!("{:+.4}", h.local_y)).monospace().size(10.0));
                        ui.label(
                            RichText::new(format!("{:.4}", h.total_power_mw()))
                                .monospace()
                                .size(10.0),
                        );
                        ui.label(RichText::new(format!("{:.4}", h.opl_mm)).monospace().size(10.0));
                        ui.end_row();
                    }
                });
        }
    }
}

fn draw_element_specs_card(
    ui: &mut egui::Ui,
    el: &OpticalElement,
    ambient: Material,
    lambda_nm: f64,
) {
    let n0 = ambient.refractive_index(lambda_nm);
    egui::Frame::group(ui.style())
        .fill(Color32::from_rgb(13, 18, 25))
        .show(ui, |ui| {
            ui.label(
                RichText::new(format!("{} — Exact Physics Specs", el.kind_name()))
                    .size(11.0)
                    .strong()
                    .color(Color32::from_rgb(155, 200, 235)),
            );

            if let Some(p) = element_paraxial(el, ambient, lambda_nm) {
                if let Some(efl) = p.efl_mm {
                    ui.label(
                        RichText::new(format!(
                            "EFL: {:.4} mm | BFL: {:.4} mm | FFL: {:.4} mm",
                            efl,
                            p.bfl_mm.unwrap_or(0.0),
                            p.ffl_mm.unwrap_or(0.0)
                        ))
                        .monospace()
                        .size(10.5),
                    );
                }
                if let Some(lca) = p.paraxial_lca_fc_mm {
                    ui.label(
                        RichText::new(format!("Element LCA (C−F): {:+.4} mm", lca))
                            .monospace()
                            .size(10.5),
                    );
                }
            }

            let show_glass = |ui: &mut egui::Ui, label: &str, mat: Material| {
                let n_cur = mat.refractive_index(lambda_nm);
                let vd = mat
                    .abbe_vd()
                    .map(|v| format!("{:.2}", v))
                    .unwrap_or_else(|| "∞".into());
                let th_b = brewster_angle_rad(n0, n_cur).to_degrees();
                let th_c = critical_angle_rad(n_cur, n0)
                    .map(|r| format!("{:.3}°", r.to_degrees()))
                    .unwrap_or_else(|| "—".into());
                ui.label(
                    RichText::new(format!(
                        "{}: n({:.0}nm)={:.5}, n_d={:.5}, V_d={}",
                        label, lambda_nm, n_cur, mat.nd(), vd
                    ))
                    .monospace()
                    .size(10.0),
                );
                ui.label(
                    RichText::new(format!("Brewster θ_B={:.3}° | Critical θ_c={}", th_b, th_c))
                        .monospace()
                        .size(10.0)
                        .color(Color32::from_rgb(150, 170, 195)),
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
                    let half_a = (apex_deg * 0.5).to_radians();
                    let arg = n * half_a.sin();
                    if arg < 1.0 {
                        let delta_min = (2.0 * arg.asin() - apex_deg.to_radians()).to_degrees();
                        ui.label(
                            RichText::new(format!(
                                "Min Deviation δ_min({:.0}nm) = {:.4}°",
                                lambda_nm, delta_min
                            ))
                            .monospace()
                            .size(10.5)
                            .color(Color32::from_rgb(255, 205, 110)),
                        );
                    } else {
                        ui.label(
                            RichText::new("No symmetric transmission (TIR exceeds apex)")
                                .monospace()
                                .size(10.0),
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
                        RichText::new(format!(
                            "Pitch d = {:.4} μm | m=+1 (normal inc.) = {}",
                            pitch_um, th1
                        ))
                        .monospace()
                        .size(10.5),
                    );
                }
                _ => {}
            }
        });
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

fn material_picker(
    ui: &mut egui::Ui,
    label: &str,
    mat: &mut Material,
    id_salt: &str,
) -> bool {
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
                    .selectable_label(matches!(coating, Coating::Uncoated), "Uncoated (Exact Fresnel)")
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
    ui.label(
        RichText::new(k)
            .size(11.0)
            .color(Color32::from_rgb(165, 180, 200)),
    );
    ui.label(
        RichText::new(v)
            .monospace()
            .size(11.0)
            .color(Color32::from_rgb(232, 240, 250)),
    );
    ui.end_row();
}

fn configure_dark_theme(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.window_fill = Color32::from_rgb(18, 23, 31);
    visuals.panel_fill = Color32::from_rgb(16, 21, 29);
    visuals.extreme_bg_color = Color32::from_rgb(10, 14, 20);
    visuals.widgets.noninteractive.bg_fill = Color32::from_rgb(22, 28, 38);
    visuals.widgets.inactive.bg_fill = Color32::from_rgb(28, 36, 48);
    visuals.widgets.hovered.bg_fill = Color32::from_rgb(38, 50, 66);
    visuals.widgets.active.bg_fill = Color32::from_rgb(46, 66, 92);
    visuals.selection.bg_fill = Color32::from_rgb(42, 92, 145);
    ctx.set_visuals(visuals);
}

fn load_logo_texture(ctx: &egui::Context) -> Option<TextureHandle> {
    let bytes = include_bytes!("../../assets/lightlab.png");
    let img = image::load_from_memory(bytes).ok()?.to_rgba8();
    let size = [img.width() as usize, img.height() as usize];
    let color_image = ColorImage::from_rgba_unmultiplied(size, img.as_raw());
    Some(ctx.load_texture("lightlab_logo", color_image, TextureOptions::LINEAR))
}
