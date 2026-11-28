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
    /// Setting abbe_vd >= 1e5 (or <= 0.0) disables dispersion (constant n = nd).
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

    pub fn slug(&self) -> &'static str {
        match self {
            Material::Vacuum => "vacuum",
            Material::Air => "air",
            Material::NBk7 => "nbk7",
            Material::NSf11 => "nsf11",
            Material::NF2 => "nf2",
            Material::FusedSilica => "fused-silica",
            Material::NLak9 => "nlak9",
            Material::CaF2 => "caf2",
            Material::Water => "water",
            Material::Diamond => "diamond",
            Material::Custom { .. } => "custom",
        }
    }

    /// Parse material from case-insensitive CLI slug or `"nd:vd"` custom syntax (e.g. `"1.65:45"`).
    pub fn from_slug(s: &str) -> Option<Self> {
        let k = s.trim().to_ascii_lowercase().replace(['_', ' '], "-");
        match k.as_str() {
            "vacuum" | "vac" => Some(Self::Vacuum),
            "air" | "stp" => Some(Self::Air),
            "nbk7" | "n-bk7" | "bk7" | "crown" => Some(Self::NBk7),
            "nsf11" | "n-sf11" | "sf11" => Some(Self::NSf11),
            "nf2" | "n-f2" | "f2" | "flint" => Some(Self::NF2),
            "fused-silica" | "silica" | "sio2" | "quartz" => Some(Self::FusedSilica),
            "nlak9" | "n-lak9" | "lak9" => Some(Self::NLak9),
            "caf2" | "fluorite" => Some(Self::CaF2),
            "water" | "h2o" => Some(Self::Water),
            "diamond" => Some(Self::Diamond),
            _ => {
                if let Some((a, b)) = k.split_once(':') {
                    let nd = a.parse::<f64>().ok()?;
                    let vd = b.parse::<f64>().ok()?;
                    Some(Self::Custom { nd, abbe_vd: vd })
                } else if let Ok(nd) = k.parse::<f64>() {
                    Some(Self::Custom { nd, abbe_vd: 1e6 })
                } else {
                    None
                }
            }
        }
    }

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
            Material::FusedSilica => sellmeier3(
                l2,
                [0.6961663, 0.4079426, 0.8974794],
                [
                    0.0684043_f64.powi(2),
                    0.1162414_f64.powi(2),
                    9.896161_f64.powi(2),
                ],
            ),
            Material::NLak9 => sellmeier3(
                l2,
                [1.46231905, 0.344399589, 1.15508372],
                [0.00724270156, 0.0243353131, 85.4686868],
            ),
            Material::CaF2 => sellmeier3(
                l2,
                [0.5675888, 0.4710914, 3.8484723],
                [
                    0.050263605_f64.powi(2),
                    0.1003909_f64.powi(2),
                    34.649040_f64.powi(2),
                ],
            ),
            Material::Water => {
                let n2 = 1.0
                    + 5.684027565e-1 * l2 / (l2 - 5.101829712e-3)
                    + 1.726177391e-1 * l2 / (l2 - 1.821153936e-2)
                    + 2.086189578e-2 * l2 / (l2 - 2.620722293e-2)
                    + 1.130748688e-1 * l2 / (l2 - 1.069792721e1);
                n2.max(1.0).sqrt()
            }
            Material::Diamond => {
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

    /// Group refractive index n_g(lambda) = n - lambda * dn/dlambda via central finite difference.
    pub fn group_index(&self, lambda_nm: f64) -> f64 {
        let h = 0.25;
        let n = self.refractive_index(lambda_nm);
        let dn_dl =
            (self.refractive_index(lambda_nm + h) - self.refractive_index(lambda_nm - h)) / (2.0 * h);
        n - lambda_nm * dn_dl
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

    /// Sample dispersion curve (lambda_nm, n(lambda)) across [lam_min_nm, lam_max_nm].
    pub fn sample_dispersion(&self, lam_min_nm: f64, lam_max_nm: f64, steps: usize) -> Vec<(f64, f64)> {
        let n = steps.max(2);
        (0..=n)
            .map(|i| {
                let lam = lam_min_nm + (lam_max_nm - lam_min_nm) * (i as f64 / n as f64);
                (lam, self.refractive_index(lam))
            })
            .collect()
    }

    /// Glass tint RGBA for canvas rendering.
    pub fn display_tint(&self) -> [u8; 4] {
        match self {
            Material::Vacuum | Material::Air => [160, 200, 240, 20],
            Material::NBk7 => [88, 196, 250, 56],
            Material::NF2 => [155, 148, 250, 62],
            Material::NSf11 => [205, 145, 255, 68],
            Material::FusedSilica => [145, 230, 245, 48],
            Material::NLak9 => [105, 220, 200, 58],
            Material::CaF2 => [155, 242, 215, 46],
            Material::Water => [64, 172, 248, 60],
            Material::Diamond => [225, 242, 255, 76],
            Material::Custom { .. } => [175, 210, 148, 54],
        }
    }
}

#[inline]
fn sellmeier3(l2: f64, b: [f64; 3], c: [f64; 3]) -> f64 {
    let n2 = 1.0 + b[0] * l2 / (l2 - c[0]) + b[1] * l2 / (l2 - c[1]) + b[2] * l2 / (l2 - c[2]);
    n2.max(1.0).sqrt()
}

/// Exact Fresnel power reflectances (Rs, Rp), optional cos(theta_t), and reflection phase shift delta = delta_p - delta_s.
pub fn fresnel_full(n1: f64, n2: f64, cos_i: f64) -> (f64, f64, Option<f64>, f64) {
    let cos_i = cos_i.clamp(0.0, 1.0);
    let sin2_i = (1.0 - cos_i * cos_i).max(0.0);
    let eta = n1 / n2;
    let sin2_t = eta * eta * sin2_i;
    if sin2_t >= 1.0 {
        // Total Internal Reflection with exact TIR phase retardance (Fresnel rhomb physics!)
        let root = (n1 * n1 * sin2_i - n2 * n2).max(0.0).sqrt();
        let denom_s = (n1 * cos_i).max(1e-15);
        let denom_p = (n2 * n2 * cos_i).max(1e-15);
        let delta_s = -2.0 * (root / denom_s).atan();
        let delta_p = -2.0 * ((n1 * root) / denom_p).atan();
        return (1.0, 1.0, None, delta_p - delta_s);
    }
    let cos_t = (1.0 - sin2_t).sqrt();

    let rs_amp = if (n1 * cos_i + n2 * cos_t).abs() > 1e-15 {
        (n1 * cos_i - n2 * cos_t) / (n1 * cos_i + n2 * cos_t)
    } else {
        -1.0
    };
    let rp_amp = if (n1 * cos_t + n2 * cos_i).abs() > 1e-15 {
        (n2 * cos_i - n1 * cos_t) / (n2 * cos_i + n1 * cos_t)
    } else {
        1.0
    };

    let rs = (rs_amp * rs_amp).clamp(0.0, 1.0);
    let rp = (rp_amp * rp_amp).clamp(0.0, 1.0);
    // Relative reflection phase shift between p and s (0 or pi below critical angle)
    let delta = if rs_amp * rp_amp < 0.0 {
        std::f64::consts::PI
    } else {
        0.0
    };

    (rs, rp, Some(cos_t), delta)
}

/// Exact Fresnel power reflectances (Rs, Rp) and cos(theta_t) for a dielectric boundary from n1 to n2.
pub fn fresnel_reflectance(n1: f64, n2: f64, cos_i: f64) -> (f64, f64, Option<f64>) {
    let (rs, rp, ct, _) = fresnel_full(n1, n2, cos_i);
    (rs, rp, ct)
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
