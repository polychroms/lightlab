use std::io::Cursor;

use image::{ImageFormat, Rgba, RgbaImage};

use crate::optics::analysis::OpticalAnalysis;
use crate::optics::elements::{ElementKind, OpticalElement, Scene};
use crate::optics::geometry::{
    effective_lens_half_height, effective_lens_half_height_asph, prism_vertices_local,
    sample_conic_arc, sample_surface_arc, Asphere,
};
use crate::optics::tracer::TraceResult;
use crate::optics::{wavelength_to_rgb, Vec2};

#[derive(Debug, Clone, Copy)]
struct ViewportTransform {
    center: Vec2,
    px_per_mm: f64,
    width: u32,
    height: u32,
}

impl ViewportTransform {
    fn fit(scene: &Scene, analysis: &OpticalAnalysis, width: u32, height: u32) -> Self {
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
            let pad = match e.kind {
                ElementKind::Prism { side_length, .. } => side_length * 0.7,
                ElementKind::Aperture {
                    outer_half_height, ..
                } => outer_half_height,
                ElementKind::Mirror { half_height, .. }
                | ElementKind::ThickLens { half_height, .. }
                | ElementKind::DoubletLens { half_height, .. }
                | ElementKind::BeamSplitter { half_height, .. }
                | ElementKind::Grating { half_height, .. }
                | ElementKind::Waveplate { half_height, .. }
                | ElementKind::Detector { half_height } => half_height,
            }
            .max(12.0);
            include(e.position, pad);
        }
        if let Some(f) = &analysis.focus {
            if f.marginal_na > 0.02
                && f.best_focus_pos.x.abs() < 400.0
                && f.best_focus_pos.y.abs() < 400.0
            {
                include(f.best_focus_pos, 25.0);
            }
        }

        if !min_x.is_finite() {
            return Self {
                center: Vec2::ZERO,
                px_per_mm: 3.0,
                width,
                height,
            };
        }

        let center = Vec2::new(0.5 * (min_x + max_x), 0.5 * (min_y + max_y));
        let span_x = (max_x - min_x).max(60.0);
        let span_y = (max_y - min_y).max(60.0);
        let zx = (width as f64 * 0.82) / span_x;
        let zy = (height as f64 * 0.80) / span_y;
        Self {
            center,
            px_per_mm: zx.min(zy).clamp(0.25, 45.0),
            width,
            height,
        }
    }

    #[inline]
    fn to_px(self, w: Vec2) -> (f64, f64) {
        let sx = (self.width as f64) * 0.5 + (w.x - self.center.x) * self.px_per_mm;
        let sy = (self.height as f64) * 0.5 - (w.y - self.center.y) * self.px_per_mm;
        (sx, sy)
    }
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Render a publication-ready standalone Vector SVG diagram of the optical bench and ray trace.
pub fn render_scene_svg(
    scene: &Scene,
    trace: &TraceResult,
    analysis: &OpticalAnalysis,
    width: u32,
    height: u32,
) -> String {
    let w = width.max(320);
    let h = height.max(240);
    let vp = ViewportTransform::fit(scene, analysis, w, h);

    let mut out = String::with_capacity(32_768);
    out.push_str(&format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w}\" height=\"{h}\" viewBox=\"0 0 {w} {h}\">\n"
    ));
    out.push_str("  <rect width=\"100%\" height=\"100%\" fill=\"#090c12\"/>\n");

    // Metric grid
    let step_mm = nice_grid_step(75.0 / vp.px_per_mm);
    let half_w_mm = (w as f64 * 0.5) / vp.px_per_mm;
    let half_h_mm = (h as f64 * 0.5) / vp.px_per_mm;
    let mut gx = ((vp.center.x - half_w_mm) / step_mm).floor() * step_mm;
    while gx <= vp.center.x + half_w_mm {
        let (sx, _) = vp.to_px(Vec2::new(gx, 0.0));
        out.push_str(&format!(
            "  <line x1=\"{sx:.1}\" y1=\"0\" x2=\"{sx:.1}\" y2=\"{h}\" stroke=\"#1a2434\" stroke-width=\"1\"/>\n"
        ));
        gx += step_mm;
    }
    let mut gy = ((vp.center.y - half_h_mm) / step_mm).floor() * step_mm;
    while gy <= vp.center.y + half_h_mm {
        let (_, sy) = vp.to_px(Vec2::new(0.0, gy));
        out.push_str(&format!(
            "  <line x1=\"0\" y1=\"{sy:.1}\" x2=\"{w}\" y2=\"{sy:.1}\" stroke=\"#1a2434\" stroke-width=\"1\"/>\n"
        ));
        gy += step_mm;
    }

    // Optical axis y = 0
    let (_, ay) = vp.to_px(Vec2::ZERO);
    if (0.0..=h as f64).contains(&ay) {
        out.push_str(&format!(
            "  <line x1=\"0\" y1=\"{ay:.1}\" x2=\"{w}\" y2=\"{ay:.1}\" stroke=\"#354966\" stroke-width=\"1.2\" stroke-dasharray=\"7 5\"/>\n"
        ));
    }

    // Elements
    for el in &scene.elements {
        if !el.enabled {
            continue;
        }
        svg_draw_element(&mut out, &vp, el);
    }

    // Rays
    let max_p = trace
        .segments
        .iter()
        .map(|s| s.total_power_mw())
        .fold(0.0_f64, f64::max)
        .max(1e-9);

    for seg in &trace.segments {
        let (x0, y0) = vp.to_px(seg.start);
        let (x1, y1) = vp.to_px(seg.end);
        let [r, g, b] = wavelength_to_rgb(seg.lambda_nm);
        let p_norm = (seg.total_power_mw() / max_p).sqrt().clamp(0.15, 1.0);
        if seg.is_ghost {
            out.push_str(&format!(
                "  <line x1=\"{x0:.2}\" y1=\"{y0:.2}\" x2=\"{x1:.2}\" y2=\"{y1:.2}\" stroke=\"rgb({r},{g},{b})\" stroke-width=\"1.0\" stroke-opacity=\"{:.2}\"/>\n",
                p_norm * 0.42
            ));
        } else {
            out.push_str(&format!(
                "  <line x1=\"{x0:.2}\" y1=\"{y0:.2}\" x2=\"{x1:.2}\" y2=\"{y1:.2}\" stroke=\"rgb({r},{g},{b})\" stroke-width=\"3.6\" stroke-opacity=\"{:.2}\" stroke-linecap=\"round\"/>\n",
                p_norm * 0.24
            ));
            out.push_str(&format!(
                "  <line x1=\"{x0:.2}\" y1=\"{y0:.2}\" x2=\"{x1:.2}\" y2=\"{y1:.2}\" stroke=\"rgb({r},{g},{b})\" stroke-width=\"1.5\" stroke-opacity=\"{:.2}\" stroke-linecap=\"round\"/>\n",
                0.45 + 0.55 * p_norm
            ));
        }
    }

    // Best focus marker
    if let Some(f) = &analysis.focus {
        let (fx, fy) = vp.to_px(f.best_focus_pos);
        out.push_str(&format!(
            "  <circle cx=\"{fx:.2}\" cy=\"{fy:.2}\" r=\"6\" fill=\"none\" stroke=\"#fbbf24\" stroke-width=\"1.6\"/>\n"
        ));
    }

    // Telemetry header badge
    let mut subtitle = format!("Ambient: {} | Rays: {}", scene.settings.ambient.name(), trace.segments.len());
    if let Some(p) = &analysis.paraxial {
        if let Some(efl) = p.efl_mm {
            subtitle.push_str(&format!(" | EFL = {:.2} mm", efl));
        }
    }
    if let Some(f) = &analysis.focus {
        subtitle.push_str(&format!(
            " | Best Focus x = {:.2} mm | RMS Spot = {:.2} um",
            f.best_focus_pos.x, f.rms_spot_radius_um
        ));
        if let Some(st) = f.strehl_ratio {
            subtitle.push_str(&format!(" | Strehl = {:.4}", st));
        }
    }

    out.push_str("  <rect x=\"14\" y=\"14\" width=\"640\" height=\"52\" rx=\"8\" fill=\"#0f1522\" fill-opacity=\"0.88\" stroke=\"#344460\" stroke-width=\"1\"/>\n");
    out.push_str(&format!(
        "  <text x=\"26\" y=\"35\" fill=\"#e8f0fa\" font-family=\"monospace\" font-size=\"14\" font-weight=\"bold\">LightLab — {}</text>\n",
        xml_escape(&scene.name)
    ));
    out.push_str(&format!(
        "  <text x=\"26\" y=\"54\" fill=\"#9ab0cc\" font-family=\"monospace\" font-size=\"11\">{}</text>\n",
        xml_escape(&subtitle)
    ));

    out.push_str("</svg>\n");
    out
}

fn svg_draw_element(out: &mut String, vp: &ViewportTransform, el: &OpticalElement) {
    let map_pts = |pts: Vec<Vec2>| -> String {
        pts.into_iter()
            .map(|p| {
                let (x, y) = vp.to_px(el.local_to_world(p));
                format!("{x:.2},{y:.2}")
            })
            .collect::<Vec<_>>()
            .join(" ")
    };

    match el.kind {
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
            for (y0, y1) in arcs {
                let pts = map_pts(sample_conic_arc(0.0, radius, conic, y0, y1, 36));
                out.push_str(&format!(
                    "  <polyline points=\"{pts}\" fill=\"none\" stroke=\"#dbeafe\" stroke-width=\"3.2\" stroke-linecap=\"round\"/>\n"
                ));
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
            let mut poly = sample_surface_arc(-0.5 * tc, r1, k1, asph1, -h, h, 36);
            poly.extend(sample_surface_arc(0.5 * tc, r2, k2, asph2, h, -h, 36));
            let [r, g, b, a] = material.display_tint();
            out.push_str(&format!(
                "  <polygon points=\"{}\" fill=\"rgb({r},{g},{b})\" fill-opacity=\"{:.2}\" stroke=\"#7dd3fc\" stroke-width=\"1.6\"/>\n",
                map_pts(poly),
                (a as f64) / 255.0
            ));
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
            let mut p1 = sample_conic_arc(x1, r1, 0.0, -h, h, 32);
            p1.extend(sample_conic_arc(x2, r2, 0.0, h, -h, 32));
            let [r, g, b, a] = mat1.display_tint();
            out.push_str(&format!(
                "  <polygon points=\"{}\" fill=\"rgb({r},{g},{b})\" fill-opacity=\"{:.2}\" stroke=\"#7dd3fc\" stroke-width=\"1.5\"/>\n",
                map_pts(p1),
                (a as f64) / 255.0
            ));
            let mut p2 = sample_conic_arc(x2, r2, 0.0, -h, h, 32);
            p2.extend(sample_conic_arc(x3, r3, 0.0, h, -h, 32));
            let [r2c, g2c, b2c, a2c] = mat2.display_tint();
            out.push_str(&format!(
                "  <polygon points=\"{}\" fill=\"rgb({r2c},{g2c},{b2c})\" fill-opacity=\"{:.2}\" stroke=\"#a5b4fc\" stroke-width=\"1.5\"/>\n",
                map_pts(p2),
                (a2c as f64) / 255.0
            ));
        }
        ElementKind::Prism {
            apex_deg,
            side_length,
            material,
            ..
        } => {
            let verts = prism_vertices_local(apex_deg, side_length.max(2.0)).to_vec();
            let [r, g, b, a] = material.display_tint();
            out.push_str(&format!(
                "  <polygon points=\"{}\" fill=\"rgb({r},{g},{b})\" fill-opacity=\"{:.2}\" stroke=\"#7dd3fc\" stroke-width=\"1.6\"/>\n",
                map_pts(verts),
                (a as f64) / 255.0
            ));
        }
        ElementKind::Aperture {
            opening_half_height,
            outer_half_height,
        } => {
            let inner = opening_half_height.max(0.0);
            let outer = outer_half_height.max(inner + 0.5);
            for (ya, yb) in [(inner, outer), (-outer, -inner)] {
                let (x0, y0) = vp.to_px(el.local_to_world(Vec2::new(0.0, ya)));
                let (x1, y1) = vp.to_px(el.local_to_world(Vec2::new(0.0, yb)));
                out.push_str(&format!(
                    "  <line x1=\"{x0:.2}\" y1=\"{y0:.2}\" x2=\"{x1:.2}\" y2=\"{y1:.2}\" stroke=\"#cbd5e1\" stroke-width=\"4\"/>\n"
                ));
            }
        }
        ElementKind::BeamSplitter { half_height, .. }
        | ElementKind::Grating { half_height, .. }
        | ElementKind::Waveplate { half_height, .. }
        | ElementKind::Detector { half_height } => {
            let h = half_height.max(0.5);
            let (x0, y0) = vp.to_px(el.local_to_world(Vec2::new(0.0, -h)));
            let (x1, y1) = vp.to_px(el.local_to_world(Vec2::new(0.0, h)));
            let col = match el.kind {
                ElementKind::Detector { .. } => "#34d399",
                ElementKind::Waveplate { .. } => "#f59e0b",
                ElementKind::Grating { .. } => "#c084fc",
                _ => "#38bdf8",
            };
            out.push_str(&format!(
                "  <line x1=\"{x0:.2}\" y1=\"{y0:.2}\" x2=\"{x1:.2}\" y2=\"{y1:.2}\" stroke=\"{col}\" stroke-width=\"2.8\"/>\n"
            ));
        }
    }
}

/// Render an anti-aliased RGBA PNG image of the optical bench completely headlessly (no GPU/display required).
pub fn render_scene_png(
    scene: &Scene,
    trace: &TraceResult,
    analysis: &OpticalAnalysis,
    width: u32,
    height: u32,
) -> Result<Vec<u8>, String> {
    let w = width.clamp(240, 8192);
    let h = height.clamp(180, 8192);
    let vp = ViewportTransform::fit(scene, analysis, w, h);

    let mut img = RgbaImage::from_pixel(w, h, Rgba([9, 12, 18, 255]));

    // Grid
    let step_mm = nice_grid_step(75.0 / vp.px_per_mm);
    let half_w_mm = (w as f64 * 0.5) / vp.px_per_mm;
    let half_h_mm = (h as f64 * 0.5) / vp.px_per_mm;
    let mut gx = ((vp.center.x - half_w_mm) / step_mm).floor() * step_mm;
    while gx <= vp.center.x + half_w_mm {
        let (sx, _) = vp.to_px(Vec2::new(gx, 0.0));
        draw_line_aa(&mut img, sx, 0.0, sx, h as f64 - 1.0, 1.0, [26, 36, 52, 140]);
        gx += step_mm;
    }
    let mut gy = ((vp.center.y - half_h_mm) / step_mm).floor() * step_mm;
    while gy <= vp.center.y + half_h_mm {
        let (_, sy) = vp.to_px(Vec2::new(0.0, gy));
        draw_line_aa(&mut img, 0.0, sy, w as f64 - 1.0, sy, 1.0, [26, 36, 52, 140]);
        gy += step_mm;
    }

    let (_, ay) = vp.to_px(Vec2::ZERO);
    draw_line_aa(&mut img, 0.0, ay, w as f64 - 1.0, ay, 1.0, [62, 84, 118, 150]);

    // Elements
    for el in &scene.elements {
        if !el.enabled {
            continue;
        }
        png_draw_element(&mut img, &vp, el);
    }

    // Rays with additive-style luminous core + soft halo
    let max_p = trace
        .segments
        .iter()
        .map(|s| s.total_power_mw())
        .fold(0.0_f64, f64::max)
        .max(1e-9);

    for seg in &trace.segments {
        let (x0, y0) = vp.to_px(seg.start);
        let (x1, y1) = vp.to_px(seg.end);
        let [r, g, b] = wavelength_to_rgb(seg.lambda_nm);
        let p_norm = (seg.total_power_mw() / max_p).sqrt().clamp(0.15, 1.0);
        if seg.is_ghost {
            draw_line_aa(
                &mut img,
                x0,
                y0,
                x1,
                y1,
                1.0,
                [r, g, b, (p_norm * 105.0) as u8],
            );
        } else {
            draw_line_aa(
                &mut img,
                x0,
                y0,
                x1,
                y1,
                3.4,
                [r, g, b, (p_norm * 65.0) as u8],
            );
            draw_line_aa(
                &mut img,
                x0,
                y0,
                x1,
                y1,
                1.4,
                [r, g, b, (130.0 + p_norm * 125.0) as u8],
            );
        }
    }

    if let Some(f) = &analysis.focus {
        let (fx, fy) = vp.to_px(f.best_focus_pos);
        draw_line_aa(&mut img, fx - 6.0, fy, fx + 6.0, fy, 1.5, [251, 191, 36, 235]);
        draw_line_aa(&mut img, fx, fy - 6.0, fx, fy + 6.0, 1.5, [251, 191, 36, 235]);
    }

    let mut bytes: Vec<u8> = Vec::new();
    img.write_to(&mut Cursor::new(&mut bytes), ImageFormat::Png)
        .map_err(|e| format!("PNG encode failed: {e}"))?;
    Ok(bytes)
}

fn png_draw_element(img: &mut RgbaImage, vp: &ViewportTransform, el: &OpticalElement) {
    let draw_poly = |img: &mut RgbaImage, pts: &[Vec2], closed: bool, width: f64, col: [u8; 4]| {
        if pts.len() < 2 {
            return;
        }
        for i in 0..(pts.len() - 1) {
            let (x0, y0) = vp.to_px(el.local_to_world(pts[i]));
            let (x1, y1) = vp.to_px(el.local_to_world(pts[i + 1]));
            draw_line_aa(img, x0, y0, x1, y1, width, col);
        }
        if closed {
            let (x0, y0) = vp.to_px(el.local_to_world(*pts.last().unwrap()));
            let (x1, y1) = vp.to_px(el.local_to_world(pts[0]));
            draw_line_aa(img, x0, y0, x1, y1, width, col);
        }
    };

    match el.kind {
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
            for (y0, y1) in arcs {
                let pts = sample_conic_arc(0.0, radius, conic, y0, y1, 40);
                draw_poly(img, &pts, false, 2.8, [220, 236, 255, 240]);
            }
        }
        ElementKind::ThickLens {
            r1,
            k1,
            r2,
            k2,
            thickness,
            half_height,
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
            let mut poly = sample_surface_arc(-0.5 * tc, r1, k1, asph1, -h, h, 36);
            poly.extend(sample_surface_arc(0.5 * tc, r2, k2, asph2, h, -h, 36));
            draw_poly(img, &poly, true, 1.8, [125, 211, 252, 225]);
        }
        ElementKind::DoubletLens {
            r1,
            r2,
            r3,
            t1,
            t2,
            half_height,
            ..
        } => {
            let t1 = t1.max(0.2);
            let t2 = t2.max(0.2);
            let h = effective_lens_half_height(half_height, r1, 0.0, r2, 0.0, t1)
                .min(effective_lens_half_height(half_height, r2, 0.0, r3, 0.0, t2));
            let x1 = -0.5 * (t1 + t2);
            let x2 = x1 + t1;
            let x3 = x2 + t2;
            let mut p1 = sample_conic_arc(x1, r1, 0.0, -h, h, 32);
            p1.extend(sample_conic_arc(x2, r2, 0.0, h, -h, 32));
            draw_poly(img, &p1, true, 1.7, [125, 211, 252, 225]);
            let mut p2 = sample_conic_arc(x2, r2, 0.0, -h, h, 32);
            p2.extend(sample_conic_arc(x3, r3, 0.0, h, -h, 32));
            draw_poly(img, &p2, true, 1.7, [167, 139, 250, 225]);
        }
        ElementKind::Prism {
            apex_deg,
            side_length,
            ..
        } => {
            let verts = prism_vertices_local(apex_deg, side_length.max(2.0));
            draw_poly(img, &verts, true, 1.8, [125, 211, 252, 225]);
        }
        ElementKind::Aperture {
            opening_half_height,
            outer_half_height,
        } => {
            let inner = opening_half_height.max(0.0);
            let outer = outer_half_height.max(inner + 0.5);
            for (ya, yb) in [(inner, outer), (-outer, -inner)] {
                draw_poly(
                    img,
                    &[Vec2::new(0.0, ya), Vec2::new(0.0, yb)],
                    false,
                    3.5,
                    [203, 213, 225, 235],
                );
            }
        }
        ElementKind::BeamSplitter { half_height, .. }
        | ElementKind::Grating { half_height, .. }
        | ElementKind::Waveplate { half_height, .. }
        | ElementKind::Detector { half_height } => {
            let h = half_height.max(0.5);
            let col = match el.kind {
                ElementKind::Detector { .. } => [52, 211, 153, 240],
                ElementKind::Waveplate { .. } => [251, 191, 36, 235],
                ElementKind::Grating { .. } => [192, 132, 252, 235],
                _ => [56, 189, 248, 230],
            };
            draw_poly(
                img,
                &[Vec2::new(0.0, -h), Vec2::new(0.0, h)],
                false,
                2.6,
                col,
            );
        }
    }
}

/// Anti-aliased capsule-distance line rasterizer with alpha blending.
fn draw_line_aa(
    img: &mut RgbaImage,
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
    thickness: f64,
    col: [u8; 4],
) {
    let w = img.width() as i32;
    let h = img.height() as i32;
    let r = (0.5 * thickness).max(0.5);
    let pad = (r + 1.5).ceil() as i32;

    let min_x = (x0.min(x1).floor() as i32 - pad).max(0);
    let max_x = (x0.max(x1).ceil() as i32 + pad).min(w - 1);
    let min_y = (y0.min(y1).floor() as i32 - pad).max(0);
    let max_y = (y0.max(y1).ceil() as i32 + pad).min(h - 1);
    if min_x > max_x || min_y > max_y {
        return;
    }

    let dx = x1 - x0;
    let dy = y1 - y0;
    let len_sq = dx * dx + dy * dy;
    let base_alpha = (col[3] as f64) / 255.0;

    for py in min_y..=max_y {
        let cy = py as f64 + 0.5;
        for px in min_x..=max_x {
            let cx = px as f64 + 0.5;
            let dist = if len_sq < 1e-9 {
                (cx - x0).hypot(cy - y0)
            } else {
                let t = (((cx - x0) * dx + (cy - y0) * dy) / len_sq).clamp(0.0, 1.0);
                (cx - (x0 + t * dx)).hypot(cy - (y0 + t * dy))
            };
            let cov = (r + 0.5 - dist).clamp(0.0, 1.0);
            if cov <= 0.0 {
                continue;
            }
            let a = (base_alpha * cov).clamp(0.0, 1.0);
            let dst = img.get_pixel_mut(px as u32, py as u32);
            for ch in 0..3 {
                let blended = (col[ch] as f64) * a + (dst[ch] as f64) * (1.0 - a);
                dst[ch] = blended.round().clamp(0.0, 255.0) as u8;
            }
        }
    }
}

fn nice_grid_step(raw_step: f64) -> f64 {
    let raw = raw_step.max(0.1);
    let pow10 = 10.0_f64.powf(raw.log10().floor());
    let mult = raw / pow10;
    if mult < 1.5 {
        pow10
    } else if mult < 3.5 {
        2.0 * pow10
    } else if mult < 7.5 {
        5.0 * pow10
    } else {
        10.0 * pow10
    }
}
