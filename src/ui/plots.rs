use eframe::egui::{self, Color32, CornerRadius, Pos2, Rect, Stroke, StrokeKind, Vec2 as EguiVec2};

use crate::optics::analysis::{DetectorMetrics, FanSample};
use crate::optics::material::{
    brewster_angle_rad, critical_angle_rad, fresnel_reflectance, Material,
};
use crate::optics::tracer3d::DetectorMetrics3D;
use crate::optics::{wavelength_to_rgb, LAMBDA_C, LAMBDA_D, LAMBDA_F};
use crate::ui::theme::{
    ACCENT_AMBER, ACCENT_CYAN, ACCENT_EMERALD, ACCENT_VIOLET, BG_CARD_HEADER, BG_WELL,
    BORDER_DEFAULT, BORDER_SUBTLE, TEXT_MUTED, TEXT_PRIMARY, TEXT_SECONDARY,
};

fn spec_color(lambda_nm: f64, alpha: u8) -> Color32 {
    let [r, g, b] = wavelength_to_rgb(lambda_nm);
    Color32::from_rgba_unmultiplied(r, g, b, alpha)
}

fn alloc_plot_box(
    ui: &mut egui::Ui,
    height: f32,
    title: &str,
    legend: Option<&str>,
) -> (egui::Painter, Rect) {
    let (rect, _) = ui.allocate_exact_size(
        EguiVec2::new(ui.available_width().max(120.0), height),
        egui::Sense::hover(),
    );
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, CornerRadius::same(6), BG_WELL);

    let header_rect = Rect::from_min_max(rect.min, Pos2::new(rect.max.x, rect.min.y + 22.0));
    painter.rect_filled(
        header_rect,
        CornerRadius {
            nw: 6,
            ne: 6,
            sw: 0,
            se: 0,
        },
        BG_CARD_HEADER,
    );
    painter.line_segment(
        [
            Pos2::new(rect.min.x, header_rect.max.y),
            Pos2::new(rect.max.x, header_rect.max.y),
        ],
        Stroke::new(1.0_f32, BORDER_SUBTLE),
    );
    painter.rect_stroke(
        rect,
        CornerRadius::same(6),
        Stroke::new(1.0_f32, BORDER_DEFAULT),
        StrokeKind::Inside,
    );
    painter.text(
        Pos2::new(rect.min.x + 8.0, header_rect.center().y),
        egui::Align2::LEFT_CENTER,
        title,
        egui::FontId::proportional(10.8),
        TEXT_PRIMARY,
    );
    if let Some(leg) = legend {
        painter.text(
            Pos2::new(rect.max.x - 8.0, header_rect.center().y),
            egui::Align2::RIGHT_CENTER,
            leg,
            egui::FontId::monospace(9.5),
            TEXT_MUTED,
        );
    }
    let plot = Rect::from_min_max(
        Pos2::new(rect.min.x + 48.0, header_rect.max.y + 8.0),
        Pos2::new(rect.max.x - 10.0, rect.max.y - 20.0),
    );
    let sub_grid = Color32::from_rgba_unmultiplied(255, 255, 255, 10);
    for frac in [0.25_f32, 0.5, 0.75] {
        let gx = plot.min.x + plot.width() * frac;
        let gy = plot.min.y + plot.height() * frac;
        painter.line_segment(
            [Pos2::new(gx, plot.min.y), Pos2::new(gx, plot.max.y)],
            Stroke::new(1.0_f32, sub_grid),
        );
        painter.line_segment(
            [Pos2::new(plot.min.x, gy), Pos2::new(plot.max.x, gy)],
            Stroke::new(1.0_f32, sub_grid),
        );
    }
    (painter, plot)
}

/// Draw Transverse Ray Aberration Fan: dy (um) vs normalized pupil coordinate [-1, 1].
pub fn draw_ray_fan_plot(ui: &mut egui::Ui, samples: &[FanSample]) {
    let (painter, plot) = alloc_plot_box(
        ui,
        152.0,
        "Transverse Ray Fan",
        Some("Δy (μm) vs Pupil"),
    );

    if samples.len() < 2 {
        painter.text(
            plot.center(),
            egui::Align2::CENTER_CENTER,
            "Need focusing multi-ray beam",
            egui::FontId::proportional(11.0),
            TEXT_MUTED,
        );
        return;
    }

    let max_abs = samples
        .iter()
        .map(|s| s.dy_um.abs())
        .fold(0.0_f64, f64::max)
        .max(1.0)
        * 1.12;

    draw_centered_axes(&painter, plot, max_abs, "μm");

    for lam in distinct_wavelengths(samples) {
        let mut pts: Vec<Pos2> = samples
            .iter()
            .filter(|s| (s.lambda_nm - lam).abs() < 0.5)
            .map(|s| {
                let x = plot.min.x + ((s.pupil + 1.0) * 0.5) as f32 * plot.width();
                let y = plot.center().y - (s.dy_um / max_abs) as f32 * (plot.height() * 0.5);
                Pos2::new(x, y.clamp(plot.min.y, plot.max.y))
            })
            .collect();
        pts.sort_by(|a, b| a.x.total_cmp(&b.x));
        let col = spec_color(lam, 240);
        if pts.len() >= 2 {
            painter.add(egui::Shape::line(pts.clone(), Stroke::new(1.7_f32, col)));
        }
        for p in pts {
            painter.circle_filled(p, 2.2, col);
        }
    }
}

/// Draw Wavefront Error (OPD in waves) vs normalized pupil coordinate [-1, 1].
pub fn draw_opd_plot(ui: &mut egui::Ui, samples: &[FanSample]) {
    let (painter, plot) = alloc_plot_box(ui, 152.0, "Wavefront OPD (λ)", Some("±0.25λ Rayleigh"));

    if samples.len() < 3 {
        painter.text(
            plot.center(),
            egui::Align2::CENTER_CENTER,
            "Need ≥ 3 focusing rays",
            egui::FontId::proportional(11.0),
            TEXT_MUTED,
        );
        return;
    }

    let max_abs = samples
        .iter()
        .map(|s| s.opd_waves.abs())
        .fold(0.0_f64, f64::max)
        .max(0.5)
        * 1.15;

    draw_centered_axes(&painter, plot, max_abs, "λ");

    if max_abs >= 0.25 {
        for sign in [-1.0_f64, 1.0_f64] {
            let y = plot.center().y - (sign * 0.25 / max_abs) as f32 * (plot.height() * 0.5);
            painter.line_segment(
                [Pos2::new(plot.min.x, y), Pos2::new(plot.max.x, y)],
                Stroke::new(
                    1.0_f32,
                    Color32::from_rgba_unmultiplied(52, 211, 153, 100),
                ),
            );
        }
    }

    for lam in distinct_wavelengths(samples) {
        let mut pts: Vec<Pos2> = samples
            .iter()
            .filter(|s| (s.lambda_nm - lam).abs() < 0.5)
            .map(|s| {
                let x = plot.min.x + ((s.pupil + 1.0) * 0.5) as f32 * plot.width();
                let y = plot.center().y - (s.opd_waves / max_abs) as f32 * (plot.height() * 0.5);
                Pos2::new(x, y.clamp(plot.min.y, plot.max.y))
            })
            .collect();
        pts.sort_by(|a, b| a.x.total_cmp(&b.x));
        let col = spec_color(lam, 240);
        if pts.len() >= 2 {
            painter.add(egui::Shape::line(pts.clone(), Stroke::new(1.7_f32, col)));
        }
        for p in pts {
            painter.circle_filled(p, 2.0, col);
        }
    }
}

/// Draw Detector Irradiance Histogram (bars = incoherent power, amber curve = coherent interferogram).
pub fn draw_detector_irradiance(ui: &mut egui::Ui, det: &DetectorMetrics) {
    let title = format!("Detector Irradiance — {}", det.detector_name);
    let (painter, plot) = alloc_plot_box(ui, 146.0, &title, Some("Bars: Inc | Line: Coh"));

    if det.irradiance_bins.is_empty() || det.hit_count == 0 {
        painter.text(
            plot.center(),
            egui::Align2::CENTER_CENTER,
            "No rays hitting detector",
            egui::FontId::proportional(11.0),
            TEXT_MUTED,
        );
        return;
    }

    let max_p = det
        .irradiance_bins
        .iter()
        .map(|b| b.1.max(b.2))
        .fold(0.0_f64, f64::max)
        .max(1e-9);

    let n = det.irradiance_bins.len() as f32;
    let bar_w = (plot.width() / n).max(1.5);
    let mut coh_pts: Vec<Pos2> = Vec::with_capacity(det.irradiance_bins.len());

    for (i, &(_y, p_inc, p_coh, lam)) in det.irradiance_bins.iter().enumerate() {
        let x0 = plot.min.x + (i as f32) * bar_w;
        if p_inc > 0.0 {
            let h = ((p_inc / max_p) as f32) * plot.height();
            let bar = Rect::from_min_max(
                Pos2::new(x0, plot.max.y - h),
                Pos2::new((x0 + bar_w - 0.5).max(x0 + 1.0), plot.max.y),
            );
            painter.rect_filled(bar, 1.0, spec_color(lam, 195));
        }
        let yc = plot.max.y - ((p_coh / max_p) as f32) * plot.height();
        coh_pts.push(Pos2::new(x0 + 0.5 * bar_w, yc.clamp(plot.min.y, plot.max.y)));
    }

    if (det.coherent_power_mw - det.total_power_mw).abs() > 1e-5 && coh_pts.len() >= 2 {
        painter.add(egui::Shape::line(coh_pts, Stroke::new(1.5_f32, ACCENT_AMBER)));
    }

    painter.line_segment(
        [
            Pos2::new(plot.min.x, plot.max.y),
            Pos2::new(plot.max.x, plot.max.y),
        ],
        Stroke::new(1.0_f32, BORDER_DEFAULT),
    );
    let y_first = det.irradiance_bins.first().map(|b| b.0).unwrap_or(0.0);
    let y_last = det.irradiance_bins.last().map(|b| b.0).unwrap_or(0.0);
    let font = egui::FontId::monospace(9.5);
    painter.text(
        Pos2::new(plot.min.x, plot.max.y + 2.0),
        egui::Align2::LEFT_TOP,
        format!("{:.2} mm", y_first),
        font.clone(),
        TEXT_SECONDARY,
    );
    painter.text(
        Pos2::new(plot.max.x, plot.max.y + 2.0),
        egui::Align2::RIGHT_TOP,
        format!("{:.2} mm", y_last),
        font.clone(),
        TEXT_SECONDARY,
    );
    painter.text(
        Pos2::new(plot.min.x - 4.0, plot.min.y),
        egui::Align2::RIGHT_TOP,
        format!("{:.2}mW", max_p),
        font,
        TEXT_SECONDARY,
    );
}

/// Interactive Sellmeier Dispersion Curve n(lambda) across 380..780 nm with Fraunhofer F, d, C markers.
pub fn draw_dispersion_plot(ui: &mut egui::Ui, mat: Material, active_lambda_nm: f64) {
    let title = format!("Sellmeier Dispersion — {}", mat.name());
    let (painter, plot) = alloc_plot_box(ui, 156.0, &title, Some("n(λ) 380–780 nm"));

    let pts_raw = mat.sample_dispersion(380.0, 780.0, 80);
    let mut n_min = pts_raw.iter().map(|p| p.1).fold(f64::INFINITY, f64::min);
    let mut n_max = pts_raw
        .iter()
        .map(|p| p.1)
        .fold(f64::NEG_INFINITY, f64::max);
    if (n_max - n_min).abs() < 1e-6 {
        n_min -= 0.01;
        n_max += 0.01;
    } else {
        let pad = (n_max - n_min) * 0.12;
        n_min -= pad;
        n_max += pad;
    }

    let map_pt = |lam: f64, n: f64| -> Pos2 {
        let fx = ((lam - 380.0) / 400.0).clamp(0.0, 1.0) as f32;
        let fy = ((n - n_min) / (n_max - n_min)).clamp(0.0, 1.0) as f32;
        Pos2::new(plot.min.x + fx * plot.width(), plot.max.y - fy * plot.height())
    };

    // Baseline grid
    painter.line_segment(
        [
            Pos2::new(plot.min.x, plot.max.y),
            Pos2::new(plot.max.x, plot.max.y),
        ],
        Stroke::new(1.0_f32, BORDER_DEFAULT),
    );

    // Fraunhofer F, d, C reference lines
    let font = egui::FontId::monospace(9.5);
    for (lbl, w) in [("F", LAMBDA_F), ("d", LAMBDA_D), ("C", LAMBDA_C)] {
        let p = map_pt(w, mat.refractive_index(w));
        painter.line_segment(
            [Pos2::new(p.x, plot.min.y), Pos2::new(p.x, plot.max.y)],
            Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(120, 145, 180, 45)),
        );
        painter.circle_filled(p, 2.8, spec_color(w, 240));
        painter.text(
            Pos2::new(p.x + 2.0, plot.min.y + 1.0),
            egui::Align2::LEFT_TOP,
            lbl,
            font.clone(),
            TEXT_MUTED,
        );
    }

    // Spectral curve segments
    for w in pts_raw.windows(2) {
        let p0 = map_pt(w[0].0, w[0].1);
        let p1 = map_pt(w[1].0, w[1].1);
        painter.line_segment([p0, p1], Stroke::new(2.1_f32, spec_color(w[0].0, 245)));
    }

    // Active wavelength crosshair
    if (380.0..=780.0).contains(&active_lambda_nm) {
        let pa = map_pt(active_lambda_nm, mat.refractive_index(active_lambda_nm));
        painter.circle_stroke(pa, 4.8, Stroke::new(1.5_f32, ACCENT_AMBER));
    }

    painter.text(
        Pos2::new(plot.min.x - 4.0, plot.min.y),
        egui::Align2::RIGHT_TOP,
        format!("{:.4}", n_max),
        font.clone(),
        TEXT_SECONDARY,
    );
    painter.text(
        Pos2::new(plot.min.x - 4.0, plot.max.y),
        egui::Align2::RIGHT_BOTTOM,
        format!("{:.4}", n_min),
        font.clone(),
        TEXT_SECONDARY,
    );
    painter.text(
        Pos2::new(plot.min.x, plot.max.y + 2.0),
        egui::Align2::LEFT_TOP,
        "380 nm",
        font.clone(),
        TEXT_SECONDARY,
    );
    painter.text(
        Pos2::new(plot.max.x, plot.max.y + 2.0),
        egui::Align2::RIGHT_TOP,
        "780 nm",
        font,
        TEXT_SECONDARY,
    );
}

/// Fresnel Reflectance Curve Rs(theta), Rp(theta) from 0..90 deg with Brewster & TIR markers.
pub fn draw_fresnel_plot(ui: &mut egui::Ui, n1: f64, n2: f64, label: &str) {
    let title = format!("Fresnel — {label}");
    let (painter, plot) = alloc_plot_box(ui, 156.0, &title, Some("Cyan Rs | Amber Rp"));

    let steps = 90usize;
    let mut rs_pts = Vec::with_capacity(steps + 1);
    let mut rp_pts = Vec::with_capacity(steps + 1);

    for i in 0..=steps {
        let deg = (i as f64 / steps as f64) * 89.95;
        let (rs, rp, _) = fresnel_reflectance(n1, n2, deg.to_radians().cos());
        let x = plot.min.x + (deg / 90.0) as f32 * plot.width();
        rs_pts.push(Pos2::new(x, plot.max.y - (rs as f32) * plot.height()));
        rp_pts.push(Pos2::new(x, plot.max.y - (rp as f32) * plot.height()));
    }

    painter.line_segment(
        [
            Pos2::new(plot.min.x, plot.max.y),
            Pos2::new(plot.max.x, plot.max.y),
        ],
        Stroke::new(1.0_f32, BORDER_DEFAULT),
    );

    let font = egui::FontId::monospace(9.5);
    // Brewster marker
    let brew_deg = brewster_angle_rad(n1, n2).to_degrees();
    if (0.5..89.5).contains(&brew_deg) {
        let bx = plot.min.x + (brew_deg / 90.0) as f32 * plot.width();
        painter.line_segment(
            [Pos2::new(bx, plot.min.y), Pos2::new(bx, plot.max.y)],
            Stroke::new(1.0_f32, ACCENT_EMERALD.gamma_multiply(0.55)),
        );
        painter.text(
            Pos2::new(bx + 2.0, plot.max.y - 12.0),
            egui::Align2::LEFT_BOTTOM,
            format!("θB {:.1}°", brew_deg),
            font.clone(),
            ACCENT_EMERALD,
        );
    }

    // Critical angle marker (if internal reflection n1 > n2)
    if let Some(crit) = critical_angle_rad(n1, n2) {
        let cdeg = crit.to_degrees();
        let cx = plot.min.x + (cdeg / 90.0) as f32 * plot.width();
        painter.line_segment(
            [Pos2::new(cx, plot.min.y), Pos2::new(cx, plot.max.y)],
            Stroke::new(1.0_f32, ACCENT_VIOLET.gamma_multiply(0.7)),
        );
        painter.text(
            Pos2::new(cx + 2.0, plot.min.y + 2.0),
            egui::Align2::LEFT_TOP,
            format!("θc {:.1}°", cdeg),
            font.clone(),
            ACCENT_VIOLET,
        );
    }

    painter.add(egui::Shape::line(rs_pts, Stroke::new(1.8_f32, ACCENT_CYAN)));
    painter.add(egui::Shape::line(rp_pts, Stroke::new(1.8_f32, ACCENT_AMBER)));

    painter.text(
        Pos2::new(plot.min.x - 4.0, plot.min.y),
        egui::Align2::RIGHT_TOP,
        "100%",
        font.clone(),
        TEXT_SECONDARY,
    );
    painter.text(
        Pos2::new(plot.min.x - 4.0, plot.max.y),
        egui::Align2::RIGHT_BOTTOM,
        "0%",
        font.clone(),
        TEXT_SECONDARY,
    );
    painter.text(
        Pos2::new(plot.min.x, plot.max.y + 2.0),
        egui::Align2::LEFT_TOP,
        "0°",
        font.clone(),
        TEXT_SECONDARY,
    );
    painter.text(
        Pos2::new(plot.center().x, plot.max.y + 2.0),
        egui::Align2::CENTER_TOP,
        "45°",
        font.clone(),
        TEXT_SECONDARY,
    );
    painter.text(
        Pos2::new(plot.max.x, plot.max.y + 2.0),
        egui::Align2::RIGHT_TOP,
        "90°",
        font,
        TEXT_SECONDARY,
    );
}

fn draw_centered_axes(painter: &egui::Painter, plot: Rect, max_abs: f64, unit: &str) {
    painter.line_segment(
        [
            Pos2::new(plot.min.x, plot.center().y),
            Pos2::new(plot.max.x, plot.center().y),
        ],
        Stroke::new(1.0_f32, BORDER_DEFAULT),
    );
    painter.line_segment(
        [
            Pos2::new(plot.center().x, plot.min.y),
            Pos2::new(plot.center().x, plot.max.y),
        ],
        Stroke::new(1.0_f32, BORDER_DEFAULT),
    );

    let font = egui::FontId::monospace(9.5);
    let fmt = |v: f64| -> String {
        if v.abs() >= 100.0 {
            format!("{:+.0}", v)
        } else if v.abs() >= 10.0 {
            format!("{:+.1}", v)
        } else {
            format!("{:+.2}", v)
        }
    };
    painter.text(
        Pos2::new(plot.min.x - 4.0, plot.min.y),
        egui::Align2::RIGHT_TOP,
        fmt(max_abs),
        font.clone(),
        TEXT_SECONDARY,
    );
    painter.text(
        Pos2::new(plot.min.x - 4.0, plot.center().y),
        egui::Align2::RIGHT_CENTER,
        format!("0{unit}"),
        font.clone(),
        TEXT_SECONDARY,
    );
    painter.text(
        Pos2::new(plot.min.x - 4.0, plot.max.y),
        egui::Align2::RIGHT_BOTTOM,
        fmt(-max_abs),
        font.clone(),
        TEXT_SECONDARY,
    );
    painter.text(
        Pos2::new(plot.min.x, plot.max.y + 2.0),
        egui::Align2::LEFT_TOP,
        "-1",
        font.clone(),
        TEXT_SECONDARY,
    );
    painter.text(
        Pos2::new(plot.center().x, plot.max.y + 2.0),
        egui::Align2::CENTER_TOP,
        "0",
        font.clone(),
        TEXT_SECONDARY,
    );
    painter.text(
        Pos2::new(plot.max.x, plot.max.y + 2.0),
        egui::Align2::RIGHT_TOP,
        "+1",
        font,
        TEXT_SECONDARY,
    );
}

fn distinct_wavelengths(samples: &[FanSample]) -> Vec<f64> {
    let mut out = Vec::new();
    for s in samples {
        if !out.iter().any(|&w: &f64| (w - s.lambda_nm).abs() < 0.5) {
            out.push(s.lambda_nm);
        }
    }
    out
}

/// Draw 2D (y, z) Spot Diagram from real 3D skew-ray detector hits, with RMS spot circle.
pub fn draw_spot_diagram_3d(ui: &mut egui::Ui, det: &DetectorMetrics3D) {
    let (painter, plot) = alloc_plot_box(ui, 172.0, "3D Sensor Spot Diagram", Some("(Δy, Δz)"));

    if det.spot_hits.is_empty() {
        painter.text(
            plot.center(),
            egui::Align2::CENTER_CENTER,
            "No 3D rays hitting detector",
            egui::FontId::proportional(11.0),
            TEXT_MUTED,
        );
        return;
    }

    let side = plot.width().min(plot.height());
    let sq = Rect::from_center_size(plot.center(), EguiVec2::splat(side));
    painter.rect_stroke(
        sq,
        CornerRadius::same(4),
        Stroke::new(0.8_f32, BORDER_DEFAULT),
        StrokeKind::Inside,
    );
    painter.line_segment(
        [
            Pos2::new(sq.min.x, sq.center().y),
            Pos2::new(sq.max.x, sq.center().y),
        ],
        Stroke::new(0.7_f32, BORDER_DEFAULT),
    );
    painter.line_segment(
        [
            Pos2::new(sq.center().x, sq.min.y),
            Pos2::new(sq.center().x, sq.max.y),
        ],
        Stroke::new(0.7_f32, BORDER_DEFAULT),
    );

    let max_r_mm = det
        .spot_hits
        .iter()
        .map(|h| (h.local_y_mm - det.centroid_y_mm).hypot(h.local_z_mm - det.centroid_z_mm))
        .fold(0.0_f64, f64::max)
        .max(0.005)
        * 1.25;
    let half_px = side * 0.48;

    // RMS spot radius dashed/amber reference ring
    let rms_mm = det.rms_spot_radius_um * 1e-3;
    let rms_px = ((rms_mm / max_r_mm) as f32 * half_px).clamp(1.5, half_px);
    painter.circle_stroke(sq.center(), rms_px, Stroke::new(1.2_f32, ACCENT_AMBER));

    for h in &det.spot_hits {
        let dy = h.local_y_mm - det.centroid_y_mm;
        let dz = h.local_z_mm - det.centroid_z_mm;
        let sx = sq.center().x + (dy / max_r_mm) as f32 * half_px;
        let sy = sq.center().y - (dz / max_r_mm) as f32 * half_px;
        if sq.contains(Pos2::new(sx, sy)) {
            painter.circle_filled(Pos2::new(sx, sy), 2.3, spec_color(h.lambda_nm, 235));
        }
    }

    let scale_label = if max_r_mm < 1.0 {
        format!("±{:.1} μm", max_r_mm * 1000.0)
    } else {
        format!("±{:.2} mm", max_r_mm)
    };
    painter.text(
        Pos2::new(sq.max.x + 6.0, sq.min.y + 4.0),
        egui::Align2::LEFT_TOP,
        scale_label,
        egui::FontId::monospace(9.5),
        TEXT_SECONDARY,
    );
    painter.text(
        Pos2::new(sq.max.x + 6.0, sq.min.y + 18.0),
        egui::Align2::LEFT_TOP,
        format!("RMS {:.1}μm", det.rms_spot_radius_um),
        egui::FontId::monospace(9.5),
        ACCENT_AMBER,
    );
}
