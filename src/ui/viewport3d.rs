use std::time::Instant;

use eframe::egui::{
    self, Color32, ColorImage, Pos2, Rect, RichText, Stroke, TextureHandle, TextureOptions,
    Vec2 as EguiVec2,
};

use crate::optics::elements::{ElementKind, Scene};
use crate::optics::tracer3d::{Analysis3D, PupilPattern3D, Trace3DConfig, TraceResult3D};
use crate::optics::{wavelength_to_rgb, Vec3};
use crate::render3d::{
    accumulate_raytrace_pass, resolve_hdr_to_rgba, sample_element_wireframe_3d, Camera3D,
    CameraPreset3D, Picked3D, RaytraceWorld3D, Render3DSettings, StudioBackdrop,
};
use crate::ui::canvas::SelectedItem;
use crate::ui::theme::{
    draw_glass_panel, ACCENT_AMBER, ACCENT_CYAN, ACCENT_EMERALD, ACCENT_ROSE, ACCENT_VIOLET,
    BG_CANVAS, BORDER_GLASS, TEXT_MUTED, TEXT_PRIMARY, TEXT_SECONDARY,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct RenderKey3D {
    scene_rev: u64,
    w: u32,
    h: u32,
    yaw_bits: u64,
    pitch_bits: u64,
    dist_bits: u64,
    tx_bits: u64,
    ty_bits: u64,
    tz_bits: u64,
    flags: u32,
    bright_bits: u32,
    dof_bits: u32,
    hq: bool,
}

impl RenderKey3D {
    fn from_state(
        scene_rev: u64,
        w: u32,
        h: u32,
        cam: &Camera3D,
        settings: &Render3DSettings,
        hq: bool,
    ) -> Self {
        let mut flags = (settings.backdrop as u32) & 0x7;
        if settings.show_bench_table {
            flags |= 1 << 3;
        }
        if settings.show_emitters {
            flags |= 1 << 4;
        }
        if settings.chromatic_glass {
            flags |= 1 << 5;
        }
        if settings.spectral_rt {
            flags |= 1 << 6;
        }
        if settings.caustics_enabled {
            flags |= 1 << 7;
        }
        if settings.gobo_shadow {
            flags |= 1 << 8;
        }
        if settings.show_beams {
            flags |= 1 << 9;
        }
        flags |= (settings.max_camera_bounces & 0xF) << 12;
        Self {
            scene_rev,
            w,
            h,
            yaw_bits: cam.yaw_rad.to_bits(),
            pitch_bits: cam.pitch_rad.to_bits(),
            dist_bits: cam.distance.to_bits(),
            tx_bits: cam.target.x.to_bits(),
            ty_bits: cam.target.y.to_bits(),
            tz_bits: cam.target.z.to_bits(),
            flags,
            bright_bits: settings.beam_brightness.to_bits(),
            dof_bits: settings.dof_aperture_mm.to_bits(),
            hq,
        }
    }
}

pub struct Viewport3DState {
    pub camera: Camera3D,
    pub render_settings: Render3DSettings,
    pub trace_cfg: Trace3DConfig,
    pub needs_fit: bool,
    pub show_rt_studio: bool,
    texture: Option<TextureHandle>,
    accum_hdr: Vec<[f32; 3]>,
    accum_samples: u32,
    last_key: Option<RenderKey3D>,
    last_post_key: (u32, u32),
    last_render_ms: f32,
    last_dims: (u32, u32),
    last_was_hq: bool,
    is_interacting: bool,
}

impl Default for Viewport3DState {
    fn default() -> Self {
        Self {
            camera: Camera3D::default(),
            render_settings: Render3DSettings::default(),
            trace_cfg: Trace3DConfig::default(),
            needs_fit: true,
            show_rt_studio: true,
            texture: None,
            accum_hdr: Vec::new(),
            accum_samples: 0,
            last_key: None,
            last_post_key: (0, 0),
            last_render_ms: 0.0,
            last_dims: (0, 0),
            last_was_hq: false,
            is_interacting: false,
        }
    }
}

pub struct Viewport3DOutcome {
    pub trace_cfg_changed: bool,
    pub world_rebuild_needed: bool,
}

/// Draw the interactive Real-Raytraced 3D Optical Studio Viewport with Progressive Spectral Path Tracing & Caustics.
#[allow(clippy::too_many_arguments)]
pub fn draw_viewport_3d(
    ui: &mut egui::Ui,
    scene: &Scene,
    trace3d: &TraceResult3D,
    analysis3d: &Analysis3D,
    world3d: &RaytraceWorld3D,
    scene_rev: u64,
    state: &mut Viewport3DState,
    selected: &mut Option<SelectedItem>,
) -> Viewport3DOutcome {
    let mut outcome = Viewport3DOutcome {
        trace_cfg_changed: false,
        world_rebuild_needed: false,
    };

    if state.needs_fit {
        if state.render_settings.backdrop == StudioBackdrop::BrightStudio
            && state.render_settings.gobo_shadow
        {
            state.camera.fit_studio_hero(scene);
        } else {
            state.camera.fit_scene(scene);
        }
        state.needs_fit = false;
    }

    let avail = ui.available_size();
    let (rect, response) = ui.allocate_exact_size(avail, egui::Sense::click_and_drag());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 0.0, BG_CANVAS);

    let aspect = (rect.width().max(1.0) / rect.height().max(1.0)) as f64;
    let mut interacted_now = false;

    // Smooth scroll zoom
    if response.hovered() {
        let scroll_y = ui.input(|i| i.smooth_scroll_delta.y);
        if scroll_y.abs() > 0.01 {
            state.camera.zoom(scroll_y as f64);
            interacted_now = true;
        }
    }

    // Left-drag: 360° Orbit | Right/Middle-drag or Shift+Left-drag: Pan
    let shift = ui.input(|i| i.modifiers.shift);
    if response.dragged_by(egui::PointerButton::Secondary)
        || response.dragged_by(egui::PointerButton::Middle)
        || (shift && response.dragged_by(egui::PointerButton::Primary))
    {
        let d = response.drag_delta();
        if d.length_sq() > 0.0 {
            state
                .camera
                .pan(d.x as f64, d.y as f64, rect.height() as f64);
            interacted_now = true;
        }
    } else if response.dragged_by(egui::PointerButton::Primary) {
        let d = response.drag_delta();
        if d.length_sq() > 0.0 {
            state.camera.orbit(d.x as f64, d.y as f64);
            interacted_now = true;
        }
    }

    // 3D Raycast click-to-select optical element or light source
    if response.clicked_by(egui::PointerButton::Primary) {
        if let Some(pos) = response.interact_pointer_pos() {
            let u = ((pos.x - rect.min.x) / rect.width().max(1.0)) as f64;
            let v = ((pos.y - rect.min.y) / rect.height().max(1.0)) as f64;
            if let Some(picked) = world3d.pick(&state.camera, u, v, aspect) {
                *selected = Some(match picked {
                    Picked3D::Source(id) => SelectedItem::Source(id),
                    Picked3D::Element(id) => SelectedItem::Element(id),
                });
            }
        }
    }

    let still_dragging = response.dragged();
    let want_hq = !interacted_now && !still_dragging;

    if !state.render_settings.wireframe_only {
        // Progressive spectral path tracing: fast 1-spp Draft while orbiting -> progressive HQ accumulation on release!
        let max_w = if want_hq { 960.0_f32 } else { 360.0_f32 };
        let scale = if want_hq {
            (max_w / rect.width().max(64.0)).min(1.0)
        } else {
            (max_w / rect.width().max(64.0)).min(0.40)
        };
        let rw = ((rect.width() * scale).round() as u32).clamp(96, 1280);
        let rh = ((rect.height() * scale).round() as u32).clamp(64, 900);

        let key = RenderKey3D::from_state(
            scene_rev,
            rw,
            rh,
            &state.camera,
            &state.render_settings,
            want_hq,
        );
        let post_key = (
            state.render_settings.bloom_strength.to_bits(),
            state.render_settings.exposure.to_bits(),
        );
        let target_spp = if want_hq {
            state.render_settings.target_spp.clamp(1, 256)
        } else {
            1
        };

        let key_changed = state.last_key != Some(key);
        let need_more_spp = want_hq && state.accum_samples < target_spp;
        let post_changed = state.last_post_key != post_key;

        if key_changed {
            state.accum_hdr.resize((rw as usize) * (rh as usize), [0.0; 3]);
            state.accum_samples = 0;
            state.last_key = Some(key);
        }

        if key_changed || need_more_spp {
            let t0 = Instant::now();
            accumulate_raytrace_pass(
                world3d,
                &state.camera,
                &state.render_settings,
                rw,
                rh,
                state.accum_samples,
                want_hq,
                &mut state.accum_hdr,
            );
            state.accum_samples += 1;
            state.last_render_ms = t0.elapsed().as_secs_f32() * 1000.0;
            state.last_dims = (rw, rh);
            state.last_was_hq = want_hq;

            let rgba = resolve_hdr_to_rgba(
                &state.accum_hdr,
                rw,
                rh,
                state.accum_samples,
                &state.render_settings,
            );
            state.last_post_key = post_key;
            let img = ColorImage::from_rgba_unmultiplied([rw as usize, rh as usize], &rgba);
            match &mut state.texture {
                Some(tex) => tex.set(img, TextureOptions::LINEAR),
                None => {
                    state.texture = Some(ui.ctx().load_texture(
                        "lightlab_3d_raytrace",
                        img,
                        TextureOptions::LINEAR,
                    ));
                }
            }
        } else if post_changed && state.accum_samples > 0 {
            let rgba = resolve_hdr_to_rgba(
                &state.accum_hdr,
                rw,
                rh,
                state.accum_samples,
                &state.render_settings,
            );
            state.last_post_key = post_key;
            let img = ColorImage::from_rgba_unmultiplied([rw as usize, rh as usize], &rgba);
            if let Some(tex) = &mut state.texture {
                tex.set(img, TextureOptions::LINEAR);
            }
        }

        if let Some(tex) = &state.texture {
            painter.image(
                tex.id(),
                rect,
                Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                Color32::WHITE,
            );
        }

        // Continue accumulating progressive spectral path-tracing samples until target_spp is reached!
        if !want_hq {
            state.is_interacting = true;
        } else if state.is_interacting || state.accum_samples < target_spp {
            state.is_interacting = false;
            ui.ctx().request_repaint();
        }
    }

    // Optional 3D Wireframe CAD mode / Overlay + Selected Highlight + 3D Best Focus marker
    if state.render_settings.wireframe_only || state.render_settings.wireframe_overlay {
        draw_wireframe_3d(
            &painter,
            rect,
            scene,
            trace3d,
            &state.camera,
            *selected,
            state.render_settings.wireframe_only,
        );
    } else if let Some(sel) = *selected {
        if state.render_settings.backdrop != StudioBackdrop::BrightStudio {
            draw_selected_3d_highlight(&painter, rect, scene, &state.camera, sel);
        }
    }

    // 3D Best Focus crosshair marker (hidden in clean photo studio mode unless wireframe overlay on)
    if state.render_settings.backdrop != StudioBackdrop::BrightStudio
        || state.render_settings.wireframe_overlay
    {
        if let Some(f) = &analysis3d.focus {
            if f.marginal_na > 0.02 {
                if let Some((u, v, _)) = state.camera.project_to_uv(f.best_focus_pos, aspect) {
                    if (0.0..=1.0).contains(&u) && (0.0..=1.0).contains(&v) {
                        let p = Pos2::new(
                            rect.min.x + u as f32 * rect.width(),
                            rect.min.y + v as f32 * rect.height(),
                        );
                        painter.circle_stroke(p, 5.5, Stroke::new(1.3_f32, ACCENT_AMBER));
                        painter.line_segment(
                            [Pos2::new(p.x - 8.0, p.y), Pos2::new(p.x + 8.0, p.y)],
                            Stroke::new(1.0_f32, ACCENT_AMBER),
                        );
                        painter.line_segment(
                            [Pos2::new(p.x, p.y - 8.0), Pos2::new(p.x, p.y + 8.0)],
                            Stroke::new(1.0_f32, ACCENT_AMBER),
                        );
                    }
                }
            }
        }
    }

    // 3D Orientation Axis Triad (bottom-right)
    draw_axis_triad_3d(&painter, rect, &state.camera);

    // Floating Obsidian Glass 3D Telemetry HUD (top-right)
    draw_3d_telemetry_hud(&painter, rect, analysis3d, world3d, state);

    // Floating Obsidian Glass 3D RT Studio Controls HUD (top-left)
    egui::Area::new(egui::Id::new("hud_3d_controls"))
        .fixed_pos(Pos2::new(rect.min.x + 12.0, rect.min.y + 12.0))
        .show(ui.ctx(), |ui| {
            egui::Frame::NONE
                .fill(Color32::from_rgba_unmultiplied(12, 17, 27, 228))
                .stroke(Stroke::new(1.0_f32, Color32::from_rgb(52, 68, 96)))
                .corner_radius(egui::CornerRadius::same(8))
                .inner_margin(egui::Margin::symmetric(8, 6))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.selectable_value(
                            &mut state.render_settings.wireframe_only,
                            false,
                            "✦ Path-Traced",
                        )
                        .on_hover_text("Progressive continuous-spectrum path tracer + photon-mapped caustics");
                        ui.selectable_value(
                            &mut state.render_settings.wireframe_only,
                            true,
                            "◇ Wire",
                        );
                        ui.separator();
                        for (preset, lbl) in [
                            (CameraPreset3D::Isometric, "Iso"),
                            (CameraPreset3D::StudioHero, "Hero"),
                            (CameraPreset3D::TopDown, "Top"),
                            (CameraPreset3D::SideXZ, "Side"),
                        ] {
                            if ui.small_button(lbl).clicked() {
                                if preset == CameraPreset3D::StudioHero {
                                    state.camera.fit_studio_hero(scene);
                                } else {
                                    state.camera.set_preset(preset);
                                    state.camera.fit_scene(scene);
                                }
                            }
                        }
                        if ui.small_button("Fit").on_hover_text("Reframe [F]").clicked() {
                            state.needs_fit = true;
                        }
                        ui.separator();
                        let toggle_lbl = if state.show_rt_studio { "▾ RT" } else { "▸ RT" };
                        if ui.small_button(toggle_lbl).on_hover_text("Show/hide Raytracing Studio controls").clicked() {
                            state.show_rt_studio = !state.show_rt_studio;
                        }
                    });

                    if state.show_rt_studio {
                        ui.add_space(3.0);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Studio:").size(10.5).color(TEXT_MUTED));
                            for b in [
                                StudioBackdrop::Breadboard,
                                StudioBackdrop::BrightStudio,
                                StudioBackdrop::Darkroom,
                                StudioBackdrop::Void,
                            ] {
                                let selected_b = state.render_settings.backdrop == b;
                                if ui.selectable_label(selected_b, b.label()).clicked() && !selected_b {
                                    state.render_settings.backdrop = b;
                                    if b == StudioBackdrop::BrightStudio {
                                        state.render_settings.show_emitters = false;
                                        state.render_settings.gobo_shadow = true;
                                        state.render_settings.caustics_enabled = true;
                                    } else if b == StudioBackdrop::Breadboard {
                                        state.render_settings.show_emitters = true;
                                        state.render_settings.gobo_shadow = false;
                                    }
                                    outcome.world_rebuild_needed = true;
                                }
                            }
                        });

                        ui.add_space(2.0);
                        ui.horizontal(|ui| {
                            if ui
                                .checkbox(&mut state.render_settings.caustics_enabled, "Caustics")
                                .on_hover_text("Real continuous-spectrum photon-mapped rainbow & lens caustics on tabletop")
                                .changed()
                            {
                                outcome.world_rebuild_needed = true;
                            }
                            ui.checkbox(&mut state.render_settings.spectral_rt, "Spectral RT")
                                .on_hover_text("Continuous 390–700 nm CIE wavelength dispersion through crystal glass");
                            ui.checkbox(&mut state.render_settings.gobo_shadow, "Gobo")
                                .on_hover_text("Studio split shadow flag for dramatic high-contrast rainbow photography");
                            ui.checkbox(&mut state.render_settings.show_beams, "Beams");
                            ui.checkbox(&mut state.render_settings.show_emitters, "Emitters");
                            ui.checkbox(&mut state.render_settings.wireframe_overlay, "Wire");
                        });

                        ui.add_space(2.0);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("SPP:").size(10.5).color(TEXT_MUTED));
                            for spp in [16u32, 32, 64, 128] {
                                ui.selectable_value(
                                    &mut state.render_settings.target_spp,
                                    spp,
                                    format!("{spp}"),
                                );
                            }
                            ui.separator();
                            ui.label(RichText::new("Bloom").size(10.5).color(TEXT_MUTED));
                            ui.add(
                                egui::DragValue::new(&mut state.render_settings.bloom_strength)
                                    .range(0.0..=1.2)
                                    .speed(0.02)
                                    .fixed_decimals(2),
                            );
                            ui.label(RichText::new("DoF").size(10.5).color(TEXT_MUTED));
                            ui.add(
                                egui::DragValue::new(&mut state.render_settings.dof_aperture_mm)
                                    .range(0.0..=20.0)
                                    .speed(0.1)
                                    .fixed_decimals(1)
                                    .suffix("mm"),
                            );
                            ui.label(RichText::new("EV").size(10.5).color(TEXT_MUTED));
                            ui.add(
                                egui::DragValue::new(&mut state.render_settings.exposure)
                                    .range(0.3..=3.5)
                                    .speed(0.03)
                                    .fixed_decimals(2),
                            );
                            ui.label(RichText::new("Bounces").size(10.5).color(TEXT_MUTED));
                            ui.add(
                                egui::DragValue::new(&mut state.render_settings.max_camera_bounces)
                                    .range(3..=12),
                            );
                        });

                        ui.add_space(2.0);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("3D Pupil:").size(10.5).color(TEXT_MUTED));
                            for (rings, lbl) in [(2, "19"), (3, "37"), (4, "61")] {
                                if ui
                                    .selectable_label(state.trace_cfg.pupil_rings == rings, lbl)
                                    .clicked()
                                {
                                    state.trace_cfg.pupil_rings = rings;
                                    outcome.trace_cfg_changed = true;
                                }
                            }
                            let is_hex = state.trace_cfg.pattern == PupilPattern3D::CircularHex;
                            if ui
                                .small_button(if is_hex { "Hex" } else { "Cross" })
                                .clicked()
                            {
                                state.trace_cfg.pattern = if is_hex {
                                    PupilPattern3D::CrossAxes
                                } else {
                                    PupilPattern3D::CircularHex
                                };
                                outcome.trace_cfg_changed = true;
                            }
                            ui.separator();
                            ui.label(RichText::new("Photons:").size(10.5).color(TEXT_MUTED));
                            for (cnt, lbl) in [(80_000, "80k"), (180_000, "180k"), (360_000, "360k")] {
                                if ui
                                    .selectable_label(state.render_settings.caustic_photons == cnt, lbl)
                                    .clicked()
                                {
                                    state.render_settings.caustic_photons = cnt;
                                    outcome.world_rebuild_needed = true;
                                }
                            }
                        });
                    }
                });
        });

    // Subtle 3D interaction hint (bottom-left)
    let hint_col = if state.render_settings.backdrop == StudioBackdrop::BrightStudio {
        Color32::from_rgb(70, 82, 102)
    } else {
        TEXT_MUTED
    };
    painter.text(
        Pos2::new(rect.min.x + 12.0, rect.max.y - 10.0),
        egui::Align2::LEFT_BOTTOM,
        "L-Drag: Orbit 360°  ·  R/Shift-Drag: Pan  ·  Scroll: Zoom  ·  Click: Select  ·  [3] 2D/3D  ·  [F] Fit",
        egui::FontId::proportional(10.5),
        hint_col,
    );

    outcome
}

fn draw_wireframe_3d(
    painter: &egui::Painter,
    rect: Rect,
    scene: &Scene,
    trace3d: &TraceResult3D,
    cam: &Camera3D,
    selected: Option<SelectedItem>,
    draw_rays: bool,
) {
    let aspect = (rect.width().max(1.0) / rect.height().max(1.0)) as f64;
    let project = |p: Vec3| -> Option<Pos2> {
        let (u, v, _) = cam.project_to_uv(p, aspect)?;
        Some(Pos2::new(
            rect.min.x + u as f32 * rect.width(),
            rect.min.y + v as f32 * rect.height(),
        ))
    };

    if draw_rays {
        let grid_col = Color32::from_rgba_unmultiplied(45, 62, 88, 65);
        for g in (-200..=200).step_by(25) {
            if let (Some(a), Some(b)) = (
                project(Vec3::new(g as f64, -150.0, 0.0)),
                project(Vec3::new(g as f64, 150.0, 0.0)),
            ) {
                painter.line_segment([a, b], Stroke::new(0.7_f32, grid_col));
            }
        }
        for g in (-150..=150).step_by(25) {
            if let (Some(a), Some(b)) = (
                project(Vec3::new(-200.0, g as f64, 0.0)),
                project(Vec3::new(200.0, g as f64, 0.0)),
            ) {
                painter.line_segment([a, b], Stroke::new(0.7_f32, grid_col));
            }
        }

        let max_p = trace3d
            .segments
            .iter()
            .map(|s| s.total_power_mw())
            .fold(0.0_f64, f64::max)
            .max(1e-6);
        for seg in &trace3d.segments {
            if let (Some(a), Some(b)) = (project(seg.start), project(seg.end)) {
                let [r, g, bl] = wavelength_to_rgb(seg.lambda_nm);
                let rel = (seg.total_power_mw() / max_p).sqrt().clamp(0.15, 1.0);
                let alpha = if seg.is_ghost {
                    (rel * 85.0) as u8
                } else {
                    (rel * 215.0) as u8
                };
                painter.line_segment(
                    [a, b],
                    Stroke::new(
                        if seg.is_ghost { 0.9_f32 } else { 1.4_f32 },
                        Color32::from_rgba_unmultiplied(r, g, bl, alpha),
                    ),
                );
            }
        }
    }

    for el in &scene.elements {
        if !el.enabled {
            continue;
        }
        let is_sel = selected == Some(SelectedItem::Element(el.id));
        let col = if is_sel {
            ACCENT_AMBER
        } else {
            match el.kind {
                ElementKind::ThickLens { .. }
                | ElementKind::DoubletLens { .. }
                | ElementKind::Prism { .. } => ACCENT_CYAN,
                ElementKind::Mirror { .. } => Color32::from_rgb(215, 228, 244),
                ElementKind::Detector { .. } => ACCENT_EMERALD,
                ElementKind::Grating { .. } | ElementKind::Waveplate { .. } => ACCENT_VIOLET,
                _ => TEXT_SECONDARY,
            }
        };
        let width = if is_sel { 2.0_f32 } else { 1.1_f32 };
        for poly in sample_element_wireframe_3d(scene, el) {
            let pts: Vec<Pos2> = poly.into_iter().filter_map(project).collect();
            if pts.len() >= 2 {
                painter.add(egui::Shape::line(pts, Stroke::new(width, col)));
            }
        }
    }
}

fn draw_selected_3d_highlight(
    painter: &egui::Painter,
    rect: Rect,
    scene: &Scene,
    cam: &Camera3D,
    selected: SelectedItem,
) {
    let aspect = (rect.width().max(1.0) / rect.height().max(1.0)) as f64;
    let project = |p: Vec3| -> Option<Pos2> {
        let (u, v, _) = cam.project_to_uv(p, aspect)?;
        Some(Pos2::new(
            rect.min.x + u as f32 * rect.width(),
            rect.min.y + v as f32 * rect.height(),
        ))
    };
    let col = Color32::from_rgba_unmultiplied(251, 191, 36, 175);
    match selected {
        SelectedItem::Element(id) => {
            if let Some(el) = scene.elements.iter().find(|e| e.id == id && e.enabled) {
                for poly in sample_element_wireframe_3d(scene, el) {
                    let pts: Vec<Pos2> = poly.into_iter().filter_map(project).collect();
                    if pts.len() >= 2 {
                        painter.add(egui::Shape::line(pts, Stroke::new(1.5_f32, col)));
                    }
                }
            }
        }
        SelectedItem::Source(id) => {
            if let Some(src) = scene.sources.iter().find(|s| s.id == id && s.enabled) {
                let f = scene.source_frame_3d(src);
                if let Some(p) = project(f.origin) {
                    painter.circle_stroke(p, 9.0, Stroke::new(1.7_f32, col));
                }
            }
        }
    }
}

fn draw_axis_triad_3d(painter: &egui::Painter, rect: Rect, cam: &Camera3D) {
    let (_, _, right, up) = cam.basis();
    let origin = Pos2::new(rect.max.x - 42.0, rect.max.y - 42.0);
    let len = 24.0_f32;
    painter.circle_filled(
        origin,
        30.0,
        Color32::from_rgba_unmultiplied(12, 17, 27, 210),
    );
    painter.circle_stroke(
        origin,
        30.0,
        Stroke::new(1.0_f32, Color32::from_rgb(48, 64, 92)),
    );

    for (axis, label, col) in [
        (Vec3::X, "X", ACCENT_ROSE),
        (Vec3::Y, "Y", ACCENT_EMERALD),
        (Vec3::Z, "Z", ACCENT_CYAN),
    ] {
        let sx = axis.dot(right) as f32 * len;
        let sy = -(axis.dot(up) as f32) * len;
        let end = Pos2::new(origin.x + sx, origin.y + sy);
        painter.line_segment([origin, end], Stroke::new(1.8_f32, col));
        painter.text(
            Pos2::new(origin.x + sx * 1.24, origin.y + sy * 1.24),
            egui::Align2::CENTER_CENTER,
            label,
            egui::FontId::monospace(10.0),
            col,
        );
    }
}

fn draw_3d_telemetry_hud(
    painter: &egui::Painter,
    rect: Rect,
    analysis3d: &Analysis3D,
    world3d: &RaytraceWorld3D,
    state: &Viewport3DState,
) {
    let mut lines: Vec<(String, Color32)> = Vec::new();
    let mode_tag = if state.render_settings.wireframe_only {
        "3D WIREFRAME".to_string()
    } else if state.last_was_hq {
        format!(
            "SPECTRAL PT  {}×{}  SPP {}/{} ({:.0}ms)",
            state.last_dims.0,
            state.last_dims.1,
            state.accum_samples,
            state.render_settings.target_spp,
            state.last_render_ms
        )
    } else {
        format!(
            "3D DRAFT  {}×{} ({:.1} ms)",
            state.last_dims.0, state.last_dims.1, state.last_render_ms
        )
    };
    lines.push((mode_tag, ACCENT_CYAN));
    lines.push((
        format!(
            "3D Rays: {} · Caustic Hits: {}k",
            analysis3d.segment_count,
            world3d.caustic_map.photon_hits / 1000
        ),
        TEXT_SECONDARY,
    ));
    if let Some(f) = &analysis3d.focus {
        lines.push((
            format!(
                "3D Focus: ({:.2}, {:.2}, {:.2}) mm",
                f.best_focus_pos.x, f.best_focus_pos.y, f.best_focus_pos.z
            ),
            TEXT_PRIMARY,
        ));
        lines.push((
            format!(
                "3D RMS Spot: {:.2} μm · NA {:.3}",
                f.rms_spot_radius_um, f.marginal_na
            ),
            ACCENT_AMBER,
        ));
        if let Some(s) = f.strehl_ratio {
            lines.push((format!("3D Strehl Ratio: {:.4}", s), ACCENT_EMERALD));
        }
    }
    if let Some(d) = &analysis3d.detector {
        lines.push((
            format!(
                "3D Sensor: {} hits · {:.2}% · {:.2} μm",
                d.hit_count, d.throughput_pct, d.rms_spot_radius_um
            ),
            ACCENT_EMERALD,
        ));
    }

    let box_w = 296.0_f32;
    let box_h = 14.0 + lines.len() as f32 * 16.0;
    let hud_rect = Rect::from_min_size(
        Pos2::new(rect.max.x - box_w - 12.0, rect.min.y + 12.0),
        EguiVec2::new(box_w, box_h),
    );
    draw_glass_panel(painter, hud_rect, BORDER_GLASS, 8);
    for (i, (text, col)) in lines.into_iter().enumerate() {
        painter.text(
            Pos2::new(hud_rect.min.x + 10.0, hud_rect.min.y + 8.0 + i as f32 * 16.0),
            egui::Align2::LEFT_TOP,
            text,
            egui::FontId::monospace(10.6),
            col,
        );
    }
}
