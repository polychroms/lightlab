use serde::Serialize;

use crate::optics::elements::{ElementKind, Scene, SourceKind};
use crate::optics::paraxial::{analyze_system_paraxial, ParaxialResult};
use crate::optics::tracer::{DetectorHit, RaySegment, TraceResult};
use crate::optics::{Stokes, Vec2, LAMBDA_C, LAMBDA_D, LAMBDA_F};

#[derive(Debug, Clone, Serialize)]
pub struct FocusMetrics {
    pub best_focus_pos: Vec2,
    pub rms_spot_radius_um: f64,
    pub geo_spot_radius_um: f64,
    pub marginal_na: f64,
    pub f_number: Option<f64>,
    pub airy_radius_um: Option<f64>,
    pub diffraction_limited: Option<bool>,
    pub lsa_mm: Option<f64>,
    pub tsa_um: Option<f64>,
    pub ray_lca_fc_mm: Option<f64>,
    pub opd_pv_waves: Option<f64>,
    pub opd_rms_waves: Option<f64>,
    pub strehl_ratio: Option<f64>,
    pub ray_count: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct DetectorMetrics {
    pub detector_id: u64,
    pub detector_name: String,
    pub hit_count: usize,
    pub total_power_mw: f64,
    /// Coherent interferometric power (superposing complex phasors sqrt(P)*exp(i*(2*pi*OPL/lambda + phi)) per bin).
    pub coherent_power_mw: f64,
    /// Michelson fringe visibility (I_max - I_min)/(I_max + I_min) when >= 2 coherent beams overlap.
    pub fringe_visibility: Option<f64>,
    pub throughput_pct: f64,
    pub stokes: Stokes,
    pub power_s_mw: f64,
    pub power_p_mw: f64,
    pub dop: f64,
    pub dolp: f64,
    pub docp: f64,
    pub centroid_y_mm: f64,
    pub rms_spot_radius_um: f64,
    pub geo_spot_radius_um: f64,
    pub mean_angle_deg: f64,
    pub opl_min_mm: f64,
    pub opl_max_mm: f64,
    pub opl_spread_um: f64,
    /// Histogram bins: (y_mm_center, incoherent_power_mw, coherent_power_mw, dominant_lambda_nm).
    pub irradiance_bins: Vec<(f64, f64, f64, f64)>,
}

#[derive(Debug, Clone, Copy, Serialize)]
pub struct FanSample {
    pub pupil: f64,
    pub dy_um: f64,
    pub opd_waves: f64,
    pub lambda_nm: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct OpticalAnalysis {
    pub primary_lambda_nm: f64,
    pub paraxial: Option<ParaxialResult>,
    pub focus: Option<FocusMetrics>,
    pub detector: Option<DetectorMetrics>,
    pub ray_fan: Vec<FanSample>,
    pub total_emitted_mw: f64,
    pub segment_count: usize,
    pub truncated: bool,
}

/// Run full scientific optical diagnostics from the scene and its exact ray trace.
pub fn analyze_optics(scene: &Scene, trace: &TraceResult) -> OpticalAnalysis {
    let primary_lambda_nm = scene
        .sources
        .iter()
        .find(|s| s.enabled)
        .map(|s| s.spectrum.primary_wavelength())
        .unwrap_or(LAMBDA_D);

    let paraxial = analyze_system_paraxial(scene, primary_lambda_nm);

    let mut exit_rays: Vec<&RaySegment> = trace
        .segments
        .iter()
        .filter(|s| s.is_terminal && !s.is_ghost && s.interacted && s.dir.x.abs() > 0.05)
        .collect();

    if let Some(first_src) = scene.sources.iter().find(|s| s.enabled) {
        let same_src: Vec<&RaySegment> = exit_rays
            .iter()
            .copied()
            .filter(|s| s.source_id == first_src.id)
            .collect();
        if !same_src.is_empty() {
            exit_rays = same_src;
        }
    }

    // If multiple bounce depths exist (e.g. Cassegrain primary+secondary bounce=2 vs stray bounce=1),
    // select the bounce depth carrying the greatest total optical power.
    let mut bounce_powers: Vec<(u32, f64)> = Vec::new();
    for r in &exit_rays {
        if let Some(entry) = bounce_powers.iter_mut().find(|e| e.0 == r.bounce) {
            entry.1 += r.total_power_mw();
        } else {
            bounce_powers.push((r.bounce, r.total_power_mw()));
        }
    }
    if bounce_powers.len() > 1 {
        if let Some((dom_b, _)) = bounce_powers
            .into_iter()
            .max_by(|a, b| a.1.total_cmp(&b.1))
        {
            let dom: Vec<&RaySegment> = exit_rays
                .iter()
                .copied()
                .filter(|r| r.bounce == dom_b)
                .collect();
            if dom.len() >= 2 {
                exit_rays = dom;
            }
        }
    }

    let primary_rays: Vec<&RaySegment> = exit_rays
        .iter()
        .copied()
        .filter(|s| (s.lambda_nm - primary_lambda_nm).abs() < 1.0)
        .collect();

    let focus = compute_focus_metrics(
        &primary_rays,
        &exit_rays,
        primary_lambda_nm,
        paraxial.as_ref(),
        scene,
    );

    let ray_fan = compute_ray_fan(&exit_rays, focus.as_ref(), paraxial.as_ref());
    let detector = analyze_primary_detector(scene, trace);

    OpticalAnalysis {
        primary_lambda_nm,
        paraxial,
        focus,
        detector,
        ray_fan,
        total_emitted_mw: trace.total_emitted_mw,
        segment_count: trace.segments.len(),
        truncated: trace.truncated,
    }
}

/// Closed-form weighted least-squares best focus x where transverse ray variance sigma_y^2(x) is minimal.
pub fn solve_best_focus(rays: &[&RaySegment]) -> Option<(Vec2, f64, f64)> {
    if rays.len() < 2 {
        return None;
    }

    let mut w_sum = 0.0;
    let mut b_mean = 0.0;
    let mut m_mean = 0.0;

    let lines: Vec<(f64, f64, f64)> = rays
        .iter()
        .filter_map(|r| {
            if r.dir.x.abs() < 1e-6 {
                return None;
            }
            let m = r.dir.y / r.dir.x;
            let b = r.start.y - m * r.start.x;
            let w = r.total_power_mw().max(1e-12);
            Some((b, m, w))
        })
        .collect();

    if lines.len() < 2 {
        return None;
    }

    for &(b, m, w) in &lines {
        w_sum += w;
        b_mean += w * b;
        m_mean += w * m;
    }
    b_mean /= w_sum;
    m_mean /= w_sum;

    let mut num = 0.0;
    let mut den = 0.0;
    for &(b, m, w) in &lines {
        let db = b - b_mean;
        let dm = m - m_mean;
        num += w * db * dm;
        den += w * dm * dm;
    }

    if den < 1e-12 * w_sum {
        return None;
    }

    let x_best = -num / den;
    if !x_best.is_finite() || x_best.abs() > 1e6 {
        return None;
    }
    let y_best = b_mean + m_mean * x_best;

    let mut var = 0.0;
    let mut max_dev = 0.0_f64;
    for &(b, m, w) in &lines {
        let dy = (b + m * x_best) - y_best;
        var += w * dy * dy;
        max_dev = max_dev.max(dy.abs());
    }
    let rms_mm = (var / w_sum).sqrt();
    Some((Vec2::new(x_best, y_best), rms_mm * 1000.0, max_dev * 1000.0))
}

fn compute_focus_metrics(
    primary_rays: &[&RaySegment],
    all_exit_rays: &[&RaySegment],
    primary_lambda_nm: f64,
    paraxial: Option<&ParaxialResult>,
    scene: &Scene,
) -> Option<FocusMetrics> {
    let eval_rays = if primary_rays.len() >= 2 {
        primary_rays
    } else {
        all_exit_rays
    };
    let (best_focus_pos, rms_um, geo_um) = solve_best_focus(eval_rays)?;

    let mean_dir = {
        let mut s = Vec2::ZERO;
        for r in eval_rays {
            s = s + r.dir * r.total_power_mw().max(1e-12);
        }
        s.normalized()
    };
    let mut max_sin = 0.0_f64;
    let mut n_img = 1.0_f64;
    for r in eval_rays {
        let sin_th = r.dir.cross(mean_dir).abs().min(1.0);
        if sin_th > max_sin {
            max_sin = sin_th;
            n_img = r.n_medium;
        }
    }
    let marginal_na = n_img * max_sin;
    let f_number = if marginal_na > 1e-5 {
        Some(1.0 / (2.0 * marginal_na))
    } else {
        None
    };

    let airy_radius_um = f_number.map(|fno| 1.22 * (primary_lambda_nm * 1e-3) * fno);
    let diffraction_limited = airy_radius_um.map(|airy| rms_um <= airy);

    let (lsa_mm, tsa_um) = compute_spherical_aberration(eval_rays, paraxial, best_focus_pos.y);

    let c_rays: Vec<&RaySegment> = all_exit_rays
        .iter()
        .copied()
        .filter(|r| (r.lambda_nm - LAMBDA_C).abs() < 2.0)
        .collect();
    let f_rays: Vec<&RaySegment> = all_exit_rays
        .iter()
        .copied()
        .filter(|r| (r.lambda_nm - LAMBDA_F).abs() < 2.0)
        .collect();
    let ray_lca_fc_mm = match (solve_best_focus(&c_rays), solve_best_focus(&f_rays)) {
        (Some((fc, _, _)), Some((ff, _, _))) => Some(fc.x - ff.x),
        _ => None,
    };

    let coherent_source = scene.sources.iter().find(|s| s.enabled).is_some_and(|s| {
        matches!(
            s.kind,
            SourceKind::Collimated { .. } | SourceKind::PointFan { .. }
        )
    });
    let (opd_pv_waves, opd_rms_waves, strehl_ratio) = if coherent_source && primary_rays.len() >= 3
    {
        compute_opd_metrics(primary_rays, best_focus_pos, primary_lambda_nm)
    } else {
        (None, None, None)
    };

    Some(FocusMetrics {
        best_focus_pos,
        rms_spot_radius_um: rms_um,
        geo_spot_radius_um: geo_um,
        marginal_na,
        f_number,
        airy_radius_um,
        diffraction_limited,
        lsa_mm,
        tsa_um,
        ray_lca_fc_mm,
        opd_pv_waves,
        opd_rms_waves,
        strehl_ratio,
        ray_count: eval_rays.len(),
    })
}

fn compute_spherical_aberration(
    rays: &[&RaySegment],
    paraxial: Option<&ParaxialResult>,
    y_axis: f64,
) -> (Option<f64>, Option<f64>) {
    let Some(px) = paraxial.and_then(|p| p.f2_world_x) else {
        return (None, None);
    };
    let marginal = rays
        .iter()
        .copied()
        .filter(|r| r.pupil_coord.abs() > 0.5 && r.dir.y.abs() > 1e-8)
        .max_by(|a, b| a.pupil_coord.abs().total_cmp(&b.pupil_coord.abs()));

    let Some(mr) = marginal else {
        return (None, None);
    };
    let m = mr.dir.y / mr.dir.x;
    let x_marginal = mr.start.x + (y_axis - mr.start.y) / m;
    let lsa = x_marginal - px;
    let y_at_paraxial = mr.start.y + m * (px - mr.start.x);
    let tsa = (y_at_paraxial - y_axis).abs() * 1000.0;
    (Some(lsa), Some(tsa))
}

fn compute_opd_metrics(
    rays: &[&RaySegment],
    focus: Vec2,
    lambda_nm: f64,
) -> (Option<f64>, Option<f64>, Option<f64>) {
    let opds = compute_ray_opds(rays, focus, lambda_nm);
    if opds.len() < 3 {
        return (None, None, None);
    }

    let n = opds.len() as f64;
    let mean = opds.iter().sum::<f64>() / n;
    let mut min_w = f64::INFINITY;
    let mut max_w = f64::NEG_INFINITY;
    let mut var = 0.0;
    for &w in &opds {
        min_w = min_w.min(w);
        max_w = max_w.max(w);
        var += (w - mean).powi(2);
    }
    let pv = max_w - min_w;
    let rms = (var / n).sqrt();
    let strehl = (-(2.0 * std::f64::consts::PI * rms).powi(2)).exp();
    (Some(pv), Some(rms), Some(strehl))
}

fn compute_ray_opds(rays: &[&RaySegment], focus: Vec2, lambda_nm: f64) -> Vec<f64> {
    if rays.is_empty() {
        return Vec::new();
    }
    let lam_mm = lambda_nm * 1e-6;
    let chief = rays
        .iter()
        .copied()
        .min_by(|a, b| a.pupil_coord.abs().total_cmp(&b.pupil_coord.abs()))
        .unwrap();

    let mut max_perp = 0.0_f64;
    for r in rays {
        let v = r.start - focus;
        let proj = v.dot(r.dir);
        let perp2 = (v.norm_sq() - proj * proj).max(0.0);
        max_perp = max_perp.max(perp2.sqrt());
    }
    let r_ref = (chief.start - focus).norm().max(2.0 * max_perp + 10.0);

    let opl_to_sphere = |r: &RaySegment| -> f64 {
        let v = r.start - focus;
        let b = v.dot(r.dir);
        let perp2 = (v.norm_sq() - b * b).max(0.0);
        let disc = (r_ref * r_ref - perp2).max(0.0);
        let s = -b - disc.sqrt();
        r.opl_start_mm + r.n_medium * s
    };

    let opl_chief = opl_to_sphere(chief);
    rays.iter()
        .map(|r| (opl_to_sphere(r) - opl_chief) / lam_mm)
        .collect()
}

fn compute_ray_fan(
    exit_rays: &[&RaySegment],
    focus: Option<&FocusMetrics>,
    paraxial: Option<&ParaxialResult>,
) -> Vec<FanSample> {
    let ref_pt = if let Some(f) = focus {
        f.best_focus_pos
    } else if let Some(fx) = paraxial.and_then(|p| p.f2_world_x) {
        Vec2::new(fx, 0.0)
    } else {
        return Vec::new();
    };

    let mut wavelengths: Vec<f64> = Vec::new();
    for r in exit_rays {
        if !wavelengths.iter().any(|&w| (w - r.lambda_nm).abs() < 0.5) {
            wavelengths.push(r.lambda_nm);
        }
    }

    let mut samples = Vec::with_capacity(exit_rays.len());
    for lam in wavelengths {
        let group: Vec<&RaySegment> = exit_rays
            .iter()
            .copied()
            .filter(|r| (r.lambda_nm - lam).abs() < 0.5)
            .collect();
        let opds = compute_ray_opds(&group, ref_pt, lam);
        for (r, opd) in group.into_iter().zip(opds) {
            if r.dir.x.abs() < 1e-6 {
                continue;
            }
            let m = r.dir.y / r.dir.x;
            let y_at_focus = r.start.y + m * (ref_pt.x - r.start.x);
            let dy_um = (y_at_focus - ref_pt.y) * 1000.0;
            samples.push(FanSample {
                pupil: r.pupil_coord,
                dy_um,
                opd_waves: opd,
                lambda_nm: r.lambda_nm,
            });
        }
    }

    samples.sort_by(|a, b| a.pupil.total_cmp(&b.pupil));
    samples
}

fn analyze_primary_detector(scene: &Scene, trace: &TraceResult) -> Option<DetectorMetrics> {
    let detectors: Vec<_> = scene
        .elements
        .iter()
        .filter(|e| e.enabled && matches!(e.kind, ElementKind::Detector { .. }))
        .collect();
    if detectors.is_empty() {
        return None;
    }

    let det = detectors
        .into_iter()
        .max_by_key(|d| {
            trace
                .detector_hits
                .iter()
                .filter(|h| h.detector_id == d.id)
                .count()
        })
        .unwrap();

    let hits: Vec<&DetectorHit> = trace
        .detector_hits
        .iter()
        .filter(|h| h.detector_id == det.id)
        .collect();

    if hits.is_empty() {
        return Some(DetectorMetrics {
            detector_id: det.id,
            detector_name: det.name.clone(),
            hit_count: 0,
            total_power_mw: 0.0,
            coherent_power_mw: 0.0,
            fringe_visibility: None,
            throughput_pct: 0.0,
            stokes: Stokes::ZERO,
            power_s_mw: 0.0,
            power_p_mw: 0.0,
            dop: 0.0,
            dolp: 0.0,
            docp: 0.0,
            centroid_y_mm: 0.0,
            rms_spot_radius_um: 0.0,
            geo_spot_radius_um: 0.0,
            mean_angle_deg: 0.0,
            opl_min_mm: 0.0,
            opl_max_mm: 0.0,
            opl_spread_um: 0.0,
            irradiance_bins: Vec::new(),
        });
    }

    let mut total_p = 0.0;
    let mut sum_stokes = Stokes::ZERO;
    let mut y_sum = 0.0;
    let mut ang_sum = 0.0;
    let mut opl_min = f64::INFINITY;
    let mut opl_max = f64::NEG_INFINITY;

    for h in &hits {
        let p = h.total_power_mw();
        total_p += p;
        sum_stokes = sum_stokes + h.stokes;
        y_sum += p * h.local_y;
        ang_sum += p * h.incidence_rad.to_degrees();
        opl_min = opl_min.min(h.opl_mm);
        opl_max = opl_max.max(h.opl_mm);
    }

    let denom = total_p.max(1e-15);
    let centroid = y_sum / denom;
    let mut var = 0.0;
    let mut max_r = 0.0_f64;
    for h in &hits {
        let p = h.total_power_mw();
        let dy = h.local_y - centroid;
        var += p * dy * dy;
        max_r = max_r.max(dy.abs());
    }

    let half_h = match det.kind {
        ElementKind::Detector { half_height } => half_height.max(1.0),
        _ => 25.0,
    };

    // 49-bin (odd!) incoherent + coherent phasor irradiance histogram so y = centroid sits squarely in the center bin
    let bin_count = 49usize;
    let span_half = (max_r * 1.25).max(0.25).min(half_h);
    let y_lo = (centroid - span_half).max(-half_h);
    let y_hi = (centroid + span_half).min(half_h);
    let width = (y_hi - y_lo).max(1e-4);

    let mut bin_incoh = vec![0.0_f64; bin_count];
    let mut bin_lam_w = vec![0.0_f64; bin_count];
    let mut bin_hits: Vec<Vec<&DetectorHit>> = vec![Vec::new(); bin_count];

    for &h in &hits {
        let frac = ((h.local_y - y_lo) / width).clamp(0.0, 0.999999);
        let idx = (frac * bin_count as f64) as usize;
        let p = h.total_power_mw();
        bin_incoh[idx] += p;
        bin_lam_w[idx] += p * h.lambda_nm;
        bin_hits[idx].push(h);
    }

    let mut total_coherent = 0.0;
    let mut active_bin_coh: Vec<f64> = Vec::new();
    let mut multi_ray_overlap = false;

    let irradiance_bins = (0..bin_count)
        .map(|i| {
            let y_c = y_lo + ((i as f64 + 0.5) / bin_count as f64) * width;
            let p_inc = bin_incoh[i];
            let lam = if p_inc > 1e-15 {
                bin_lam_w[i] / p_inc
            } else {
                LAMBDA_D
            };
            let p_coh = coherent_bin_power(&bin_hits[i]);
            if bin_hits[i].len() >= 2 {
                multi_ray_overlap = true;
                active_bin_coh.push(p_coh);
            }
            total_coherent += p_coh;
            (y_c, p_inc, p_coh, lam)
        })
        .collect();

    let fringe_visibility = if multi_ray_overlap && active_bin_coh.len() >= 2 {
        let i_max = active_bin_coh.iter().copied().fold(0.0_f64, f64::max);
        let i_min = active_bin_coh
            .iter()
            .copied()
            .fold(f64::INFINITY, f64::min);
        if i_max + i_min > 1e-12 {
            Some(((i_max - i_min) / (i_max + i_min)).clamp(0.0, 1.0))
        } else {
            None
        }
    } else if hits.len() == 2 && (hits[0].local_y - hits[1].local_y).abs() < 1e-3 {
        // Two-beam interferometer spot visibility V = 2*sqrt(I1*I2)/(I1+I2)
        let p1 = hits[0].total_power_mw();
        let p2 = hits[1].total_power_mw();
        if p1 + p2 > 1e-15 {
            Some((2.0 * (p1 * p2).sqrt() / (p1 + p2)).clamp(0.0, 1.0))
        } else {
            None
        }
    } else {
        None
    };

    let throughput_pct = if trace.total_emitted_mw > 1e-15 {
        100.0 * total_p / trace.total_emitted_mw
    } else {
        0.0
    };

    Some(DetectorMetrics {
        detector_id: det.id,
        detector_name: det.name.clone(),
        hit_count: hits.len(),
        total_power_mw: total_p,
        coherent_power_mw: total_coherent,
        fringe_visibility,
        throughput_pct,
        stokes: sum_stokes,
        power_s_mw: sum_stokes.power_s(),
        power_p_mw: sum_stokes.power_p(),
        dop: sum_stokes.dop(),
        dolp: sum_stokes.dolp(),
        docp: sum_stokes.docp(),
        centroid_y_mm: centroid,
        rms_spot_radius_um: (var / denom).sqrt() * 1000.0,
        geo_spot_radius_um: max_r * 1000.0,
        mean_angle_deg: ang_sum / denom,
        opl_min_mm: opl_min,
        opl_max_mm: opl_max,
        opl_spread_um: (opl_max - opl_min) * 1000.0,
        irradiance_bins,
    })
}

/// Coherent phasor superposition within a detector spatial bin:
/// Rays from the same source and wavelength interfere coherently in s and p channels;
/// distinct sources or wavelengths add incoherently.
fn coherent_bin_power(hits: &[&DetectorHit]) -> f64 {
    if hits.is_empty() {
        return 0.0;
    }
    if hits.len() == 1 {
        return hits[0].total_power_mw();
    }

    let mut groups: Vec<(u64, f64, f64, f64, f64, f64)> = Vec::new(); // (src, lam, re_s, im_s, re_p, im_p)
    for h in hits {
        let lam_mm = h.lambda_nm * 1e-6;
        let phase = (2.0 * std::f64::consts::PI * (h.opl_mm / lam_mm)) + h.phase_shift_rad;
        let (sp, cp) = phase.sin_cos();
        let as_amp = h.power_s_mw.max(0.0).sqrt();
        let ap_amp = h.power_p_mw.max(0.0).sqrt();

        if let Some(g) = groups
            .iter_mut()
            .find(|g| g.0 == h.source_id && (g.1 - h.lambda_nm).abs() < 0.05)
        {
            g.2 += as_amp * cp;
            g.3 += as_amp * sp;
            g.4 += ap_amp * cp;
            g.5 += ap_amp * sp;
        } else {
            groups.push((
                h.source_id,
                h.lambda_nm,
                as_amp * cp,
                as_amp * sp,
                ap_amp * cp,
                ap_amp * sp,
            ));
        }
    }

    groups
        .into_iter()
        .map(|(_, _, rs, is, rp, ip)| rs * rs + is * is + rp * rp + ip * ip)
        .sum()
}

/// Format a crisp scientific text report suitable for CLI stdout, file export, or clipboard.
pub fn format_scientific_report(scene: &Scene, analysis: &OpticalAnalysis) -> String {
    let mut s = String::from("=== LightLab Scientific Optical Report ===\n");
    s.push_str(&format!("Scene: {}\n", scene.name));
    s.push_str(&format!(
        "Ambient: {} (n_d = {:.6})\n",
        scene.settings.ambient.name(),
        scene.settings.ambient.nd()
    ));
    s.push_str(&format!(
        "Reference Wavelength: {:.4} nm | Emitted Power: {:.4} mW | Segments: {}\n\n",
        analysis.primary_lambda_nm, analysis.total_emitted_mw, analysis.segment_count
    ));

    if let Some(p) = &analysis.paraxial {
        s.push_str("--- Paraxial ABCD Matrix (Gaussian Optics) ---\n");
        s.push_str(&format!(
            "A = {:+.8}   B = {:+.8} mm\nC = {:+.8} mm^-1   D = {:+.8}\n",
            p.abcd.a, p.abcd.b, p.abcd.c, p.abcd.d
        ));
        s.push_str(&format!("det(ABCD) = {:.10}\n", p.abcd.det()));
        if let Some(efl) = p.efl_mm {
            s.push_str(&format!("EFL = {:.6} mm\n", efl));
        }
        if let Some(bfl) = p.bfl_mm {
            s.push_str(&format!("BFL = {:.6} mm\n", bfl));
        }
        if let Some(ffl) = p.ffl_mm {
            s.push_str(&format!("FFL = {:.6} mm\n", ffl));
        }
        if let (Some(h1), Some(h2)) = (p.h1_world_x, p.h2_world_x) {
            s.push_str(&format!("Principal Planes: H1 = {:.6} mm, H2 = {:.6} mm\n", h1, h2));
        }
        if let (Some(f1), Some(f2)) = (p.f1_world_x, p.f2_world_x) {
            s.push_str(&format!("Focal Points:     F1 = {:.6} mm, F2 = {:.6} mm\n", f1, f2));
        }
        if let Some(mag) = p.afocal_angular_mag {
            s.push_str(&format!("Afocal Angular Magnification = {:+.6}x\n", mag));
        }
        if let Some(lca) = p.paraxial_lca_fc_mm {
            s.push_str(&format!("Paraxial LCA (F2_C - F2_F) = {:+.6} mm\n", lca));
        }
        s.push('\n');
    }

    if let Some(f) = &analysis.focus {
        s.push_str("--- Exact Ray-Traced Focus & Aberrations ---\n");
        s.push_str(&format!(
            "Best Focus: ({:.6}, {:.6}) mm\n",
            f.best_focus_pos.x, f.best_focus_pos.y
        ));
        s.push_str(&format!(
            "RMS Spot Radius: {:.4} um | GEO Radius: {:.4} um\n",
            f.rms_spot_radius_um, f.geo_spot_radius_um
        ));
        if let (Some(fno), Some(airy)) = (f.f_number, f.airy_radius_um) {
            let status = if f.diffraction_limited.unwrap_or(false) {
                "Diffraction-Limited"
            } else {
                "Aberration-Limited"
            };
            s.push_str(&format!(
                "Working f/# = f/{:.3} | NA = {:.5} | Airy Radius = {:.4} um ({})\n",
                fno, f.marginal_na, airy, status
            ));
        }
        if let Some(lsa) = f.lsa_mm {
            s.push_str(&format!("Longitudinal Spherical Aberration (LSA) = {:+.6} mm\n", lsa));
        }
        if let Some(lca) = f.ray_lca_fc_mm {
            s.push_str(&format!("Ray-Traced LCA (C - F) = {:+.6} mm\n", lca));
        }
        if let (Some(pv), Some(rms), Some(strehl)) =
            (f.opd_pv_waves, f.opd_rms_waves, f.strehl_ratio)
        {
            s.push_str(&format!(
                "Wavefront OPD: PV = {:.4} waves | RMS = {:.4} waves | Strehl = {:.4}\n",
                pv, rms, strehl
            ));
        }
        s.push('\n');
    }

    if let Some(d) = &analysis.detector {
        s.push_str(&format!("--- Detector: {} ---\n", d.detector_name));
        s.push_str(&format!(
            "Hits: {} | Incoherent Power: {:.5} mW ({:.3}% throughput) | Coherent Power: {:.5} mW\n",
            d.hit_count, d.total_power_mw, d.throughput_pct, d.coherent_power_mw
        ));
        s.push_str(&format!(
            "Stokes: [{:+.4}, {:+.4}, {:+.4}, {:+.4}] mW | DoP = {:.4} | DoLP = {:.4} | DoCP = {:+.4}\n",
            d.stokes.0[0], d.stokes.0[1], d.stokes.0[2], d.stokes.0[3], d.dop, d.dolp, d.docp
        ));
        s.push_str(&format!(
            "Centroid y = {:.6} mm | RMS = {:.4} um | GEO = {:.4} um\n",
            d.centroid_y_mm, d.rms_spot_radius_um, d.geo_spot_radius_um
        ));
        s.push_str(&format!(
            "OPL Range: [{:.6}, {:.6}] mm (spread {:.4} um)\n",
            d.opl_min_mm, d.opl_max_mm, d.opl_spread_um
        ));
    }

    s
}

/// Export detector hits as CSV for external scientific analysis.
pub fn export_detector_csv(trace: &TraceResult) -> String {
    let mut csv = String::from(
        "detector_id,world_x_mm,world_y_mm,local_y_mm,dir_x,dir_y,incidence_deg,lambda_nm,power_s_mw,power_p_mw,power_total_mw,stokes_s1,stokes_s2,stokes_s3,opl_mm,phase_rad,bounce,is_ghost,pupil_coord\n",
    );
    for h in &trace.detector_hits {
        csv.push_str(&format!(
            "{},{:.9},{:.9},{:.9},{:.9},{:.9},{:.6},{:.4},{:.9},{:.9},{:.9},{:.9},{:.9},{:.9},{:.9},{:.6},{},{},{:.6}\n",
            h.detector_id,
            h.world_pos.x,
            h.world_pos.y,
            h.local_y,
            h.dir.x,
            h.dir.y,
            h.incidence_rad.to_degrees(),
            h.lambda_nm,
            h.power_s_mw,
            h.power_p_mw,
            h.total_power_mw(),
            h.stokes.0[1],
            h.stokes.0[2],
            h.stokes.0[3],
            h.opl_mm,
            h.phase_shift_rad,
            h.bounce,
            h.is_ghost,
            h.pupil_coord
        ));
    }
    csv
}
