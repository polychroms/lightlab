use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::optics::material::Material;
use crate::optics::{Stokes, Vec2, Vec3, LAMBDA_C, LAMBDA_D, LAMBDA_E, LAMBDA_F, LAMBDA_G};

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum PolarizationMode {
    Unpolarized,
    SPolarized,
    PPolarized,
    LinearAngle { deg: f64 },
    CircularRight,
    CircularLeft,
}

impl PolarizationMode {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Unpolarized => "Unpolarized (50/50)",
            Self::SPolarized => "s-Polarized (90° TE)",
            Self::PPolarized => "p-Polarized (0° TM)",
            Self::LinearAngle { .. } => "Linear (Custom Angle)",
            Self::CircularRight => "Circular Right (RCP)",
            Self::CircularLeft => "Circular Left (LCP)",
        }
    }

    pub fn to_stokes(self, total_mw: f64) -> Stokes {
        match self {
            Self::Unpolarized => Stokes::unpolarized(total_mw),
            Self::PPolarized => Stokes::linear_deg(total_mw, 0.0),
            Self::SPolarized => Stokes::linear_deg(total_mw, 90.0),
            Self::LinearAngle { deg } => Stokes::linear_deg(total_mw, deg),
            Self::CircularRight => Stokes::circular(total_mw, true),
            Self::CircularLeft => Stokes::circular(total_mw, false),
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
    pub angle_deg: f64,
    pub kind: SourceKind,
    pub spectrum: SpectrumMode,
    pub polarization: PolarizationMode,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PolarizerKind {
    LinearPolarizer,
    QuarterWavePlate,
    HalfWavePlate,
}

impl PolarizerKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::LinearPolarizer => "Linear Polarizer (Malus)",
            Self::QuarterWavePlate => "Quarter-Wave Plate (λ/4)",
            Self::HalfWavePlate => "Half-Wave Plate (λ/2)",
        }
    }
}

/// Coating / Fresnel behavior on refractive glass surfaces.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum Coating {
    Uncoated,
    IdealAR,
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
    /// Flat (radius == 0) or Conic mirror, with optional central Cassegrain hole `hole_half_height`.
    Mirror {
        radius: f64,
        conic: f64,
        half_height: f64,
        reflectivity: f64,
        #[serde(default)]
        hole_half_height: f64,
    },
    /// Exact thick spherical, conic, or even-aspheric singlet lens.
    ThickLens {
        r1: f64,
        k1: f64,
        r2: f64,
        k2: f64,
        thickness: f64,
        half_height: f64,
        material: Material,
        coating: Coating,
        #[serde(default)]
        a4_front: f64,
        #[serde(default)]
        a6_front: f64,
        #[serde(default)]
        a4_back: f64,
        #[serde(default)]
        a6_back: f64,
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
    /// Mueller-matrix polarization optic: Linear Polarizer (Malus's law), Quarter-Wave, or Half-Wave plate.
    Waveplate {
        half_height: f64,
        kind: PolarizerKind,
        /// Transmission axis (for Linear Polarizer) or fast axis (for Waveplate) in degrees [0=p, 90=s].
        axis_deg: f64,
    },
    /// Absorbing sensor screen logging exact hit position, angle, wavelength, Stokes vector, OPL & phase.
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
            ElementKind::ThickLens {
                a4_front,
                a6_front,
                a4_back,
                a6_back,
                ..
            } => {
                if a4_front.abs() > 1e-20
                    || a6_front.abs() > 1e-24
                    || a4_back.abs() > 1e-20
                    || a6_back.abs() > 1e-24
                {
                    "Aspheric Thick Lens"
                } else {
                    "Thick Lens"
                }
            }
            ElementKind::DoubletLens { .. } => "Achromatic Doublet",
            ElementKind::Prism { .. } => "Prism",
            ElementKind::BeamSplitter { .. } => "Beam Splitter",
            ElementKind::Aperture { .. } => "Aperture Stop",
            ElementKind::Grating { .. } => "Diffraction Grating",
            ElementKind::Waveplate { kind, .. } => kind.label(),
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
    pub trace_fresnel_ghosts: bool,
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

/// Optional out-of-plane 3D elevation (z_mm), pitch tilt (pitch_deg), and prism/plate half-height override.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Transform3D {
    pub z_mm: f64,
    pub pitch_deg: f64,
    #[serde(default)]
    pub extrude_half_z: f64,
}

impl Transform3D {
    #[inline]
    pub fn is_zero(self) -> bool {
        self.z_mm.abs() < 1e-9 && self.pitch_deg.abs() < 1e-9 && self.extrude_half_z.abs() < 1e-9
    }
}

/// Right-handed 3D local frame for an optical element or light source.
/// Local +x is the optical axis, +y is bench transverse, +z is vertical up (when pitch = 0).
#[derive(Debug, Clone, Copy)]
pub struct Frame3D {
    pub origin: Vec3,
    pub ex: Vec3,
    pub ey: Vec3,
    pub ez: Vec3,
}

impl Frame3D {
    pub fn from_pose(xy: Vec2, yaw_deg: f64, t3: Transform3D) -> Self {
        let (sy, cy) = yaw_deg.to_radians().sin_cos();
        let (sp, cp) = t3.pitch_deg.to_radians().sin_cos();
        let ex = Vec3::new(cy * cp, sy * cp, sp);
        let ey = Vec3::new(-sy, cy, 0.0);
        let ez = Vec3::new(-cy * sp, -sy * sp, cp);
        Self {
            origin: Vec3::new(xy.x, xy.y, t3.z_mm),
            ex,
            ey,
            ez,
        }
    }

    #[inline]
    pub fn world_to_local(&self, p: Vec3) -> Vec3 {
        let d = p - self.origin;
        Vec3::new(d.dot(self.ex), d.dot(self.ey), d.dot(self.ez))
    }

    #[inline]
    pub fn local_to_world(&self, p: Vec3) -> Vec3 {
        self.origin + self.ex * p.x + self.ey * p.y + self.ez * p.z
    }

    #[inline]
    pub fn dir_world_to_local(&self, d: Vec3) -> Vec3 {
        Vec3::new(d.dot(self.ex), d.dot(self.ey), d.dot(self.ez))
    }

    #[inline]
    pub fn dir_local_to_world(&self, d: Vec3) -> Vec3 {
        self.ex * d.x + self.ey * d.y + self.ez * d.z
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
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub transforms_3d: BTreeMap<u64, Transform3D>,
}

impl Scene {
    pub fn alloc_id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    pub fn transform_3d(&self, id: u64) -> Transform3D {
        self.transforms_3d.get(&id).copied().unwrap_or_default()
    }

    pub fn set_transform_3d(&mut self, id: u64, t: Transform3D) {
        if t.is_zero() {
            self.transforms_3d.remove(&id);
        } else {
            self.transforms_3d.insert(id, t);
        }
    }

    pub fn has_3d_offsets(&self) -> bool {
        !self.transforms_3d.is_empty()
    }

    pub fn source_frame_3d(&self, src: &LightSource) -> Frame3D {
        Frame3D::from_pose(src.position, src.angle_deg, self.transform_3d(src.id))
    }

    pub fn element_frame_3d(&self, el: &OpticalElement) -> Frame3D {
        Frame3D::from_pose(el.position, el.angle_deg, self.transform_3d(el.id))
    }
}
