use std::collections::VecDeque;

use crate::optics::elements::{
    Coating, ElementKind, GratingMode, LightSource, OpticalElement, Scene, SourceKind,
};
use crate::optics::geometry::{
    conic_sag, effective_lens_half_height, intersect_conic_local, intersect_segment,
    prism_vertices_local, EPS_T,
};
use crate::optics::material::{fresnel_reflectance, Material};
use crate::optics::Vec2;

const MAX_TOTAL_SEGMENTS: usize = 30_000;

/// One straight ray segment in world coordinates (mm) with exact radiometric and OPL data.
#[derive(Debug, Clone)]
pub struct RaySegment {
    pub start: Vec2,
    pub end: Vec2,
    pub dir: Vec2,
    pub lambda_nm: f64,
    pub n_medium: f64,
    pub power_s_mw: f64,
    pub power_p_mw: f64,
    pub opl_start_mm: f64,
    pub opl_end_mm: f64,
    pub bounce: u32,
    pub is_ghost: bool,
    pub source_id: u64,
    /// Normalized pupil coordinate in [-1, 1] for collimated/fan sources (0 for single/chief ray).
    pub pupil_coord: f64,
    /// True if this segment is the final free-space segment after optical elements (or arriving at detector).
    pub is_terminal: bool,
    /// Element ID hit at the end of this segment, if any.
    pub hit_element_id: Option<u64>,
    /// True if this ray experienced at least one optical deflection (mirror/lens/doublet/prism/grating).
    pub interacted: bool,
}

impl RaySegment {
    #[inline]
    pub fn total_power_mw(&self) -> f64 {
        self.power_s_mw + self.power_p_mw
    }
}

/// Exact ray hit recorded on a Detector surface.
#[derive(Debug, Clone)]
pub struct DetectorHit {
    pub detector_id: u64,
    pub world_pos: Vec2,
    /// Local height along the detector sensor (mm).
    pub local_y: f64,
    pub dir: Vec2,
    /// Angle of incidence relative to detector normal (radians).
    pub incidence_rad: f64,
    pub lambda_nm: f64,
    pub power_s_mw: f64,
    pub power_p_mw: f64,
    pub opl_mm: f64,
    pub bounce: u32,
    pub is_ghost: bool,
    pub source_id: u64,
    pub pupil_coord: f64,
}

impl DetectorHit {
    #[inline]
    pub fn total_power_mw(&self) -> f64 {
        self.power_s_mw + self.power_p_mw
    }
}

/// Surface hit normal for optional visual overlay.
#[derive(Debug, Clone, Copy)]
pub struct SurfaceNormalMark {
    pub pos: Vec2,
    pub normal: Vec2,
}

#[derive(Debug, Clone, Default)]
pub struct TraceResult {
    pub segments: Vec<RaySegment>,
    pub detector_hits: Vec<DetectorHit>,
    pub normals: Vec<SurfaceNormalMark>,
    pub total_emitted_mw: f64,
    pub truncated: bool,
}

#[derive(Debug, Clone)]
struct ActiveRay {
    origin: Vec2,
    dir: Vec2,
    lambda_nm: f64,
    medium: Material,
    power_s: f64,
    power_p: f64,
    initial_power: f64,
    opl_mm: f64,
    bounce: u32,
    is_ghost: bool,
    source_id: u64,
    pupil_coord: f64,
    interacted: bool,
}

#[derive(Debug, Clone, Copy)]
enum SurfaceHitKind {
    Mirror {
        reflectivity: f64,
    },
    /// Oriented dielectric boundary: normal points from `side_a` toward `side_b`.
    Dielectric {
        side_a: Material,
        side_b: Material,
        coating: Coating,
    },
    BeamSplitter {
        reflectivity: f64,
    },
    Grating {
        lines_per_mm: f64,
        max_order: i32,
        mode: GratingMode,
        tangent_world: Vec2,
    },
    Detector {
        local_y: f64,
    },
    Absorb,
}

#[derive(Debug, Clone, Copy)]
struct HitInfo {
    t: f64,
    world_pos: Vec2,
    world_normal: Vec2,
    element_id: u64,
    kind: SurfaceHitKind,
}

/// Trace all enabled sources in the scene using exact f64 non-sequential ray tracing.
pub fn trace_scene(scene: &Scene) -> TraceResult {
    let mut result = TraceResult::default();
    let mut queue: VecDeque<ActiveRay> = VecDeque::new();

    for src in &scene.sources {
        if !src.enabled || src.power_mw <= 0.0 {
            continue;
        }
        emit_source_rays(src, scene.settings.ambient, &mut queue);
        result.total_emitted_mw += src.power_mw;
    }

    let min_frac = scene.settings.min_power_fraction.clamp(1e-9, 0.5);
    let max_len = scene.settings.max_ray_length_mm.max(10.0);

    while let Some(ray) = queue.pop_front() {
        if result.segments.len() >= MAX_TOTAL_SEGMENTS {
            result.truncated = true;
            break;
        }
        let p_tot = ray.power_s + ray.power_p;
        if p_tot <= ray.initial_power * min_frac || p_tot <= 1e-15 {
            continue;
        }

        let hit = find_closest_hit(&ray, &scene.elements, scene.settings.ambient);

        let Some(hit) = hit else {
            let n_med = ray.medium.refractive_index(ray.lambda_nm);
            let end = ray.origin + ray.dir * max_len;
            result.segments.push(RaySegment {
                start: ray.origin,
                end,
                dir: ray.dir,
                lambda_nm: ray.lambda_nm,
                n_medium: n_med,
                power_s_mw: ray.power_s,
                power_p_mw: ray.power_p,
                opl_start_mm: ray.opl_mm,
                opl_end_mm: ray.opl_mm + n_med * max_len,
                bounce: ray.bounce,
                is_ghost: ray.is_ghost,
                source_id: ray.source_id,
                pupil_coord: ray.pupil_coord,
                is_terminal: true,
                hit_element_id: None,
                interacted: ray.interacted,
            });
            continue;
        };

        // Determine exact incident medium index (for dielectric boundaries, use boundary orientation directly).
        let n_seg = match hit.kind {
            SurfaceHitKind::Dielectric { side_a, side_b, .. } => {
                let inc_mat = if ray.dir.dot(hit.world_normal) < 0.0 {
                    side_b
                } else {
                    side_a
                };
                inc_mat.refractive_index(ray.lambda_nm)
            }
            _ => ray.medium.refractive_index(ray.lambda_nm),
        };

        let opl_end = ray.opl_mm + n_seg * hit.t;
        let is_terminal = matches!(
            hit.kind,
            SurfaceHitKind::Detector { .. } | SurfaceHitKind::Absorb
        ) || ray.bounce >= scene.settings.max_bounces;

        result.segments.push(RaySegment {
            start: ray.origin,
            end: hit.world_pos,
            dir: ray.dir,
            lambda_nm: ray.lambda_nm,
            n_medium: n_seg,
            power_s_mw: ray.power_s,
            power_p_mw: ray.power_p,
            opl_start_mm: ray.opl_mm,
            opl_end_mm: opl_end,
            bounce: ray.bounce,
            is_ghost: ray.is_ghost,
            source_id: ray.source_id,
            pupil_coord: ray.pupil_coord,
            is_terminal,
            hit_element_id: Some(hit.element_id),
            interacted: ray.interacted,
        });

        if !ray.is_ghost && result.normals.len() < 4096 {
            let n_facing = if ray.dir.dot(hit.world_normal) < 0.0 {
                hit.world_normal
            } else {
                -hit.world_normal
            };
            result.normals.push(SurfaceNormalMark {
                pos: hit.world_pos,
                normal: n_facing,
            });
        }

        if let SurfaceHitKind::Detector { local_y } = hit.kind {
            let cos_inc = ray.dir.dot(hit.world_normal).abs().clamp(0.0, 1.0);
            result.detector_hits.push(DetectorHit {
                detector_id: hit.element_id,
                world_pos: hit.world_pos,
                local_y,
                dir: ray.dir,
                incidence_rad: cos_inc.acos(),
                lambda_nm: ray.lambda_nm,
                power_s_mw: ray.power_s,
                power_p_mw: ray.power_p,
                opl_mm: opl_end,
                bounce: ray.bounce,
                is_ghost: ray.is_ghost,
                source_id: ray.source_id,
                pupil_coord: ray.pupil_coord,
            });
            continue;
        }

        if matches!(hit.kind, SurfaceHitKind::Absorb) || ray.bounce >= scene.settings.max_bounces {
            continue;
        }

        let next_bounce = ray.bounce + 1;

        match hit.kind {
            SurfaceHitKind::Mirror { reflectivity } => {
                let refl = reflectivity.clamp(0.0, 1.0);
                let n = if ray.dir.dot(hit.world_normal) < 0.0 {
                    hit.world_normal
                } else {
                    -hit.world_normal
                };
                let r_dir = (ray.dir - n * (2.0 * ray.dir.dot(n))).normalized();
                queue.push_back(ActiveRay {
                    origin: hit.world_pos + r_dir * EPS_T,
                    dir: r_dir,
                    lambda_nm: ray.lambda_nm,
                    medium: ray.medium,
                    power_s: ray.power_s * refl,
                    power_p: ray.power_p * refl,
                    initial_power: ray.initial_power,
                    opl_mm: opl_end,
                    bounce: next_bounce,
                    is_ghost: ray.is_ghost,
                    source_id: ray.source_id,
                    pupil_coord: ray.pupil_coord,
                    interacted: true,
                });
            }

            SurfaceHitKind::Dielectric {
                side_a,
                side_b,
                coating,
            } => {
                let entering_a = ray.dir.dot(hit.world_normal) < 0.0;
                let (mat_in, mat_out, n_face) = if entering_a {
                    (side_b, side_a, hit.world_normal)
                } else {
                    (side_a, side_b, -hit.world_normal)
                };
                let n1 = mat_in.refractive_index(ray.lambda_nm);
                let n2 = mat_out.refractive_index(ray.lambda_nm);
                let cos_i = (-ray.dir.dot(n_face)).clamp(0.0, 1.0);

                let (rs_fresnel, rp_fresnel, cos_t_opt) = fresnel_reflectance(n1, n2, cos_i);

                let r_dir = (ray.dir - n_face * (2.0 * ray.dir.dot(n_face))).normalized();

                match cos_t_opt {
                    None => {
                        // Total Internal Reflection: 100% power reflected, stays primary ray (not ghost).
                        queue.push_back(ActiveRay {
                            origin: hit.world_pos + r_dir * EPS_T,
                            dir: r_dir,
                            lambda_nm: ray.lambda_nm,
                            medium: mat_in,
                            power_s: ray.power_s,
                            power_p: ray.power_p,
                            initial_power: ray.initial_power,
                            opl_mm: opl_end,
                            bounce: next_bounce,
                            is_ghost: ray.is_ghost,
                            source_id: ray.source_id,
                            pupil_coord: ray.pupil_coord,
                            interacted: true,
                        });
                    }
                    Some(cos_t) => {
                        let (rs, rp) = match coating {
                            Coating::Uncoated => (rs_fresnel, rp_fresnel),
                            Coating::IdealAR => (0.0, 0.0),
                            Coating::ResidualAR { reflectance } => {
                                let r = reflectance.clamp(0.0, 1.0);
                                (r, r)
                            }
                        };

                        // Exact vector Snell refraction: t = eta * d + (eta * cos_i - cos_t) * n_face
                        let eta = n1 / n2;
                        let t_dir = (ray.dir * eta + n_face * (eta * cos_i - cos_t)).normalized();

                        let ts = 1.0 - rs;
                        let tp = 1.0 - rp;
                        queue.push_back(ActiveRay {
                            origin: hit.world_pos + t_dir * EPS_T,
                            dir: t_dir,
                            lambda_nm: ray.lambda_nm,
                            medium: mat_out,
                            power_s: ray.power_s * ts,
                            power_p: ray.power_p * tp,
                            initial_power: ray.initial_power,
                            opl_mm: opl_end,
                            bounce: next_bounce,
                            is_ghost: ray.is_ghost,
                            source_id: ray.source_id,
                            pupil_coord: ray.pupil_coord,
                            interacted: true,
                        });

                        if scene.settings.trace_fresnel_ghosts {
                            let refl_s = ray.power_s * rs;
                            let refl_p = ray.power_p * rp;
                            if refl_s + refl_p > ray.initial_power * min_frac {
                                queue.push_back(ActiveRay {
                                    origin: hit.world_pos + r_dir * EPS_T,
                                    dir: r_dir,
                                    lambda_nm: ray.lambda_nm,
                                    medium: mat_in,
                                    power_s: refl_s,
                                    power_p: refl_p,
                                    initial_power: ray.initial_power,
                                    opl_mm: opl_end,
                                    bounce: next_bounce,
                                    is_ghost: true,
                                    source_id: ray.source_id,
                                    pupil_coord: ray.pupil_coord,
                                    interacted: true,
                                });
                            }
                        }
                    }
                }
            }

            SurfaceHitKind::BeamSplitter { reflectivity } => {
                let refl = reflectivity.clamp(0.0, 1.0);
                let trans = 1.0 - refl;
                let n = if ray.dir.dot(hit.world_normal) < 0.0 {
                    hit.world_normal
                } else {
                    -hit.world_normal
                };
                let r_dir = (ray.dir - n * (2.0 * ray.dir.dot(n))).normalized();

                if trans > 1e-6 {
                    queue.push_back(ActiveRay {
                        origin: hit.world_pos + ray.dir * EPS_T,
                        dir: ray.dir,
                        lambda_nm: ray.lambda_nm,
                        medium: ray.medium,
                        power_s: ray.power_s * trans,
                        power_p: ray.power_p * trans,
                        initial_power: ray.initial_power,
                        opl_mm: opl_end,
                        bounce: next_bounce,
                        is_ghost: ray.is_ghost,
                        source_id: ray.source_id,
                        pupil_coord: ray.pupil_coord,
                        interacted: true,
                    });
                }
                if refl > 1e-6 {
                    queue.push_back(ActiveRay {
                        origin: hit.world_pos + r_dir * EPS_T,
                        dir: r_dir,
                        lambda_nm: ray.lambda_nm,
                        medium: ray.medium,
                        power_s: ray.power_s * refl,
                        power_p: ray.power_p * refl,
                        initial_power: ray.initial_power,
                        opl_mm: opl_end,
                        bounce: next_bounce,
                        is_ghost: ray.is_ghost,
                        source_id: ray.source_id,
                        pupil_coord: ray.pupil_coord,
                        interacted: true,
                    });
                }
            }

            SurfaceHitKind::Grating {
                lines_per_mm,
                max_order,
                mode,
                tangent_world,
            } => {
                let n_med = ray.medium.refractive_index(ray.lambda_nm);
                let lam_mm = ray.lambda_nm * 1e-6;
                let sin_i = ray.dir.dot(tangent_world);
                let dot_n = ray.dir.dot(hit.world_normal);
                let n_sign = if dot_n >= 0.0 { 1.0 } else { -1.0 };
                let out_n_dir = match mode {
                    GratingMode::Transmission => hit.world_normal * n_sign,
                    GratingMode::Reflection => hit.world_normal * (-n_sign),
                };

                let m_lim = max_order.clamp(0, 5);
                let mut valid_orders: Vec<(i32, Vec2)> = Vec::new();
                for m in -m_lim..=m_lim {
                    let sin_m = sin_i + (m as f64) * lam_mm * lines_per_mm / n_med;
                    if sin_m.abs() < 0.999_999 {
                        let cos_m = (1.0 - sin_m * sin_m).sqrt();
                        let d_out = (out_n_dir * cos_m + tangent_world * sin_m).normalized();
                        valid_orders.push((m, d_out));
                    }
                }
                if !valid_orders.is_empty() {
                    // Energy-conserving order weights (0th and +-1st carry dominant power, higher orders taper).
                    let weights: Vec<f64> = valid_orders
                        .iter()
                        .map(|(m, _)| 1.0 / (1.0 + (*m as f64).powi(2)))
                        .collect();
                    let w_sum: f64 = weights.iter().sum();

                    for ((_m, d_out), w) in valid_orders.into_iter().zip(weights) {
                        let frac = w / w_sum;
                        queue.push_back(ActiveRay {
                            origin: hit.world_pos + d_out * EPS_T,
                            dir: d_out,
                            lambda_nm: ray.lambda_nm,
                            medium: ray.medium,
                            power_s: ray.power_s * frac,
                            power_p: ray.power_p * frac,
                            initial_power: ray.initial_power,
                            opl_mm: opl_end,
                            bounce: next_bounce,
                            is_ghost: ray.is_ghost,
                            source_id: ray.source_id,
                            pupil_coord: ray.pupil_coord,
                            interacted: true,
                        });
                    }
                }
            }

            SurfaceHitKind::Detector { .. } | SurfaceHitKind::Absorb => {}
        }
    }

    result
}

fn emit_source_rays(src: &LightSource, ambient: Material, queue: &mut VecDeque<ActiveRay>) {
    let wavelengths = src.spectrum.wavelengths();
    if wavelengths.is_empty() {
        return;
    }
    let dir0 = Vec2::from_angle(src.angle_deg.to_radians());
    let perp = dir0.perp_ccw();

    let geom_rays: Vec<(Vec2, Vec2, f64)> = match src.kind {
        SourceKind::SingleRay => vec![(src.position, dir0, 0.0)],
        SourceKind::Collimated {
            beam_width,
            ray_count,
        } => {
            let n = ray_count.clamp(1, 201);
            if n == 1 {
                vec![(src.position, dir0, 0.0)]
            } else {
                let half = 0.5 * beam_width.max(0.1);
                (0..n)
                    .map(|i| {
                        let p = -1.0 + 2.0 * (i as f64) / ((n - 1) as f64);
                        (src.position + perp * (p * half), dir0, p)
                    })
                    .collect()
            }
        }
        SourceKind::PointFan {
            half_angle_deg,
            ray_count,
        } => {
            let n = ray_count.clamp(1, 201);
            if n == 1 {
                vec![(src.position, dir0, 0.0)]
            } else {
                let half_rad = half_angle_deg.clamp(0.05, 89.0).to_radians();
                let base_rad = src.angle_deg.to_radians();
                (0..n)
                    .map(|i| {
                        let p = -1.0 + 2.0 * (i as f64) / ((n - 1) as f64);
                        let d = Vec2::from_angle(base_rad + p * half_rad);
                        (src.position, d, p)
                    })
                    .collect()
            }
        }
    };

    let total_rays = (geom_rays.len() * wavelengths.len()) as f64;
    let per_ray_power = src.power_mw / total_rays;
    let (ps, pp) = src.polarization.split_power(per_ray_power);

    for &lam in &wavelengths {
        for &(origin, dir, pupil_coord) in &geom_rays {
            queue.push_back(ActiveRay {
                origin,
                dir,
                lambda_nm: lam,
                medium: ambient,
                power_s: ps,
                power_p: pp,
                initial_power: per_ray_power,
                opl_mm: 0.0,
                bounce: 0,
                is_ghost: false,
                source_id: src.id,
                pupil_coord,
                interacted: false,
            });
        }
    }
}

fn find_closest_hit(
    ray: &ActiveRay,
    elements: &[OpticalElement],
    ambient: Material,
) -> Option<HitInfo> {
    let mut best: Option<HitInfo> = None;

    for el in elements {
        if !el.enabled {
            continue;
        }
        if let Some(hit) = intersect_element(ray, el, ambient) {
            if best.is_none_or(|b| hit.t < b.t) {
                best = Some(hit);
            }
        }
    }
    best
}

fn intersect_element(
    ray: &ActiveRay,
    el: &OpticalElement,
    ambient: Material,
) -> Option<HitInfo> {
    let lo = el.world_to_local(ray.origin);
    let ld = el.dir_world_to_local(ray.dir);
    let mut best: Option<HitInfo> = None;

    let mut consider = |t: f64, local_pt: Vec2, local_n: Vec2, kind: SurfaceHitKind| {
        if best.is_none_or(|b| t < b.t) {
            best = Some(HitInfo {
                t,
                world_pos: el.local_to_world(local_pt),
                world_normal: el.dir_local_to_world(local_n).normalized(),
                element_id: el.id,
                kind,
            });
        }
    };

    match el.kind {
        ElementKind::Mirror {
            radius,
            conic,
            half_height,
            reflectivity,
        } => {
            if let Some((t, pt, n)) =
                intersect_conic_local(lo, ld, 0.0, radius, conic, half_height.max(0.2))
            {
                consider(t, pt, n, SurfaceHitKind::Mirror { reflectivity });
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
            coating,
        } => {
            let tc = thickness.max(0.2);
            let h = effective_lens_half_height(half_height, r1, k1, r2, k2, tc);
            let x1 = -0.5 * tc;
            let x2 = 0.5 * tc;

            if let Some((t, pt, n)) = intersect_conic_local(lo, ld, x1, r1, k1, h) {
                consider(
                    t,
                    pt,
                    n,
                    SurfaceHitKind::Dielectric {
                        side_a: material,
                        side_b: ambient,
                        coating,
                    },
                );
            }
            if let Some((t, pt, n_minus_x)) = intersect_conic_local(lo, ld, x2, r2, k2, h) {
                // Outward normal of back surface points +x (from glass side_a into ambient side_b).
                consider(
                    t,
                    pt,
                    -n_minus_x,
                    SurfaceHitKind::Dielectric {
                        side_a: material,
                        side_b: ambient,
                        coating,
                    },
                );
            }
            // Absorbing blackened ground lens edges (top and bottom rims).
            let z1 = conic_sag(h, r1, k1).unwrap_or(0.0);
            let z2 = conic_sag(h, r2, k2).unwrap_or(0.0);
            let top_a = Vec2::new(x1 + z1, h);
            let top_b = Vec2::new(x2 + z2, h);
            let bot_a = Vec2::new(x1 + z1, -h);
            let bot_b = Vec2::new(x2 + z2, -h);
            if let Some((t, pt, n)) = intersect_segment(lo, ld, top_a, top_b) {
                consider(t, pt, n, SurfaceHitKind::Absorb);
            }
            if let Some((t, pt, n)) = intersect_segment(lo, ld, bot_b, bot_a) {
                consider(t, pt, n, SurfaceHitKind::Absorb);
            }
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
            let t1 = t1.max(0.2);
            let t2 = t2.max(0.2);
            let h = effective_lens_half_height(half_height, r1, 0.0, r2, 0.0, t1)
                .min(effective_lens_half_height(half_height, r2, 0.0, r3, 0.0, t2));
            let x1 = -0.5 * (t1 + t2);
            let x2 = x1 + t1;
            let x3 = x2 + t2;

            if let Some((t, pt, n)) = intersect_conic_local(lo, ld, x1, r1, 0.0, h) {
                consider(
                    t,
                    pt,
                    n,
                    SurfaceHitKind::Dielectric {
                        side_a: mat1,
                        side_b: ambient,
                        coating,
                    },
                );
            }
            if let Some((t, pt, n_minus_x)) = intersect_conic_local(lo, ld, x2, r2, 0.0, h) {
                // Cemented interface: normal points +x from mat1 (left) to mat2 (right).
                consider(
                    t,
                    pt,
                    -n_minus_x,
                    SurfaceHitKind::Dielectric {
                        side_a: mat1,
                        side_b: mat2,
                        coating,
                    },
                );
            }
            if let Some((t, pt, n_minus_x)) = intersect_conic_local(lo, ld, x3, r3, 0.0, h) {
                consider(
                    t,
                    pt,
                    -n_minus_x,
                    SurfaceHitKind::Dielectric {
                        side_a: mat2,
                        side_b: ambient,
                        coating,
                    },
                );
            }
            let z1 = conic_sag(h, r1, 0.0).unwrap_or(0.0);
            let z2 = conic_sag(h, r2, 0.0).unwrap_or(0.0);
            let z3 = conic_sag(h, r3, 0.0).unwrap_or(0.0);
            for (xa, xb) in [(x1 + z1, x2 + z2), (x2 + z2, x3 + z3)] {
                if let Some((t, pt, n)) =
                    intersect_segment(lo, ld, Vec2::new(xa, h), Vec2::new(xb, h))
                {
                    consider(t, pt, n, SurfaceHitKind::Absorb);
                }
                if let Some((t, pt, n)) =
                    intersect_segment(lo, ld, Vec2::new(xb, -h), Vec2::new(xa, -h))
                {
                    consider(t, pt, n, SurfaceHitKind::Absorb);
                }
            }
        }

        ElementKind::Prism {
            apex_deg,
            side_length,
            material,
            coating,
        } => {
            let verts = prism_vertices_local(apex_deg, side_length.max(2.0));
            for i in 0..3 {
                let a = verts[i];
                let b = verts[(i + 1) % 3];
                if let Some((t, pt, n_out)) = intersect_segment(lo, ld, a, b) {
                    consider(
                        t,
                        pt,
                        n_out,
                        SurfaceHitKind::Dielectric {
                            side_a: material,
                            side_b: ambient,
                            coating,
                        },
                    );
                }
            }
        }

        ElementKind::BeamSplitter {
            half_height,
            reflectivity,
        } => {
            let h = half_height.max(0.5);
            if let Some((t, pt, n)) = intersect_conic_local(lo, ld, 0.0, 0.0, 0.0, h) {
                consider(t, pt, n, SurfaceHitKind::BeamSplitter { reflectivity });
            }
        }

        ElementKind::Aperture {
            opening_half_height,
            outer_half_height,
        } => {
            let inner = opening_half_height.max(0.0);
            let outer = outer_half_height.max(inner + 0.5);
            if let Some((t, pt, n)) = intersect_conic_local(lo, ld, 0.0, 0.0, 0.0, outer) {
                if pt.y.abs() >= inner {
                    consider(t, pt, n, SurfaceHitKind::Absorb);
                }
            }
        }

        ElementKind::Grating {
            half_height,
            lines_per_mm,
            max_order,
            mode,
        } => {
            let h = half_height.max(0.5);
            if let Some((t, pt, n)) = intersect_conic_local(lo, ld, 0.0, 0.0, 0.0, h) {
                let tangent_world = el.dir_local_to_world(Vec2::Y).normalized();
                consider(
                    t,
                    pt,
                    n,
                    SurfaceHitKind::Grating {
                        lines_per_mm: lines_per_mm.max(0.0),
                        max_order,
                        mode,
                        tangent_world,
                    },
                );
            }
        }

        ElementKind::Detector { half_height } => {
            let h = half_height.max(0.5);
            if let Some((t, pt, n)) = intersect_conic_local(lo, ld, 0.0, 0.0, 0.0, h) {
                consider(t, pt, n, SurfaceHitKind::Detector { local_y: pt.y });
            }
        }
    }

    best
}
