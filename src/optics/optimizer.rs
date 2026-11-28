use crate::optics::analysis::analyze_optics;
use crate::optics::elements::{ElementKind, OpticalElement, Scene};
use crate::optics::paraxial::element_paraxial;
use crate::optics::tracer::trace_scene;
use crate::optics::LAMBDA_D;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OptimizationKind {
    /// Optimize lens Coddington shape factor (R1, R2) while preserving exact paraxial EFL!
    LensBending,
    /// Optimize front conic K1 + even-asphere A4, A6 to eliminate spherical aberration & wavefront OPD.
    LensAsphere,
    /// Snap (or create) detector at exact ray-traced Best Focus.
    Autofocus,
}

#[derive(Debug, Clone)]
pub struct OptimizationSummary {
    pub kind: OptimizationKind,
    pub element_name: String,
    pub initial_rms_um: f64,
    pub final_rms_um: f64,
    pub final_strehl: Option<f64>,
    pub message: String,
}

/// Optimize the first (or selected) ThickLens or Detector in `scene`.
pub fn optimize_scene(
    scene: &mut Scene,
    kind: OptimizationKind,
    target_element_id: Option<u64>,
) -> Result<OptimizationSummary, String> {
    match kind {
        OptimizationKind::Autofocus => run_autofocus(scene),
        OptimizationKind::LensBending => run_lens_bending(scene, target_element_id),
        OptimizationKind::LensAsphere => run_lens_asphere(scene, target_element_id),
    }
}

fn eval_rms_um(scene: &Scene) -> (f64, Option<f64>) {
    let trace = trace_scene(scene);
    let analysis = analyze_optics(scene, &trace);
    if let Some(f) = analysis.focus {
        (f.rms_spot_radius_um, f.strehl_ratio)
    } else {
        (1e9, None)
    }
}

fn run_autofocus(scene: &mut Scene) -> Result<OptimizationSummary, String> {
    let trace = trace_scene(scene);
    let analysis = analyze_optics(scene, &trace);
    let focus = analysis
        .focus
        .ok_or_else(|| "No converging ray bundle found for autofocus.".to_string())?;
    let target = focus.best_focus_pos;
    let init_det_rms = analysis
        .detector
        .as_ref()
        .map(|d| d.rms_spot_radius_um)
        .unwrap_or(focus.rms_spot_radius_um);

    let name = if let Some(det) = scene
        .elements
        .iter_mut()
        .find(|e| e.enabled && matches!(e.kind, ElementKind::Detector { .. }))
    {
        det.position = target;
        det.name.clone()
    } else {
        let id = scene.alloc_id();
        let n = "Best Focus Sensor".to_string();
        scene.elements.push(OpticalElement {
            id,
            name: n.clone(),
            enabled: true,
            position: target,
            angle_deg: 0.0,
            kind: ElementKind::Detector { half_height: 20.0 },
        });
        n
    };

    let trace2 = trace_scene(scene);
    let analysis2 = analyze_optics(scene, &trace2);
    let final_rms = analysis2
        .detector
        .as_ref()
        .map(|d| d.rms_spot_radius_um)
        .unwrap_or(focus.rms_spot_radius_um);

    Ok(OptimizationSummary {
        kind: OptimizationKind::Autofocus,
        element_name: name.clone(),
        initial_rms_um: init_det_rms,
        final_rms_um: final_rms,
        final_strehl: focus.strehl_ratio,
        message: format!(
            "Autofocused '{}' to ({:.4}, {:.4}) mm — spot {:.2} -> {:.2} μm",
            name, target.x, target.y, init_det_rms, final_rms
        ),
    })
}

/// Optimize Coddington shape factor X = (c1 + c2)/(c1 - c2) of a ThickLens while holding paraxial EFL constant!
fn run_lens_bending(
    scene: &mut Scene,
    target_id: Option<u64>,
) -> Result<OptimizationSummary, String> {
    let idx = find_thick_lens_index(scene, target_id)
        .ok_or_else(|| "Select or add a Thick Lens to optimize bending.".to_string())?;

    let lam = scene
        .sources
        .iter()
        .find(|s| s.enabled)
        .map(|s| s.spectrum.primary_wavelength())
        .unwrap_or(LAMBDA_D);
    let ambient = scene.settings.ambient;
    let target_efl = element_paraxial(&scene.elements[idx], ambient, lam)
        .and_then(|p| p.efl_mm)
        .ok_or_else(|| "Lens must have finite focal length to optimize bending.".to_string())?;

    let (init_rms, _) = eval_rms_um(scene);

    let (tc, n_rel) = match scene.elements[idx].kind {
        ElementKind::ThickLens {
            thickness,
            material,
            ..
        } => (
            thickness.max(0.2),
            material.refractive_index(lam) / ambient.refractive_index(lam),
        ),
        _ => unreachable!(),
    };

    // Given front curvature c1, solve exact thick-lens equation for back curvature c2 so EFL == target_efl:
    // Phi = (n - 1) * (c1 - c2 + ((n - 1)/n) * tc * c1 * c2) = 1 / target_efl
    // => c1 - Phi/(n - 1) = c2 * (1 - ((n - 1)/n) * tc * c1)
    let phi = 1.0 / target_efl;
    let nm1 = n_rel - 1.0;
    let solve_c2 = |c1: f64| -> Option<f64> {
        let denom = 1.0 - (nm1 / n_rel) * tc * c1;
        if denom.abs() < 1e-9 {
            None
        } else {
            Some((c1 - phi / nm1) / denom)
        }
    };

    let apply_c1 = |sc: &mut Scene, c1: f64| -> bool {
        let Some(c2) = solve_c2(c1) else {
            return false;
        };
        if let ElementKind::ThickLens { r1, r2, .. } = &mut sc.elements[idx].kind {
            *r1 = if c1.abs() < 1e-7 { 0.0 } else { 1.0 / c1 };
            *r2 = if c2.abs() < 1e-7 { 0.0 } else { 1.0 / c2 };
            true
        } else {
            false
        }
    };

    // Coarse global scan over c1 in [-0.04, +0.04] mm^-1 + Golden-section refinement!
    let mut work = scene.clone();
    // Temporarily disable detector during focus evaluation so rays aren't clipped before shifted focus
    for e in &mut work.elements {
        if matches!(e.kind, ElementKind::Detector { .. }) {
            e.enabled = false;
        }
    }

    let mut best_c1 = match scene.elements[idx].kind {
        ElementKind::ThickLens { r1, .. } => {
            if r1 == 0.0 {
                0.0
            } else {
                1.0 / r1
            }
        }
        _ => 0.01,
    };
    let mut best_rms = eval_rms_um(&work).0;

    for i in -80..=80 {
        let c1 = (i as f64) * 0.00045;
        if apply_c1(&mut work, c1) {
            let (rms, _) = eval_rms_um(&work);
            if rms.is_finite() && rms < best_rms {
                best_rms = rms;
                best_c1 = c1;
            }
        }
    }

    // Golden-section local polish around best_c1
    let gr = 0.618_033_988_749_895;
    let mut lo = best_c1 - 0.0012;
    let mut hi = best_c1 + 0.0012;
    for _ in 0..36 {
        let m1 = hi - gr * (hi - lo);
        let m2 = lo + gr * (hi - lo);
        let f1 = if apply_c1(&mut work, m1) {
            eval_rms_um(&work).0
        } else {
            1e12
        };
        let f2 = if apply_c1(&mut work, m2) {
            eval_rms_um(&work).0
        } else {
            1e12
        };
        if f1 < f2 {
            hi = m2;
            if f1 < best_rms {
                best_rms = f1;
                best_c1 = m1;
            }
        } else {
            lo = m1;
            if f2 < best_rms {
                best_rms = f2;
                best_c1 = m2;
            }
        }
    }

    apply_c1(scene, best_c1);
    // Also snap detector if present so sensor immediately reflects improved BFL
    let _ = run_autofocus(scene);
    let (final_rms, final_strehl) = eval_rms_um(scene);
    let el_name = scene.elements[idx].name.clone();
    let (r1_f, r2_f) = match scene.elements[idx].kind {
        ElementKind::ThickLens { r1, r2, .. } => (r1, r2),
        _ => (0.0, 0.0),
    };

    Ok(OptimizationSummary {
        kind: OptimizationKind::LensBending,
        element_name: el_name.clone(),
        initial_rms_um: init_rms,
        final_rms_um: final_rms,
        final_strehl,
        message: format!(
            "Optimized '{}' bending (EFL={:.2}mm): R1={:+.2}, R2={:+.2} mm — RMS {:.2} -> {:.2} μm",
            el_name, target_efl, r1_f, r2_f, init_rms, final_rms
        ),
    })
}

/// Optimize front conic K1 + even-asphere A4, A6 via Nelder-Mead Simplex to crush spherical aberration & OPD.
fn run_lens_asphere(
    scene: &mut Scene,
    target_id: Option<u64>,
) -> Result<OptimizationSummary, String> {
    let idx = find_thick_lens_index(scene, target_id)
        .ok_or_else(|| "Select or add a Thick Lens to optimize asphere.".to_string())?;

    let (init_rms, _) = eval_rms_um(scene);
    let mut work = scene.clone();
    for e in &mut work.elements {
        if matches!(e.kind, ElementKind::Detector { .. }) {
            e.enabled = false;
        }
    }

    let (k1_0, a4_0, a6_0) = match work.elements[idx].kind {
        ElementKind::ThickLens {
            k1,
            a4_front,
            a6_front,
            ..
        } => (k1, a4_front, a6_front),
        _ => unreachable!(),
    };

    let apply = |sc: &mut Scene, p: [f64; 3]| {
        if let ElementKind::ThickLens {
            k1,
            a4_front,
            a6_front,
            ..
        } = &mut sc.elements[idx].kind
        {
            *k1 = p[0].clamp(-8.0, 4.0);
            *a4_front = p[1];
            *a6_front = p[2];
        }
    };

    let mut cost_fn = |p: [f64; 3]| -> f64 {
        if !(-8.0..=4.0).contains(&p[0]) {
            return 1e12;
        }
        apply(&mut work, p);
        let tr = trace_scene(&work);
        let an = analyze_optics(&work, &tr);
        if let Some(f) = an.focus {
            let opd_pen = f.opd_rms_waves.unwrap_or(0.0) * 100.0;
            f.rms_spot_radius_um + opd_pen
        } else {
            1e12
        }
    };

    // Two-restart Nelder-Mead Simplex in (K1, A4, A6)
    let p0 = [k1_0, a4_0, a6_0];
    let best_1 = nelder_mead_3d(&mut cost_fn, p0, [0.6, 2e-7, 2e-11], 220);
    let best = nelder_mead_3d(&mut cost_fn, best_1, [0.08, 2e-8, 2e-12], 180);

    apply(scene, best);
    let _ = run_autofocus(scene);
    let (final_rms, final_strehl) = eval_rms_um(scene);
    let el_name = scene.elements[idx].name.clone();

    Ok(OptimizationSummary {
        kind: OptimizationKind::LensAsphere,
        element_name: el_name.clone(),
        initial_rms_um: init_rms,
        final_rms_um: final_rms,
        final_strehl,
        message: format!(
            "Aspherized '{}': K1={:+.4}, A4={:+.3e} — RMS {:.2} -> {:.3} μm (Strehl {:.4})",
            el_name,
            best[0],
            best[1],
            init_rms,
            final_rms,
            final_strehl.unwrap_or(0.0)
        ),
    })
}

fn nelder_mead_3d<F: FnMut([f64; 3]) -> f64>(
    f: &mut F,
    start: [f64; 3],
    scales: [f64; 3],
    max_iters: usize,
) -> [f64; 3] {
    let mut simplex: [([f64; 3], f64); 4] = [
        (start, f(start)),
        ([start[0] + scales[0], start[1], start[2]], 0.0),
        ([start[0], start[1] + scales[1], start[2]], 0.0),
        ([start[0], start[1], start[2] + scales[2]], 0.0),
    ];
    for s in &mut simplex[1..] {
        s.1 = f(s.0);
    }

    for _ in 0..max_iters {
        simplex.sort_by(|a, b| a.1.total_cmp(&b.1));
        if (simplex[3].1 - simplex[0].1).abs() < 1e-9 {
            break;
        }
        let mut c = [0.0; 3];
        for s in &simplex[..3] {
            for (cj, &sj) in c.iter_mut().zip(&s.0) {
                *cj += sj / 3.0;
            }
        }
        let worst = simplex[3].0;
        let xr = [
            c[0] + (c[0] - worst[0]),
            c[1] + (c[1] - worst[1]),
            c[2] + (c[2] - worst[2]),
        ];
        let fr = f(xr);

        if fr < simplex[0].1 {
            let xe = [
                c[0] + 2.0 * (xr[0] - c[0]),
                c[1] + 2.0 * (xr[1] - c[1]),
                c[2] + 2.0 * (xr[2] - c[2]),
            ];
            let fe = f(xe);
            simplex[3] = if fe < fr { (xe, fe) } else { (xr, fr) };
        } else if fr < simplex[2].1 {
            simplex[3] = (xr, fr);
        } else {
            let xc = if fr < simplex[3].1 {
                [
                    c[0] + 0.5 * (xr[0] - c[0]),
                    c[1] + 0.5 * (xr[1] - c[1]),
                    c[2] + 0.5 * (xr[2] - c[2]),
                ]
            } else {
                [
                    c[0] + 0.5 * (worst[0] - c[0]),
                    c[1] + 0.5 * (worst[1] - c[1]),
                    c[2] + 0.5 * (worst[2] - c[2]),
                ]
            };
            let fc = f(xc);
            if fc < simplex[3].1.min(fr) {
                simplex[3] = (xc, fc);
            } else {
                let best = simplex[0].0;
                for s in &mut simplex[1..] {
                    for (sj, &bj) in s.0.iter_mut().zip(&best) {
                        *sj = bj + 0.5 * (*sj - bj);
                    }
                    s.1 = f(s.0);
                }
            }
        }
    }
    simplex.sort_by(|a, b| a.1.total_cmp(&b.1));
    simplex[0].0
}

fn find_thick_lens_index(scene: &Scene, target_id: Option<u64>) -> Option<usize> {
    if let Some(id) = target_id {
        if let Some(i) = scene
            .elements
            .iter()
            .position(|e| e.id == id && matches!(e.kind, ElementKind::ThickLens { .. }))
        {
            return Some(i);
        }
    }
    scene
        .elements
        .iter()
        .position(|e| e.enabled && matches!(e.kind, ElementKind::ThickLens { .. }))
}
