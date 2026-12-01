pub mod analysis;
pub mod elements;
pub mod geometry;
pub mod material;
pub mod optimizer;
pub mod paraxial;
pub mod tracer;
pub mod tracer3d;

use serde::{Deserialize, Serialize};
use std::ops::{Add, Div, Mul, Neg, Sub};

/// Double-precision 2D vector (world units: millimeters, +x right, +y up).
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Vec2 {
    pub x: f64,
    pub y: f64,
}

impl Vec2 {
    pub const ZERO: Self = Self { x: 0.0, y: 0.0 };
    pub const X: Self = Self { x: 1.0, y: 0.0 };
    pub const Y: Self = Self { x: 0.0, y: 1.0 };

    #[inline]
    pub const fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }

    #[inline]
    pub fn from_angle(rad: f64) -> Self {
        let (s, c) = rad.sin_cos();
        Self { x: c, y: s }
    }

    #[inline]
    pub fn dot(self, rhs: Self) -> f64 {
        self.x * rhs.x + self.y * rhs.y
    }

    #[inline]
    pub fn cross(self, rhs: Self) -> f64 {
        self.x * rhs.y - self.y * rhs.x
    }

    #[inline]
    pub fn norm_sq(self) -> f64 {
        self.dot(self)
    }

    #[inline]
    pub fn norm(self) -> f64 {
        self.x.hypot(self.y)
    }

    #[inline]
    pub fn normalized(self) -> Self {
        let n = self.norm();
        if n > 0.0 {
            Self {
                x: self.x / n,
                y: self.y / n,
            }
        } else {
            Self::X
        }
    }

    #[inline]
    pub fn rotate(self, rad: f64) -> Self {
        let (s, c) = rad.sin_cos();
        Self {
            x: self.x * c - self.y * s,
            y: self.x * s + self.y * c,
        }
    }

    /// Rotate by -rad (world vector to element-local vector).
    #[inline]
    pub fn rotate_inv(self, rad: f64) -> Self {
        let (s, c) = rad.sin_cos();
        Self {
            x: self.x * c + self.y * s,
            y: -self.x * s + self.y * c,
        }
    }

    #[inline]
    pub fn angle(self) -> f64 {
        self.y.atan2(self.x)
    }

    #[inline]
    pub fn perp_ccw(self) -> Self {
        Self {
            x: -self.y,
            y: self.x,
        }
    }
}

impl Add for Vec2 {
    type Output = Self;
    #[inline]
    fn add(self, rhs: Self) -> Self {
        Self::new(self.x + rhs.x, self.y + rhs.y)
    }
}

impl Sub for Vec2 {
    type Output = Self;
    #[inline]
    fn sub(self, rhs: Self) -> Self {
        Self::new(self.x - rhs.x, self.y - rhs.y)
    }
}

impl Neg for Vec2 {
    type Output = Self;
    #[inline]
    fn neg(self) -> Self {
        Self::new(-self.x, -self.y)
    }
}

impl Mul<f64> for Vec2 {
    type Output = Self;
    #[inline]
    fn mul(self, rhs: f64) -> Self {
        Self::new(self.x * rhs, self.y * rhs)
    }
}

impl Mul<Vec2> for f64 {
    type Output = Vec2;
    #[inline]
    fn mul(self, rhs: Vec2) -> Vec2 {
        Vec2::new(self * rhs.x, self * rhs.y)
    }
}

impl Div<f64> for Vec2 {
    type Output = Self;
    #[inline]
    fn div(self, rhs: f64) -> Self {
        Self::new(self.x / rhs, self.y / rhs)
    }
}

/// Double-precision 3D vector (world units: millimeters; X-Y is the optical breadboard plane, +Z is vertical up).
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Vec3 {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

impl Vec3 {
    pub const ZERO: Self = Self {
        x: 0.0,
        y: 0.0,
        z: 0.0,
    };
    pub const X: Self = Self {
        x: 1.0,
        y: 0.0,
        z: 0.0,
    };
    pub const Y: Self = Self {
        x: 0.0,
        y: 1.0,
        z: 0.0,
    };
    pub const Z: Self = Self {
        x: 0.0,
        y: 0.0,
        z: 1.0,
    };

    #[inline]
    pub const fn new(x: f64, y: f64, z: f64) -> Self {
        Self { x, y, z }
    }

    #[inline]
    pub const fn from_xy(v: Vec2, z: f64) -> Self {
        Self { x: v.x, y: v.y, z }
    }

    #[inline]
    pub const fn xy(self) -> Vec2 {
        Vec2::new(self.x, self.y)
    }

    #[inline]
    pub fn dot(self, rhs: Self) -> f64 {
        self.x * rhs.x + self.y * rhs.y + self.z * rhs.z
    }

    #[inline]
    pub fn cross(self, rhs: Self) -> Self {
        Self {
            x: self.y * rhs.z - self.z * rhs.y,
            y: self.z * rhs.x - self.x * rhs.z,
            z: self.x * rhs.y - self.y * rhs.x,
        }
    }

    #[inline]
    pub fn norm_sq(self) -> f64 {
        self.dot(self)
    }

    #[inline]
    pub fn norm(self) -> f64 {
        self.norm_sq().sqrt()
    }

    #[inline]
    pub fn normalized(self) -> Self {
        let n = self.norm();
        if n > 0.0 {
            Self {
                x: self.x / n,
                y: self.y / n,
                z: self.z / n,
            }
        } else {
            Self::X
        }
    }

    #[inline]
    pub fn reflect(self, unit_normal: Self) -> Self {
        self - unit_normal * (2.0 * self.dot(unit_normal))
    }

    #[inline]
    pub fn min_comp(self, rhs: Self) -> Self {
        Self::new(self.x.min(rhs.x), self.y.min(rhs.y), self.z.min(rhs.z))
    }

    #[inline]
    pub fn max_comp(self, rhs: Self) -> Self {
        Self::new(self.x.max(rhs.x), self.y.max(rhs.y), self.z.max(rhs.z))
    }
}

impl Add for Vec3 {
    type Output = Self;
    #[inline]
    fn add(self, rhs: Self) -> Self {
        Self::new(self.x + rhs.x, self.y + rhs.y, self.z + rhs.z)
    }
}

impl Sub for Vec3 {
    type Output = Self;
    #[inline]
    fn sub(self, rhs: Self) -> Self {
        Self::new(self.x - rhs.x, self.y - rhs.y, self.z - rhs.z)
    }
}

impl Neg for Vec3 {
    type Output = Self;
    #[inline]
    fn neg(self) -> Self {
        Self::new(-self.x, -self.y, -self.z)
    }
}

impl Mul<f64> for Vec3 {
    type Output = Self;
    #[inline]
    fn mul(self, rhs: f64) -> Self {
        Self::new(self.x * rhs, self.y * rhs, self.z * rhs)
    }
}

impl Mul<Vec3> for f64 {
    type Output = Vec3;
    #[inline]
    fn mul(self, rhs: Vec3) -> Vec3 {
        Vec3::new(self * rhs.x, self * rhs.y, self * rhs.z)
    }
}

impl Div<f64> for Vec3 {
    type Output = Self;
    #[inline]
    fn div(self, rhs: f64) -> Self {
        Self::new(self.x / rhs, self.y / rhs, self.z / rhs)
    }
}

/// Exact 4-element Stokes polarization vector [S0, S1, S2, S3] in milliwatts (mW).
/// Basis: p-polarized (in-plane, 0 deg) => S1 = +S0; s-polarized (out-of-plane, 90 deg) => S1 = -S0;
/// +45/-45 deg linear => S2 = +-S0; Right/Left circular => S3 = +-S0.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Stokes(pub [f64; 4]);

impl Stokes {
    pub const ZERO: Self = Self([0.0; 4]);

    #[inline]
    pub fn unpolarized(power_mw: f64) -> Self {
        Self([power_mw.max(0.0), 0.0, 0.0, 0.0])
    }

    #[inline]
    pub fn linear_deg(power_mw: f64, angle_deg: f64) -> Self {
        let p = power_mw.max(0.0);
        let (s, c) = (2.0 * angle_deg.to_radians()).sin_cos();
        Self([p, p * c, p * s, 0.0])
    }

    #[inline]
    pub fn circular(power_mw: f64, right_handed: bool) -> Self {
        let p = power_mw.max(0.0);
        Self([p, 0.0, 0.0, if right_handed { p } else { -p }])
    }

    #[inline]
    pub fn power(self) -> f64 {
        self.0[0].max(0.0)
    }

    #[inline]
    pub fn power_p(self) -> f64 {
        (0.5 * (self.0[0] + self.0[1])).max(0.0)
    }

    #[inline]
    pub fn power_s(self) -> f64 {
        (0.5 * (self.0[0] - self.0[1])).max(0.0)
    }

    #[inline]
    pub fn scale(self, factor: f64) -> Self {
        let f = factor.max(0.0);
        Self([self.0[0] * f, self.0[1] * f, self.0[2] * f, self.0[3] * f])
    }

    /// Total Degree of Polarization sqrt(S1^2 + S2^2 + S3^2) / S0 in [0, 1].
    #[inline]
    pub fn dop(self) -> f64 {
        if self.0[0] <= 1e-15 {
            0.0
        } else {
            let p_pol = (self.0[1].powi(2) + self.0[2].powi(2) + self.0[3].powi(2)).sqrt();
            (p_pol / self.0[0]).clamp(0.0, 1.0)
        }
    }

    /// Degree of Linear Polarization sqrt(S1^2 + S2^2) / S0 in [0, 1].
    #[inline]
    pub fn dolp(self) -> f64 {
        if self.0[0] <= 1e-15 {
            0.0
        } else {
            (self.0[1].hypot(self.0[2]) / self.0[0]).clamp(0.0, 1.0)
        }
    }

    /// Signed Degree of Circular Polarization S3 / S0 in [-1, 1].
    #[inline]
    pub fn docp(self) -> f64 {
        if self.0[0] <= 1e-15 {
            0.0
        } else {
            (self.0[3] / self.0[0]).clamp(-1.0, 1.0)
        }
    }

    /// Mueller matrix transformation for a dielectric/metallic interface with power weights (wp, ws)
    /// and relative phase shift delta = delta_p - delta_s (radians).
    #[inline]
    pub fn apply_interface(self, wp: f64, ws: f64, delta_rad: f64) -> Self {
        let wp = wp.clamp(0.0, 1.0);
        let ws = ws.clamp(0.0, 1.0);
        let a = 0.5 * (wp + ws);
        let b = 0.5 * (wp - ws);
        let g = (wp * ws).sqrt();
        let (sd, cd) = delta_rad.sin_cos();
        Self([
            (a * self.0[0] + b * self.0[1]).max(0.0),
            b * self.0[0] + a * self.0[1],
            g * (self.0[2] * cd - self.0[3] * sd),
            g * (self.0[2] * sd + self.0[3] * cd),
        ])
    }

    /// Ideal linear polarizer with transmission axis at `axis_deg` (0 deg = p, 90 deg = s).
    /// Reproduces exact Malus's law I = I0 * cos^2(alpha - axis).
    #[inline]
    pub fn apply_linear_polarizer(self, axis_deg: f64) -> Self {
        let (s, c) = (2.0 * axis_deg.to_radians()).sin_cos();
        let p_out = (0.5 * (self.0[0] + c * self.0[1] + s * self.0[2])).max(0.0);
        Self([p_out, p_out * c, p_out * s, 0.0])
    }

    /// Ideal waveplate retarder with fast axis at `fast_axis_deg` and phase retardance `retardance_rad`
    /// (pi/2 for quarter-wave plate, pi for half-wave plate).
    #[inline]
    pub fn apply_waveplate(self, fast_axis_deg: f64, retardance_rad: f64) -> Self {
        let (s2, c2) = (2.0 * fast_axis_deg.to_radians()).sin_cos();
        let (sd, cd) = retardance_rad.sin_cos();
        let u1 = self.0[1] * c2 + self.0[2] * s2;
        let u2 = -self.0[1] * s2 + self.0[2] * c2;
        let u2p = u2 * cd - self.0[3] * sd;
        let s3p = u2 * sd + self.0[3] * cd;
        Self([
            self.0[0],
            u1 * c2 - u2p * s2,
            u1 * s2 + u2p * c2,
            s3p,
        ])
    }
}

impl Add for Stokes {
    type Output = Self;

    #[inline]
    fn add(self, rhs: Self) -> Self {
        Self([
            self.0[0] + rhs.0[0],
            self.0[1] + rhs.0[1],
            self.0[2] + rhs.0[2],
            self.0[3] + rhs.0[3],
        ])
    }
}

/// Standard Fraunhofer spectral reference wavelengths in nanometers.
pub const LAMBDA_G: f64 = 435.8343; // Hg g-line (violet)
pub const LAMBDA_F: f64 = 486.1327; // H F-line (blue-cyan)
pub const LAMBDA_E: f64 = 546.0740; // Hg e-line (green)
pub const LAMBDA_D: f64 = 587.5618; // He d-line (yellow, standard refractive index reference)
pub const LAMBDA_C: f64 = 656.2725; // H C-line (red)

/// Approximate physically-motivated RGB color [0..255] for a monochromatic wavelength in nm (380..780).
pub fn wavelength_to_rgb(lambda_nm: f64) -> [u8; 3] {
    let (r, g, b) = if lambda_nm < 380.0 {
        (0.45, 0.0, 0.75)
    } else if lambda_nm < 440.0 {
        (-(lambda_nm - 440.0) / (440.0 - 380.0), 0.0, 1.0)
    } else if lambda_nm < 490.0 {
        (0.0, (lambda_nm - 440.0) / (490.0 - 440.0), 1.0)
    } else if lambda_nm < 510.0 {
        (0.0, 1.0, -(lambda_nm - 510.0) / (510.0 - 490.0))
    } else if lambda_nm < 580.0 {
        ((lambda_nm - 510.0) / (580.0 - 510.0), 1.0, 0.0)
    } else if lambda_nm < 645.0 {
        (1.0, -(lambda_nm - 645.0) / (645.0 - 580.0), 0.0)
    } else if lambda_nm <= 780.0 {
        (1.0, 0.0, 0.0)
    } else {
        (0.65, 0.08, 0.08)
    };

    let factor = if lambda_nm < 380.0 {
        0.55
    } else if lambda_nm < 420.0 {
        0.35 + 0.65 * (lambda_nm - 380.0) / (420.0 - 380.0)
    } else if lambda_nm <= 700.0 {
        1.0
    } else if lambda_nm <= 780.0 {
        0.35 + 0.65 * (780.0 - lambda_nm) / (780.0 - 700.0)
    } else {
        0.55
    };

    let gamma = 0.8;
    let map = |c: f64| -> u8 {
        if c <= 0.0 {
            0
        } else {
            ((c * factor).clamp(0.0, 1.0).powf(gamma) * 255.0).round() as u8
        }
    };
    [map(r), map(g), map(b)]
}
