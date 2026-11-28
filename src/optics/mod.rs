pub mod analysis;
pub mod elements;
pub mod geometry;
pub mod material;
pub mod paraxial;
pub mod tracer;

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

/// Standard Fraunhofer spectral reference wavelengths in nanometers.
pub const LAMBDA_G: f64 = 435.8343; // Hg g-line (violet)
pub const LAMBDA_F: f64 = 486.1327; // H F-line (blue-cyan)
pub const LAMBDA_E: f64 = 546.0740; // Hg e-line (green)
pub const LAMBDA_D: f64 = 587.5618; // He d-line (yellow, standard refractive index reference)
pub const LAMBDA_C: f64 = 656.2725; // H C-line (red)

/// Approximate physically-motivated RGB color [0..255] for a monochromatic wavelength in nm (380..780).
/// Uses Dan Bruton's piecewise spectral approximation with gamma correction; UV renders deep violet, IR deep crimson.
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
