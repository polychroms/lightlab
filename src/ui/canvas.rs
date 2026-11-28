use eframe::egui::{self, Color32, Pos2, Rect, Stroke, Vec2 as EguiVec2};

use crate::optics::analysis::OpticalAnalysis;
use crate::optics::elements::{ElementKind, LightSource, OpticalElement, Scene, SourceKind};
use crate::optics::geometry::{
    conic_sag, effective_lens_half_height, prism_vertices_local, sample_conic_arc,
};
use crate::optics::tracer::TraceResult;
use crate::optics::{wavelength_to_rgb, Vec2};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectedItem {
    Source(u64),
    Element(u64),
}

#[derive(Debug, Clone, Copy)]
pub struct CanvasView {
    /// World point (mm) at the center of the canvas.
    pub center: Vec2,
    /// Pixels per millimeter.
    pub px_per_mm: f64,
    pub show_grid: bool,
    pub show_cardinal: bool,
    pub show_normals: bool,
    pub snap_grid: bool,
}

impl Default for CanvasView {
    fn default() -> Self {
        Self {
            center: Vec2::new(20.0, 0.0),
            px_per_mm: 2.8,
            show_grid: true,
            show_cardinal: true,
            show_normals: false,
            snap_grid: true,
        }
    }
}

impl CanvasView {
    pub fn world_to_screen(&self, rect: Rect, w: Vec2) -> Pos2 {
        let sx = rect.center().x + ((w.x - self.center.x) * self.px_per_mm) as f32;
        let sy = rect.center().y - ((w.y - self.center.y) * self.px_per_mm) as f32;
        Pos2::new(sx, sy)
    }

    pub fn screen_to_world(&self, rect: Rect, p: Pos2) -> Vec2 {
        let wx = self.center.x + ((p.x - rect.center().x) as f64) / self.px_per_mm;
        let wy = self.center.y - ((p.y - rect.center().y) as f64) / self.px_per_mm;
        Vec2::new(wx, wy)
    }

    /// Frame all sources, elements, and focus points inside `rect`.
    pub fn fit_scene(&mut self, scene: &Scene, analysis: &OpticalAnalysis, rect: Rect) {
        let mut min_x = f64::INFINITY;
        let mut max_x = f64::NEG_INFINITY;
        let mut min_y = f64::INFINITY;
        let mut max_y = f64::NEG_INFINITY;

        let mut include = |p: Vec2, pad: f64| {
            min_x = min_x.min(p.x - pad);
            max_x = max_x.max(p.x + pad);
            min_y = min_y.min(p.y - pad);
            max_y = max_y.max(p.y + pad);
        };

        for s in &scene.sources {
            include(s.position, 25.0);
        }
        for e in &scene.elements {
            let pad = element_visual_radius(e);
            include(e.position, pad);
        }
        if let Some(f) = &analysis.focus {
            if f.best_focus_pos.x.abs() < 800.0 && f.best_focus_pos.y.abs() < 800.0 {
                include(f.best_focus_pos, 25.0);
            }
        }

        if !min_x.is_finite() {
            self.center = Vec2::ZERO;
            self.px_per_mm = 2.8;
            return;
        }

        self.center = Vec2::new(0.5 * (min_x + max_x), 0.5 * (min_y + max_y));
        let span_x = (max_x - min_x).max(60.0);
        let span_y = (max_y - min_y).max(60.0);
        let zx = (rect.width().max(200.0) as f64 * 0.82) / span_x;
        let zy = (rect.height().max(200.0) as f64 * 0.82) / span_y;
        self.px_per_mm = zx.min(zy).clamp(0.25, 40.0);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DragMode {
    #[default]
    None,
    Pan,
    Move(SelectedItem),
    Rotate(SelectedItem),
}

#[derive(Default)]
pub struct CanvasInteraction {
    pub drag: DragMode,
    pub drag_offset_world: Vec2,
    pub last_rect: Option<Rect>,
}

/// Render the interactive 2D optical bench canvas. Returns true if the scene was mutated.
pub fn draw_optical_canvas(
    ui: &mut egui::Ui,
    scene: &mut Scene,
    trace: &TraceResult,
    analysis: &OpticalAnalysis,
    view: &mut CanvasView,
    selected: &mut Option<SelectedItem>,
    interaction: &mut CanvasInteraction,
) -> bool {
    let mut mutated = false;
    let avail = ui.available_size();
    let (rect, response) = ui.allocate_exact_size(avail, egui::Sense::click_and_drag());
    interaction.last_rect = Some(rect);

    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 0.0, Color32::from_rgb(10, 14, 20));

    // Handle scroll zoom centered on pointer
    if response.hovered() {
        let scroll_y = ui.input(|i| i.smooth_scroll_delta.y);
        if scroll_y.abs() > 0.01 {
            let pointer_pos = ui
                .input(|i| i.pointer.hover_pos())
                .unwrap_or(rect.center());
            let before = view.screen_to_world(rect, pointer_pos);
            let factor = (scroll_y as f64 * 0.0022).exp();
            view.px_per_mm = (view.px_per_mm * factor).clamp(0.2, 80.0);
            let after = view.screen_to_world(rect, pointer_pos);
            view.center = view.center + (before - after);
        }
    }

    // Pointer interaction: pan, select, move, rotate
    let pointer_pos = response.interact_pointer_pos();
    if response.drag_started_by(egui::PointerButton::Middle)
        || response.drag_started_by(egui::PointerButton::Secondary)
    {
        interaction.drag = DragMode::Pan;
    } else if response.drag_started_by(egui::PointerButton::Primary) {
        if let Some(p) = pointer_pos {
            let w = view.screen_to_world(rect, p);
            if let Some(sel) = *selected {
                if let Some(handle_pos) = rotation_handle_screen(*selected, scene, view, rect) {
                    if handle_pos.distance(p) <= 12.0 {
                        interaction.drag = DragMode::Rotate(sel);
                    }
                }
            }
            if interaction.drag == DragMode::None {
                if let Some((hit_item, item_pos)) = pick_item(scene, view, rect, p) {
                    *selected = Some(hit_item);
                    interaction.drag = DragMode::Move(hit_item);
                    interaction.drag_offset_world = item_pos - w;
                } else {
                    // Drag empty space pans if no object under cursor
                    interaction.drag = DragMode::Pan;
                }
            }
        }
    }

    if response.dragged() {
        match interaction.drag {
            DragMode::Pan => {
                let delta = response.drag_delta();
                view.center.x -= (delta.x as f64) / view.px_per_mm;
                view.center.y += (delta.y as f64) / view.px_per_mm;
            }
            DragMode::Move(item) => {
                if let Some(p) = pointer_pos {
                    let mut target = view.screen_to_world(rect, p) + interaction.drag_offset_world;
                    if view.snap_grid {
                        target.x = (target.x * 2.0).round() * 0.5;
                        target.y = if target.y.abs() < 2.2 {
                            0.0
                        } else {
                            (target.y * 2.0).round() * 0.5
                        };
                    }
                    set_item_position(scene, item, target);
                    mutated = true;
                }
            }
            DragMode::Rotate(item) => {
                if let Some(p) = pointer_pos {
                    let w = view.screen_to_world(rect, p);
                    if let Some(origin) = get_item_position(scene, item) {
                        let d = w - origin;
                        if d.norm() > 1e-4 {
                            let mut deg = d.angle().to_degrees();
                            if view.snap_grid {
                                deg = (deg * 2.0).round() * 0.5;
                            }
                            set_item_angle(scene, item, deg);
                            mutated = true;
                        }
                    }
                }
            }
            DragMode::None => {}
        }
    }

    if response.drag_stopped() {
        interaction.drag = DragMode::None;
    }

    if response.clicked_by(egui::PointerButton::Primary) {
        if let Some(p) = pointer_pos {
            *selected = pick_item(scene, view, rect, p).map(|(item, _)| item);
        }
    }
    if response.double_clicked() {
        view.fit_scene(scene, analysis, rect);
    }

    // 1. Metric grid & optical axis
    if view.show_grid {
        draw_metric_grid(&painter, rect, view);
    }
    draw_optical_axis(&painter, rect, view);

    // 2. Optical elements (under rays so glass fills sit beneath luminous beams)
    for el in &scene.elements {
        let is_sel = *selected == Some(SelectedItem::Element(el.id));
        draw_element(&painter, rect, view, el, is_sel);
    }

    // 3. Light sources
    for src in &scene.sources {
        let is_sel = *selected == Some(SelectedItem::Source(src.id));
        draw_source(&painter, rect, view, src, is_sel);
    }

    // 4. Ray segments (ghosts first, primary bright rays on top)
    let hover_ray = if response.hovered() {
        ui.input(|i| i.pointer.hover_pos())
            .and_then(|p| find_hovered_ray(trace, view, rect, p))
    } else {
        None
    };

    let max_seg_p = trace
        .segments
        .iter()
        .map(|s| s.total_power_mw())
        .fold(0.0_f64, f64::max)
        .max(1e-9);

    for (idx, seg) in trace.segments.iter().enumerate() {
        let p0 = view.world_to_screen(rect, seg.start);
        let p1 = view.world_to_screen(rect, seg.end);
        let [r, g, b] = wavelength_to_rgb(seg.lambda_nm);
        let p_norm = (seg.total_power_mw() / max_seg_p).sqrt().clamp(0.12, 1.0);
        let hovered = hover_ray == Some(idx);

        if hovered {
            painter.line_segment(
                [p0, p1],
                Stroke::new(4.5_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 110)),
            );
            painter.line_segment([p0, p1], Stroke::new(2.2_f32, Color32::from_rgb(r, g, b)));
        } else if seg.is_ghost {
            let a = (p_norm * 105.0).round() as u8;
            painter.line_segment(
                [p0, p1],
                Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(r, g, b, a)),
            );
        } else {
            // Subtle outer glow + sharp luminous core
            let glow_a = (p_norm * 55.0).round() as u8;
            let core_a = (120.0 + p_norm * 135.0).round() as u8;
            painter.line_segment(
                [p0, p1],
                Stroke::new(3.6_f32, Color32::from_rgba_unmultiplied(r, g, b, glow_a)),
            );
            painter.line_segment(
                [p0, p1],
                Stroke::new(1.4_f32, Color32::from_rgba_unmultiplied(r, g, b, core_a)),
            );
        }
    }

    // 5. Detector hit markers
    for h in &trace.detector_hits {
        let p = view.world_to_screen(rect, h.world_pos);
        let [r, g, b] = wavelength_to_rgb(h.lambda_nm);
        painter.circle_filled(p, 2.8, Color32::from_rgba_unmultiplied(r, g, b, 235));
    }

    // 6. Optional surface normals
    if view.show_normals {
        let n_col = Color32::from_rgba_unmultiplied(255, 195, 75, 175);
        for nm in &trace.normals {
            let p0 = view.world_to_screen(rect, nm.pos);
            let p1 = view.world_to_screen(rect, nm.pos + nm.normal * (12.0 / view.px_per_mm).max(4.0));
            painter.line_segment([p0, p1], Stroke::new(1.1_f32, n_col));
        }
    }

    // 7. Paraxial Cardinal Planes (H1, H2, F1, F2) and Best Focus Marker
    if view.show_cardinal {
        draw_cardinal_overlays(&painter, rect, view, analysis);
    }

    // 8. Selection rotation handle
    if let Some(handle) = rotation_handle_screen(*selected, scene, view, rect) {
        if let Some(item) = *selected {
            if let Some(w_orig) = get_item_position(scene, item) {
                let s_orig = view.world_to_screen(rect, w_orig);
                painter.line_segment(
                    [s_orig, handle],
                    Stroke::new(1.2_f32, Color32::from_rgba_unmultiplied(250, 204, 21, 170)),
                );
                painter.circle_filled(handle, 5.5, Color32::from_rgb(250, 204, 21));
                painter.circle_stroke(handle, 5.5, Stroke::new(1.2_f32, Color32::BLACK));
            }
        }
    }

    // 9. Bottom-left live coordinate / ray probe HUD + scale bar
    draw_hud_overlay(&painter, rect, view, ui, trace, hover_ray);

    mutated
}

fn draw_metric_grid(painter: &egui::Painter, rect: Rect, view: &CanvasView) {
    // Choose a nice metric step (1, 2, 5, 10, 20, 50, 100 mm) targeting ~65 px spacing.
    let raw_step = 65.0 / view.px_per_mm;
    let pow10 = 10.0_f64.powf(raw_step.log10().floor());
    let mult = raw_step / pow10;
    let major = if mult < 1.5 {
        pow10
    } else if mult < 3.5 {
        2.0 * pow10
    } else if mult < 7.5 {
        5.0 * pow10
    } else {
        10.0 * pow10
    };
    let minor = major * 0.2;

    let tl = view.screen_to_world(rect, rect.min);
    let br = view.screen_to_world(rect, rect.max);

    let minor_col = Color32::from_rgba_unmultiplied(120, 145, 180, 14);
    let major_col = Color32::from_rgba_unmultiplied(130, 160, 200, 34);
    let text_col = Color32::from_rgb(95, 112, 134);
    let font = egui::FontId::monospace(9.5);

    // Minor lines
    let mut x = (tl.x / minor).floor() * minor;
    while x <= br.x {
        let sx = view.world_to_screen(rect, Vec2::new(x, 0.0)).x;
        painter.line_segment(
            [Pos2::new(sx, rect.min.y), Pos2::new(sx, rect.max.y)],
            Stroke::new(1.0_f32, minor_col),
        );
        x += minor;
    }
    let mut y = (br.y / minor).floor() * minor;
    while y <= tl.y {
        let sy = view.world_to_screen(rect, Vec2::new(0.0, y)).y;
        painter.line_segment(
            [Pos2::new(rect.min.x, sy), Pos2::new(rect.max.x, sy)],
            Stroke::new(1.0_f32, minor_col),
        );
        y += minor;
    }

    // Major lines + mm tick labels
    let mut xm = (tl.x / major).floor() * major;
    while xm <= br.x {
        let sx = view.world_to_screen(rect, Vec2::new(xm, 0.0)).x;
        painter.line_segment(
            [Pos2::new(sx, rect.min.y), Pos2::new(sx, rect.max.y)],
            Stroke::new(1.0_f32, major_col),
        );
        if sx > rect.min.x + 28.0 && sx < rect.max.x - 16.0 {
            let label = if major >= 1.0 {
                format!("{:.0}", xm)
            } else {
                format!("{:.1}", xm)
            };
            painter.text(
                Pos2::new(sx + 2.0, rect.min.y + 4.0),
                egui::Align2::LEFT_TOP,
                label,
                font.clone(),
                text_col,
            );
        }
        xm += major;
    }

    let mut ym = (br.y / major).floor() * major;
    while ym <= tl.y {
        let sy = view.world_to_screen(rect, Vec2::new(0.0, ym)).y;
        painter.line_segment(
            [Pos2::new(rect.min.x, sy), Pos2::new(rect.max.x, sy)],
            Stroke::new(1.0_f32, major_col),
        );
        if sy > rect.min.y + 18.0 && sy < rect.max.y - 26.0 {
            let label = if major >= 1.0 {
                format!("{:.0}", ym)
            } else {
                format!("{:.1}", ym)
            };
            painter.text(
                Pos2::new(rect.min.x + 4.0, sy - 2.0),
                egui::Align2::LEFT_BOTTOM,
                label,
                font.clone(),
                text_col,
            );
        }
        ym += major;
    }
}

fn draw_optical_axis(painter: &egui::Painter, rect: Rect, view: &CanvasView) {
    let origin = view.world_to_screen(rect, Vec2::ZERO);
    let axis_col = Color32::from_rgba_unmultiplied(150, 180, 220, 62);
    if origin.y >= rect.min.y && origin.y <= rect.max.y {
        draw_dashed_line(
            painter,
            Pos2::new(rect.min.x, origin.y),
            Pos2::new(rect.max.x, origin.y),
            Stroke::new(1.0_f32, axis_col),
            8.0,
            6.0,
        );
    }
    if origin.x >= rect.min.x && origin.x <= rect.max.x {
        painter.line_segment(
            [Pos2::new(origin.x, rect.min.y), Pos2::new(origin.x, rect.max.y)],
            Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(150, 180, 220, 32)),
        );
    }
}

fn draw_source(
    painter: &egui::Painter,
    rect: Rect,
    view: &CanvasView,
    src: &LightSource,
    selected: bool,
) {
    let dir = Vec2::from_angle(src.angle_deg.to_radians());
    let perp = dir.perp_ccw();
    let [r, g, b] = wavelength_to_rgb(src.spectrum.primary_wavelength());
    let accent = if !src.enabled {
        Color32::from_rgb(90, 95, 105)
    } else if selected {
        Color32::from_rgb(250, 204, 21)
    } else {
        Color32::from_rgb(r, g, b)
    };

    let center = view.world_to_screen(rect, src.position);
    let half_w_mm = match src.kind {
        SourceKind::Collimated { beam_width, .. } => (0.5 * beam_width).max(3.0),
        SourceKind::PointFan { .. } | SourceKind::SingleRay => 4.5,
    };

    // Emitter aperture bar
    let p_top = view.world_to_screen(rect, src.position + perp * half_w_mm);
    let p_bot = view.world_to_screen(rect, src.position - perp * half_w_mm);
    let back_mm = (10.0 / view.px_per_mm).clamp(3.0, 14.0);
    let b_top = view.world_to_screen(rect, src.position + perp * half_w_mm - dir * back_mm);
    let b_bot = view.world_to_screen(rect, src.position - perp * half_w_mm - dir * back_mm);

    painter.add(egui::Shape::convex_polygon(
        vec![b_bot, p_bot, p_top, b_top],
        Color32::from_rgba_unmultiplied(32, 42, 56, 220),
        Stroke::new(if selected { 2.0 } else { 1.3_f32 }, accent),
    ));

    // Direction chevron
    let tip = view.world_to_screen(rect, src.position + dir * (back_mm * 0.85));
    painter.line_segment([center, tip], Stroke::new(1.6_f32, accent));
    painter.circle_filled(center, 3.0, accent);

    painter.text(
        Pos2::new(center.x, p_top.y.min(p_bot.y) - 6.0),
        egui::Align2::CENTER_BOTTOM,
        &src.name,
        egui::FontId::proportional(10.5),
        Color32::from_rgb(195, 210, 230),
    );
}

fn draw_element(
    painter: &egui::Painter,
    rect: Rect,
    view: &CanvasView,
    el: &OpticalElement,
    selected: bool,
) {
    let dim_alpha = if el.enabled { 1.0 } else { 0.35 };
    let sel_stroke = if selected {
        Color32::from_rgb(250, 204, 21)
    } else {
        Color32::from_rgb(130, 185, 230)
    };

    let to_scr = |local: Vec2| view.world_to_screen(rect, el.local_to_world(local));

    match el.kind {
        ElementKind::Mirror {
            radius,
            conic,
            half_height,
            ..
        } => {
            let h = half_height.max(0.5);
            let pts: Vec<Pos2> = sample_conic_arc(0.0, radius, conic, -h, h, 40)
                .into_iter()
                .map(to_scr)
                .collect();
            let mirror_col = if selected {
                Color32::from_rgb(250, 204, 21)
            } else {
                Color32::from_rgba_unmultiplied(215, 232, 250, (240.0 * dim_alpha) as u8)
            };
            painter.add(egui::Shape::line(pts.clone(), Stroke::new(3.0_f32, mirror_col)));

            // Substrate hatching ticks behind mirror (+x side)
            let tick_mm = (6.0 / view.px_per_mm).clamp(1.5, 8.0);
            for i in (0..pts.len()).step_by(5) {
                let y = -h + 2.0 * h * (i as f64 / (pts.len() - 1) as f64);
                let z = conic_sag(y, radius, conic).unwrap_or(0.0);
                let a = to_scr(Vec2::new(z, y));
                let b = to_scr(Vec2::new(z + tick_mm, y - tick_mm * 0.5));
                painter.line_segment(
                    [a, b],
                    Stroke::new(1.1_f32, Color32::from_rgba_unmultiplied(125, 145, 170, (170.0 * dim_alpha) as u8)),
                );
            }
        }

        ElementKind::ThickLens {
            r1,
            k1,
            r2,
            k2,
            thickness,
            half_height,
            material,
            ..
        } => {
            let tc = thickness.max(0.2);
            let h = effective_lens_half_height(half_height, r1, k1, r2, k2, tc);
            let mut poly = sample_conic_arc(-0.5 * tc, r1, k1, -h, h, 36);
            let mut back = sample_conic_arc(0.5 * tc, r2, k2, h, -h, 36);
            poly.append(&mut back);
            let scr_poly: Vec<Pos2> = poly.into_iter().map(to_scr).collect();
            let [tr, tg, tb, ta] = material.display_tint();
            let fill = Color32::from_rgba_unmultiplied(tr, tg, tb, (ta as f32 * dim_alpha) as u8);
            draw_filled_polygon(
                painter,
                &scr_poly,
                fill,
                Stroke::new(if selected { 2.0 } else { 1.4_f32 }, sel_stroke),
            );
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

            // Crown element
            let mut p1 = sample_conic_arc(x1, r1, 0.0, -h, h, 30);
            p1.extend(sample_conic_arc(x2, r2, 0.0, h, -h, 30));
            let s1: Vec<Pos2> = p1.into_iter().map(to_scr).collect();
            let [r, g, b, a] = mat1.display_tint();
            draw_filled_polygon(
                painter,
                &s1,
                Color32::from_rgba_unmultiplied(r, g, b, (a as f32 * dim_alpha) as u8),
                Stroke::new(if selected { 2.0 } else { 1.3_f32 }, sel_stroke),
            );

            // Flint element
            let mut p2 = sample_conic_arc(x2, r2, 0.0, -h, h, 30);
            p2.extend(sample_conic_arc(x3, r3, 0.0, h, -h, 30));
            let s2: Vec<Pos2> = p2.into_iter().map(to_scr).collect();
            let [r2c, g2c, b2c, a2c] = mat2.display_tint();
            draw_filled_polygon(
                painter,
                &s2,
                Color32::from_rgba_unmultiplied(r2c, g2c, b2c, (a2c as f32 * dim_alpha) as u8),
                Stroke::new(if selected { 2.0 } else { 1.3_f32 }, sel_stroke),
            );
        }

        ElementKind::Prism {
            apex_deg,
            side_length,
            material,
            ..
        } => {
            let verts = prism_vertices_local(apex_deg, side_length.max(2.0));
            let scr: Vec<Pos2> = verts.into_iter().map(to_scr).collect();
            let [r, g, b, a] = material.display_tint();
            painter.add(egui::Shape::convex_polygon(
                scr,
                Color32::from_rgba_unmultiplied(r, g, b, (a as f32 * dim_alpha) as u8),
                Stroke::new(if selected { 2.0 } else { 1.5_f32 }, sel_stroke),
            ));
        }

        ElementKind::BeamSplitter { half_height, .. } => {
            let h = half_height.max(0.5);
            let p0 = to_scr(Vec2::new(0.0, -h));
            let p1 = to_scr(Vec2::new(0.0, h));
            let col = if selected {
                Color32::from_rgb(250, 204, 21)
            } else {
                Color32::from_rgba_unmultiplied(120, 230, 235, (215.0 * dim_alpha) as u8)
            };
            painter.line_segment([p0, p1], Stroke::new(4.0_f32, Color32::from_rgba_unmultiplied(100, 210, 230, 55)));
            draw_dashed_line(painter, p0, p1, Stroke::new(1.8_f32, col), 6.0, 4.0);
        }

        ElementKind::Aperture {
            opening_half_height,
            outer_half_height,
        } => {
            let inner = opening_half_height.max(0.0);
            let outer = outer_half_height.max(inner + 0.5);
            let col = if selected {
                Color32::from_rgb(250, 204, 21)
            } else {
                Color32::from_rgba_unmultiplied(185, 195, 210, (235.0 * dim_alpha) as u8)
            };
            let t0 = to_scr(Vec2::new(0.0, inner));
            let t1 = to_scr(Vec2::new(0.0, outer));
            let b0 = to_scr(Vec2::new(0.0, -inner));
            let b1 = to_scr(Vec2::new(0.0, -outer));
            painter.line_segment([t0, t1], Stroke::new(4.0_f32, col));
            painter.line_segment([b0, b1], Stroke::new(4.0_f32, col));
        }

        ElementKind::Grating { half_height, .. } => {
            let h = half_height.max(0.5);
            let p0 = to_scr(Vec2::new(0.0, -h));
            let p1 = to_scr(Vec2::new(0.0, h));
            let col = if selected {
                Color32::from_rgb(250, 204, 21)
            } else {
                Color32::from_rgba_unmultiplied(195, 155, 255, (235.0 * dim_alpha) as u8)
            };
            painter.line_segment([p0, p1], Stroke::new(2.2_f32, col));
            let steps = 16;
            let tick_mm = (4.0 / view.px_per_mm).clamp(1.0, 5.0);
            for i in 0..=steps {
                let y = -h + 2.0 * h * (i as f64 / steps as f64);
                let a = to_scr(Vec2::new(-tick_mm * 0.6, y));
                let b = to_scr(Vec2::new(tick_mm * 0.6, y));
                painter.line_segment([a, b], Stroke::new(1.1_f32, col));
            }
        }

        ElementKind::Detector { half_height } => {
            let h = half_height.max(0.5);
            let p0 = to_scr(Vec2::new(0.0, -h));
            let p1 = to_scr(Vec2::new(0.0, h));
            let col = if selected {
                Color32::from_rgb(250, 204, 21)
            } else {
                Color32::from_rgba_unmultiplied(74, 222, 128, (235.0 * dim_alpha) as u8)
            };
            painter.line_segment(
                [p0, p1],
                Stroke::new(5.0_f32, Color32::from_rgba_unmultiplied(74, 222, 128, 45)),
            );
            painter.line_segment([p0, p1], Stroke::new(2.4_f32, col));
        }
    }

    // Element name label above element
    let label_anchor = view.world_to_screen(
        rect,
        el.position + Vec2::new(0.0, element_visual_radius(el) * 0.95),
    );
    painter.text(
        Pos2::new(label_anchor.x, label_anchor.y - 4.0),
        egui::Align2::CENTER_BOTTOM,
        &el.name,
        egui::FontId::proportional(10.5),
        if selected {
            Color32::from_rgb(250, 220, 90)
        } else {
            Color32::from_rgb(155, 175, 200)
        },
    );
}

/// Fill an arbitrary simple polygon (handles concave meniscus lenses accurately via triangle fan / scan or convex split).
/// For symmetric optical lens contours (left arc + right arc with matching sample counts), pair strips as quads!
fn draw_filled_polygon(painter: &egui::Painter, pts: &[Pos2], fill: Color32, stroke: Stroke) {
    let n = pts.len();
    if n < 3 {
        return;
    }
    // Lens contour has n/2 front points going bottom->top and n/2 back points going top->bottom.
    let half = n / 2;
    let mut mesh = egui::Mesh::default();
    for &p in pts {
        mesh.colored_vertex(p, fill);
    }
    for i in 0..(half.saturating_sub(1)) {
        let a = i as u32;
        let b = (i + 1) as u32;
        let c = (n - 1 - (i + 1)) as u32;
        let d = (n - 1 - i) as u32;
        if b < n as u32 && c < n as u32 && d < n as u32 {
            mesh.add_triangle(a, b, c);
            mesh.add_triangle(a, c, d);
        }
    }
    painter.add(egui::Shape::mesh(mesh));

    let mut closed = pts.to_vec();
    closed.push(pts[0]);
    painter.add(egui::Shape::line(closed, stroke));
}

fn draw_cardinal_overlays(
    painter: &egui::Painter,
    rect: Rect,
    view: &CanvasView,
    analysis: &OpticalAnalysis,
) {
    let font = egui::FontId::monospace(10.0);

    if let Some(p) = &analysis.paraxial {
        let h_col = Color32::from_rgba_unmultiplied(130, 175, 255, 120);
        for (label, x_opt) in [("H1", p.h1_world_x), ("H2", p.h2_world_x)] {
            if let Some(x) = x_opt {
                let top = view.world_to_screen(rect, Vec2::new(x, 38.0));
                let bot = view.world_to_screen(rect, Vec2::new(x, -38.0));
                draw_dashed_line(painter, top, bot, Stroke::new(1.0_f32, h_col), 4.0, 4.0);
                painter.text(
                    Pos2::new(top.x + 2.0, top.y),
                    egui::Align2::LEFT_BOTTOM,
                    label,
                    font.clone(),
                    Color32::from_rgb(130, 175, 255),
                );
            }
        }

        let f_col = Color32::from_rgb(96, 185, 255);
        for (label, x_opt) in [("F1", p.f1_world_x), ("F2", p.f2_world_x)] {
            if let Some(x) = x_opt {
                if x.abs() < 2000.0 {
                    let pt = view.world_to_screen(rect, Vec2::new(x, 0.0));
                    draw_cross(painter, pt, 5.5, Stroke::new(1.4_f32, f_col));
                    painter.text(
                        Pos2::new(pt.x, pt.y + 8.0),
                        egui::Align2::CENTER_TOP,
                        label,
                        font.clone(),
                        f_col,
                    );
                }
            }
        }
    }

    if let Some(f) = &analysis.focus {
        let pt = view.world_to_screen(rect, f.best_focus_pos);
        let col = Color32::from_rgb(255, 196, 61);
        painter.circle_stroke(pt, 6.5, Stroke::new(1.6_f32, col));
        draw_cross(painter, pt, 4.0, Stroke::new(1.2_f32, col));
        painter.text(
            Pos2::new(pt.x, pt.y - 10.0),
            egui::Align2::CENTER_BOTTOM,
            format!("Best Focus ({:.2} mm)", f.best_focus_pos.x),
            font,
            col,
        );
    }
}

fn draw_hud_overlay(
    painter: &egui::Painter,
    rect: Rect,
    view: &CanvasView,
    ui: &egui::Ui,
    trace: &TraceResult,
    hover_ray: Option<usize>,
) {
    let font = egui::FontId::monospace(10.5);
    let mut lines: Vec<String> = Vec::new();

    if let Some(pos) = ui.input(|i| i.pointer.hover_pos()) {
        if rect.contains(pos) {
            let w = view.screen_to_world(rect, pos);
            lines.push(format!("Cursor: x = {:+.2} mm, y = {:+.2} mm", w.x, w.y));
        }
    }

    if let Some(idx) = hover_ray {
        if let Some(seg) = trace.segments.get(idx) {
            let ang_deg = seg.dir.angle().to_degrees();
            let ghost_tag = if seg.is_ghost { " [Fresnel Ghost]" } else { "" };
            lines.push(format!(
                "Ray{}: λ={:.2} nm | n={:.5} | θ={:+.3}° | P={:.4} mW (s:{:.3} p:{:.3}) | OPL={:.4} mm | b={}",
                ghost_tag,
                seg.lambda_nm,
                seg.n_medium,
                ang_deg,
                seg.total_power_mw(),
                seg.power_s_mw,
                seg.power_p_mw,
                seg.opl_end_mm,
                seg.bounce
            ));
        }
    }

    if !lines.is_empty() {
        let text = lines.join("\n");
        let galley = painter.layout_no_wrap(text, font.clone(), Color32::from_rgb(215, 228, 245));
        let box_rect = Rect::from_min_size(
            Pos2::new(rect.min.x + 10.0, rect.max.y - galley.size().y - 16.0),
            galley.size() + EguiVec2::new(14.0, 8.0),
        );
        painter.rect_filled(
            box_rect,
            4.0,
            Color32::from_rgba_unmultiplied(15, 20, 28, 225),
        );
        painter.rect_stroke(
            box_rect,
            4.0,
            Stroke::new(1.0_f32, Color32::from_rgb(48, 60, 76)),
            egui::StrokeKind::Inside,
        );
        painter.galley(box_rect.min + EguiVec2::new(7.0, 4.0), galley, Color32::WHITE);
    }

    // Bottom-right dynamic metric scale bar
    let target_px = 90.0;
    let raw_mm = target_px / view.px_per_mm;
    let pow10 = 10.0_f64.powf(raw_mm.log10().floor());
    let mult = raw_mm / pow10;
    let bar_mm = if mult < 1.5 {
        pow10
    } else if mult < 3.5 {
        2.0 * pow10
    } else if mult < 7.5 {
        5.0 * pow10
    } else {
        10.0 * pow10
    };
    let bar_px = (bar_mm * view.px_per_mm) as f32;
    let y_bar = rect.max.y - 14.0;
    let x1 = rect.max.x - 16.0;
    let x0 = x1 - bar_px;
    let col = Color32::from_rgb(170, 188, 210);
    painter.line_segment([Pos2::new(x0, y_bar), Pos2::new(x1, y_bar)], Stroke::new(1.8_f32, col));
    painter.line_segment(
        [Pos2::new(x0, y_bar - 4.0), Pos2::new(x0, y_bar + 4.0)],
        Stroke::new(1.5_f32, col),
    );
    painter.line_segment(
        [Pos2::new(x1, y_bar - 4.0), Pos2::new(x1, y_bar + 4.0)],
        Stroke::new(1.5_f32, col),
    );
    let bar_label = if bar_mm >= 1.0 {
        format!("{:.0} mm", bar_mm)
    } else {
        format!("{:.2} mm", bar_mm)
    };
    painter.text(
        Pos2::new(0.5 * (x0 + x1), y_bar - 5.0),
        egui::Align2::CENTER_BOTTOM,
        bar_label,
        font,
        col,
    );
}

fn draw_cross(painter: &egui::Painter, p: Pos2, r: f32, stroke: Stroke) {
    painter.line_segment([Pos2::new(p.x - r, p.y), Pos2::new(p.x + r, p.y)], stroke);
    painter.line_segment([Pos2::new(p.x, p.y - r), Pos2::new(p.x, p.y + r)], stroke);
}

fn draw_dashed_line(
    painter: &egui::Painter,
    a: Pos2,
    b: Pos2,
    stroke: Stroke,
    dash: f32,
    gap: f32,
) {
    let diff = b - a;
    let len = diff.length();
    if len < 0.5 {
        return;
    }
    let dir = diff / len;
    let step = (dash + gap).max(2.0);
    let mut d = 0.0;
    while d < len {
        let p0 = a + dir * d;
        let p1 = a + dir * (d + dash).min(len);
        painter.line_segment([p0, p1], stroke);
        d += step;
    }
}

fn element_visual_radius(el: &OpticalElement) -> f64 {
    match el.kind {
        ElementKind::Mirror { half_height, .. }
        | ElementKind::ThickLens { half_height, .. }
        | ElementKind::DoubletLens { half_height, .. }
        | ElementKind::BeamSplitter { half_height, .. }
        | ElementKind::Grating { half_height, .. }
        | ElementKind::Detector { half_height } => half_height.max(8.0),
        ElementKind::Aperture {
            outer_half_height, ..
        } => outer_half_height.max(8.0),
        ElementKind::Prism { side_length, .. } => (side_length * 0.65).max(12.0),
    }
}

fn rotation_handle_screen(
    selected: Option<SelectedItem>,
    scene: &Scene,
    view: &CanvasView,
    rect: Rect,
) -> Option<Pos2> {
    let item = selected?;
    let (pos, angle_deg, dist_mm) = match item {
        SelectedItem::Source(id) => {
            let s = scene.sources.iter().find(|s| s.id == id)?;
            (s.position, s.angle_deg, (36.0 / view.px_per_mm).max(12.0))
        }
        SelectedItem::Element(id) => {
            let e = scene.elements.iter().find(|e| e.id == id)?;
            (e.position, e.angle_deg, (38.0 / view.px_per_mm).max(14.0))
        }
    };
    let dir = Vec2::from_angle(angle_deg.to_radians());
    Some(view.world_to_screen(rect, pos + dir * dist_mm))
}

fn pick_item(
    scene: &Scene,
    view: &CanvasView,
    rect: Rect,
    pointer: Pos2,
) -> Option<(SelectedItem, Vec2)> {
    let w = view.screen_to_world(rect, pointer);
    let mut best: Option<(f64, SelectedItem, Vec2)> = None;
    let max_px_tol = 14.0 / view.px_per_mm;

    for s in &scene.sources {
        let d = (w - s.position).norm();
        let rad = match s.kind {
            SourceKind::Collimated { beam_width, .. } => (0.5 * beam_width).max(6.0),
            _ => 8.0,
        }
        .max(max_px_tol);
        if d <= rad && best.is_none_or(|b| d < b.0) {
            best = Some((d, SelectedItem::Source(s.id), s.position));
        }
    }

    for e in &scene.elements {
        let local = e.world_to_local(w);
        let hit = match e.kind {
            ElementKind::ThickLens {
                thickness,
                half_height,
                ..
            } => local.x.abs() <= (0.5 * thickness).max(max_px_tol) + max_px_tol
                && local.y.abs() <= half_height + max_px_tol * 0.5,
            ElementKind::DoubletLens {
                t1,
                t2,
                half_height,
                ..
            } => local.x.abs() <= (0.5 * (t1 + t2)).max(max_px_tol) + max_px_tol
                && local.y.abs() <= half_height + max_px_tol * 0.5,
            ElementKind::Prism { side_length, .. } => local.norm() <= side_length * 0.65,
            ElementKind::Aperture {
                outer_half_height, ..
            } => local.x.abs() <= max_px_tol && local.y.abs() <= outer_half_height + max_px_tol,
            _ => {
                let h = element_visual_radius(e);
                local.x.abs() <= max_px_tol * 1.4 && local.y.abs() <= h + max_px_tol * 0.5
            }
        };
        if hit {
            let d = (w - e.position).norm();
            if best.is_none_or(|b| d < b.0) {
                best = Some((d, SelectedItem::Element(e.id), e.position));
            }
        }
    }

    best.map(|(_, item, pos)| (item, pos))
}

fn find_hovered_ray(
    trace: &TraceResult,
    view: &CanvasView,
    rect: Rect,
    pointer: Pos2,
) -> Option<usize> {
    let mut best_dist = 7.5_f32;
    let mut best_idx = None;

    for (i, seg) in trace.segments.iter().enumerate() {
        let a = view.world_to_screen(rect, seg.start);
        let b = view.world_to_screen(rect, seg.end);
        let d = point_to_segment_dist(pointer, a, b);
        if d < best_dist {
            best_dist = d;
            best_idx = Some(i);
        }
    }
    best_idx
}

fn point_to_segment_dist(p: Pos2, a: Pos2, b: Pos2) -> f32 {
    let ab = b - a;
    let len_sq = ab.length_sq();
    if len_sq < 1e-6 {
        return p.distance(a);
    }
    let t = ((p - a).dot(ab) / len_sq).clamp(0.0, 1.0);
    p.distance(a + ab * t)
}

fn get_item_position(scene: &Scene, item: SelectedItem) -> Option<Vec2> {
    match item {
        SelectedItem::Source(id) => scene.sources.iter().find(|s| s.id == id).map(|s| s.position),
        SelectedItem::Element(id) => scene
            .elements
            .iter()
            .find(|e| e.id == id)
            .map(|e| e.position),
    }
}

fn set_item_position(scene: &mut Scene, item: SelectedItem, pos: Vec2) {
    match item {
        SelectedItem::Source(id) => {
            if let Some(s) = scene.sources.iter_mut().find(|s| s.id == id) {
                s.position = pos;
            }
        }
        SelectedItem::Element(id) => {
            if let Some(e) = scene.elements.iter_mut().find(|e| e.id == id) {
                e.position = pos;
            }
        }
    }
}

fn set_item_angle(scene: &mut Scene, item: SelectedItem, angle_deg: f64) {
    match item {
        SelectedItem::Source(id) => {
            if let Some(s) = scene.sources.iter_mut().find(|s| s.id == id) {
                s.angle_deg = angle_deg;
            }
        }
        SelectedItem::Element(id) => {
            if let Some(e) = scene.elements.iter_mut().find(|e| e.id == id) {
                e.angle_deg = angle_deg;
            }
        }
    }
}

