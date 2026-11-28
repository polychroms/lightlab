use std::ops::Mul;

use serde::Serialize;

use crate::optics::elements::{ElementKind, OpticalElement, Scene};
use crate::optics::geometry::curvature_from_radius;
use crate::optics::material::Material;
use crate::optics::{LAMBDA_C, LAMBDA_D, LAMBDA_F};

/// Exact 2x2 paraxial ray transfer matrix operating on reduced coordinates (y, n*theta).
#[derive(Debug, Clone, Copy, Serialize)]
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

    #[inline]
    pub fn translate(d_mm: f64, n: f64) -> Self {
        Self {
            a: 1.0,
            b: d_mm / n,
            c: 0.0,
            d: 1.0,
        }
    }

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

    /// Reflection from an on-axis mirror with local signed radius `r` in medium `n0`
    /// approached along axial direction `dir_sign` (+1 from left, -1 from right).
    #[inline]
    pub fn reflect_dir(r: f64, n0: f64, dir_sign: f64) -> Self {
        let phi = -dir_sign * 2.0 * n0 * curvature_from_radius(r);
        Self {
            a: 1.0,
            b: 0.0,
            c: -phi,
            d: 1.0,
        }
    }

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

#[derive(Debug, Clone, Serialize)]
pub struct ParaxialResult {
    pub lambda_nm: f64,
    pub element_count: usize,
    /// Outgoing propagation direction (+1.0 = +x right, -1.0 = -x left).
    pub is_reflective: bool,
    pub abcd: Mat2,
    pub x_first_vertex: f64,
    pub x_last_vertex: f64,
    pub efl_mm: Option<f64>,
    pub bfl_mm: Option<f64>,
    pub ffl_mm: Option<f64>,
    pub f2_world_x: Option<f64>,
    pub f1_world_x: Option<f64>,
    pub h1_world_x: Option<f64>,
    pub h2_world_x: Option<f64>,
    pub afocal_angular_mag: Option<f64>,
    pub paraxial_lca_fc_mm: Option<f64>,
    pub efl_f_d_c: Option<(f64, f64, f64)>,
}

pub fn element_paraxial(
    el: &OpticalElement,
    ambient: Material,
    lambda_nm: f64,
) -> Option<ParaxialResult> {
    let n0 = ambient.refractive_index(lambda_nm);
    let (m_red, x_first, x_last, is_refl) = single_element_matrix(el, n0, lambda_nm, 1.0)?;
    let mut res = build_paraxial_result(m_red, n0, x_first, x_last, is_refl, 1, lambda_nm);

    if !is_refl {
        let nf0 = ambient.refractive_index(LAMBDA_F);
        let nd0 = ambient.refractive_index(LAMBDA_D);
        let nc0 = ambient.refractive_index(LAMBDA_C);
        if let (Some((mf, _, xf_last, _)), Some((md, _, _, _)), Some((mc, _, xc_last, _))) = (
            single_element_matrix(el, nf0, LAMBDA_F, 1.0),
            single_element_matrix(el, nd0, LAMBDA_D, 1.0),
            single_element_matrix(el, nc0, LAMBDA_C, 1.0),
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

pub fn analyze_system_paraxial(scene: &Scene, lambda_nm: f64) -> Option<ParaxialResult> {
    let mut res = cascade_on_axis(scene, lambda_nm)?;
    let rf = cascade_on_axis(scene, LAMBDA_F);
    let rd = cascade_on_axis(scene, LAMBDA_D);
    let rc = cascade_on_axis(scene, LAMBDA_C);
    if let (Some(rf), Some(rd), Some(rc)) = (rf, rd, rc) {
        if let (Some(ef), Some(ed), Some(ec)) = (rf.efl_mm, rd.efl_mm, rc.efl_mm) {
            if (ef - ec).abs() > 1e-9 {
                res.efl_f_d_c = Some((ef, ed, ec));
            }
        }
        if let (Some(f2f), Some(f2c)) = (rf.f2_world_x, rc.f2_world_x) {
            if (f2c - f2f).abs() > 1e-9 {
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

    // Check for two-mirror Cassegrain/Gregorian configuration:
    // Secondary mirror at x_sec < x_pri (no central hole) and Primary mirror at x_pri with hole_half_height > 0!
    let mirrors: Vec<&OpticalElement> = on_axis
        .iter()
        .copied()
        .filter(|e| matches!(e.kind, ElementKind::Mirror { .. }))
        .collect();

    if mirrors.len() == 2 {
        let m_left = mirrors[0];
        let m_right = mirrors[1];
        let right_has_hole = matches!(
            m_right.kind,
            ElementKind::Mirror {
                hole_half_height,
                ..
            } if hole_half_height > 0.0
        );
        if right_has_hole {
            // Cassegrain / Gregorian sequence: Primary (right, +1) -> d -> Secondary (left, -1) -> lenses to the right of primary (if any)
            let (m1, xf1, xl1, _) = single_element_matrix(m_right, n0, lambda_nm, 1.0)?;
            let (m2, _xf2, xl2, _) = single_element_matrix(m_left, n0, lambda_nm, -1.0)?;
            let d12 = (xl1 - xl2).abs();
            let mut m_tot = m2 * Mat2::translate(d12, n0) * m1;
            let mut prev_x = xl2;
            let mut count = 2usize;

            // Any refractive field-corrector lenses placed after the primary hole along +x
            for el in &on_axis {
                if el.position.x > m_right.position.x && !matches!(el.kind, ElementKind::Mirror { .. }) {
                    if let Some((m_el, xf, xl, _)) = single_element_matrix(el, n0, lambda_nm, 1.0) {
                        let gap = xf - prev_x;
                        m_tot = m_el * Mat2::translate(gap, n0) * m_tot;
                        prev_x = xl;
                        count += 1;
                    }
                }
            }
            return Some(build_paraxial_result(
                m_tot, n0, xf1, prev_x, false, count, lambda_nm,
            ));
        }
    }

    let mut m_total = Mat2::IDENTITY;
    let mut x_first = 0.0;
    let mut prev_x_last = 0.0;
    let mut count = 0usize;
    let mut is_refl = false;

    for el in on_axis {
        let Some((m_el, xf, xl, el_refl)) = single_element_matrix(el, n0, lambda_nm, 1.0) else {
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
    dir_sign: f64,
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
            let m = Mat2::reflect_dir(r_eff, n0, dir_sign);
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
