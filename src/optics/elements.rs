use serde::{Deserialize, Serialize};

use crate::optics::material::Material;
use crate::optics::{Vec2, LAMBDA_C, LAMBDA_D, LAMBDA_E, LAMBDA_F, LAMBDA_G};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PolarizationMode {
    Unpolarized,
    SPolarized,
    PPolarized,
}

impl PolarizationMode {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Unpolarized => "Unpolarized (50/50)",
            Self::SPolarized => "s-Polarized (TE)",
            Self::PPolarized => "p-Polarized (TM)",
        }
    }

    pub fn split_power(&self, total_mw: f64) -> (f64, f64) {
        match self {
            Self::Unpolarized => (0.5 * total_mw, 0.5 * total_mw),
            Self::SPolarized => (total_mw, 0.0),
            Self::PPolarized => (0.0, total_mw),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum SpectrumMode {
    Monochromatic { lambda_nm: f64 },
    FraunhoferFDC,
    Visible7,
}

impl SpectrumMode {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Monochromatic { .. } => "Monochromatic",
            Self::FraunhoferFDC => "Fraunhofer F-d-C (3λ)",
            Self::Visible7 => "Visible Spectrum (7λ)",
        }
    }

    /// Returns wavelengths in nm; the first or middle reference wavelength is used as primary d-line when polychromatic.
    pub fn wavelengths(&self) -> Vec<f64> {
        match *self {
            Self::Monochromatic { lambda_nm } => vec![lambda_nm.clamp(200.0, 2000.0)],
            Self::FraunhoferFDC => vec![LAMBDA_C, LAMBDA_D, LAMBDA_F],
            Self::Visible7 => vec![680.0, LAMBDA_C, 610.0, LAMBDA_D, LAMBDA_E, LAMBDA_F, LAMBDA_G],
        }
    }

    pub fn primary_wavelength(&self) -> f64 {
        match *self {
            Self::Monochromatic { lambda_nm } => lambda_nm.clamp(200.0, 2000.0),
            Self::FraunhoferFDC | Self::Visible7 => LAMBDA_D,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum SourceKind {
    /// Parallel beam of width `beam_width` (mm) with `ray_count` rays across the pupil.
    Collimated { beam_width: f64, ray_count: usize },
    /// Point source radiating symmetrically within `[-half_angle_deg, +half_angle_deg]`.
    PointFan { half_angle_deg: f64, ray_count: usize },
    /// Single precision laser ray.
    SingleRay,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LightSource {
    pub id: u64,
    pub name: String,
    pub enabled: bool,
    pub position: Vec2,
    /// Propagation direction in degrees (0 deg = +x).
    pub angle_deg: f64,
    pub kind: SourceKind,
    pub spectrum: SpectrumMode,
    pub polarization: PolarizationMode,
    /// Total emitted optical power in milliwatts (mW).
    pub power_mw: f64,
}

impl LightSource {
    pub fn kind_name(&self) -> &'static str {
        match self.kind {
            SourceKind::Collimated { .. } => "Collimated Beam",
            SourceKind::PointFan { .. } => "Point Source",
            SourceKind::SingleRay => "Laser Ray",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum GratingMode {
    Transmission,
    Reflection,
}

/// Coating / Fresnel behavior on refractive glass surfaces.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum Coating {
    /// Uncoated dielectric: exact Fresnel Rs, Rp reflections & losses.
    Uncoated,
    /// Ideal anti-reflection coating: zero surface reflection (except Total Internal Reflection).
    IdealAR,
    /// Single-layer / broadband AR with fixed residual power reflectance (e.g. 0.005 = 0.5%).
    ResidualAR { reflectance: f64 },
}

impl Coating {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Uncoated => "Uncoated (Exact Fresnel)",
            Self::IdealAR => "Ideal AR (0% R)",
            Self::ResidualAR { .. } => "AR Coated (Fixed R)",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum ElementKind {
    /// Flat (radius == 0) or Conic (spherical K=0, parabolic K=-1, hyperbolic K<-1) mirror.
    Mirror {
        radius: f64,
        conic: f64,
        half_height: f64,
        reflectivity: f64,
    },
    /// Exact thick spherical or conic singlet lens with two real refracting surfaces and absorbing rim.
    ThickLens {
        r1: f64,
        k1: f64,
        r2: f64,
        k2: f64,
        thickness: f64,
        half_height: f64,
        material: Material,
        coating: Coating,
    },
    /// Exact 3-surface cemented doublet lens (e.g. crown + flint Fraunhofer achromat).
    DoubletLens {
        r1: f64,
        r2: f64,
        r3: f64,
        t1: f64,
        t2: f64,
        half_height: f64,
        mat1: Material,
        mat2: Material,
        coating: Coating,
    },
    /// Triangular optical prism with exact Sellmeier dispersion and TIR.
    Prism {
        apex_deg: f64,
        side_length: f64,
        material: Material,
        coating: Coating,
    },
    /// Partial reflector / beam splitter splitting power R reflected and (1-R) transmitted.
    BeamSplitter {
        half_height: f64,
        reflectivity: f64,
    },
    /// Opaque aperture stop with central opening `opening_half_height` inside `outer_half_height`.
    Aperture {
        opening_half_height: f64,
        outer_half_height: f64,
    },
    /// Planar diffraction grating obeying n2*sin(theta_m) - n1*sin(theta_i) = m * lambda * G.
    Grating {
        half_height: f64,
        lines_per_mm: f64,
        max_order: i32,
        mode: GratingMode,
    },
    /// Absorbing sensor screen that logs exact hit position, angle, wavelength, power, OPL & polarization.
    Detector {
        half_height: f64,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OpticalElement {
    pub id: u64,
    pub name: String,
    pub enabled: bool,
    pub position: Vec2,
    /// Rotation angle in degrees (0 deg = optical axis aligned with +x).
    pub angle_deg: f64,
    pub kind: ElementKind,
}

impl OpticalElement {
    pub fn kind_name(&self) -> &'static str {
        match &self.kind {
            ElementKind::Mirror { radius, conic, .. } => {
                if radius.abs() < 1e-6 || radius.abs() >= 1e7 {
                    "Flat Mirror"
                } else if (conic + 1.0).abs() < 1e-4 {
                    "Parabolic Mirror"
                } else if conic.abs() < 1e-4 {
                    "Spherical Mirror"
                } else {
                    "Conic Mirror"
                }
            }
            ElementKind::ThickLens { .. } => "Thick Lens",
            ElementKind::DoubletLens { .. } => "Achromatic Doublet",
            ElementKind::Prism { .. } => "Prism",
            ElementKind::BeamSplitter { .. } => "Beam Splitter",
            ElementKind::Aperture { .. } => "Aperture Stop",
            ElementKind::Grating { .. } => "Diffraction Grating",
            ElementKind::Detector { .. } => "Detector",
        }
    }

    pub fn world_to_local(&self, p: Vec2) -> Vec2 {
        (p - self.position).rotate_inv(self.angle_deg.to_radians())
    }

    pub fn local_to_world(&self, p: Vec2) -> Vec2 {
        self.position + p.rotate(self.angle_deg.to_radians())
    }

    pub fn dir_world_to_local(&self, d: Vec2) -> Vec2 {
        d.rotate_inv(self.angle_deg.to_radians())
    }

    pub fn dir_local_to_world(&self, d: Vec2) -> Vec2 {
        d.rotate(self.angle_deg.to_radians())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SimulationSettings {
    pub ambient: Material,
    pub max_bounces: u32,
    pub min_power_fraction: f64,
    /// Spawn secondary Fresnel ghost reflection rays at uncoated/AR dielectric interfaces.
    pub trace_fresnel_ghosts: bool,
    /// Maximum world ray extent (mm) for rays that leave the bench without hitting an absorber.
    pub max_ray_length_mm: f64,
}

impl Default for SimulationSettings {
    fn default() -> Self {
        Self {
            ambient: Material::Vacuum,
            max_bounces: 24,
            min_power_fraction: 1e-4,
            trace_fresnel_ghosts: true,
            max_ray_length_mm: 700.0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Scene {
    pub name: String,
    pub description: String,
    pub settings: SimulationSettings,
    pub sources: Vec<LightSource>,
    pub elements: Vec<OpticalElement>,
    pub next_id: u64,
}

impl Scene {
    pub fn alloc_id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }
}
