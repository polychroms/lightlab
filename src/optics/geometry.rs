use crate::optics::Vec2;

pub const EPS_T: f64 = 1e-7;

/// Optional even-asphere polynomial sag coefficients: z_asph(y) = a4 * y^4 + a6 * y^6.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Asphere {
    pub a4: f64,
    pub a6: f64,
}

impl Asphere {
    pub const ZERO: Self = Self { a4: 0.0, a6: 0.0 };

    #[inline]
    pub fn is_nonzero(self) -> bool {
        self.a4.abs() > 1e-22 || self.a6.abs() > 1e-26
    }

    #[inline]
    pub fn sag(self, y: f64) -> f64 {
        let y2 = y * y;
        let y4 = y2 * y2;
        self.a4 * y4 + self.a6 * y4 * y2
    }

    #[inline]
    pub fn dsag_dy(self, y: f64) -> f64 {
        let y2 = y * y;
        let y3 = y2 * y;
        4.0 * self.a4 * y3 + 6.0 * self.a6 * y3 * y2
    }
}

/// Convert a signed optical radius of curvature (mm) into curvature c = 1/R (mm^-1).
#[inline]
pub fn curvature_from_radius(radius: f64) -> f64 {
    if !radius.is_finite() || radius == 0.0 || radius.abs() >= 1e7 {
        0.0
    } else {
        1.0 / radius
    }
}

/// Maximum mathematically valid semi-aperture for a conic surface before the square root vanishes.
pub fn conic_max_semi_aperture(radius: f64, conic: f64) -> f64 {
    let c = curvature_from_radius(radius);
    let k1 = 1.0 + conic;
    if c == 0.0 || k1 <= 0.0 {
        f64::INFINITY
    } else {
        0.9995 / (c.abs() * k1.sqrt())
    }
}

/// Exact conic surface sagitta z(y) = x - x_vertex in local coordinates.
pub fn conic_sag(y: f64, radius: f64, conic: f64) -> Option<f64> {
    conic_asphere_sag(y, radius, conic, Asphere::ZERO)
}

/// Exact conic + even-asphere surface sagitta z(y) = x - x_vertex in local coordinates.
pub fn conic_asphere_sag(y: f64, radius: f64, conic: f64, asph: Asphere) -> Option<f64> {
    let c = curvature_from_radius(radius);
    let base = if c == 0.0 {
        0.0
    } else {
        let disc = 1.0 - (1.0 + conic) * c * c * y * y;
        if disc <= 0.0 {
            return None;
        }
        (c * y * y) / (1.0 + disc.sqrt())
    };
    Some(base + asph.sag(y))
}

/// Exact derivative dz/dy of a conic + even-asphere surface.
pub fn conic_asphere_slope(y: f64, radius: f64, conic: f64, asph: Asphere) -> Option<f64> {
    let c = curvature_from_radius(radius);
    let base = if c == 0.0 {
        0.0
    } else {
        let disc = 1.0 - (1.0 + conic) * c * c * y * y;
        if disc <= 1e-14 {
            return None;
        }
        (c * y) / disc.sqrt()
    };
    Some(base + asph.dsag_dy(y))
}

/// Exact unit normal of conic + even-asphere surface at local point (z = x - x_vertex, y),
/// ALWAYS oriented toward local -x (the side facing left).
#[inline]
pub fn conic_normal_minus_x(z: f64, y: f64, radius: f64, conic: f64) -> Vec2 {
    let c = curvature_from_radius(radius);
    if c == 0.0 {
        return Vec2::new(-1.0, 0.0);
    }
    let nx = -(1.0 - (1.0 + conic) * c * z);
    let ny = c * y;
    Vec2::new(nx, ny).normalized()
}

#[inline]
pub fn surface_normal_minus_x(y: f64, radius: f64, conic: f64, asph: Asphere, z_conic: f64) -> Vec2 {
    if !asph.is_nonzero() {
        return conic_normal_minus_x(z_conic, y, radius, conic);
    }
    if let Some(dz_dy) = conic_asphere_slope(y, radius, conic, asph) {
        // Surface F(z, y) = dz_asph(y) - z = 0 => grad = (-1, dz/dy), pointing -x.
        Vec2::new(-1.0, dz_dy).normalized()
    } else {
        Vec2::new(-1.0, 0.0)
    }
}

/// Exact intersection of a local-space ray with a pure conic surface.
pub fn intersect_conic_local(
    origin: Vec2,
    dir: Vec2,
    x_vertex: f64,
    radius: f64,
    conic: f64,
    half_height: f64,
) -> Option<(f64, Vec2, Vec2)> {
    intersect_surface_local(origin, dir, x_vertex, radius, conic, Asphere::ZERO, 0.0, half_height)
}

/// Exact intersection of a local-space ray with a conic + even-asphere surface
/// with optional central hole `hole_half_height` (e.g. Cassegrain primary mirror!).
#[allow(clippy::too_many_arguments)]
pub fn intersect_surface_local(
    origin: Vec2,
    dir: Vec2,
    x_vertex: f64,
    radius: f64,
    conic: f64,
    asph: Asphere,
    hole_half_height: f64,
    half_height: f64,
) -> Option<(f64, Vec2, Vec2)> {
    let c = curvature_from_radius(radius);
    let z0 = origin.x - x_vertex;
    let y0 = origin.y;
    let max_dom = conic_max_semi_aperture(radius, conic);
    let h_lim = half_height.min(max_dom);
    let hole = hole_half_height.max(0.0);

    // Step 1: solve base conic analytically for seed candidate(s)
    let mut seeds = [f64::NAN; 2];
    let mut seed_count = 0usize;

    if c == 0.0 {
        if dir.x.abs() >= 1e-14 {
            seeds[0] = -z0 / dir.x;
            seed_count = 1;
        }
    } else {
        let k1 = 1.0 + conic;
        let a = c * (k1 * dir.x * dir.x + dir.y * dir.y);
        let b = 2.0 * (c * (k1 * z0 * dir.x + y0 * dir.y) - dir.x);
        let cc = c * (k1 * z0 * z0 + y0 * y0) - 2.0 * z0;

        if a.abs() < 1e-14 {
            if b.abs() > 1e-14 {
                seeds[0] = -cc / b;
                seed_count = 1;
            }
        } else {
            let disc = b * b - 4.0 * a * cc;
            if disc >= 0.0 {
                let sqrt_d = disc.sqrt();
                let q = -0.5 * (b + if b >= 0.0 { sqrt_d } else { -sqrt_d });
                if q.abs() > 1e-15 {
                    seeds[0] = q / a;
                    seeds[1] = cc / q;
                    seed_count = 2;
                } else {
                    seeds[0] = -b / (2.0 * a);
                    seed_count = 1;
                }
            }
        }
    }

    // If aspheric terms exist and conic missed slightly near edge, add flat-plane seed -z0 / dir.x as backup.
    let mut all_seeds = [f64::NAN; 3];
    let mut n_seeds = seed_count;
    all_seeds[..seed_count].copy_from_slice(&seeds[..seed_count]);
    if asph.is_nonzero() && dir.x.abs() > 1e-12 {
        all_seeds[n_seeds] = -z0 / dir.x;
        n_seeds += 1;
    }

    let k1 = 1.0 + conic;
    let mut best_t = f64::INFINITY;
    let mut best_pt = Vec2::ZERO;
    let mut best_n = Vec2::ZERO;

    for &t_init in &all_seeds[..n_seeds] {
        if !t_init.is_finite() {
            continue;
        }
        let mut t = t_init;

        if asph.is_nonzero() {
            // Refine f(t) = (z0 + t*dx) - sag(y0 + t*dy) = 0 via exact Newton-Raphson
            let mut converged = false;
            for _ in 0..12 {
                let y = (y0 + t * dir.y).clamp(-h_lim, h_lim);
                let Some(s) = conic_asphere_sag(y, radius, conic, asph) else {
                    break;
                };
                let z = z0 + t * dir.x;
                let res = z - s;
                if res.abs() < 1e-13 {
                    converged = true;
                    break;
                }
                let Some(ds_dy) = conic_asphere_slope(y, radius, conic, asph) else {
                    break;
                };
                let df_dt = dir.x - ds_dy * dir.y;
                if df_dt.abs() < 1e-14 {
                    break;
                }
                t -= res / df_dt;
            }
            if !converged {
                let y_chk = y0 + t * dir.y;
                if let Some(s) = conic_asphere_sag(y_chk, radius, conic, asph) {
                    if ((z0 + t * dir.x) - s).abs() > 1e-8 {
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
        let z = z0 + t * dir.x;
        let y = y0 + t * dir.y;
        if y.abs() > h_lim + 1e-9 || (hole > 0.0 && y.abs() < hole - 1e-9) {
            continue;
        }
        if !asph.is_nonzero() && c != 0.0 && 1.0 - k1 * c * z < -1e-9 {
            continue;
        }

        best_t = t;
        best_pt = Vec2::new(x_vertex + z, y);
        best_n = surface_normal_minus_x(y, radius, conic, asph, z);
    }

    if best_t.is_finite() {
        Some((best_t, best_pt, best_n))
    } else {
        None
    }
}

/// Exact intersection of a ray (origin, dir) with line segment A -> B.
pub fn intersect_segment(origin: Vec2, dir: Vec2, a: Vec2, b: Vec2) -> Option<(f64, Vec2, Vec2)> {
    let e = b - a;
    let denom = dir.cross(e);
    if denom.abs() < 1e-14 {
        return None;
    }
    let ao = a - origin;
    let t = ao.cross(e) / denom;
    let u = ao.cross(dir) / denom;
    if t > EPS_T && (-1e-9..=1.0 + 1e-9).contains(&u) {
        let pt = origin + dir * t;
        let n = Vec2::new(e.y, -e.x).normalized();
        Some((t, pt, n))
    } else {
        None
    }
}

/// Compute maximum valid semi-aperture for a lens with two conic+aspheric faces so surfaces never cross.
#[allow(clippy::too_many_arguments)]
pub fn effective_lens_half_height_asph(
    requested_h: f64,
    r1: f64,
    k1: f64,
    asph1: Asphere,
    r2: f64,
    k2: f64,
    asph2: Asphere,
    thickness: f64,
) -> f64 {
    let mut h_max = requested_h
        .min(conic_max_semi_aperture(r1, k1))
        .min(conic_max_semi_aperture(r2, k2))
        .max(0.2);

    let gap = |h: f64| -> f64 {
        let z1 = conic_asphere_sag(h, r1, k1, asph1).unwrap_or(0.0);
        let z2 = conic_asphere_sag(h, r2, k2, asph2).unwrap_or(0.0);
        thickness + z2 - z1
    };

    if gap(h_max) < 0.05 {
        let mut lo = 0.2_f64.min(h_max);
        let mut hi = h_max;
        for _ in 0..48 {
            let mid = 0.5 * (lo + hi);
            if gap(mid) >= 0.05 {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        h_max = lo;
    }
    h_max
}

pub fn effective_lens_half_height(
    requested_h: f64,
    r1: f64,
    k1: f64,
    r2: f64,
    k2: f64,
    thickness: f64,
) -> f64 {
    effective_lens_half_height_asph(
        requested_h,
        r1,
        k1,
        Asphere::ZERO,
        r2,
        k2,
        Asphere::ZERO,
        thickness,
    )
}

/// Sample points along a conic + even-asphere arc from y_start to y_end.
pub fn sample_surface_arc(
    x_vertex: f64,
    radius: f64,
    conic: f64,
    asph: Asphere,
    y_start: f64,
    y_end: f64,
    steps: usize,
) -> Vec<Vec2> {
    let n = steps.max(2);
    let mut pts = Vec::with_capacity(n + 1);
    for i in 0..=n {
        let f = i as f64 / n as f64;
        let y = y_start + f * (y_end - y_start);
        let z = conic_asphere_sag(y, radius, conic, asph).unwrap_or(0.0);
        pts.push(Vec2::new(x_vertex + z, y));
    }
    pts
}

pub fn sample_conic_arc(
    x_vertex: f64,
    radius: f64,
    conic: f64,
    y_start: f64,
    y_end: f64,
    steps: usize,
) -> Vec<Vec2> {
    sample_surface_arc(x_vertex, radius, conic, Asphere::ZERO, y_start, y_end, steps)
}

/// Build local CCW vertices of an isosceles or right-angle optical prism centered near the origin.
pub fn prism_vertices_local(apex_deg: f64, side_length: f64) -> [Vec2; 3] {
    let half_alpha = (apex_deg.clamp(5.0, 160.0) * 0.5).to_radians();
    let half_base = side_length * half_alpha.sin();
    let height = side_length * half_alpha.cos();
    let y_top = (2.0 / 3.0) * height;
    let y_bot = -(1.0 / 3.0) * height;
    [
        Vec2::new(-half_base, y_bot),
        Vec2::new(half_base, y_bot),
        Vec2::new(0.0, y_top),
    ]
}
