use std::ops::Mul;

use crate::optics::elements::{ElementKind, OpticalElement, Scene};
use crate::optics::geometry::curvature_from_radius;
use crate::optics::material::Material;
use crate::optics::{LAMBDA_C, LAMBDA_D, LAMBDA_F};

/// Exact 2x2 paraxial ray transfer matrix operating on reduced coordinates (y, n*theta).
/// Determinant is identically 1.0 for every lossless passive optical system.
#[derive(Debug, Clone, Copy)]
pub struct Mat2 {
    pub a: f64,
    pub b: f64,
    pub c: f64,
    pub d: f64,
}

impl Mat2 {
    pub const IDENTITY: Self = Self {
        a: 1.0,
        b: 0.0,
        c: 0.0,
        d: 1.0,
    };

    #[inline]
    pub fn det(self) -> f64 {
        self.a * self.d - self.b * self.c
    }

    /// Free-space translation over distance `d_mm` in medium of refractive index `n`.
    #[inline]
    pub fn translate(d_mm: f64, n: f64) -> Self {
        Self {
            a: 1.0,
            b: d_mm / n,
            c: 0.0,
            d: 1.0,
        }
    }

    /// Refraction at spherical/conic interface of signed radius `r` from `n1` to `n2`.
    #[inline]
    pub fn refract(r: f64, n1: f64, n2: f64) -> Self {
        let phi = (n2 - n1) * curvature_from_radius(r);
        Self {
            a: 1.0,
            b: 0.0,
            c: -phi,
            d: 1.0,
        }
    }

    /// Reflection from an on-axis mirror of signed radius `r` in medium `n0`
    /// (concave facing left has r < 0 and positive optical power phi = -2*n0/r > 0).
    #[inline]
    pub fn reflect(r: f64, n0: f64) -> Self {
        let phi = -2.0 * n0 * curvature_from_radius(r);
        Self {
            a: 1.0,
            b: 0.0,
            c: -phi,
            d: 1.0,
        }
    }

    /// Convert reduced-angle matrix (y, n0*theta) to geometric-angle matrix (y, theta) in ambient n0.
    #[inline]
    pub fn to_geometric(self, n0: f64) -> Self {
        Self {
            a: self.a,
            b: self.b * n0,
            c: self.c / n0,
            d: self.d,
        }
    }
}

impl Mul for Mat2 {
    type Output = Self;

    #[inline]
    fn mul(self, rhs: Self) -> Self {
        Self {
            a: self.a * rhs.a + self.b * rhs.c,
            b: self.a * rhs.b + self.b * rhs.d,
            c: self.c * rhs.a + self.d * rhs.c,
            d: self.c * rhs.b + self.d * rhs.d,
        }
    }
}

/// Complete paraxial Gaussian optics characterization of an optical system or single element.
#[derive(Debug, Clone)]
pub struct ParaxialResult {
    pub lambda_nm: f64,
    pub element_count: usize,
    pub is_reflective: bool,
    /// Geometric ABCD matrix between first vertex and last vertex in ambient medium n0.
    pub abcd: Mat2,
    pub x_first_vertex: f64,
    pub x_last_vertex: f64,
    /// Effective focal length (mm). None when system is afocal (|C| < 1e-10).
    pub efl_mm: Option<f64>,
    /// Back focal length (distance from last vertex to back focus F2 along outgoing axis, mm).
    pub bfl_mm: Option<f64>,
    /// Front focal length (distance from front focus F1 to first vertex, mm).
    pub ffl_mm: Option<f64>,
    /// World x-coordinate of back focal point F2 (mm).
    pub f2_world_x: Option<f64>,
    /// World x-coordinate of front focal point F1 (mm).
    pub f1_world_x: Option<f64>,
    /// World x-coordinate of front principal plane H1 (mm).
    pub h1_world_x: Option<f64>,
    /// World x-coordinate of back principal plane H2 (mm).
    pub h2_world_x: Option<f64>,
    /// Afocal angular magnification (for telescopes where C ~ 0): m_theta = D = 1/A.
    pub afocal_angular_mag: Option<f64>,
    /// Exact paraxial longitudinal chromatic aberration: F2(C) - F2(F) in mm.
    pub paraxial_lca_fc_mm: Option<f64>,
    /// Paraxial EFL at Fraunhofer F, d, C lines (mm).
    pub efl_f_d_c: Option<(f64, f64, f64)>,
}

/// Compute exact paraxial ABCD matrix for a single element (ThickLens, DoubletLens, or Curved Mirror).
pub fn element_paraxial(
    el: &OpticalElement,
    ambient: Material,
    lambda_nm: f64,
) -> Option<ParaxialResult> {
    let n0 = ambient.refractive_index(lambda_nm);
    let (m_red, x_first, x_last, is_refl) = single_element_matrix(el, n0, lambda_nm)?;
    let mut res = build_paraxial_result(m_red, n0, x_first, x_last, is_refl, 1, lambda_nm);

    if !is_refl {
        let nf0 = ambient.refractive_index(LAMBDA_F);
        let nd0 = ambient.refractive_index(LAMBDA_D);
        let nc0 = ambient.refractive_index(LAMBDA_C);
        if let (Some((mf, _, xf_last, _)), Some((md, _, _, _)), Some((mc, _, xc_last, _))) = (
            single_element_matrix(el, nf0, LAMBDA_F),
            single_element_matrix(el, nd0, LAMBDA_D),
            single_element_matrix(el, nc0, LAMBDA_C),
        ) {
            let rf = build_paraxial_result(mf, nf0, x_first, xf_last, false, 1, LAMBDA_F);
            let rd = build_paraxial_result(md, nd0, x_first, x_last, false, 1, LAMBDA_D);
            let rc = build_paraxial_result(mc, nc0, x_first, xc_last, false, 1, LAMBDA_C);
            if let (Some(ef), Some(ed), Some(ec)) = (rf.efl_mm, rd.efl_mm, rc.efl_mm) {
                res.efl_f_d_c = Some((ef, ed, ec));
            }
            if let (Some(f2f), Some(f2c)) = (rf.f2_world_x, rc.f2_world_x) {
                res.paraxial_lca_fc_mm = Some(f2c - f2f);
            }
        }
    }
    Some(res)
}

/// Compute exact cascaded paraxial ABCD system analysis for all enabled on-axis refractive/mirror elements.
/// Elements are considered on-axis when |y| <= 1.0 mm and rotation is within 2 deg of 0 or 180 deg.
pub fn analyze_system_paraxial(scene: &Scene, lambda_nm: f64) -> Option<ParaxialResult> {
    let mut res = cascade_on_axis(scene, lambda_nm)?;
    if !res.is_reflective {
        let rf = cascade_on_axis(scene, LAMBDA_F);
        let rd = cascade_on_axis(scene, LAMBDA_D);
        let rc = cascade_on_axis(scene, LAMBDA_C);
        if let (Some(rf), Some(rd), Some(rc)) = (rf, rd, rc) {
            if let (Some(ef), Some(ed), Some(ec)) = (rf.efl_mm, rd.efl_mm, rc.efl_mm) {
                res.efl_f_d_c = Some((ef, ed, ec));
            }
            if let (Some(f2f), Some(f2c)) = (rf.f2_world_x, rc.f2_world_x) {
                res.paraxial_lca_fc_mm = Some(f2c - f2f);
            }
        }
    }
    Some(res)
}

fn cascade_on_axis(scene: &Scene, lambda_nm: f64) -> Option<ParaxialResult> {
    let n0 = scene.settings.ambient.refractive_index(lambda_nm);

    let mut on_axis: Vec<&OpticalElement> = scene
        .elements
        .iter()
        .filter(|e| {
            if !e.enabled {
                return false;
            }
            let ang = e.angle_deg.rem_euclid(360.0);
            let aligned = ang < 2.0 || ang > 358.0 || (ang - 180.0).abs() < 2.0;
            aligned
                && e.position.y.abs() <= 1.5
                && matches!(
                    e.kind,
                    ElementKind::ThickLens { .. }
                        | ElementKind::DoubletLens { .. }
                        | ElementKind::Mirror { .. }
                )
        })
        .collect();

    if on_axis.is_empty() {
        return None;
    }

    on_axis.sort_by(|a, b| a.position.x.total_cmp(&b.position.x));

    // Handle pure curved mirror (single on-axis curved mirror) directly.
    if on_axis.len() == 1 {
        if let Some((m, xf, xl, is_refl)) = single_element_matrix(on_axis[0], n0, lambda_nm) {
            return Some(build_paraxial_result(
                m, n0, xf, xl, is_refl, 1, lambda_nm,
            ));
        }
    }

    // Cascade refractive elements along +x (stop if an on-axis mirror terminates forward path).
    let mut m_total = Mat2::IDENTITY;
    let mut x_first = 0.0;
    let mut prev_x_last = 0.0;
    let mut count = 0usize;
    let mut is_refl = false;

    for el in on_axis {
        let Some((m_el, xf, xl, el_refl)) = single_element_matrix(el, n0, lambda_nm) else {
            continue;
        };
        if count == 0 {
            x_first = xf;
            m_total = m_el;
            prev_x_last = xl;
            count = 1;
            is_refl = el_refl;
            if el_refl {
                break;
            }
        } else {
            let gap = xf - prev_x_last;
            m_total = m_el * Mat2::translate(gap, n0) * m_total;
            prev_x_last = xl;
            count += 1;
            if el_refl {
                is_refl = true;
                break;
            }
        }
    }

    if count == 0 {
        return None;
    }

    Some(build_paraxial_result(
        m_total,
        n0,
        x_first,
        prev_x_last,
        is_refl,
        count,
        lambda_nm,
    ))
}

fn single_element_matrix(
    el: &OpticalElement,
    n0: f64,
    lambda_nm: f64,
) -> Option<(Mat2, f64, f64, bool)> {
    let flipped = (el.angle_deg.rem_euclid(360.0) - 180.0).abs() < 2.0;

    match el.kind {
        ElementKind::ThickLens {
            r1,
            r2,
            thickness,
            material,
            ..
        } => {
            let n = material.refractive_index(lambda_nm);
            let tc = thickness.max(0.2);
            let (ra, rb) = if flipped { (-r2, -r1) } else { (r1, r2) };
            let m = Mat2::refract(rb, n, n0)
                * Mat2::translate(tc, n)
                * Mat2::refract(ra, n0, n);
            Some((m, el.position.x - 0.5 * tc, el.position.x + 0.5 * tc, false))
        }
        ElementKind::DoubletLens {
            r1,
            r2,
            r3,
            t1,
            t2,
            mat1,
            mat2,
            ..
        } => {
            let t1 = t1.max(0.2);
            let t2 = t2.max(0.2);
            let n1 = mat1.refractive_index(lambda_nm);
            let n2 = mat2.refractive_index(lambda_nm);
            let (ra, rb, rc, ta, tb, na, nb) = if flipped {
                (-r3, -r2, -r1, t2, t1, n2, n1)
            } else {
                (r1, r2, r3, t1, t2, n1, n2)
            };
            let m = Mat2::refract(rc, nb, n0)
                * Mat2::translate(tb, nb)
                * Mat2::refract(rb, na, nb)
                * Mat2::translate(ta, na)
                * Mat2::refract(ra, n0, na);
            let half = 0.5 * (t1 + t2);
            Some((m, el.position.x - half, el.position.x + half, false))
        }
        ElementKind::Mirror { radius, .. } => {
            if curvature_from_radius(radius) == 0.0 {
                return None;
            }
            let r_eff = if flipped { -radius } else { radius };
            let m = Mat2::reflect(r_eff, n0);
            Some((m, el.position.x, el.position.x, true))
        }
        _ => None,
    }
}

fn build_paraxial_result(
    m_red: Mat2,
    n0: f64,
    x_first: f64,
    x_last: f64,
    is_reflective: bool,
    element_count: usize,
    lambda_nm: f64,
) -> ParaxialResult {
    let abcd = m_red.to_geometric(n0);
    let c = abcd.c;

    if c.abs() < 1e-10 {
        let afocal_mag = if abcd.a.abs() > 1e-12 {
            Some(abcd.d)
        } else {
            None
        };
        return ParaxialResult {
            lambda_nm,
            element_count,
            is_reflective,
            abcd,
            x_first_vertex: x_first,
            x_last_vertex: x_last,
            efl_mm: None,
            bfl_mm: None,
            ffl_mm: None,
            f2_world_x: None,
            f1_world_x: None,
            h1_world_x: None,
            h2_world_x: None,
            afocal_angular_mag: afocal_mag,
            paraxial_lca_fc_mm: None,
            efl_f_d_c: None,
        };
    }

    let efl = -1.0 / c;
    let bfl = abcd.a * efl;
    let ffl = abcd.d * efl;

    // For a concave mirror facing left (is_reflective = true), outgoing rays travel toward -x,
    // so positive focal distance lies to the LEFT of the mirror vertex.
    let (f2_x, h2_x, f1_x, h1_x) = if is_reflective {
        let f_pos = x_last - bfl;
        (f_pos, x_last - (bfl - efl), f_pos, x_first)
    } else {
        let f2 = x_last + bfl;
        let h2 = f2 - efl;
        let f1 = x_first - ffl;
        let h1 = f1 + efl;
        (f2, h2, f1, h1)
    };

    ParaxialResult {
        lambda_nm,
        element_count,
        is_reflective,
        abcd,
        x_first_vertex: x_first,
        x_last_vertex: x_last,
        efl_mm: Some(efl),
        bfl_mm: Some(bfl),
        ffl_mm: Some(ffl),
        f2_world_x: Some(f2_x),
        f1_world_x: Some(f1_x),
        h1_world_x: Some(h1_x),
        h2_world_x: Some(h2_x),
        afocal_angular_mag: None,
        paraxial_lca_fc_mm: None,
        efl_f_d_c: None,
    }
}
