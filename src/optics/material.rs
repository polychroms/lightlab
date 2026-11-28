use serde::{Deserialize, Serialize};

use crate::optics::{LAMBDA_C, LAMBDA_D, LAMBDA_F};

/// Standard optical materials with published Sellmeier / Ciddor dispersion models.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum Material {
    Vacuum,
    Air,
    NBk7,
    NSf11,
    NF2,
    FusedSilica,
    NLak9,
    CaF2,
    Water,
    Diamond,
    /// Custom dispersive glass defined by d-line index n_d and Abbe number V_d (Cauchy 2-term).
    /// Setting abbe_vd >= 1e6 (or <= 0.0) disables dispersion (constant n = nd).
    Custom { nd: f64, abbe_vd: f64 },
}

impl Material {
    pub const PRESETS: &'static [Material] = &[
        Material::Vacuum,
        Material::Air,
        Material::NBk7,
        Material::NF2,
        Material::NSf11,
        Material::FusedSilica,
        Material::NLak9,
        Material::CaF2,
        Material::Water,
        Material::Diamond,
    ];

    pub fn name(&self) -> &'static str {
        match self {
            Material::Vacuum => "Vacuum",
            Material::Air => "Air (STP)",
            Material::NBk7 => "N-BK7 (Crown)",
            Material::NSf11 => "N-SF11 (Dense Flint)",
            Material::NF2 => "N-F2 (Flint)",
            Material::FusedSilica => "Fused Silica (SiO2)",
            Material::NLak9 => "N-LAK9 (La Crown)",
            Material::CaF2 => "CaF2 (Fluorite)",
            Material::Water => "Water (20 C)",
            Material::Diamond => "Diamond",
            Material::Custom { .. } => "Custom Glass",
        }
    }

    /// Exact refractive index n(lambda) for wavelength in nanometers (nm).
    pub fn refractive_index(&self, lambda_nm: f64) -> f64 {
        let lam_um = (lambda_nm * 1e-3).max(0.18);
        let l2 = lam_um * lam_um;

        match *self {
            Material::Vacuum => 1.0,
            Material::Air => {
                // Ciddor (1996) standard dry air at 15 C, 101.325 kPa, 450 ppm CO2
                let inv_l2 = 1.0 / l2;
                1.0 + 0.05792105 / (238.0185 - inv_l2) + 0.00167917 / (57.362 - inv_l2)
            }
            Material::NBk7 => sellmeier3(
                l2,
                [1.03961212, 0.231792344, 1.01046945],
                [0.00600069867, 0.0200179144, 103.560653],
            ),
            Material::NSf11 => sellmeier3(
                l2,
                [1.73759695, 0.313747346, 1.89878101],
                [0.013188707, 0.0623068142, 155.23629],
            ),
            Material::NF2 => sellmeier3(
                l2,
                [1.39757037, 0.159201403, 1.2686543],
                [0.00995906143, 0.0546931752, 119.248346],
            ),
            Material::FusedSilica => {
                // Malitson (1965)
                sellmeier3(
                    l2,
                    [0.6961663, 0.4079426, 0.8974794],
                    [0.0684043_f64.powi(2), 0.1162414_f64.powi(2), 9.896161_f64.powi(2)],
                )
            }
            Material::NLak9 => sellmeier3(
                l2,
                [1.46231905, 0.344399589, 1.15508372],
                [0.00724270156, 0.0243353131, 85.4686868],
            ),
            Material::CaF2 => {
                // Malitson (1963)
                sellmeier3(
                    l2,
                    [0.5675888, 0.4710914, 3.8484723],
                    [0.050263605_f64.powi(2), 0.1003909_f64.powi(2), 34.649040_f64.powi(2)],
                )
            }
            Material::Water => {
                // Daimon & Masumura (2007), distilled water at 20 C
                let n2 = 1.0
                    + 5.684027565e-1 * l2 / (l2 - 5.101829712e-3)
                    + 1.726177391e-1 * l2 / (l2 - 1.821153936e-2)
                    + 2.086189578e-2 * l2 / (l2 - 2.620722293e-2)
                    + 1.130748688e-1 * l2 / (l2 - 1.069792721e1);
                n2.max(1.0).sqrt()
            }
            Material::Diamond => {
                // Peter (1923)
                let n2 = 1.0
                    + 0.3306 * l2 / (l2 - 0.175_f64.powi(2))
                    + 4.3356 * l2 / (l2 - 0.106_f64.powi(2));
                n2.max(1.0).sqrt()
            }
            Material::Custom { nd, abbe_vd } => {
                let nd = nd.max(1.0);
                if abbe_vd <= 0.0 || abbe_vd >= 1e5 || (nd - 1.0).abs() < 1e-12 {
                    nd
                } else {
                    let lf = LAMBDA_F * 1e-3;
                    let ld = LAMBDA_D * 1e-3;
                    let lc = LAMBDA_C * 1e-3;
                    let b = (nd - 1.0) / (abbe_vd * (1.0 / (lf * lf) - 1.0 / (lc * lc)));
                    let a = nd - b / (ld * ld);
                    (a + b / l2).max(1.0)
                }
            }
        }
    }

    /// Reference refractive index at Fraunhofer d-line (587.5618 nm).
    pub fn nd(&self) -> f64 {
        self.refractive_index(LAMBDA_D)
    }

    /// Abbe number V_d = (n_d - 1) / (n_F - n_C). Returns None for non-dispersive media (vacuum).
    pub fn abbe_vd(&self) -> Option<f64> {
        let nd = self.refractive_index(LAMBDA_D);
        let nf = self.refractive_index(LAMBDA_F);
        let nc = self.refractive_index(LAMBDA_C);
        let diff = nf - nc;
        if diff.abs() < 1e-12 {
            None
        } else {
            Some((nd - 1.0) / diff)
        }
    }

    /// Glass tint RGBA for canvas rendering (subtle physical hint: crown cool cyan, flint amber/violet).
    pub fn display_tint(&self) -> [u8; 4] {
        match self {
            Material::Vacuum | Material::Air => [160, 200, 240, 20],
            Material::NBk7 => [110, 195, 245, 52],
            Material::NF2 => [160, 155, 245, 58],
            Material::NSf11 => [210, 150, 255, 64],
            Material::FusedSilica => [150, 225, 240, 46],
            Material::NLak9 => [120, 215, 200, 56],
            Material::CaF2 => [160, 240, 215, 44],
            Material::Water => [70, 170, 245, 58],
            Material::Diamond => [225, 240, 255, 72],
            Material::Custom { .. } => [175, 205, 150, 52],
        }
    }
}

#[inline]
fn sellmeier3(l2: f64, b: [f64; 3], c: [f64; 3]) -> f64 {
    let n2 = 1.0 + b[0] * l2 / (l2 - c[0]) + b[1] * l2 / (l2 - c[1]) + b[2] * l2 / (l2 - c[2]);
    n2.max(1.0).sqrt()
}

/// Exact Fresnel power reflectances (Rs, Rp) for a dielectric boundary from n1 to n2.
/// `cos_i` >= 0 is cos(theta_i). Returns (1.0, 1.0) under Total Internal Reflection.
pub fn fresnel_reflectance(n1: f64, n2: f64, cos_i: f64) -> (f64, f64, Option<f64>) {
    let cos_i = cos_i.clamp(0.0, 1.0);
    let sin2_i = (1.0 - cos_i * cos_i).max(0.0);
    let eta = n1 / n2;
    let sin2_t = eta * eta * sin2_i;
    if sin2_t >= 1.0 {
        return (1.0, 1.0, None);
    }
    let cos_t = (1.0 - sin2_t).sqrt();

    let rs_num = n1 * cos_i - n2 * cos_t;
    let rs_den = n1 * cos_i + n2 * cos_t;
    let rs = if rs_den.abs() > 1e-15 {
        (rs_num / rs_den).powi(2)
    } else {
        1.0
    };

    let rp_num = n1 * cos_t - n2 * cos_i;
    let rp_den = n1 * cos_t + n2 * cos_i;
    let rp = if rp_den.abs() > 1e-15 {
        (rp_num / rp_den).powi(2)
    } else {
        1.0
    };

    (rs.clamp(0.0, 1.0), rp.clamp(0.0, 1.0), Some(cos_t))
}

/// Brewster's polarizing angle (radians) where Rp = 0 when going from n1 to n2.
pub fn brewster_angle_rad(n1: f64, n2: f64) -> f64 {
    (n2 / n1).atan()
}

/// Critical angle for Total Internal Reflection (radians) when n1 > n2.
pub fn critical_angle_rad(n1: f64, n2: f64) -> Option<f64> {
    if n1 > n2 && n2 > 0.0 {
        Some((n2 / n1).asin())
    } else {
        None
    }
}
