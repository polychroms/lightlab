use eframe::egui::{self, Color32, Pos2, Rect, Stroke, Vec2 as EguiVec2};

use crate::optics::analysis::{DetectorMetrics, FanSample};
use crate::optics::wavelength_to_rgb;

fn spec_color(lambda_nm: f64, alpha: u8) -> Color32 {
    let [r, g, b] = wavelength_to_rgb(lambda_nm);
    Color32::from_rgba_unmultiplied(r, g, b, alpha)
}

/// Draw Transverse Ray Aberration Fan: dy (um) vs normalized pupil coordinate [-1, 1].
pub fn draw_ray_fan_plot(ui: &mut egui::Ui, samples: &[FanSample]) {
    let height = 135.0;
    let (rect, _) = ui.allocate_exact_size(
        EguiVec2::new(ui.available_width().max(120.0), height),
        egui::Sense::hover(),
    );
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 4.0, Color32::from_rgb(13, 17, 23));
    painter.rect_stroke(
        rect,
        4.0,
        Stroke::new(1.0_f32, Color32::from_rgb(42, 50, 62)),
        egui::StrokeKind::Inside,
    );

    let pad_l = 44.0;
    let pad_r = 10.0;
    let pad_t = 18.0;
    let pad_b = 18.0;
    let plot = Rect::from_min_max(
        Pos2::new(rect.min.x + pad_l, rect.min.y + pad_t),
        Pos2::new(rect.max.x - pad_r, rect.max.y - pad_b),
    );

    painter.text(
        Pos2::new(rect.min.x + 6.0, rect.min.y + 3.0),
        egui::Align2::LEFT_TOP,
        "Transverse Ray Fan: Δy (μm) vs Pupil p",
        egui::FontId::proportional(11.0),
        Color32::from_rgb(185, 200, 220),
    );

    if samples.len() < 2 {
        painter.text(
            plot.center(),
            egui::Align2::CENTER_CENTER,
            "Need focusing multi-ray beam",
            egui::FontId::proportional(11.0),
            Color32::from_rgb(120, 130, 145),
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

    // Group by wavelength
    let wavelengths = distinct_wavelengths(samples);
    for lam in wavelengths {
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
        let col = spec_color(lam, 235);
        if pts.len() >= 2 {
            painter.add(egui::Shape::line(pts.clone(), Stroke::new(1.6_f32, col)));
        }
        for p in pts {
            painter.circle_filled(p, 2.2, col);
        }
    }
}

/// Draw Wavefront Error (OPD in waves) vs normalized pupil coordinate [-1, 1],
/// with Rayleigh +-0.25 wave diffraction limit guide lines.
pub fn draw_opd_plot(ui: &mut egui::Ui, samples: &[FanSample]) {
    let height = 135.0;
    let (rect, _) = ui.allocate_exact_size(
        EguiVec2::new(ui.available_width().max(120.0), height),
        egui::Sense::hover(),
    );
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 4.0, Color32::from_rgb(13, 17, 23));
    painter.rect_stroke(
        rect,
        4.0,
        Stroke::new(1.0_f32, Color32::from_rgb(42, 50, 62)),
        egui::StrokeKind::Inside,
    );

    let plot = Rect::from_min_max(
        Pos2::new(rect.min.x + 44.0, rect.min.y + 18.0),
        Pos2::new(rect.max.x - 10.0, rect.max.y - 18.0),
    );

    painter.text(
        Pos2::new(rect.min.x + 6.0, rect.min.y + 3.0),
        egui::Align2::LEFT_TOP,
        "Wavefront OPD (waves λ) vs Pupil p",
        egui::FontId::proportional(11.0),
        Color32::from_rgb(185, 200, 220),
    );

    if samples.len() < 3 {
        painter.text(
            plot.center(),
            egui::Align2::CENTER_CENTER,
            "Need ≥ 3 focusing rays",
            egui::FontId::proportional(11.0),
            Color32::from_rgb(120, 130, 145),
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

    // +-0.25 wave Rayleigh quarter-wave criterion lines
    if max_abs >= 0.25 {
        for sign in [-1.0_f64, 1.0_f64] {
            let y = plot.center().y - (sign * 0.25 / max_abs) as f32 * (plot.height() * 0.5);
            painter.line_segment(
                [Pos2::new(plot.min.x, y), Pos2::new(plot.max.x, y)],
                Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(80, 210, 140, 90)),
            );
        }
    }

    let wavelengths = distinct_wavelengths(samples);
    for lam in wavelengths {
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
        let col = spec_color(lam, 235);
        if pts.len() >= 2 {
            painter.add(egui::Shape::line(pts.clone(), Stroke::new(1.6_f32, col)));
        }
        for p in pts {
            painter.circle_filled(p, 2.0, col);
        }
    }
}

/// Draw Detector Irradiance Histogram across the sensor.
pub fn draw_detector_irradiance(ui: &mut egui::Ui, det: &DetectorMetrics) {
    let height = 125.0;
    let (rect, _) = ui.allocate_exact_size(
        EguiVec2::new(ui.available_width().max(120.0), height),
        egui::Sense::hover(),
    );
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 4.0, Color32::from_rgb(13, 17, 23));
    painter.rect_stroke(
        rect,
        4.0,
        Stroke::new(1.0_f32, Color32::from_rgb(42, 50, 62)),
        egui::StrokeKind::Inside,
    );

    let plot = Rect::from_min_max(
        Pos2::new(rect.min.x + 40.0, rect.min.y + 18.0),
        Pos2::new(rect.max.x - 10.0, rect.max.y - 18.0),
    );

    painter.text(
        Pos2::new(rect.min.x + 6.0, rect.min.y + 3.0),
        egui::Align2::LEFT_TOP,
        format!("Detector Profile: {} (mW vs y)", det.detector_name),
        egui::FontId::proportional(11.0),
        Color32::from_rgb(185, 200, 220),
    );

    if det.irradiance_bins.is_empty() || det.hit_count == 0 {
        painter.text(
            plot.center(),
            egui::Align2::CENTER_CENTER,
            "No rays hitting detector",
            egui::FontId::proportional(11.0),
            Color32::from_rgb(120, 130, 145),
        );
        return;
    }

    let max_p = det
        .irradiance_bins
        .iter()
        .map(|b| b.1)
        .fold(0.0_f64, f64::max)
        .max(1e-9);

    let n = det.irradiance_bins.len() as f32;
    let bar_w = (plot.width() / n).max(1.5);
    for (i, &(_y, p, lam)) in det.irradiance_bins.iter().enumerate() {
        if p <= 0.0 {
            continue;
        }
        let h = ((p / max_p) as f32) * plot.height();
        let x0 = plot.min.x + (i as f32) * bar_w;
        let bar = Rect::from_min_max(
            Pos2::new(x0, plot.max.y - h),
            Pos2::new((x0 + bar_w - 0.5).max(x0 + 1.0), plot.max.y),
        );
        painter.rect_filled(bar, 1.0, spec_color(lam, 220));
    }

    // Baseline and axis labels
    painter.line_segment(
        [
            Pos2::new(plot.min.x, plot.max.y),
            Pos2::new(plot.max.x, plot.max.y),
        ],
        Stroke::new(1.0_f32, Color32::from_rgb(70, 82, 98)),
    );
    let y_first = det.irradiance_bins.first().map(|b| b.0).unwrap_or(0.0);
    let y_last = det.irradiance_bins.last().map(|b| b.0).unwrap_or(0.0);
    painter.text(
        Pos2::new(plot.min.x, plot.max.y + 2.0),
        egui::Align2::LEFT_TOP,
        format!("{:.2} mm", y_first),
        egui::FontId::monospace(9.5),
        Color32::from_rgb(140, 152, 168),
    );
    painter.text(
        Pos2::new(plot.max.x, plot.max.y + 2.0),
        egui::Align2::RIGHT_TOP,
        format!("{:.2} mm", y_last),
        egui::FontId::monospace(9.5),
        Color32::from_rgb(140, 152, 168),
    );
    painter.text(
        Pos2::new(plot.min.x - 4.0, plot.min.y),
        egui::Align2::RIGHT_TOP,
        format!("{:.2}", max_p),
        egui::FontId::monospace(9.5),
        Color32::from_rgb(140, 152, 168),
    );
}

fn draw_centered_axes(painter: &egui::Painter, plot: Rect, max_abs: f64, unit: &str) {
    let grid_col = Color32::from_rgb(44, 52, 66);
    painter.line_segment(
        [
            Pos2::new(plot.min.x, plot.center().y),
            Pos2::new(plot.max.x, plot.center().y),
        ],
        Stroke::new(1.0_f32, grid_col),
    );
    painter.line_segment(
        [
            Pos2::new(plot.center().x, plot.min.y),
            Pos2::new(plot.center().x, plot.max.y),
        ],
        Stroke::new(1.0_f32, grid_col),
    );

    let label_col = Color32::from_rgb(140, 152, 168);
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
        label_col,
    );
    painter.text(
        Pos2::new(plot.min.x - 4.0, plot.center().y),
        egui::Align2::RIGHT_CENTER,
        format!("0{}", unit),
        font.clone(),
        label_col,
    );
    painter.text(
        Pos2::new(plot.min.x - 4.0, plot.max.y),
        egui::Align2::RIGHT_BOTTOM,
        fmt(-max_abs),
        font.clone(),
        label_col,
    );
    painter.text(
        Pos2::new(plot.min.x, plot.max.y + 2.0),
        egui::Align2::LEFT_TOP,
        "-1",
        font.clone(),
        label_col,
    );
    painter.text(
        Pos2::new(plot.center().x, plot.max.y + 2.0),
        egui::Align2::CENTER_TOP,
        "0",
        font.clone(),
        label_col,
    );
    painter.text(
        Pos2::new(plot.max.x, plot.max.y + 2.0),
        egui::Align2::RIGHT_TOP,
        "+1",
        font,
        label_col,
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
