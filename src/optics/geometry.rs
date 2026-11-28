use crate::optics::Vec2;

pub const EPS_T: f64 = 1e-7;

/// Convert a signed optical radius of curvature (mm) into curvature c = 1/R (mm^-1).
/// Optical prescription convention: r == 0.0 or |r| >= 1e7 denotes a flat surface (c = 0).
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
        0.9999 / (c.abs() * k1.sqrt())
    }
}

/// Exact conic surface sagitta z(y) = x - x_vertex in local coordinates.
/// Returns None if |y| exceeds the geometric domain of the conic.
pub fn conic_sag(y: f64, radius: f64, conic: f64) -> Option<f64> {
    let c = curvature_from_radius(radius);
    if c == 0.0 {
        return Some(0.0);
    }
    let disc = 1.0 - (1.0 + conic) * c * c * y * y;
    if disc < 0.0 {
        return None;
    }
    Some((c * y * y) / (1.0 + disc.sqrt()))
}

/// Exact unit normal of conic surface at local point (z = x - x_vertex, y),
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

/// Exact intersection of a local-space ray (origin, dir) with a conic optical surface:
/// vertex at (x_vertex, 0), signed radius `radius` (0 = flat), conic constant `conic`,
/// bounded to |y| <= `half_height`.
/// Returns `(t, local_point, normal_pointing_minus_x)`.
pub fn intersect_conic_local(
    origin: Vec2,
    dir: Vec2,
    x_vertex: f64,
    radius: f64,
    conic: f64,
    half_height: f64,
) -> Option<(f64, Vec2, Vec2)> {
    let c = curvature_from_radius(radius);
    let z0 = origin.x - x_vertex;
    let y0 = origin.y;

    if c == 0.0 {
        if dir.x.abs() < 1e-14 {
            return None;
        }
        let t = -z0 / dir.x;
        if t <= EPS_T {
            return None;
        }
        let y = y0 + t * dir.y;
        if y.abs() <= half_height + 1e-9 {
            return Some((t, Vec2::new(x_vertex, y), Vec2::new(-1.0, 0.0)));
        }
        return None;
    }

    let k1 = 1.0 + conic;
    // Implicit conic equation: k1 * c * z^2 - 2 * z + c * y^2 = 0
    let a = c * (k1 * dir.x * dir.x + dir.y * dir.y);
    let b = 2.0 * (c * (k1 * z0 * dir.x + y0 * dir.y) - dir.x);
    let cc = c * (k1 * z0 * z0 + y0 * y0) - 2.0 * z0;

    let mut candidates = [f64::NAN; 2];
    let mut count = 0usize;

    if a.abs() < 1e-14 {
        if b.abs() > 1e-14 {
            candidates[0] = -cc / b;
            count = 1;
        }
    } else {
        let disc = b * b - 4.0 * a * cc;
        if disc < 0.0 {
            return None;
        }
        let sqrt_d = disc.sqrt();
        // Numerically stable quadratic roots (Citardauq form)
        let q = -0.5 * (b + if b >= 0.0 { sqrt_d } else { -sqrt_d });
        if q.abs() > 1e-15 {
            candidates[0] = q / a;
            candidates[1] = cc / q;
            count = 2;
        } else {
            candidates[0] = -b / (2.0 * a);
            count = 1;
        }
    }

    let mut best_t = f64::INFINITY;
    let mut best_pt = Vec2::ZERO;
    let mut best_n = Vec2::ZERO;

    for &t in &candidates[..count] {
        if !t.is_finite() || t <= EPS_T || t >= best_t {
            continue;
        }
        let z = z0 + t * dir.x;
        let y = y0 + t * dir.y;
        if y.abs() > half_height + 1e-9 {
            continue;
        }
        // Select primary vertex branch of the conic (excludes opposite sphere/ellipse pole & second hyperbola sheet).
        if 1.0 - k1 * c * z < -1e-9 {
            continue;
        }
        best_t = t;
        best_pt = Vec2::new(x_vertex + z, y);
        best_n = conic_normal_minus_x(z, y, radius, conic);
    }

    if best_t.is_finite() {
        Some((best_t, best_pt, best_n))
    } else {
        None
    }
}

/// Exact intersection of a ray (origin, dir) with line segment A -> B.
/// Returns `(t, hit_point, right_hand_unit_normal)` where right-hand normal points outward for CCW polygons.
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

/// Compute the maximum physically valid semi-aperture for a lens with two conic faces
/// so the front and back surfaces never cross inside [-h, +h] and stay within each conic's domain.
pub fn effective_lens_half_height(
    requested_h: f64,
    r1: f64,
    k1: f64,
    r2: f64,
    k2: f64,
    thickness: f64,
) -> f64 {
    let mut h_max = requested_h
        .min(conic_max_semi_aperture(r1, k1))
        .min(conic_max_semi_aperture(r2, k2))
        .max(0.2);

    // Check edge thickness at h_max; if surfaces cross (negative edge thickness), bisect to zero-edge-thickness aperture.
    let gap = |h: f64| -> f64 {
        let z1 = conic_sag(h, r1, k1).unwrap_or(0.0);
        let z2 = conic_sag(h, r2, k2).unwrap_or(0.0);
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

/// Sample points along a conic arc from y_start to y_end (for rendering lenses/mirrors).
pub fn sample_conic_arc(
    x_vertex: f64,
    radius: f64,
    conic: f64,
    y_start: f64,
    y_end: f64,
    steps: usize,
) -> Vec<Vec2> {
    let n = steps.max(2);
    let mut pts = Vec::with_capacity(n + 1);
    for i in 0..=n {
        let f = i as f64 / n as f64;
        let y = y_start + f * (y_end - y_start);
        let z = conic_sag(y, radius, conic).unwrap_or(0.0);
        pts.push(Vec2::new(x_vertex + z, y));
    }
    pts
}

/// Build local CCW vertices of an isosceles or right-angle optical prism centered near the origin.
/// `apex_deg`: apex angle at the top vertex (e.g. 60 deg for equilateral, 90 deg for right-angle Porro).
/// `side_length`: length of each equal side adjacent to the apex (mm).
pub fn prism_vertices_local(apex_deg: f64, side_length: f64) -> [Vec2; 3] {
    let half_alpha = (apex_deg.clamp(5.0, 160.0) * 0.5).to_radians();
    let half_base = side_length * half_alpha.sin();
    let height = side_length * half_alpha.cos();
    // Centroid at (0, 0)
    let y_top = (2.0 / 3.0) * height;
    let y_bot = -(1.0 / 3.0) * height;
    // CCW order: bottom-left -> bottom-right -> top-apex
    [
        Vec2::new(-half_base, y_bot),
        Vec2::new(half_base, y_bot),
        Vec2::new(0.0, y_top),
    ]
}
