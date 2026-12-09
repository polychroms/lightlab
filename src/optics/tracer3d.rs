use std::collections::VecDeque;

use serde::{Deserialize, Serialize};

use crate::optics::elements::{
    Coating, ElementKind, Frame3D, GratingMode, LightSource, OpticalElement, PolarizerKind, Scene,
    SourceKind,
};
use crate::optics::geometry::{
    conic_asphere_sag, conic_asphere_slope, conic_max_semi_aperture, conic_sag,
    curvature_from_radius, effective_lens_half_height, effective_lens_half_height_asph,
    prism_vertices_local, Asphere, EPS_T,
};
use crate::optics::material::{fresnel_full, Material};
use crate::optics::{Stokes, Vec3, LAMBDA_D};

const MAX_TOTAL_SEGMENTS_3D: usize = 60_000;

/// Half-extrusion depth (mm) of a 3D solid prism along local +/-Z.
#[inline]
pub fn prism_half_z(side_length: f64) -> f64 {
    (side_length.max(2.0) * 0.42).clamp(8.0, 42.0)
}

/// Half-height (mm) along local +/-Z for square/rectangular plates (BeamSplitter, Grating, Detector).
#[inline]
pub fn plate_half_z(half_height: f64) -> f64 {
    half_height.clamp(4.0, 42.0)
}

/// Sampling pattern across a 3D beam pupil.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PupilPattern3D {
    /// True 3D concentric hexagonal circular pupil (filling y^2 + z^2 <= R^2).
    CircularHex,
    /// Cross-hair (meridional Y + sagittal Z axes) for ultra-clean inspection.
    CrossAxes,
}

/// Configuration for the real 3D skew-ray optical tracer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Trace3DConfig {
    /// Concentric ring count for CircularHex (1 -> 7, 2 -> 19, 3 -> 37, 4 -> 61, 5 -> 91 rays).
    pub pupil_rings: usize,
    pub pattern: PupilPattern3D,
}

impl Default for Trace3DConfig {
    fn default() -> Self {
        Self {
            pupil_rings: 3,
            pattern: PupilPattern3D::CircularHex,
        }
    }
}

/// One 3D straight optical ray segment in world coordinates (mm).
#[derive(Debug, Clone)]
pub struct RaySegment3D {
    pub start: Vec3,
    pub end: Vec3,
    pub dir: Vec3,
    pub lambda_nm: f64,
    pub n_medium: f64,
    pub stokes: Stokes,
    pub opl_start_mm: f64,
    pub opl_end_mm: f64,
    pub phase_shift_rad: f64,
    pub bounce: u32,
    pub is_ghost: bool,
    pub source_id: u64,
    pub is_terminal: bool,
    pub hit_element_id: Option<u64>,
    pub interacted: bool,
}

impl RaySegment3D {
    #[inline]
    pub fn total_power_mw(&self) -> f64 {
        self.stokes.power()
    }
}

/// Exact 3D ray hit logged on a Detector screen (with 2D local_y, local_z spot coordinates).
#[derive(Debug, Clone)]
pub struct DetectorHit3D {
    pub detector_id: u64,
    pub world_pos: Vec3,
    pub local_y: f64,
    pub local_z: f64,
    pub dir: Vec3,
    pub incidence_rad: f64,
    pub lambda_nm: f64,
    pub stokes: Stokes,
    pub opl_mm: f64,
    pub phase_shift_rad: f64,
    pub bounce: u32,
    pub is_ghost: bool,
    pub source_id: u64,
}

impl DetectorHit3D {
    #[inline]
    pub fn total_power_mw(&self) -> f64 {
        self.stokes.power()
    }
}

#[derive(Debug, Clone, Default)]
pub struct TraceResult3D {
    pub segments: Vec<RaySegment3D>,
    pub detector_hits: Vec<DetectorHit3D>,
    pub total_emitted_mw: f64,
    pub truncated: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct FocusMetrics3D {
    pub best_focus_pos: Vec3,
    pub rms_spot_radius_um: f64,
    pub geo_spot_radius_um: f64,
    pub marginal_na: f64,
    pub opd_pv_waves: Option<f64>,
    pub opd_rms_waves: Option<f64>,
    pub strehl_ratio: Option<f64>,
    pub ray_count: usize,
}

#[derive(Debug, Clone, Copy, Serialize)]
pub struct SpotHit3D {
    pub local_y_mm: f64,
    pub local_z_mm: f64,
    pub lambda_nm: f64,
    pub power_mw: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct DetectorMetrics3D {
    pub detector_id: u64,
    pub detector_name: String,
    pub half_y_mm: f64,
    pub half_z_mm: f64,
    pub hit_count: usize,
    pub total_power_mw: f64,
    pub throughput_pct: f64,
    pub stokes: Stokes,
    pub dop: f64,
    pub centroid_y_mm: f64,
    pub centroid_z_mm: f64,
    pub rms_spot_radius_um: f64,
    pub geo_spot_radius_um: f64,
    pub opl_spread_um: f64,
    pub spot_hits: Vec<SpotHit3D>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Analysis3D {
    pub primary_lambda_nm: f64,
    pub segment_count: usize,
    pub total_emitted_mw: f64,
    pub truncated: bool,
    pub focus: Option<FocusMetrics3D>,
    pub detector: Option<DetectorMetrics3D>,
}

// ============================================================================
// EXACT 3D ANALYTICAL SURFACE INTERSECTIONS (shared by optical & camera tracers)
// ============================================================================

/// Exact 3D surface normal oriented toward local -x for a rotationally symmetric
/// conic + even-asphere surface `x - x_v = sag(r)` where `r = hypot(y, z)`.
#[inline]
pub fn surface_normal_3d_minus_x(
    y: f64,
    z: f64,
    radius: f64,
    conic: f64,
    asph: Asphere,
    z_sag: f64,
) -> Vec3 {
    let c = curvature_from_radius(radius);
    if !asph.is_nonzero() {
        if c == 0.0 {
            return Vec3::new(-1.0, 0.0, 0.0);
        }
        let nx = -(1.0 - (1.0 + conic) * c * z_sag);
        return Vec3::new(nx, c * y, c * z).normalized();
    }
    let r = y.hypot(z);
    if r < 1e-12 {
        return Vec3::new(-1.0, 0.0, 0.0);
    }
    if let Some(ds_dr) = conic_asphere_slope(r, radius, conic, asph) {
        Vec3::new(-1.0, ds_dr * (y / r), ds_dr * (z / r)).normalized()
    } else {
        Vec3::new(-1.0, 0.0, 0.0)
    }
}

/// Exact intersection of a local-space 3D ray with a circular conic + even-asphere surface
/// of revolution around local `x`, with optional central bore `hole_r` and outer aperture `max_r`.
#[allow(clippy::too_many_arguments)]
pub fn intersect_conic_asphere_3d(
    origin: Vec3,
    dir: Vec3,
    x_vertex: f64,
    radius: f64,
    conic: f64,
    asph: Asphere,
    hole_r: f64,
    max_r: f64,
) -> Option<(f64, Vec3, Vec3)> {
    let c = curvature_from_radius(radius);
    let x0 = origin.x - x_vertex;
    let y0 = origin.y;
    let z0 = origin.z;
    let h_lim = max_r.min(conic_max_semi_aperture(radius, conic));
    let hole = hole_r.max(0.0);

    let mut seeds = [f64::NAN; 3];
    let mut n_seeds = 0usize;

    if c == 0.0 {
        if dir.x.abs() >= 1e-14 {
            seeds[0] = -x0 / dir.x;
            n_seeds = 1;
        }
    } else {
        let k1 = 1.0 + conic;
        let a = c * (k1 * dir.x * dir.x + dir.y * dir.y + dir.z * dir.z);
        let b = 2.0 * (c * (k1 * x0 * dir.x + y0 * dir.y + z0 * dir.z) - dir.x);
        let cc = c * (k1 * x0 * x0 + y0 * y0 + z0 * z0) - 2.0 * x0;

        if a.abs() < 1e-14 {
            if b.abs() > 1e-14 {
                seeds[0] = -cc / b;
                n_seeds = 1;
            }
        } else {
            let disc = b * b - 4.0 * a * cc;
            if disc >= 0.0 {
                let sqrt_d = disc.sqrt();
                let q = -0.5 * (b + if b >= 0.0 { sqrt_d } else { -sqrt_d });
                if q.abs() > 1e-15 {
                    seeds[0] = q / a;
                    seeds[1] = cc / q;
                    n_seeds = 2;
                } else {
                    seeds[0] = -b / (2.0 * a);
                    n_seeds = 1;
                }
            }
        }
    }

    if asph.is_nonzero() && dir.x.abs() > 1e-12 && n_seeds < 3 {
        seeds[n_seeds] = -x0 / dir.x;
        n_seeds += 1;
    }

    let k1 = 1.0 + conic;
    let mut best_t = f64::INFINITY;
    let mut best_pt = Vec3::ZERO;
    let mut best_n = Vec3::ZERO;

    for &t_init in &seeds[..n_seeds] {
        if !t_init.is_finite() {
            continue;
        }
        let mut t = t_init;

        if asph.is_nonzero() {
            let mut converged = false;
            for _ in 0..14 {
                let y = y0 + t * dir.y;
                let z = z0 + t * dir.z;
                let r = y.hypot(z);
                let r_clamped = r.min(h_lim);
                let Some(s) = conic_asphere_sag(r_clamped, radius, conic, asph) else {
                    break;
                };
                let xs = x0 + t * dir.x;
                let res = xs - s;
                if res.abs() < 1e-13 {
                    converged = true;
                    break;
                }
                let Some(ds_dr) = conic_asphere_slope(r_clamped, radius, conic, asph) else {
                    break;
                };
                let dr_dt = if r > 1e-12 {
                    (y * dir.y + z * dir.z) / r
                } else {
                    0.0
                };
                let df_dt = dir.x - ds_dr * dr_dt;
                if df_dt.abs() < 1e-14 {
                    break;
                }
                t -= res / df_dt;
            }
            if !converged {
                let r_chk = (y0 + t * dir.y).hypot(z0 + t * dir.z);
                if let Some(s) = conic_asphere_sag(r_chk, radius, conic, asph) {
                    if ((x0 + t * dir.x) - s).abs() > 1e-8 {
                        continue;
                    }
                } else {
                    continue;
                }
            }
        }

        if !t.is_finite() || t <= EPS_T || t >= best_t {
            continue;
        }
        let xs = x0 + t * dir.x;
        let y = y0 + t * dir.y;
        let z = z0 + t * dir.z;
        let r = y.hypot(z);
        if r > h_lim + 1e-9 || (hole > 0.0 && r < hole - 1e-9) {
            continue;
        }
        if !asph.is_nonzero() && c != 0.0 && 1.0 - k1 * c * xs < -1e-9 {
            continue;
        }

        best_t = t;
        best_pt = Vec3::new(x_vertex + xs, y, z);
        best_n = surface_normal_3d_minus_x(y, z, radius, conic, asph, xs);
    }

    if best_t.is_finite() {
        Some((best_t, best_pt, best_n))
    } else {
        None
    }
}

/// Exact intersection of a 3D local ray with a finite open circular cylinder `y^2 + z^2 = r^2`
/// spanning `x in [x_min, x_max]`. Returns `(t, pt, outward_radial_normal)`.
pub fn intersect_cylinder_rim_3d(
    origin: Vec3,
    dir: Vec3,
    x_min: f64,
    x_max: f64,
    radius_h: f64,
) -> Option<(f64, Vec3, Vec3)> {
    let (xa, xb) = if x_min <= x_max {
        (x_min, x_max)
    } else {
        (x_max, x_min)
    };
    if xb - xa < 1e-7 {
        return None;
    }
    let a = dir.y * dir.y + dir.z * dir.z;
    if a < 1e-14 {
        return None;
    }
    let b = 2.0 * (origin.y * dir.y + origin.z * dir.z);
    let c = origin.y * origin.y + origin.z * origin.z - radius_h * radius_h;
    let disc = b * b - 4.0 * a * c;
    if disc < 0.0 {
        return None;
    }
    let sd = disc.sqrt();
    let inv2a = 0.5 / a;
    let roots = [(-b - sd) * inv2a, (-b + sd) * inv2a];
    for t in roots {
        if t > EPS_T {
            let pt = origin + dir * t;
            if pt.x >= xa - 1e-7 && pt.x <= xb + 1e-7 {
                let inv_r = 1.0 / radius_h.max(1e-9);
                let n = Vec3::new(0.0, pt.y * inv_r, pt.z * inv_r).normalized();
                return Some((t, pt, n));
            }
        }
    }
    None
}

/// Exact intersection of a 3D local ray with a finite planar rectangle at `x = 0`,
/// `|y| <= half_y`, `|z| <= half_z`. Normal points toward local `-x`.
pub fn intersect_rect_plate_3d(
    origin: Vec3,
    dir: Vec3,
    half_y: f64,
    half_z: f64,
) -> Option<(f64, Vec3, Vec3)> {
    if dir.x.abs() < 1e-14 {
        return None;
    }
    let t = -origin.x / dir.x;
    if t <= EPS_T {
        return None;
    }
    let pt = origin + dir * t;
    if pt.y.abs() <= half_y + 1e-9 && pt.z.abs() <= half_z + 1e-9 {
        Some((t, pt, Vec3::new(-1.0, 0.0, 0.0)))
    } else {
        None
    }
}

/// Effective half-extrusion depth (mm) for a 3D prism, honoring optional `Transform3D::extrude_half_z`.
#[inline]
pub fn prism_half_z_eff(side_length: f64, extrude_override: f64) -> f64 {
    if extrude_override > 1.0 {
        extrude_override
    } else {
        prism_half_z(side_length)
    }
}

/// Exact intersection of a 3D local ray with a solid extruded triangular prism
/// with explicit half-extrusion `half_z`. Returns `(t, local_pt, outward_normal)`.
pub fn intersect_prism_3d_h(
    origin: Vec3,
    dir: Vec3,
    apex_deg: f64,
    side_length: f64,
    hz: f64,
) -> Option<(f64, Vec3, Vec3)> {
    let verts = prism_vertices_local(apex_deg, side_length.max(2.0));
    let mut best: Option<(f64, Vec3, Vec3)> = None;

    // 3 rectangular side faces extruded along Z
    for i in 0..3 {
        let a = verts[i];
        let b = verts[(i + 1) % 3];
        let e = b - a;
        let e_len_sq = e.norm_sq();
        if e_len_sq < 1e-14 {
            continue;
        }
        // Outward normal in XY plane for CCW triangle (verts are CCW: bot-left -> bot-right -> top)
        let n_xy = crate::optics::Vec2::new(e.y, -e.x).normalized();
        let denom = dir.x * n_xy.x + dir.y * n_xy.y;
        if denom.abs() < 1e-14 {
            continue;
        }
        let t = ((a.x - origin.x) * n_xy.x + (a.y - origin.y) * n_xy.y) / denom;
        if t <= EPS_T || best.is_some_and(|b_hit| t >= b_hit.0) {
            continue;
        }
        let pt = origin + dir * t;
        if pt.z.abs() > hz + 1e-9 {
            continue;
        }
        let u = ((pt.x - a.x) * e.x + (pt.y - a.y) * e.y) / e_len_sq;
        if (-1e-9..=1.0 + 1e-9).contains(&u) {
            best = Some((t, pt, Vec3::new(n_xy.x, n_xy.y, 0.0)));
        }
    }

    // 2 triangular end caps at z = +hz and z = -hz
    if dir.z.abs() > 1e-14 {
        for (z_cap, nz) in [(hz, 1.0), (-hz, -1.0)] {
            let t = (z_cap - origin.z) / dir.z;
            if t <= EPS_T || best.is_some_and(|b_hit| t >= b_hit.0) {
                continue;
            }
            let pt = origin + dir * t;
            if point_in_triangle_2d(pt.x, pt.y, &verts) {
                best = Some((t, pt, Vec3::new(0.0, 0.0, nz)));
            }
        }
    }

    best
}

/// Exact intersection of a 3D local ray with a solid extruded triangular prism
/// (3 rectangular side faces + 2 triangular Z end caps).
/// Returns `(t, local_pt, outward_normal)`.
pub fn intersect_prism_3d(
    origin: Vec3,
    dir: Vec3,
    apex_deg: f64,
    side_length: f64,
) -> Option<(f64, Vec3, Vec3)> {
    intersect_prism_3d_h(origin, dir, apex_deg, side_length, prism_half_z(side_length))
}

#[inline]
fn point_in_triangle_2d(px: f64, py: f64, v: &[crate::optics::Vec2; 3]) -> bool {
    let c0 = (v[1].x - v[0].x) * (py - v[0].y) - (v[1].y - v[0].y) * (px - v[0].x);
    let c1 = (v[2].x - v[1].x) * (py - v[1].y) - (v[2].y - v[1].y) * (px - v[1].x);
    let c2 = (v[0].x - v[2].x) * (py - v[2].y) - (v[0].y - v[2].y) * (px - v[2].x);
    c0 >= -1e-9 && c1 >= -1e-9 && c2 >= -1e-9
}

// ============================================================================
// REAL 3D NON-SEQUENTIAL OPTICAL RAY TRACER
// ============================================================================

#[derive(Debug, Clone)]
struct ActiveRay3D {
    origin: Vec3,
    dir: Vec3,
    lambda_nm: f64,
    medium: Material,
    stokes: Stokes,
    initial_power: f64,
    opl_mm: f64,
    phase_shift_rad: f64,
    bounce: u32,
    is_ghost: bool,
    source_id: u64,
    interacted: bool,
}

#[derive(Debug, Clone, Copy)]
enum SurfaceHitKind3D {
    Mirror {
        reflectivity: f64,
    },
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
        disp_world: Vec3,
    },
    Waveplate {
        kind: PolarizerKind,
        axis_deg: f64,
        forward_axis_world: Vec3,
    },
    Detector {
        local_y: f64,
        local_z: f64,
    },
    Absorb,
}

#[derive(Debug, Clone, Copy)]
struct HitInfo3D {
    t: f64,
    world_pos: Vec3,
    world_normal: Vec3,
    element_id: u64,
    kind: SurfaceHitKind3D,
}

/// Trace all enabled sources in full 3D (`f64` skew rays, 3D conics/aspheres, 3D prisms, 3D Fresnel & TIR).
pub fn trace_scene_3d(scene: &Scene, cfg: Trace3DConfig) -> TraceResult3D {
    let mut result = TraceResult3D::default();
    let mut queue: VecDeque<ActiveRay3D> = VecDeque::new();

    for src in &scene.sources {
        if !src.enabled || src.power_mw <= 0.0 {
            continue;
        }
        let frame = scene.source_frame_3d(src);
        emit_source_rays_3d(src, &frame, scene.settings.ambient, cfg, &mut queue);
        result.total_emitted_mw += src.power_mw;
    }

    let frames: Vec<(usize, Frame3D)> = scene
        .elements
        .iter()
        .enumerate()
        .filter(|(_, e)| e.enabled)
        .map(|(idx, e)| (idx, scene.element_frame_3d(e)))
        .collect();

    let min_frac = scene.settings.min_power_fraction.clamp(1e-9, 0.5);
    let max_len = scene.settings.max_ray_length_mm.max(10.0);

    while let Some(ray) = queue.pop_front() {
        if result.segments.len() >= MAX_TOTAL_SEGMENTS_3D {
            result.truncated = true;
            break;
        }
        let p_tot = ray.stokes.power();
        if p_tot <= ray.initial_power * min_frac || p_tot <= 1e-15 {
            continue;
        }

        let hit = find_closest_hit_3d(&ray, scene, &frames);
        let Some(hit) = hit else {
            let n_med = ray.medium.refractive_index(ray.lambda_nm);
            let end = ray.origin + ray.dir * max_len;
            result.segments.push(RaySegment3D {
                start: ray.origin,
                end,
                dir: ray.dir,
                lambda_nm: ray.lambda_nm,
                n_medium: n_med,
                stokes: ray.stokes,
                opl_start_mm: ray.opl_mm,
                opl_end_mm: ray.opl_mm + n_med * max_len,
                phase_shift_rad: ray.phase_shift_rad,
                bounce: ray.bounce,
                is_ghost: ray.is_ghost,
                source_id: ray.source_id,
                is_terminal: true,
                hit_element_id: None,
                interacted: ray.interacted,
            });
            continue;
        };

        let n_seg = match hit.kind {
            SurfaceHitKind3D::Dielectric { side_a, side_b, .. } => {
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
        let is_terminal = matches!(hit.kind, SurfaceHitKind3D::Detector { .. });

        result.segments.push(RaySegment3D {
            start: ray.origin,
            end: hit.world_pos,
            dir: ray.dir,
            lambda_nm: ray.lambda_nm,
            n_medium: n_seg,
            stokes: ray.stokes,
            opl_start_mm: ray.opl_mm,
            opl_end_mm: opl_end,
            phase_shift_rad: ray.phase_shift_rad,
            bounce: ray.bounce,
            is_ghost: ray.is_ghost,
            source_id: ray.source_id,
            is_terminal,
            hit_element_id: Some(hit.element_id),
            interacted: ray.interacted,
        });

        if let SurfaceHitKind3D::Detector { local_y, local_z } = hit.kind {
            let cos_inc = ray.dir.dot(hit.world_normal).abs().clamp(0.0, 1.0);
            result.detector_hits.push(DetectorHit3D {
                detector_id: hit.element_id,
                world_pos: hit.world_pos,
                local_y,
                local_z,
                dir: ray.dir,
                incidence_rad: cos_inc.acos(),
                lambda_nm: ray.lambda_nm,
                stokes: ray.stokes,
                opl_mm: opl_end,
                phase_shift_rad: ray.phase_shift_rad,
                bounce: ray.bounce,
                is_ghost: ray.is_ghost,
                source_id: ray.source_id,
            });
            continue;
        }

        if matches!(hit.kind, SurfaceHitKind3D::Absorb) || ray.bounce >= scene.settings.max_bounces
        {
            continue;
        }
        let next_bounce = ray.bounce + 1;

        match hit.kind {
            SurfaceHitKind3D::Mirror { reflectivity } => {
                let refl = reflectivity.clamp(0.0, 1.0);
                let n = if ray.dir.dot(hit.world_normal) < 0.0 {
                    hit.world_normal
                } else {
                    -hit.world_normal
                };
                let r_dir = ray.dir.reflect(n).normalized();
                queue.push_back(ActiveRay3D {
                    origin: hit.world_pos + r_dir * EPS_T,
                    dir: r_dir,
                    lambda_nm: ray.lambda_nm,
                    medium: ray.medium,
                    stokes: ray.stokes.apply_interface(refl, refl, std::f64::consts::PI),
                    initial_power: ray.initial_power,
                    opl_mm: opl_end,
                    phase_shift_rad: ray.phase_shift_rad + std::f64::consts::PI,
                    bounce: next_bounce,
                    is_ghost: ray.is_ghost,
                    source_id: ray.source_id,
                    interacted: true,
                });
            }

            SurfaceHitKind3D::Dielectric {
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
                let (rs_f, rp_f, cos_t_opt, delta_refl) = fresnel_full(n1, n2, cos_i);
                let r_dir = ray.dir.reflect(n_face).normalized();

                match cos_t_opt {
                    None => {
                        queue.push_back(ActiveRay3D {
                            origin: hit.world_pos + r_dir * EPS_T,
                            dir: r_dir,
                            lambda_nm: ray.lambda_nm,
                            medium: mat_in,
                            stokes: ray.stokes.apply_interface(1.0, 1.0, delta_refl),
                            initial_power: ray.initial_power,
                            opl_mm: opl_end,
                            phase_shift_rad: ray.phase_shift_rad,
                            bounce: next_bounce,
                            is_ghost: ray.is_ghost,
                            source_id: ray.source_id,
                            interacted: true,
                        });
                    }
                    Some(cos_t) => {
                        let (rs, rp) = match coating {
                            Coating::Uncoated => (rs_f, rp_f),
                            Coating::IdealAR => (0.0, 0.0),
                            Coating::ResidualAR { reflectance } => {
                                let r = reflectance.clamp(0.0, 1.0);
                                (r, r)
                            }
                        };
                        let eta = n1 / n2;
                        let t_dir = (ray.dir * eta + n_face * (eta * cos_i - cos_t)).normalized();
                        queue.push_back(ActiveRay3D {
                            origin: hit.world_pos + t_dir * EPS_T,
                            dir: t_dir,
                            lambda_nm: ray.lambda_nm,
                            medium: mat_out,
                            stokes: ray.stokes.apply_interface(1.0 - rp, 1.0 - rs, 0.0),
                            initial_power: ray.initial_power,
                            opl_mm: opl_end,
                            phase_shift_rad: ray.phase_shift_rad,
                            bounce: next_bounce,
                            is_ghost: ray.is_ghost,
                            source_id: ray.source_id,
                            interacted: true,
                        });
                        if scene.settings.trace_fresnel_ghosts {
                            let stokes_r = ray.stokes.apply_interface(rp, rs, delta_refl);
                            if stokes_r.power() > ray.initial_power * min_frac {
                                let ext_shift = if n2 > n1 { std::f64::consts::PI } else { 0.0 };
                                queue.push_back(ActiveRay3D {
                                    origin: hit.world_pos + r_dir * EPS_T,
                                    dir: r_dir,
                                    lambda_nm: ray.lambda_nm,
                                    medium: mat_in,
                                    stokes: stokes_r,
                                    initial_power: ray.initial_power,
                                    opl_mm: opl_end,
                                    phase_shift_rad: ray.phase_shift_rad + ext_shift,
                                    bounce: next_bounce,
                                    is_ghost: true,
                                    source_id: ray.source_id,
                                    interacted: true,
                                });
                            }
                        }
                    }
                }
            }

            SurfaceHitKind3D::BeamSplitter { reflectivity } => {
                let refl = reflectivity.clamp(0.0, 1.0);
                let trans = 1.0 - refl;
                let n = if ray.dir.dot(hit.world_normal) < 0.0 {
                    hit.world_normal
                } else {
                    -hit.world_normal
                };
                let r_dir = ray.dir.reflect(n).normalized();
                if trans > 1e-6 {
                    queue.push_back(ActiveRay3D {
                        origin: hit.world_pos + ray.dir * EPS_T,
                        dir: ray.dir,
                        lambda_nm: ray.lambda_nm,
                        medium: ray.medium,
                        stokes: ray.stokes.scale(trans),
                        initial_power: ray.initial_power,
                        opl_mm: opl_end,
                        phase_shift_rad: ray.phase_shift_rad,
                        bounce: next_bounce,
                        is_ghost: ray.is_ghost,
                        source_id: ray.source_id,
                        interacted: true,
                    });
                }
                if refl > 1e-6 {
                    let from_front = ray.dir.dot(hit.world_normal) < 0.0;
                    let d_phase = if from_front { std::f64::consts::PI } else { 0.0 };
                    queue.push_back(ActiveRay3D {
                        origin: hit.world_pos + r_dir * EPS_T,
                        dir: r_dir,
                        lambda_nm: ray.lambda_nm,
                        medium: ray.medium,
                        stokes: ray.stokes.apply_interface(refl, refl, std::f64::consts::PI),
                        initial_power: ray.initial_power,
                        opl_mm: opl_end,
                        phase_shift_rad: ray.phase_shift_rad + d_phase,
                        bounce: next_bounce,
                        is_ghost: ray.is_ghost,
                        source_id: ray.source_id,
                        interacted: true,
                    });
                }
            }

            SurfaceHitKind3D::Waveplate {
                kind,
                axis_deg,
                forward_axis_world,
            } => {
                let eff_axis = if ray.dir.dot(forward_axis_world) >= 0.0 {
                    axis_deg
                } else {
                    -axis_deg
                };
                let stokes_out = match kind {
                    PolarizerKind::LinearPolarizer => ray.stokes.apply_linear_polarizer(eff_axis),
                    PolarizerKind::QuarterWavePlate => {
                        ray.stokes
                            .apply_waveplate(eff_axis, std::f64::consts::FRAC_PI_2)
                    }
                    PolarizerKind::HalfWavePlate => {
                        ray.stokes.apply_waveplate(eff_axis, std::f64::consts::PI)
                    }
                };
                if stokes_out.power() > ray.initial_power * min_frac {
                    queue.push_back(ActiveRay3D {
                        origin: hit.world_pos + ray.dir * EPS_T,
                        dir: ray.dir,
                        lambda_nm: ray.lambda_nm,
                        medium: ray.medium,
                        stokes: stokes_out,
                        initial_power: ray.initial_power,
                        opl_mm: opl_end,
                        phase_shift_rad: ray.phase_shift_rad,
                        bounce: next_bounce,
                        is_ghost: ray.is_ghost,
                        source_id: ray.source_id,
                        interacted: ray.interacted,
                    });
                }
            }

            SurfaceHitKind3D::Grating {
                lines_per_mm,
                max_order,
                mode,
                disp_world,
            } => {
                // Exact 3D conical diffraction grating equation:
                // d_out_tangential = d_in_tangential + (m * lambda * G / n) * g_hat
                let n_med = ray.medium.refractive_index(ray.lambda_nm);
                let lam_mm = ray.lambda_nm * 1e-6;
                let dot_n = ray.dir.dot(hit.world_normal);
                let n_sign = if dot_n >= 0.0 { 1.0 } else { -1.0 };
                let out_n = match mode {
                    GratingMode::Transmission => hit.world_normal * n_sign,
                    GratingMode::Reflection => hit.world_normal * (-n_sign),
                };
                let d_tan_in = ray.dir - hit.world_normal * dot_n;

                let m_lim = max_order.clamp(0, 5);
                let mut valid_orders: Vec<(i32, Vec3)> = Vec::new();
                for m in -m_lim..=m_lim {
                    let shift = (m as f64) * lam_mm * lines_per_mm / n_med;
                    let d_tan = d_tan_in + disp_world * shift;
                    let tan_sq = d_tan.norm_sq();
                    if tan_sq < 0.999_998 {
                        let d_out = (d_tan + out_n * (1.0 - tan_sq).sqrt()).normalized();
                        valid_orders.push((m, d_out));
                    }
                }
                if !valid_orders.is_empty() {
                    let weights: Vec<f64> = valid_orders
                        .iter()
                        .map(|(m, _)| 1.0 / (1.0 + (*m as f64).powi(2)))
                        .collect();
                    let w_sum: f64 = weights.iter().sum();
                    for ((_, d_out), w) in valid_orders.into_iter().zip(weights) {
                        queue.push_back(ActiveRay3D {
                            origin: hit.world_pos + d_out * EPS_T,
                            dir: d_out,
                            lambda_nm: ray.lambda_nm,
                            medium: ray.medium,
                            stokes: ray.stokes.scale(w / w_sum),
                            initial_power: ray.initial_power,
                            opl_mm: opl_end,
                            phase_shift_rad: ray.phase_shift_rad,
                            bounce: next_bounce,
                            is_ghost: ray.is_ghost,
                            source_id: ray.source_id,
                            interacted: true,
                        });
                    }
                }
            }

            SurfaceHitKind3D::Detector { .. } | SurfaceHitKind3D::Absorb => {}
        }
    }

    result
}

fn generate_pupil_offsets(cfg: Trace3DConfig, source_ray_count: usize) -> Vec<(f64, f64)> {
    let rings = cfg.pupil_rings.clamp(1, 6);
    if source_ray_count <= 1 {
        return vec![(0.0, 0.0)];
    }
    match cfg.pattern {
        PupilPattern3D::CircularHex => {
            let mut pts = vec![(0.0, 0.0)];
            for ring in 1..=rings {
                let r = ring as f64 / rings as f64;
                let count = 6 * ring;
                for k in 0..count {
                    let theta = (k as f64) * std::f64::consts::TAU / (count as f64);
                    pts.push((r * theta.cos(), r * theta.sin()));
                }
            }
            pts
        }
        PupilPattern3D::CrossAxes => {
            let mut pts = vec![(0.0, 0.0)];
            for ring in 1..=rings {
                let r = ring as f64 / rings as f64;
                pts.push((r, 0.0));
                pts.push((-r, 0.0));
                pts.push((0.0, r));
                pts.push((0.0, -r));
            }
            pts
        }
    }
}

fn emit_source_rays_3d(
    src: &LightSource,
    frame: &Frame3D,
    ambient: Material,
    cfg: Trace3DConfig,
    queue: &mut VecDeque<ActiveRay3D>,
) {
    let wavelengths = src.spectrum.wavelengths();
    if wavelengths.is_empty() {
        return;
    }

    let geom_rays: Vec<(Vec3, Vec3)> = match src.kind {
        SourceKind::SingleRay => vec![(frame.origin, frame.ex)],
        SourceKind::Collimated {
            beam_width,
            ray_count,
        } => {
            let half = 0.5 * beam_width.max(0.1);
            let offsets = generate_pupil_offsets(cfg, ray_count);
            offsets
                .into_iter()
                .map(|(uy, uz)| {
                    let pos = frame.origin + frame.ey * (uy * half) + frame.ez * (uz * half);
                    (pos, frame.ex)
                })
                .collect()
        }
        SourceKind::PointFan {
            half_angle_deg,
            ray_count,
        } => {
            let half_rad = half_angle_deg.clamp(0.05, 85.0).to_radians();
            let offsets = generate_pupil_offsets(cfg, ray_count);
            offsets
                .into_iter()
                .map(|(uy, uz)| {
                    let r = uy.hypot(uz);
                    let d = if r < 1e-12 {
                        frame.ex
                    } else {
                        let ang = r * half_rad;
                        let (sa, ca) = ang.sin_cos();
                        (frame.ex * ca + (frame.ey * (uy / r) + frame.ez * (uz / r)) * sa)
                            .normalized()
                    };
                    (frame.origin, d)
                })
                .collect()
        }
    };

    let total_rays = (geom_rays.len() * wavelengths.len()) as f64;
    let per_ray_power = src.power_mw / total_rays;
    let stokes = src.polarization.to_stokes(per_ray_power);

    for &lam in &wavelengths {
        for &(origin, dir) in &geom_rays {
            queue.push_back(ActiveRay3D {
                origin,
                dir,
                lambda_nm: lam,
                medium: ambient,
                stokes,
                initial_power: per_ray_power,
                opl_mm: 0.0,
                phase_shift_rad: 0.0,
                bounce: 0,
                is_ghost: false,
                source_id: src.id,
                interacted: false,
            });
        }
    }
}

fn find_closest_hit_3d(
    ray: &ActiveRay3D,
    scene: &Scene,
    frames: &[(usize, Frame3D)],
) -> Option<HitInfo3D> {
    let mut best: Option<HitInfo3D> = None;
    for &(idx, ref frame) in frames {
        let el = &scene.elements[idx];
        let ext_hz = scene.transform_3d(el.id).extrude_half_z;
        if let Some(hit) = intersect_element_3d(ray, el, frame, ext_hz, scene.settings.ambient) {
            if best.is_none_or(|b| hit.t < b.t) {
                best = Some(hit);
            }
        }
    }
    best
}

fn intersect_element_3d(
    ray: &ActiveRay3D,
    el: &OpticalElement,
    frame: &Frame3D,
    extrude_half_z: f64,
    ambient: Material,
) -> Option<HitInfo3D> {
    let lo = frame.world_to_local(ray.origin);
    let ld = frame.dir_world_to_local(ray.dir);
    let mut best: Option<HitInfo3D> = None;

    let mut consider = |t: f64, local_pt: Vec3, local_n: Vec3, kind: SurfaceHitKind3D| {
        if best.is_none_or(|b| t < b.t) {
            best = Some(HitInfo3D {
                t,
                world_pos: frame.local_to_world(local_pt),
                world_normal: frame.dir_local_to_world(local_n).normalized(),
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
            hole_half_height,
        } => {
            if let Some((t, pt, n)) = intersect_conic_asphere_3d(
                lo,
                ld,
                0.0,
                radius,
                conic,
                Asphere::ZERO,
                hole_half_height,
                half_height.max(0.2),
            ) {
                consider(t, pt, n, SurfaceHitKind3D::Mirror { reflectivity });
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
            a4_front,
            a6_front,
            a4_back,
            a6_back,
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
            let x1 = -0.5 * tc;
            let x2 = 0.5 * tc;

            if let Some((t, pt, n)) =
                intersect_conic_asphere_3d(lo, ld, x1, r1, k1, asph1, 0.0, h)
            {
                consider(
                    t,
                    pt,
                    n,
                    SurfaceHitKind3D::Dielectric {
                        side_a: material,
                        side_b: ambient,
                        coating,
                    },
                );
            }
            if let Some((t, pt, n_mx)) =
                intersect_conic_asphere_3d(lo, ld, x2, r2, k2, asph2, 0.0, h)
            {
                consider(
                    t,
                    pt,
                    -n_mx,
                    SurfaceHitKind3D::Dielectric {
                        side_a: material,
                        side_b: ambient,
                        coating,
                    },
                );
            }
            let z1 = conic_asphere_sag(h, r1, k1, asph1).unwrap_or(0.0);
            let z2 = conic_asphere_sag(h, r2, k2, asph2).unwrap_or(0.0);
            if let Some((t, pt, n)) = intersect_cylinder_rim_3d(lo, ld, x1 + z1, x2 + z2, h) {
                consider(t, pt, n, SurfaceHitKind3D::Absorb);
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

            if let Some((t, pt, n)) =
                intersect_conic_asphere_3d(lo, ld, x1, r1, 0.0, Asphere::ZERO, 0.0, h)
            {
                consider(
                    t,
                    pt,
                    n,
                    SurfaceHitKind3D::Dielectric {
                        side_a: mat1,
                        side_b: ambient,
                        coating,
                    },
                );
            }
            if let Some((t, pt, n_mx)) =
                intersect_conic_asphere_3d(lo, ld, x2, r2, 0.0, Asphere::ZERO, 0.0, h)
            {
                consider(
                    t,
                    pt,
                    -n_mx,
                    SurfaceHitKind3D::Dielectric {
                        side_a: mat1,
                        side_b: mat2,
                        coating,
                    },
                );
            }
            if let Some((t, pt, n_mx)) =
                intersect_conic_asphere_3d(lo, ld, x3, r3, 0.0, Asphere::ZERO, 0.0, h)
            {
                consider(
                    t,
                    pt,
                    -n_mx,
                    SurfaceHitKind3D::Dielectric {
                        side_a: mat2,
                        side_b: ambient,
                        coating,
                    },
                );
            }
            let z1 = conic_sag(h, r1, 0.0).unwrap_or(0.0);
            let z3 = conic_sag(h, r3, 0.0).unwrap_or(0.0);
            if let Some((t, pt, n)) = intersect_cylinder_rim_3d(lo, ld, x1 + z1, x3 + z3, h) {
                consider(t, pt, n, SurfaceHitKind3D::Absorb);
            }
        }

        ElementKind::Prism {
            apex_deg,
            side_length,
            material,
            coating,
        } => {
            let hz = prism_half_z_eff(side_length, extrude_half_z);
            if let Some((t, pt, n_out)) =
                intersect_prism_3d_h(lo, ld, apex_deg, side_length, hz)
            {
                consider(
                    t,
                    pt,
                    n_out,
                    SurfaceHitKind3D::Dielectric {
                        side_a: material,
                        side_b: ambient,
                        coating,
                    },
                );
            }
        }

        ElementKind::BeamSplitter {
            half_height,
            reflectivity,
        } => {
            let h = half_height.max(0.5);
            if let Some((t, pt, n)) = intersect_rect_plate_3d(lo, ld, h, plate_half_z(h)) {
                consider(t, pt, n, SurfaceHitKind3D::BeamSplitter { reflectivity });
            }
        }

        ElementKind::Aperture {
            opening_half_height,
            outer_half_height,
        } => {
            let inner = opening_half_height.max(0.0);
            let outer = outer_half_height.max(inner + 0.5);
            if let Some((t, pt, n)) =
                intersect_conic_asphere_3d(lo, ld, 0.0, 0.0, 0.0, Asphere::ZERO, inner, outer)
            {
                consider(t, pt, n, SurfaceHitKind3D::Absorb);
            }
        }

        ElementKind::Grating {
            half_height,
            lines_per_mm,
            max_order,
            mode,
        } => {
            let h = half_height.max(0.5);
            if let Some((t, pt, n)) = intersect_rect_plate_3d(lo, ld, h, plate_half_z(h)) {
                consider(
                    t,
                    pt,
                    n,
                    SurfaceHitKind3D::Grating {
                        lines_per_mm: lines_per_mm.max(0.0),
                        max_order,
                        mode,
                        disp_world: frame.ey,
                    },
                );
            }
        }

        ElementKind::Waveplate {
            half_height,
            kind,
            axis_deg,
        } => {
            let h = half_height.max(0.5);
            if let Some((t, pt, n)) =
                intersect_conic_asphere_3d(lo, ld, 0.0, 0.0, 0.0, Asphere::ZERO, 0.0, h)
            {
                consider(
                    t,
                    pt,
                    n,
                    SurfaceHitKind3D::Waveplate {
                        kind,
                        axis_deg,
                        forward_axis_world: frame.ex,
                    },
                );
            }
        }

        ElementKind::Detector { half_height } => {
            let h = half_height.max(0.5);
            if let Some((t, pt, n)) = intersect_rect_plate_3d(lo, ld, h, plate_half_z(h)) {
                consider(
                    t,
                    pt,
                    n,
                    SurfaceHitKind3D::Detector {
                        local_y: pt.y,
                        local_z: pt.z,
                    },
                );
            }
        }
    }

    best
}

// ============================================================================
// 3D OPTICAL FOCUS & 2D SPOT DIAGRAM ANALYSIS
// ============================================================================

pub fn analyze_optics_3d(scene: &Scene, trace: &TraceResult3D) -> Analysis3D {
    let primary_lambda = scene
        .sources
        .iter()
        .find(|s| s.enabled)
        .map(|s| s.spectrum.primary_wavelength())
        .unwrap_or(LAMBDA_D);

    let focus = compute_focus_3d(trace, primary_lambda);
    let detector = compute_detector_3d(scene, trace);

    Analysis3D {
        primary_lambda_nm: primary_lambda,
        segment_count: trace.segments.len(),
        total_emitted_mw: trace.total_emitted_mw,
        truncated: trace.truncated,
        focus,
        detector,
    }
}

fn compute_focus_3d(trace: &TraceResult3D, primary_lambda: f64) -> Option<FocusMetrics3D> {
    let mut bundle: Vec<&RaySegment3D> = trace
        .segments
        .iter()
        .filter(|s| {
            s.is_terminal
                && !s.is_ghost
                && s.interacted
                && (s.lambda_nm - primary_lambda).abs() < 1.0
                && s.total_power_mw() > 1e-12
        })
        .collect();
    if bundle.len() < 3 {
        return None;
    }

    // Select dominant-power bounce family to isolate the focused image bundle
    let mut bounce_power: std::collections::BTreeMap<u32, f64> = Default::default();
    for seg in &bundle {
        *bounce_power.entry(seg.bounce).or_insert(0.0) += seg.total_power_mw();
    }
    if let Some((&dom_bounce, _)) = bounce_power
        .iter()
        .max_by(|a, b| a.1.total_cmp(b.1))
    {
        let filtered: Vec<&RaySegment3D> = bundle
            .iter()
            .copied()
            .filter(|s| s.bounce == dom_bounce)
            .collect();
        if filtered.len() >= 3 {
            bundle = filtered;
        }
    }

    // Closed-form 3x3 weighted least-squares best focus point minimizing sum w_i ||(I - d d^T)(x - p_i)||^2
    let mut m = [[0.0_f64; 3]; 3];
    let mut rhs = [0.0_f64; 3];
    let mut mean_dir = Vec3::ZERO;
    let mut w_sum = 0.0;

    for seg in &bundle {
        let w = seg.total_power_mw();
        let d = seg.dir;
        let p = seg.start;
        let dv = [d.x, d.y, d.z];
        let pv = [p.x, p.y, p.z];
        for r in 0..3 {
            for c in 0..3 {
                let proj = if r == c { 1.0 } else { 0.0 } - dv[r] * dv[c];
                m[r][c] += w * proj;
                rhs[r] += w * proj * pv[c];
            }
        }
        mean_dir = mean_dir + d * w;
        w_sum += w;
    }

    let focus_pt = solve_3x3(m, rhs)?;
    if focus_pt.norm() > 5_000.0 || !focus_pt.x.is_finite() {
        return None;
    }
    let axis = mean_dir.normalized();

    let mut rms_acc = 0.0;
    let mut geo_max = 0.0_f64;
    let mut max_sin_u = 0.0_f64;
    let mut opls: Vec<(f64, f64)> = Vec::with_capacity(bundle.len());

    for seg in &bundle {
        let w = seg.total_power_mw();
        let diff = focus_pt - seg.start;
        let t_near = diff.dot(seg.dir);
        let closest = seg.start + seg.dir * t_near;
        let dist = (closest - focus_pt).norm();
        rms_acc += w * dist * dist;
        geo_max = geo_max.max(dist);

        let sin_u = seg.dir.cross(axis).norm();
        max_sin_u = max_sin_u.max(sin_u);
        let opl_focus = seg.opl_start_mm + seg.n_medium * t_near;
        opls.push((opl_focus, w));
    }

    if max_sin_u < 1e-4 {
        return None;
    }

    let rms_um = (rms_acc / w_sum.max(1e-15)).sqrt() * 1000.0;
    let geo_um = geo_max * 1000.0;
    let lam_mm = primary_lambda * 1e-6;
    let (opd_pv, opd_rms, strehl) = if opls.len() >= 3 {
        let mean_opl = opls.iter().map(|(o, w)| o * w).sum::<f64>() / w_sum.max(1e-15);
        let mut min_w = f64::INFINITY;
        let mut max_w = f64::NEG_INFINITY;
        let mut var = 0.0;
        for &(o, w) in &opls {
            let wv = (o - mean_opl) / lam_mm;
            min_w = min_w.min(wv);
            max_w = max_w.max(wv);
            var += w * wv * wv;
        }
        let rms_w = (var / w_sum.max(1e-15)).sqrt();
        let s = (-(2.0 * std::f64::consts::PI * rms_w).powi(2))
            .exp()
            .clamp(0.0, 1.0);
        (Some(max_w - min_w), Some(rms_w), Some(s))
    } else {
        (None, None, None)
    };

    Some(FocusMetrics3D {
        best_focus_pos: focus_pt,
        rms_spot_radius_um: rms_um,
        geo_spot_radius_um: geo_um,
        marginal_na: max_sin_u,
        opd_pv_waves: opd_pv,
        opd_rms_waves: opd_rms,
        strehl_ratio: strehl,
        ray_count: bundle.len(),
    })
}

fn solve_3x3(a: [[f64; 3]; 3], b: [f64; 3]) -> Option<Vec3> {
    let det = a[0][0] * (a[1][1] * a[2][2] - a[1][2] * a[2][1])
        - a[0][1] * (a[1][0] * a[2][2] - a[1][2] * a[2][0])
        + a[0][2] * (a[1][0] * a[2][1] - a[1][1] * a[2][0]);
    if det.abs() < 1e-10 {
        return None;
    }
    let inv_d = 1.0 / det;
    let dx = b[0] * (a[1][1] * a[2][2] - a[1][2] * a[2][1])
        - a[0][1] * (b[1] * a[2][2] - a[1][2] * b[2])
        + a[0][2] * (b[1] * a[2][1] - a[1][1] * b[2]);
    let dy = a[0][0] * (b[1] * a[2][2] - a[1][2] * b[2])
        - b[0] * (a[1][0] * a[2][2] - a[1][2] * a[2][0])
        + a[0][2] * (a[1][0] * b[2] - b[1] * a[2][0]);
    let dz = a[0][0] * (a[1][1] * b[2] - b[1] * a[2][1])
        - a[0][1] * (a[1][0] * b[2] - b[1] * a[2][0])
        + b[0] * (a[1][0] * a[2][1] - a[1][1] * a[2][0]);
    Some(Vec3::new(dx * inv_d, dy * inv_d, dz * inv_d))
}

fn compute_detector_3d(scene: &Scene, trace: &TraceResult3D) -> Option<DetectorMetrics3D> {
    let det_el = scene
        .elements
        .iter()
        .find(|e| e.enabled && matches!(e.kind, ElementKind::Detector { .. }))?;
    let half_y = match det_el.kind {
        ElementKind::Detector { half_height } => half_height.max(0.5),
        _ => return None,
    };
    let half_z = plate_half_z(half_y);

    let hits: Vec<&DetectorHit3D> = trace
        .detector_hits
        .iter()
        .filter(|h| h.detector_id == det_el.id)
        .collect();

    if hits.is_empty() {
        return Some(DetectorMetrics3D {
            detector_id: det_el.id,
            detector_name: det_el.name.clone(),
            half_y_mm: half_y,
            half_z_mm: half_z,
            hit_count: 0,
            total_power_mw: 0.0,
            throughput_pct: 0.0,
            stokes: Stokes::ZERO,
            dop: 0.0,
            centroid_y_mm: 0.0,
            centroid_z_mm: 0.0,
            rms_spot_radius_um: 0.0,
            geo_spot_radius_um: 0.0,
            opl_spread_um: 0.0,
            spot_hits: Vec::new(),
        });
    }

    let mut sum_stokes = Stokes::ZERO;
    let mut cy = 0.0;
    let mut cz = 0.0;
    let mut opl_min = f64::INFINITY;
    let mut opl_max = f64::NEG_INFINITY;

    for h in &hits {
        let p = h.total_power_mw();
        sum_stokes = sum_stokes + h.stokes;
        cy += p * h.local_y;
        cz += p * h.local_z;
        opl_min = opl_min.min(h.opl_mm);
        opl_max = opl_max.max(h.opl_mm);
    }
    let total_p = sum_stokes.power();
    if total_p > 1e-15 {
        cy /= total_p;
        cz /= total_p;
    }

    let mut rms_acc = 0.0;
    let mut geo_max = 0.0_f64;
    let mut spot_hits = Vec::with_capacity(hits.len());
    for h in &hits {
        let p = h.total_power_mw();
        let dy = h.local_y - cy;
        let dz = h.local_z - cz;
        let r2 = dy * dy + dz * dz;
        rms_acc += p * r2;
        geo_max = geo_max.max(r2.sqrt());
        spot_hits.push(SpotHit3D {
            local_y_mm: h.local_y,
            local_z_mm: h.local_z,
            lambda_nm: h.lambda_nm,
            power_mw: p,
        });
    }

    let throughput = if trace.total_emitted_mw > 1e-15 {
        (total_p / trace.total_emitted_mw) * 100.0
    } else {
        0.0
    };

    Some(DetectorMetrics3D {
        detector_id: det_el.id,
        detector_name: det_el.name.clone(),
        half_y_mm: half_y,
        half_z_mm: half_z,
        hit_count: hits.len(),
        total_power_mw: total_p,
        throughput_pct: throughput,
        stokes: sum_stokes,
        dop: sum_stokes.dop(),
        centroid_y_mm: cy,
        centroid_z_mm: cz,
        rms_spot_radius_um: (rms_acc / total_p.max(1e-15)).sqrt() * 1000.0,
        geo_spot_radius_um: geo_max * 1000.0,
        opl_spread_um: ((opl_max - opl_min).max(0.0)) * 1000.0,
        spot_hits,
    })
}

pub fn format_scientific_report_3d(scene: &Scene, analysis: &Analysis3D) -> String {
    let mut out = String::new();
    out.push_str("=== LightLab 3D Scientific Optical Report ===\n");
    out.push_str(&format!("Scene: {}\n", scene.name));
    out.push_str(&format!(
        "Ambient: {} (n_d = {:.6})\n",
        scene.settings.ambient.name(),
        scene.settings.ambient.nd()
    ));
    out.push_str(&format!(
        "Primary Wavelength: {:.4} nm | Emitted Power: {:.4} mW | 3D Segments: {}\n",
        analysis.primary_lambda_nm, analysis.total_emitted_mw, analysis.segment_count
    ));
    if let Some(f) = &analysis.focus {
        out.push_str("\n--- Exact 3D Skew-Ray Focus & Aberrations ---\n");
        out.push_str(&format!(
            "3D Best Focus: ({:.6}, {:.6}, {:.6}) mm ({} skew rays)\n",
            f.best_focus_pos.x, f.best_focus_pos.y, f.best_focus_pos.z, f.ray_count
        ));
        out.push_str(&format!(
            "3D RMS Spot Radius: {:.4} um | 3D GEO Radius: {:.4} um | NA: {:.5}\n",
            f.rms_spot_radius_um, f.geo_spot_radius_um, f.marginal_na
        ));
        if let (Some(pv), Some(rms), Some(st)) = (f.opd_pv_waves, f.opd_rms_waves, f.strehl_ratio) {
            out.push_str(&format!(
                "3D Wavefront OPD: PV = {:.4} waves | RMS = {:.4} waves | Strehl = {:.4}\n",
                pv, rms, st
            ));
        }
    }
    if let Some(d) = &analysis.detector {
        out.push_str(&format!("\n--- 3D Detector: {} ---\n", d.detector_name));
        out.push_str(&format!(
            "3D Hits: {} | Power: {:.5} mW ({:.3}% throughput)\n",
            d.hit_count, d.total_power_mw, d.throughput_pct
        ));
        out.push_str(&format!(
            "Centroid (y, z) = ({:+.5}, {:+.5}) mm | 3D RMS = {:.4} um | 3D GEO = {:.4} um\n",
            d.centroid_y_mm, d.centroid_z_mm, d.rms_spot_radius_um, d.geo_spot_radius_um
        ));
        out.push_str(&format!(
            "OPL Spread: {:.4} um | DoP: {:.4}\n",
            d.opl_spread_um, d.dop
        ));
    }
    out
}
