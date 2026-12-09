use std::io::Cursor;

use image::{ImageFormat, RgbaImage};
use serde::{Deserialize, Serialize};

use crate::optics::elements::{
    Coating, ElementKind, Frame3D, PolarizerKind, Scene, SourceKind, SpectrumMode,
};
use crate::optics::geometry::{
    conic_asphere_sag, conic_sag, effective_lens_half_height, effective_lens_half_height_asph,
    prism_vertices_local, Asphere, EPS_T,
};
use crate::optics::material::{fresnel_full, Material};
use crate::optics::tracer3d::{
    intersect_conic_asphere_3d, intersect_cylinder_rim_3d, intersect_prism_3d_h,
    intersect_rect_plate_3d, plate_half_z, prism_half_z_eff, TraceResult3D,
};
use crate::optics::{wavelength_to_rgb, Vec2, Vec3, LAMBDA_C, LAMBDA_D, LAMBDA_E, LAMBDA_F};

// ============================================================================
// CONTINUOUS CIE 1931 SPECTRAL COLOR MATCHING (380 - 740 nm -> Linear sRGB)
// ============================================================================

/// Wyman-Sloan-Shirley (2013) analytic piecewise-Gaussian CIE 1931 XYZ fit converted to linear sRGB,
/// normalized so integrating uniformly over [390, 700] nm yields exact neutral white (1.0, 1.0, 1.0).
#[inline]
pub fn spectral_cie_rgb(lambda_nm: f64) -> [f64; 3] {
    let t1 = (lambda_nm - 442.0) * if lambda_nm < 442.0 { 0.0624 } else { 0.0374 };
    let t2 = (lambda_nm - 599.8) * if lambda_nm < 599.8 { 0.0264 } else { 0.0323 };
    let t3 = (lambda_nm - 501.1) * if lambda_nm < 501.1 { 0.0490 } else { 0.0382 };
    let x = 0.362 * (-0.5 * t1 * t1).exp()
        + 1.056 * (-0.5 * t2 * t2).exp()
        - 0.065 * (-0.5 * t3 * t3).exp();

    let u1 = (lambda_nm - 568.8) * if lambda_nm < 568.8 { 0.0213 } else { 0.0247 };
    let u2 = (lambda_nm - 530.9) * if lambda_nm < 530.9 { 0.0613 } else { 0.0322 };
    let y = 0.821 * (-0.5 * u1 * u1).exp() + 0.286 * (-0.5 * u2 * u2).exp();

    let v1 = (lambda_nm - 437.0) * if lambda_nm < 437.0 { 0.0845 } else { 0.0278 };
    let v2 = (lambda_nm - 459.0) * if lambda_nm < 459.0 { 0.0385 } else { 0.0725 };
    let z = 1.217 * (-0.5 * v1 * v1).exp() + 0.681 * (-0.5 * v2 * v2).exp();

    // IEC 61966-2-1 XYZ -> linear sRGB
    let r = (3.2406 * x - 1.5372 * y - 0.4986 * z).max(0.0);
    let g = (-0.9689 * x + 1.8758 * y + 0.0415 * z).max(0.0);
    let b = (0.0557 * x - 0.2040 * y + 1.0570 * z).max(0.0);

    // Exact channel integrals over [390, 700] nm (mean over 310 nm span) so white averages to (1,1,1)
    [r / 0.5676, g / 0.3723, b / 0.3521]
}

// ============================================================================
// ORBIT 3D CAMERA & STUDIO SETTINGS
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CameraPreset3D {
    Isometric,
    TopDown,
    SideXZ,
    FrontYZ,
    StudioHero,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum StudioBackdrop {
    #[default]
    Breadboard,
    BrightStudio,
    Darkroom,
    Void,
}

impl StudioBackdrop {
    pub fn label(self) -> &'static str {
        match self {
            Self::Breadboard => "M6 Breadboard",
            Self::BrightStudio => "Bright Studio",
            Self::Darkroom => "Darkroom",
            Self::Void => "Void",
        }
    }

    pub fn from_slug(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "breadboard" | "bench" | "lab" => Some(Self::Breadboard),
            "bright" | "studio" | "brightstudio" | "white" | "photo" => Some(Self::BrightStudio),
            "dark" | "darkroom" | "slate" | "obsidian" => Some(Self::Darkroom),
            "void" | "none" | "space" => Some(Self::Void),
            _ => None,
        }
    }

    #[inline]
    pub fn has_table(self) -> bool {
        !matches!(self, Self::Void)
    }

    #[inline]
    pub fn flush_on_table(self) -> bool {
        matches!(self, Self::BrightStudio | Self::Darkroom)
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct Camera3D {
    pub target: Vec3,
    pub yaw_rad: f64,
    pub pitch_rad: f64,
    pub distance: f64,
    pub fov_y_deg: f64,
}

impl Default for Camera3D {
    fn default() -> Self {
        Self {
            target: Vec3::new(20.0, 0.0, 0.0),
            yaw_rad: (-72.0_f64).to_radians(),
            pitch_rad: (24.0_f64).to_radians(),
            distance: 340.0,
            fov_y_deg: 38.0,
        }
    }
}

impl Camera3D {
    pub fn eye(&self) -> Vec3 {
        let (sp, cp) = self.pitch_rad.sin_cos();
        let (sy, cy) = self.yaw_rad.sin_cos();
        self.target + Vec3::new(cp * cy, cp * sy, sp) * self.distance.max(15.0)
    }

    /// Returns `(eye, forward, right, up)` orthonormal basis (`+Z` world up).
    pub fn basis(&self) -> (Vec3, Vec3, Vec3, Vec3) {
        let eye = self.eye();
        let forward = (self.target - eye).normalized();
        let world_up = if forward.z.abs() > 0.998 {
            Vec3::Y
        } else {
            Vec3::Z
        };
        let right = forward.cross(world_up).normalized();
        let up = right.cross(forward).normalized();
        (eye, forward, right, up)
    }

    /// Generate unit world ray for normalized screen coordinates `u, v in [0, 1]` (v=0 top, v=1 bottom).
    pub fn generate_ray(&self, u: f64, v: f64, aspect: f64) -> (Vec3, Vec3) {
        let (eye, forward, right, up) = self.basis();
        let half_h = (self.fov_y_deg.to_radians() * 0.5).tan();
        let half_w = half_h * aspect;
        let sx = (2.0 * u - 1.0) * half_w;
        let sy = (1.0 - 2.0 * v) * half_h;
        let dir = (forward + right * sx + up * sy).normalized();
        (eye, dir)
    }

    /// Project a 3D world point to normalized screen coordinates `(u, v)` in `[0, 1]` + camera depth.
    pub fn project_to_uv(&self, world_p: Vec3, aspect: f64) -> Option<(f64, f64, f64)> {
        let (eye, forward, right, up) = self.basis();
        let rel = world_p - eye;
        let depth = rel.dot(forward);
        if depth <= 1.0 {
            return None;
        }
        let half_h = (self.fov_y_deg.to_radians() * 0.5).tan();
        let half_w = half_h * aspect;
        let sx = rel.dot(right) / (depth * half_w);
        let sy = rel.dot(up) / (depth * half_h);
        Some((0.5 * (sx + 1.0), 0.5 * (1.0 - sy), depth))
    }

    pub fn set_preset(&mut self, preset: CameraPreset3D) {
        match preset {
            CameraPreset3D::Isometric => {
                self.yaw_rad = (-72.0_f64).to_radians();
                self.pitch_rad = (24.0_f64).to_radians();
            }
            CameraPreset3D::TopDown => {
                self.yaw_rad = (-90.0_f64).to_radians();
                self.pitch_rad = (88.5_f64).to_radians();
            }
            CameraPreset3D::SideXZ => {
                self.yaw_rad = (-90.0_f64).to_radians();
                self.pitch_rad = (4.0_f64).to_radians();
            }
            CameraPreset3D::FrontYZ => {
                self.yaw_rad = (10.0_f64).to_radians();
                self.pitch_rad = (16.0_f64).to_radians();
            }
            CameraPreset3D::StudioHero => {
                self.yaw_rad = (-92.0_f64).to_radians();
                self.pitch_rad = (37.5_f64).to_radians();
            }
        }
    }

    pub fn fit_scene(&mut self, scene: &Scene) {
        let mut min_p = Vec3::new(f64::INFINITY, f64::INFINITY, f64::INFINITY);
        let mut max_p = Vec3::new(f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);

        let mut include = |p: Vec3, pad: f64| {
            let vpad = Vec3::new(pad, pad, pad);
            min_p = min_p.min_comp(p - vpad);
            max_p = max_p.max_comp(p + vpad);
        };

        for s in &scene.sources {
            let f = scene.source_frame_3d(s);
            include(f.origin, 18.0);
        }
        for e in &scene.elements {
            let f = scene.element_frame_3d(e);
            let ext = scene.transform_3d(e.id).extrude_half_z;
            let pad = element_bound_radius(&e.kind, ext).max(15.0);
            include(f.origin, pad);
        }

        if !min_p.x.is_finite() {
            *self = Self::default();
            return;
        }
        self.target = (min_p + max_p) * 0.5;
        let span = (max_p - min_p).norm().max(110.0);
        let half_fov = (self.fov_y_deg.to_radians() * 0.5).tan().max(0.15);
        self.distance = (span * 0.52 / half_fov).clamp(80.0, 2200.0);
    }

    pub fn fit_studio_hero(&mut self, scene: &Scene) {
        // Dramatic macro photography framing focused on the crystal prism & rainbow caustic floor
        let focus = scene
            .elements
            .iter()
            .find(|e| e.enabled && matches!(e.kind, ElementKind::Prism { .. }))
            .map(|e| {
                let f = scene.element_frame_3d(e);
                Vec3::new(f.origin.x + 6.0, f.origin.y - 30.0, f.origin.z - 10.0)
            })
            .unwrap_or(Vec3::new(6.0, -28.0, -10.0));
        self.target = focus;
        self.yaw_rad = (-92.0_f64).to_radians();
        self.pitch_rad = (37.5_f64).to_radians();
        self.distance = 318.0;
        self.fov_y_deg = 36.0;
    }

    pub fn orbit(&mut self, dx_px: f64, dy_px: f64) {
        self.yaw_rad -= dx_px * 0.0065;
        self.pitch_rad = (self.pitch_rad + dy_px * 0.0065).clamp(-1.52, 1.54);
    }

    pub fn pan(&mut self, dx_px: f64, dy_px: f64, viewport_h: f64) {
        let (_, _, right, up) = self.basis();
        let half_h = (self.fov_y_deg.to_radians() * 0.5).tan();
        let world_per_px = (2.0 * self.distance * half_h) / viewport_h.max(100.0);
        self.target = self.target - right * (dx_px * world_per_px) + up * (dy_px * world_per_px);
    }

    pub fn zoom(&mut self, scroll_y: f64) {
        let factor = (-scroll_y * 0.0018).exp();
        self.distance = (self.distance * factor).clamp(35.0, 2600.0);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Render3DSettings {
    pub backdrop: StudioBackdrop,
    pub show_bench_table: bool,
    pub show_emitters: bool,
    pub chromatic_glass: bool,
    pub spectral_rt: bool,
    pub caustics_enabled: bool,
    pub caustic_photons: usize,
    pub gobo_shadow: bool,
    pub show_beams: bool,
    pub beam_brightness: f32,
    pub bloom_strength: f32,
    pub dof_aperture_mm: f32,
    pub exposure: f32,
    pub max_camera_bounces: u32,
    pub target_spp: u32,
    pub wireframe_overlay: bool,
    pub wireframe_only: bool,
}

impl Default for Render3DSettings {
    fn default() -> Self {
        Self {
            backdrop: StudioBackdrop::Breadboard,
            show_bench_table: true,
            show_emitters: true,
            chromatic_glass: true,
            spectral_rt: true,
            caustics_enabled: true,
            caustic_photons: 160_000,
            gobo_shadow: false,
            show_beams: true,
            beam_brightness: 1.0,
            bloom_strength: 0.28,
            dof_aperture_mm: 0.0,
            exposure: 1.0,
            max_camera_bounces: 8,
            target_spp: 32,
            wireframe_overlay: false,
            wireframe_only: false,
        }
    }
}

impl Render3DSettings {
    /// Preset configuration matching high-contrast studio crystal prism caustic photography.
    pub fn studio_photo() -> Self {
        Self {
            backdrop: StudioBackdrop::BrightStudio,
            show_bench_table: true,
            show_emitters: false,
            chromatic_glass: true,
            spectral_rt: true,
            caustics_enabled: true,
            caustic_photons: 360_000,
            gobo_shadow: true,
            show_beams: false,
            beam_brightness: 0.55,
            bloom_strength: 0.42,
            dof_aperture_mm: 0.0,
            exposure: 1.16,
            max_camera_bounces: 10,
            target_spp: 32,
            wireframe_overlay: false,
            wireframe_only: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Picked3D {
    Source(u64),
    Element(u64),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RenderKey3D {
    pub scene_rev: u64,
    pub w: u32,
    pub h: u32,
    pub yaw_bits: u64,
    pub pitch_bits: u64,
    pub dist_bits: u64,
    pub tx_bits: u64,
    pub ty_bits: u64,
    pub tz_bits: u64,
    pub flags: u32,
    pub bright_bits: u32,
    pub dof_bits: u32,
    pub hq: bool,
}

impl RenderKey3D {
    pub fn from_state(
        scene_rev: u64,
        w: u32,
        h: u32,
        cam: &Camera3D,
        settings: &Render3DSettings,
        hq: bool,
    ) -> Self {
        let mut flags = (settings.backdrop as u32) & 0x7;
        if settings.show_bench_table {
            flags |= 1 << 3;
        }
        if settings.show_emitters {
            flags |= 1 << 4;
        }
        if settings.chromatic_glass {
            flags |= 1 << 5;
        }
        if settings.spectral_rt {
            flags |= 1 << 6;
        }
        if settings.caustics_enabled {
            flags |= 1 << 7;
        }
        if settings.gobo_shadow {
            flags |= 1 << 8;
        }
        if settings.show_beams {
            flags |= 1 << 9;
        }
        flags |= (settings.max_camera_bounces & 0xF) << 12;
        Self {
            scene_rev,
            w,
            h,
            yaw_bits: cam.yaw_rad.to_bits(),
            pitch_bits: cam.pitch_rad.to_bits(),
            dist_bits: cam.distance.to_bits(),
            tx_bits: cam.target.x.to_bits(),
            ty_bits: cam.target.y.to_bits(),
            tz_bits: cam.target.z.to_bits(),
            flags,
            bright_bits: settings.beam_brightness.to_bits(),
            dof_bits: settings.dof_aperture_mm.to_bits(),
            hq,
        }
    }
}

// ============================================================================
// LINEAR HDR COLOR & QUASI-RANDOM SAMPLER
// ============================================================================

const DET_TEX_RES: usize = 64;
const CAUSTIC_RES: usize = 1024;
const MAX_VOL_BEAMS: usize = 720;

#[derive(Debug, Clone, Copy)]
struct Rgb(f64, f64, f64);

impl Rgb {
    const ZERO: Self = Self(0.0, 0.0, 0.0);
    const WHITE: Self = Self(1.0, 1.0, 1.0);

    #[inline]
    fn from_arr(a: [f64; 3]) -> Self {
        Self(a[0], a[1], a[2])
    }
    #[inline]
    fn add(self, o: Self) -> Self {
        Self(self.0 + o.0, self.1 + o.1, self.2 + o.2)
    }
    #[inline]
    fn mul(self, o: Self) -> Self {
        Self(self.0 * o.0, self.1 * o.1, self.2 * o.2)
    }
    #[inline]
    fn scale(self, s: f64) -> Self {
        Self(self.0 * s, self.1 * s, self.2 * s)
    }
    #[inline]
    fn lerp(self, o: Self, t: f64) -> Self {
        let t = t.clamp(0.0, 1.0);
        Self(
            self.0 + (o.0 - self.0) * t,
            self.1 + (o.1 - self.1) * t,
            self.2 + (o.2 - self.2) * t,
        )
    }
}

#[inline]
fn srgb_to_linear(c: u8) -> f64 {
    (c as f64 / 255.0).powf(2.2)
}

#[inline]
fn wavelength_to_linear_rgb(lambda_nm: f64) -> Rgb {
    let [r, g, b] = wavelength_to_rgb(lambda_nm);
    Rgb(srgb_to_linear(r), srgb_to_linear(g), srgb_to_linear(b))
}

#[inline]
fn aces_tonemap(x: f64) -> f64 {
    let x = x.max(0.0);
    ((x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14)).clamp(0.0, 1.0)
}

#[inline]
fn linear_to_srgb_u8(x: f64) -> u8 {
    let t = aces_tonemap(x);
    (t.powf(1.0 / 2.2).clamp(0.0, 1.0) * 255.0).round() as u8
}

/// Fast deterministic splitmix64 PRNG for path tracing & photon emission.
#[derive(Clone, Copy)]
struct FastRng(u64);

impl FastRng {
    #[inline]
    fn new(seed: u64) -> Self {
        let mut r = Self(seed.wrapping_add(0x9E37_79B9_7F4A_7C15));
        let _ = r.next_u64();
        r
    }

    #[inline]
    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    #[inline]
    fn next_f64(&mut self) -> f64 {
        ((self.next_u64() >> 11) as f64) * (1.0 / ((1u64 << 53) as f64))
    }
}

/// Low-discrepancy R2 2D quasirandom point for rapid AA & spectral convergence.
#[inline]
fn r2_sample(n: u32, shift_x: f64, shift_y: f64) -> (f64, f64) {
    const A1: f64 = 0.754_877_666_246_692_7;
    const A2: f64 = 0.569_840_290_998_053_2;
    let nf = (n + 1) as f64;
    ((shift_x + nf * A1).fract(), (shift_y + nf * A2).fract())
}

// ============================================================================
// 2D SPECTRAL PHOTON-MAPPED CAUSTIC LIGHT MAP ON TABLETOP
// ============================================================================

#[derive(Debug, Clone)]
pub struct CausticMap {
    res: usize,
    min_x: f64,
    max_x: f64,
    min_y: f64,
    max_y: f64,
    pixels: Vec<[f32; 3]>,
    pub photon_hits: usize,
    pub total_energy: f64,
}

impl CausticMap {
    fn empty(min_x: f64, max_x: f64, min_y: f64, max_y: f64) -> Self {
        Self {
            res: 1,
            min_x,
            max_x,
            min_y,
            max_y,
            pixels: vec![[0.0; 3]],
            photon_hits: 0,
            total_energy: 0.0,
        }
    }

    #[inline]
    fn sample(&self, wx: f64, wy: f64) -> Rgb {
        if self.res <= 1 {
            return Rgb::ZERO;
        }
        let u = (wx - self.min_x) / (self.max_x - self.min_x).max(1e-6);
        let v = (wy - self.min_y) / (self.max_y - self.min_y).max(1e-6);
        if !(0.0..=1.0).contains(&u) || !(0.0..=1.0).contains(&v) {
            return Rgb::ZERO;
        }
        let fx = u * (self.res - 1) as f64;
        let fy = v * (self.res - 1) as f64;
        let x0 = (fx as usize).min(self.res - 1);
        let y0 = (fy as usize).min(self.res - 1);
        let x1 = (x0 + 1).min(self.res - 1);
        let y1 = (y0 + 1).min(self.res - 1);
        let tx = fx - x0 as f64;
        let ty = fy - y0 as f64;

        let load = |x: usize, y: usize| -> Rgb {
            let p = self.pixels[y * self.res + x];
            Rgb(p[0] as f64, p[1] as f64, p[2] as f64)
        };
        let c00 = load(x0, y0);
        let c10 = load(x1, y0);
        let c01 = load(x0, y1);
        let c11 = load(x1, y1);
        c00.lerp(c10, tx).lerp(c01.lerp(c11, tx), ty)
    }

    fn build(scene: &Scene, world: &RaytraceWorld3D, total_photons: usize) -> Self {
        let min_x = world.table_min_x;
        let max_x = world.table_max_x;
        let min_y = world.table_min_y;
        let max_y = world.table_max_y;
        let n_total = total_photons.clamp(4_000, 600_000);

        let enabled_sources: Vec<_> = scene
            .sources
            .iter()
            .filter(|s| s.enabled && s.power_mw > 0.0)
            .collect();
        if enabled_sources.is_empty() {
            return Self::empty(min_x, max_x, min_y, max_y);
        }

        let res = CAUSTIC_RES;
        let span_x = (max_x - min_x).max(10.0);
        let span_y = (max_y - min_y).max(10.0);
        let texel_area = (span_x / res as f64) * (span_y / res as f64);

        let n_threads = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4)
            .clamp(1, 16);
        let per_thread = n_total.div_ceil(n_threads);

        let per_source = (per_thread / enabled_sources.len().max(1)).max(256);
        let total_emitted_f = (n_threads * per_source * enabled_sources.len()) as f64;
        // Area-aware radiance normalization so caustic intensity stays consistent across zoom/scene sizes
        let norm_scale = (1120.0 * texel_area.sqrt().max(0.18)) / total_emitted_f.max(1.0);

        let primary_optic_pos = world
            .elements
            .first()
            .map(|e| e.frame.origin)
            .unwrap_or(Vec3::ZERO);

        let thread_results: Vec<(Vec<[f32; 3]>, usize)> = std::thread::scope(|scope| {
            let mut handles = Vec::with_capacity(n_threads);
            for tid in 0..n_threads {
                let srcs = &enabled_sources;
                handles.push(scope.spawn(move || {
                    let mut buf = vec![[0.0_f32; 3]; res * res];
                    let mut hits = 0usize;
                    let mut rng = FastRng::new(0xC0A5_71C0_u64 ^ ((tid as u64 + 1) * 0x517C_C1B7));

                    for src in srcs {
                        let frame = scene.source_frame_3d(src);
                        let t3 = scene.transform_3d(src.id);
                        let is_pitched_down = t3.pitch_deg < -0.35;
                        let power_scale = (src.power_mw / 10.0).clamp(0.2, 6.0);
                        let dist_to_optic = (primary_optic_pos - frame.origin)
                            .dot(frame.ex)
                            .clamp(15.0, 420.0);

                        // For polychromatic sources, trace a coherent 8-wavelength spectral bundle
                        // along every spatial ray so achromatic Fresnel/TIR white ribbons sum to pure
                        // speckle-free white while dispersive rainbows form silky continuous spectra!
                        let (n_bundles, bundle_waves): (usize, usize) = match src.spectrum {
                            SpectrumMode::Monochromatic { .. } => (per_source, 1),
                            SpectrumMode::FraunhoferFDC | SpectrumMode::Visible7 => {
                                ((per_source / 8).max(32), 8)
                            }
                        };
                        let total_bundles = (n_bundles * n_threads).max(1);
                        let jitter_amp = 0.65 / (total_bundles as f64).sqrt();
                        let wave_scale = (per_source as f64) / ((n_bundles * bundle_waves) as f64);

                        for bi in 0..n_bundles {
                            // Single global R2 quasi-random lattice across all threads + sub-cell
                            // blue-noise jitter -> zero Moire/lattice dots, velvet-smooth caustics!
                            let global_bi = (tid * n_bundles + bi) as u32;
                            let (ru, rs) = r2_sample(global_bi, 0.3719, 0.6183);
                            let q_u = (ru + (rng.next_f64() - 0.5) * jitter_amp).clamp(0.0, 1.0);
                            let q_s = (rs + (rng.next_f64() - 0.5) * jitter_amp).clamp(0.0, 1.0);

                            // Emit real 3D grazing spatial ray aimed cleanly through the optic aperture onto the tabletop
                            let (origin, dir) = match src.kind {
                                SourceKind::SingleRay => {
                                    let dy = (q_u - 0.5) * 1.4;
                                    let d = if is_pitched_down {
                                        frame.ex
                                    } else {
                                        let slope = -(0.012 + q_s * q_s * 0.14);
                                        (frame.ex + Vec3::new(0.0, 0.0, slope)).normalized()
                                    };
                                    let z_emit = if is_pitched_down {
                                        frame.origin.z + (rng.next_f64() - 0.5) * 1.2
                                    } else {
                                        let z_at_opt = world.table_z + 0.15 + rng.next_f64() * 14.0;
                                        z_at_opt - (d.z / d.x.hypot(d.y).max(0.2)) * dist_to_optic
                                    };
                                    (
                                        Vec3::new(
                                            frame.origin.x + frame.ey.x * dy,
                                            frame.origin.y + frame.ey.y * dy,
                                            z_emit,
                                        ),
                                        d,
                                    )
                                }
                                SourceKind::Collimated { beam_width, .. } => {
                                    let half_w = 0.5 * beam_width.max(0.5);
                                    let u = (q_u * 2.0 - 1.0) * half_w;
                                    if is_pitched_down {
                                        let z_off = (q_s * 2.0 - 1.0) * half_w.min(18.0);
                                        let pos = frame.origin + frame.ey * u + frame.ez * z_off;
                                        (pos, frame.ex)
                                    } else {
                                        // True collimated grazing light sheet: fixed ~8.8 deg grazing slope so
                                        // the 2D R2 quasi-random lattice (q_u, q_s) maps bijectively 1-to-1 onto
                                        // tabletop (x, y) -> O(1/N) QMC convergence, silky grain-free ribbons & rainbows!
                                        let h_span = (world.optical_top_z - world.table_z)
                                            .clamp(12.0, 44.0)
                                            .min(half_w * 2.8 + 16.0);
                                        let z_at_opt = world.table_z + 0.05 + q_s * h_span;
                                        let slope = -0.155;
                                        let d = (frame.ex + Vec3::new(0.0, 0.0, slope)).normalized();
                                        let z_emit = (z_at_opt - slope * dist_to_optic)
                                            .min(world.optical_top_z + 180.0);
                                        let p_xy = frame.origin + frame.ey * u;
                                        (Vec3::new(p_xy.x, p_xy.y, z_emit), d)
                                    }
                                }
                                SourceKind::PointFan { half_angle_deg, .. } => {
                                    let ha = half_angle_deg.clamp(0.5, 80.0).to_radians();
                                    let ay = (q_u * 2.0 - 1.0) * ha;
                                    let az = if is_pitched_down {
                                        (q_s * 2.0 - 1.0) * ha
                                    } else {
                                        -(0.015 + q_s * q_s * 0.16)
                                    };
                                    let d = (frame.ex
                                        + frame.ey * ay.tan()
                                        + frame.ez * az.tan())
                                    .normalized();
                                    let z_o = if is_pitched_down {
                                        frame.origin.z
                                    } else {
                                        let z_at_opt = world.table_z + 1.0 + rng.next_f64() * 18.0;
                                        z_at_opt - az.tan() * dist_to_optic
                                    };
                                    (Vec3::new(frame.origin.x, frame.origin.y, z_o), d)
                                }
                            };

                            let lam_jitter = rng.next_f64();
                            for wi in 0..bundle_waves {
                                let lam = match src.spectrum {
                                    SpectrumMode::Monochromatic { lambda_nm } => {
                                        lambda_nm.clamp(380.0, 740.0)
                                    }
                                    SpectrumMode::FraunhoferFDC | SpectrumMode::Visible7 => {
                                        let strat = ((wi as f64) + lam_jitter) / (bundle_waves as f64);
                                        390.0 + strat * 315.0
                                    }
                                };
                                let spec = match src.spectrum {
                                    SpectrumMode::Monochromatic { .. } => {
                                        let c = wavelength_to_linear_rgb(lam);
                                        [c.0, c.1, c.2]
                                    }
                                    _ => spectral_cie_rgb(lam),
                                };
                                let fmul = power_scale * norm_scale * wave_scale;
                                hits += trace_caustic_photon(
                                    world,
                                    origin,
                                    dir,
                                    lam,
                                    [spec[0] * fmul, spec[1] * fmul, spec[2] * fmul],
                                    world.ambient,
                                    false,
                                    0,
                                    &mut rng,
                                    &mut buf,
                                    res,
                                    min_x,
                                    max_x,
                                    min_y,
                                    max_y,
                                );
                            }
                        }
                    }
                    (buf, hits)
                }));
            }
            handles.into_iter().map(|h| h.join().unwrap()).collect()
        });

        let mut merged = vec![[0.0_f32; 3]; res * res];
        let mut total_hits = 0usize;
        for (buf, hits) in thread_results {
            total_hits += hits;
            for (dst, src) in merged.iter_mut().zip(buf.iter()) {
                dst[0] += src[0];
                dst[1] += src[1];
                dst[2] += src[2];
            }
        }

        // Smooth 7x7 separable Gaussian polish (three 3x3 binomial passes, sigma ~ 1.22 texels)
        // -> velvety grain-free white ribbons & razor-sharp continuous rainbows!
        let pass1 = blur_rgb_grid_3x3(&merged, res, res);
        let pass2 = blur_rgb_grid_3x3(&pass1, res, res);
        let smooth = blur_rgb_grid_3x3(&pass2, res, res);
        let total_energy: f64 = smooth
            .iter()
            .map(|p| (p[0] + p[1] + p[2]) as f64)
            .sum();

        Self {
            res,
            min_x,
            max_x,
            min_y,
            max_y,
            pixels: smooth,
            photon_hits: total_hits,
            total_energy,
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn trace_caustic_photon(
    world: &RaytraceWorld3D,
    mut ro: Vec3,
    mut rd: Vec3,
    lambda_nm: f64,
    mut flux: [f64; 3],
    mut medium: Material,
    mut interacted: bool,
    start_bounce: u32,
    rng: &mut FastRng,
    buf: &mut [[f32; 3]],
    res: usize,
    min_x: f64,
    max_x: f64,
    min_y: f64,
    max_y: f64,
) -> usize {
    let mut hits = 0usize;

    for bounce in start_bounce..10 {
        if flux[0] + flux[1] + flux[2] < 1e-8 {
            break;
        }
        // Check optical elements + table (NO posts, NO emitters — pure physical optics!)
        let hit = world.intersect_scene(ro, rd, true, false, false);
        let Some(hit) = hit else {
            break;
        };

        match hit.mat {
            CamMat::BenchTable => {
                // Only deposit optically-interacted caustics (refracted rainbows, Fresnel ribbons,
                // focused lens cusps) so the un-refracted emitter never washes out the studio floor!
                if interacted {
                    let gain = 3.8;
                    let deposit = [flux[0] * gain, flux[1] * gain, flux[2] * gain];
                    splat_photon(
                        buf, res, min_x, max_x, min_y, max_y, hit.pos.x, hit.pos.y, deposit,
                    );
                    hits += 1;
                }
                break;
            }

            CamMat::OpticalGlass {
                side_a,
                side_b,
                coating,
                ..
            } => {
                interacted = true;
                let entering_a = rd.dot(hit.normal) < 0.0;
                let (mat_in, mat_out, n_face) = if entering_a {
                    (side_b, side_a, hit.normal)
                } else {
                    (side_a, side_b, -hit.normal)
                };
                let n1 = mat_in.refractive_index(lambda_nm);
                let n2 = mat_out.refractive_index(lambda_nm);
                let cos_i = (-rd.dot(n_face)).clamp(0.0, 1.0);
                let (rs, rp, cos_t_opt, _) = fresnel_full(n1, n2, cos_i);
                let r_dir = rd.reflect(n_face).normalized();

                match cos_t_opt {
                    None => {
                        // Exact TIR inside crystal glass!
                        ro = hit.pos + r_dir * 1e-4;
                        rd = r_dir;
                        medium = mat_in;
                    }
                    Some(cos_t) => {
                        let refl_prob = match coating {
                            Coating::Uncoated => (0.5 * (rs + rp)).clamp(0.0, 1.0),
                            Coating::IdealAR => 0.0,
                            Coating::ResidualAR { reflectance } => reflectance.clamp(0.0, 1.0),
                        };
                        let eta = n1 / n2;
                        let t_dir = (rd * eta + n_face * (eta * cos_i - cos_t)).normalized();

                        // Deterministically split reflection + transmission on early glass interfaces so BOTH
                        // the primary rainbow AND internal Fresnel white ribbons are butter-smooth & noise-free!
                        if bounce < 2 && refl_prob > 0.025 && (1.0 - refl_prob) > 0.025 {
                            let r_flux = [
                                flux[0] * refl_prob,
                                flux[1] * refl_prob,
                                flux[2] * refl_prob,
                            ];
                            hits += trace_caustic_photon(
                                world,
                                hit.pos + r_dir * 1e-4,
                                r_dir,
                                lambda_nm,
                                r_flux,
                                mat_in,
                                true,
                                bounce + 1,
                                rng,
                                buf,
                                res,
                                min_x,
                                max_x,
                                min_y,
                                max_y,
                            );
                            let t_scale = 1.0 - refl_prob;
                            flux = [flux[0] * t_scale, flux[1] * t_scale, flux[2] * t_scale];
                            ro = hit.pos + t_dir * 1e-4;
                            rd = t_dir;
                            medium = mat_out;
                        } else if rng.next_f64() < refl_prob {
                            ro = hit.pos + r_dir * 1e-4;
                            rd = r_dir;
                            medium = mat_in;
                        } else {
                            ro = hit.pos + t_dir * 1e-4;
                            rd = t_dir;
                            medium = mat_out;
                        }
                    }
                }
            }

            CamMat::MirrorFront { reflectivity, .. } => {
                interacted = true;
                let n = face_forward(hit.normal, rd);
                let r_dir = rd.reflect(n).normalized();
                let r = reflectivity.clamp(0.0, 1.0);
                flux = [flux[0] * r, flux[1] * r, flux[2] * r];
                ro = hit.pos + r_dir * 1e-4;
                rd = r_dir;
            }

            CamMat::BeamSplitter { reflectivity, .. } => {
                interacted = true;
                let n = face_forward(hit.normal, rd);
                let r = reflectivity.clamp(0.0, 1.0);
                if rng.next_f64() < r {
                    let r_dir = rd.reflect(n).normalized();
                    ro = hit.pos + r_dir * 1e-4;
                    rd = r_dir;
                } else {
                    ro = hit.pos + rd * 1e-4;
                }
            }

            CamMat::GratingFace { disp_world, .. } => {
                interacted = true;
                let n_med = medium.refractive_index(lambda_nm);
                let order = (rng.next_u64() % 3) as i32 - 1;
                let shift = (order as f64) * (lambda_nm * 1e-6) * 600.0 / n_med;
                let dot_n = rd.dot(hit.normal);
                let out_n = hit.normal * if dot_n >= 0.0 { 1.0 } else { -1.0 };
                let d_tan = (rd - hit.normal * dot_n) + disp_world * shift;
                let t2 = d_tan.norm_sq();
                if t2 >= 0.999 {
                    break;
                }
                rd = (d_tan + out_n * (1.0 - t2).sqrt()).normalized();
                ro = hit.pos + rd * 1e-4;
            }

            CamMat::WaveplateFace { .. } => {
                ro = hit.pos + rd * 1e-4;
            }

            CamMat::DetectorFace { .. }
            | CamMat::ApertureBaffle { .. }
            | CamMat::RimMetal { .. }
            | CamMat::SourceBody { .. }
            | CamMat::SourceLens { .. }
            | CamMat::PostMetal => break,
        }
    }
    hits
}

#[allow(clippy::too_many_arguments)]
#[inline]
fn splat_photon(
    buf: &mut [[f32; 3]],
    res: usize,
    min_x: f64,
    max_x: f64,
    min_y: f64,
    max_y: f64,
    wx: f64,
    wy: f64,
    rgb: [f64; 3],
) {
    let u = (wx - min_x) / (max_x - min_x).max(1e-6);
    let v = (wy - min_y) / (max_y - min_y).max(1e-6);
    if !(0.0..=1.0).contains(&u) || !(0.0..=1.0).contains(&v) {
        return;
    }
    let fx = u * (res - 1) as f64;
    let fy = v * (res - 1) as f64;
    let x0 = (fx.floor() as usize).min(res - 1);
    let y0 = (fy.floor() as usize).min(res - 1);
    let x1 = (x0 + 1).min(res - 1);
    let y1 = (y0 + 1).min(res - 1);
    let tx = fx - x0 as f64;
    let ty = fy - y0 as f64;

    let weights = [
        (x0, y0, (1.0 - tx) * (1.0 - ty)),
        (x1, y0, tx * (1.0 - ty)),
        (x0, y1, (1.0 - tx) * ty),
        (x1, y1, tx * ty),
    ];
    for (x, y, w) in weights {
        let p = &mut buf[y * res + x];
        p[0] += (rgb[0] * w) as f32;
        p[1] += (rgb[1] * w) as f32;
        p[2] += (rgb[2] * w) as f32;
    }
}

fn blur_rgb_grid_3x3(src: &[[f32; 3]], w: usize, h: usize) -> Vec<[f32; 3]> {
    let mut tmp = vec![[0.0_f32; 3]; w * h];
    let mut dst = vec![[0.0_f32; 3]; w * h];
    for y in 0..h {
        let row = y * w;
        for x in 0..w {
            let xm = x.saturating_sub(1);
            let xp = (x + 1).min(w - 1);
            let a = src[row + xm];
            let b = src[row + x];
            let c = src[row + xp];
            tmp[row + x] = [
                0.25 * a[0] + 0.5 * b[0] + 0.25 * c[0],
                0.25 * a[1] + 0.5 * b[1] + 0.25 * c[1],
                0.25 * a[2] + 0.5 * b[2] + 0.25 * c[2],
            ];
        }
    }
    for y in 0..h {
        let ym = y.saturating_sub(1) * w;
        let yc = y * w;
        let yp = (y + 1).min(h - 1) * w;
        for x in 0..w {
            let a = tmp[ym + x];
            let b = tmp[yc + x];
            let c = tmp[yp + x];
            dst[yc + x] = [
                0.25 * a[0] + 0.5 * b[0] + 0.25 * c[0],
                0.25 * a[1] + 0.5 * b[1] + 0.25 * c[1],
                0.25 * a[2] + 0.5 * b[2] + 0.25 * c[2],
            ];
        }
    }
    dst
}

// ============================================================================
// PRECOMPUTED 3D RAYTRACING WORLD
// ============================================================================

#[derive(Debug, Clone)]
struct DetectorTex {
    element_id: u64,
    half_y: f64,
    half_z: f64,
    pixels: Vec<Rgb>,
}

impl DetectorTex {
    fn sample(&self, local_y: f64, local_z: f64) -> Rgb {
        let u = ((local_y / self.half_y.max(0.5)) * 0.5 + 0.5).clamp(0.0, 0.9999);
        let v = ((local_z / self.half_z.max(0.5)) * 0.5 + 0.5).clamp(0.0, 0.9999);
        let fx = u * (DET_TEX_RES - 1) as f64;
        let fy = v * (DET_TEX_RES - 1) as f64;
        let x0 = (fx as usize).min(DET_TEX_RES - 1);
        let y0 = (fy as usize).min(DET_TEX_RES - 1);
        let x1 = (x0 + 1).min(DET_TEX_RES - 1);
        let y1 = (y0 + 1).min(DET_TEX_RES - 1);
        let tx = fx - x0 as f64;
        let ty = fy - y0 as f64;

        let c00 = self.pixels[y0 * DET_TEX_RES + x0];
        let c10 = self.pixels[y0 * DET_TEX_RES + x1];
        let c01 = self.pixels[y1 * DET_TEX_RES + x0];
        let c11 = self.pixels[y1 * DET_TEX_RES + x1];
        c00.lerp(c10, tx).lerp(c01.lerp(c11, tx), ty)
    }
}

#[derive(Debug, Clone)]
struct RenderElement {
    id: u64,
    frame: Frame3D,
    kind: ElementKind,
    extrude_half_z: f64,
    bound_center: Vec3,
    bound_radius_sq: f64,
    post_bottom_z: f64,
    post_top_z: f64,
    post_xy: (f64, f64),
    det_tex_idx: Option<usize>,
}

#[derive(Debug, Clone)]
struct RenderSource {
    id: u64,
    frame: Frame3D,
    radius: f64,
    length: f64,
    glow_color: Rgb,
    bound_center: Vec3,
    bound_radius_sq: f64,
    post_xy: (f64, f64),
    post_top_z: f64,
}

#[derive(Debug, Clone, Copy)]
struct BeamSeg3D {
    start: Vec3,
    dir: Vec3,
    len: f64,
    color: Rgb,
    core_r_sq: f64,
    halo_r_sq: f64,
    intensity: f64,
    aabb_min: Vec3,
    aabb_max: Vec3,
}

#[derive(Debug, Clone)]
pub struct RaytraceWorld3D {
    ambient: Material,
    elements: Vec<RenderElement>,
    sources: Vec<RenderSource>,
    detector_texs: Vec<DetectorTex>,
    beams: Vec<BeamSeg3D>,
    beams_aabb_min: Vec3,
    beams_aabb_max: Vec3,
    pub caustic_map: CausticMap,
    pub table_z: f64,
    pub optical_top_z: f64,
    pub table_min_x: f64,
    pub table_max_x: f64,
    pub table_min_y: f64,
    pub table_max_y: f64,
    /// Seamless infinite photographic sweep plane for BrightStudio / Darkroom modes.
    infinite_table: bool,
    /// Studio directional key light vector (points toward the key light).
    studio_key_dir: Vec3,
    /// Anchor point (x, y) and unit normal (nx, ny) for optional studio gobo shadow divider.
    gobo_anchor: Vec2,
    gobo_normal: Vec2,
}

impl RaytraceWorld3D {
    pub fn build(scene: &Scene, trace3d: &TraceResult3D) -> Self {
        Self::build_with_settings(scene, trace3d, &Render3DSettings::default())
    }

    pub fn build_with_settings(
        scene: &Scene,
        trace3d: &TraceResult3D,
        settings: &Render3DSettings,
    ) -> Self {
        let flush = settings.backdrop.flush_on_table();
        let mut min_x = f64::INFINITY;
        let mut max_x = f64::NEG_INFINITY;
        let mut min_y = f64::INFINITY;
        let mut max_y = f64::NEG_INFINITY;
        let mut lowest_z = f64::INFINITY;
        let mut highest_z = f64::NEG_INFINITY;

        for s in &scene.sources {
            if !s.enabled {
                continue;
            }
            let f = scene.source_frame_3d(s);
            min_x = min_x.min(f.origin.x - 20.0);
            max_x = max_x.max(f.origin.x + 20.0);
            min_y = min_y.min(f.origin.y - 20.0);
            max_y = max_y.max(f.origin.y + 20.0);
            if !flush {
                let r = source_housing_radius(&s.kind);
                lowest_z = lowest_z.min(f.origin.z - r);
            }
        }
        for e in &scene.elements {
            if !e.enabled {
                continue;
            }
            let f = scene.element_frame_3d(e);
            let ext = scene.transform_3d(e.id).extrude_half_z;
            let r = element_bound_radius(&e.kind, ext);
            let hz = element_vertical_half(&e.kind, ext);
            min_x = min_x.min(f.origin.x - r);
            max_x = max_x.max(f.origin.x + r);
            min_y = min_y.min(f.origin.y - r);
            max_y = max_y.max(f.origin.y + r);
            lowest_z = lowest_z.min(f.origin.z - hz);
            highest_z = highest_z.max(f.origin.z + hz);
        }

        if !min_x.is_finite() {
            min_x = -120.0;
            max_x = 120.0;
            min_y = -80.0;
            max_y = 80.0;
        }
        if !lowest_z.is_finite() {
            lowest_z = -24.0;
            highest_z = 24.0;
        }

        // In BrightStudio / Darkroom modes, optics sit flush directly on the photographic tabletop!
        let table_z = if flush {
            lowest_z - 0.05
        } else {
            (lowest_z - 16.0).min(-28.0)
        };

        // Pre-bake 64x64 glowing irradiance textures for all Detectors
        let mut detector_texs = Vec::new();
        for el in &scene.elements {
            if !el.enabled {
                continue;
            }
            if let ElementKind::Detector { half_height } = el.kind {
                let hy = half_height.max(0.5);
                let hz = plate_half_z(hy);
                let mut pixels = vec![Rgb::ZERO; DET_TEX_RES * DET_TEX_RES];
                let det_hits: Vec<_> = trace3d
                    .detector_hits
                    .iter()
                    .filter(|h| h.detector_id == el.id)
                    .collect();
                let max_p = det_hits
                    .iter()
                    .map(|h| h.total_power_mw())
                    .fold(0.0_f64, f64::max)
                    .max(1e-6);

                for h in det_hits {
                    let u = ((h.local_y / hy) * 0.5 + 0.5) * (DET_TEX_RES - 1) as f64;
                    let v = ((h.local_z / hz) * 0.5 + 0.5) * (DET_TEX_RES - 1) as f64;
                    let col = wavelength_to_linear_rgb(h.lambda_nm);
                    let w = (h.total_power_mw() / max_p).sqrt() * 1.45;
                    let cx = u.round() as isize;
                    let cy = v.round() as isize;
                    for dy in -3..=3_isize {
                        for dx in -3..=3_isize {
                            let px = cx + dx;
                            let py = cy + dy;
                            if px >= 0
                                && px < DET_TEX_RES as isize
                                && py >= 0
                                && py < DET_TEX_RES as isize
                            {
                                let d2 = ((px as f64) - u).powi(2) + ((py as f64) - v).powi(2);
                                let g = (-d2 / 2.2).exp() * w;
                                let idx = (py as usize) * DET_TEX_RES + (px as usize);
                                pixels[idx] = pixels[idx].add(col.scale(g));
                            }
                        }
                    }
                }
                detector_texs.push(DetectorTex {
                    element_id: el.id,
                    half_y: hy,
                    half_z: hz,
                    pixels,
                });
            }
        }

        let mut elements = Vec::new();
        for (ei, el) in scene.elements.iter().enumerate() {
            if !el.enabled {
                continue;
            }
            let frame = scene.element_frame_3d(el);
            let ext = scene.transform_3d(el.id).extrude_half_z;
            let br = element_bound_radius(&el.kind, ext) + 3.0;
            let hz = element_vertical_half(&el.kind, ext);
            let det_tex_idx = detector_texs.iter().position(|d| d.element_id == el.id);
            let blocked_below = scene.elements.iter().enumerate().any(|(oi, other)| {
                if oi == ei || !other.enabled {
                    return false;
                }
                let of = scene.element_frame_3d(other);
                (of.origin.x - frame.origin.x).hypot(of.origin.y - frame.origin.y) < 12.0
                    && of.origin.z < frame.origin.z - 2.0
            });
            let (post_xy, post_top_z) = if blocked_below {
                let side = frame.origin + frame.ey * (hz + 1.5);
                ((side.x, side.y), frame.origin.z.max(table_z + 1.0))
            } else {
                (
                    (frame.origin.x, frame.origin.y),
                    (frame.origin.z - hz + 0.5).max(table_z + 1.0),
                )
            };
            elements.push(RenderElement {
                id: el.id,
                frame,
                kind: el.kind.clone(),
                extrude_half_z: ext,
                bound_center: frame.origin,
                bound_radius_sq: br * br,
                post_bottom_z: table_z,
                post_top_z,
                post_xy,
                det_tex_idx,
            });
        }

        let mut sources = Vec::new();
        for src in &scene.sources {
            if !src.enabled {
                continue;
            }
            let frame = scene.source_frame_3d(src);
            let r = source_housing_radius(&src.kind);
            let len = 18.0;
            let center = frame.origin - frame.ex * (0.5 * len);
            let br = r.hypot(0.5 * len) + 1.5;
            let glow_color = match src.spectrum {
                SpectrumMode::Visible7 => Rgb(1.0, 0.96, 0.90),
                SpectrumMode::FraunhoferFDC => Rgb(0.85, 0.95, 1.0),
                SpectrumMode::Monochromatic { lambda_nm } => wavelength_to_linear_rgb(lambda_nm),
            };
            sources.push(RenderSource {
                id: src.id,
                frame,
                radius: r,
                length: len,
                glow_color,
                bound_center: center,
                bound_radius_sq: br * br,
                post_xy: (center.x, center.y),
                post_top_z: (center.z - r + 0.5).max(table_z + 1.0),
            });
        }

        // Pack volumetric 3D optical ray segments evenly across all bounces & wavelengths
        let primary_indices: Vec<usize> = (0..trace3d.segments.len())
            .filter(|&i| !trace3d.segments[i].is_ghost)
            .collect();
        let ghost_indices: Vec<usize> = (0..trace3d.segments.len())
            .filter(|&i| trace3d.segments[i].is_ghost)
            .collect();

        let mut seg_indices: Vec<usize> = Vec::with_capacity(MAX_VOL_BEAMS);
        if primary_indices.len() <= MAX_VOL_BEAMS {
            seg_indices.extend_from_slice(&primary_indices);
            let rem = MAX_VOL_BEAMS.saturating_sub(seg_indices.len());
            if rem > 0 && !ghost_indices.is_empty() {
                if ghost_indices.len() <= rem {
                    seg_indices.extend_from_slice(&ghost_indices);
                } else {
                    for k in 0..rem {
                        let idx = (k * ghost_indices.len()) / rem;
                        seg_indices.push(ghost_indices[idx]);
                    }
                }
            }
        } else {
            for k in 0..MAX_VOL_BEAMS {
                let idx = (k * primary_indices.len()) / MAX_VOL_BEAMS;
                seg_indices.push(primary_indices[idx]);
            }
        }

        let max_p = seg_indices
            .iter()
            .map(|&i| trace3d.segments[i].total_power_mw())
            .fold(0.0_f64, f64::max)
            .max(1e-6);

        let n_beams = seg_indices.len().max(1) as f64;
        let density_norm = (8.5 / n_beams.sqrt()).clamp(0.18, 1.35);

        let mut beams = Vec::with_capacity(seg_indices.len());
        let mut beams_aabb_min = Vec3::new(f64::INFINITY, f64::INFINITY, f64::INFINITY);
        let mut beams_aabb_max = Vec3::new(f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);

        for idx in seg_indices {
            let s = &trace3d.segments[idx];
            let len = (s.end - s.start).norm();
            if len < 1e-4 {
                continue;
            }
            let rel_p = (s.total_power_mw() / max_p).clamp(0.0, 1.0);
            let ghost_mul = if s.is_ghost { 0.25 } else { 1.0 };
            let intensity = rel_p.powf(0.42) * ghost_mul * density_norm * 0.58;
            if intensity < 0.008 {
                continue;
            }
            let core_r = if s.is_ghost { 0.22 } else { 0.34 };
            let halo_r = if s.is_ghost { 0.72 } else { 1.10 };
            let pad = Vec3::new(halo_r * 3.4, halo_r * 3.4, halo_r * 3.4);
            let bmin = s.start.min_comp(s.end) - pad;
            let bmax = s.start.max_comp(s.end) + pad;
            beams_aabb_min = beams_aabb_min.min_comp(bmin);
            beams_aabb_max = beams_aabb_max.max_comp(bmax);

            beams.push(BeamSeg3D {
                start: s.start,
                dir: s.dir,
                len,
                color: wavelength_to_linear_rgb(s.lambda_nm),
                core_r_sq: core_r * core_r,
                halo_r_sq: halo_r * halo_r,
                intensity,
                aabb_min: bmin,
                aabb_max: bmax,
            });
        }

        // Tight high-res bounds for the 1024x1024 caustic photon map; in BrightStudio / Darkroom,
        // the rendered tabletop plane itself extends seamlessly as an infinite photographic sweep!
        let pad_xy = if flush { 220.0 } else { 68.0 };
        let table_min_x = min_x - pad_xy;
        let table_max_x = max_x + pad_xy;
        let table_min_y = min_y - pad_xy;
        let table_max_y = max_y + pad_xy;

        // Anchor dramatic studio gobo split shadow at the primary prism or first element
        let primary_el_pos = scene
            .elements
            .iter()
            .find(|e| e.enabled && matches!(e.kind, ElementKind::Prism { .. }))
            .or_else(|| scene.elements.iter().find(|e| e.enabled))
            .map(|e| e.position)
            .unwrap_or(Vec2::ZERO);

        // Align studio key light & gobo shadow edge with top-right studio beams (e.g. Studio Crystal Prism),
        // or use classic diagonal studio lighting for horizontal left-to-right optical benches.
        let primary_src_dir = scene
            .sources
            .iter()
            .find(|s| s.enabled)
            .map(|s| {
                let (sn, cs) = s.angle_deg.to_radians().sin_cos();
                Vec2::new(cs, sn)
            });
        let (studio_key_dir, gobo_normal, gobo_anchor) = match primary_src_dir {
            Some(d) if d.x < -0.15 && d.y < -0.15 => {
                let gn = Vec2::new(-d.y, d.x).normalized();
                let kd = Vec3::new(-d.x, -d.y, 0.72).normalized();
                (kd, gn, primary_el_pos + gn * 14.5)
            }
            _ => {
                let gn = Vec2::new(0.70, -0.714).normalized();
                let kd = Vec3::new(-0.36, 0.28, 0.89).normalized();
                (kd, gn, primary_el_pos)
            }
        };

        let mut world = Self {
            ambient: scene.settings.ambient,
            elements,
            sources,
            detector_texs,
            beams,
            beams_aabb_min,
            beams_aabb_max,
            caustic_map: CausticMap::empty(table_min_x, table_max_x, table_min_y, table_max_y),
            table_z,
            optical_top_z: highest_z,
            table_min_x,
            table_max_x,
            table_min_y,
            table_max_y,
            infinite_table: flush,
            studio_key_dir,
            gobo_anchor,
            gobo_normal,
        };

        if settings.caustics_enabled && settings.backdrop.has_table() {
            world.caustic_map = CausticMap::build(scene, &world, settings.caustic_photons);
        }

        world
    }

    /// Exact 3D raycast picking to select an optical element or source by clicking in the 3D viewport.
    pub fn pick(&self, cam: &Camera3D, u: f64, v: f64, aspect: f64) -> Option<Picked3D> {
        let (ro, rd) = cam.generate_ray(u, v, aspect);
        let hit = self.intersect_scene(ro, rd, false, false, true)?;
        match hit.mat {
            CamMat::SourceBody { id, .. } | CamMat::SourceLens { id, .. } => {
                Some(Picked3D::Source(id))
            }
            CamMat::OpticalGlass { id, .. }
            | CamMat::MirrorFront { id, .. }
            | CamMat::RimMetal { id }
            | CamMat::BeamSplitter { id, .. }
            | CamMat::DetectorFace { id, .. }
            | CamMat::ApertureBaffle { id }
            | CamMat::GratingFace { id, .. }
            | CamMat::WaveplateFace { id, .. } => Some(Picked3D::Element(id)),
            CamMat::BenchTable | CamMat::PostMetal => None,
        }
    }
}

fn source_housing_radius(kind: &SourceKind) -> f64 {
    match *kind {
        SourceKind::SingleRay => 4.8,
        SourceKind::PointFan { .. } => 6.0,
        SourceKind::Collimated { beam_width, .. } => (beam_width * 0.52).clamp(5.5, 22.0),
    }
}

fn element_bound_radius(kind: &ElementKind, extrude_half_z: f64) -> f64 {
    match *kind {
        ElementKind::Mirror { half_height, .. } => half_height.max(4.0) * 1.18,
        ElementKind::ThickLens {
            half_height,
            thickness,
            ..
        } => half_height.hypot(thickness * 0.65).max(5.0) * 1.12,
        ElementKind::DoubletLens {
            half_height,
            t1,
            t2,
            ..
        } => half_height.hypot((t1 + t2) * 0.65).max(5.0) * 1.12,
        ElementKind::Prism { side_length, .. } => {
            let hz = prism_half_z_eff(side_length, extrude_half_z);
            (side_length * 0.72).hypot(hz)
        }
        ElementKind::Aperture {
            outer_half_height, ..
        } => outer_half_height.max(5.0) * 1.08,
        ElementKind::BeamSplitter { half_height, .. }
        | ElementKind::Grating { half_height, .. }
        | ElementKind::Waveplate { half_height, .. }
        | ElementKind::Detector { half_height } => {
            half_height.hypot(plate_half_z(half_height)) * 1.05
        }
    }
}

fn element_vertical_half(kind: &ElementKind, extrude_half_z: f64) -> f64 {
    match *kind {
        ElementKind::Mirror { half_height, .. }
        | ElementKind::ThickLens { half_height, .. }
        | ElementKind::DoubletLens { half_height, .. }
        | ElementKind::Waveplate { half_height, .. } => half_height.max(4.0),
        ElementKind::Aperture {
            outer_half_height, ..
        } => outer_half_height.max(4.0),
        ElementKind::Prism { side_length, .. } => prism_half_z_eff(side_length, extrude_half_z),
        ElementKind::BeamSplitter { half_height, .. }
        | ElementKind::Grating { half_height, .. }
        | ElementKind::Detector { half_height } => plate_half_z(half_height),
    }
}

// ============================================================================
// PROGRESSIVE STOCHASTIC SPECTRAL PATH TRACER + HDR OPTICAL BLOOM
// ============================================================================

#[derive(Debug, Clone, Copy)]
enum CamMat {
    OpticalGlass {
        id: u64,
        side_a: Material,
        side_b: Material,
        coating: Coating,
        bevel_highlight: f64,
    },
    MirrorFront {
        id: u64,
        reflectivity: f64,
    },
    RimMetal {
        id: u64,
    },
    BeamSplitter {
        id: u64,
        reflectivity: f64,
        edge_dist: f64,
    },
    DetectorFace {
        id: u64,
        tex_idx: usize,
        local_y: f64,
        local_z: f64,
        half_y: f64,
        half_z: f64,
    },
    ApertureBaffle {
        id: u64,
    },
    GratingFace {
        id: u64,
        local_y: f64,
        disp_world: Vec3,
    },
    WaveplateFace {
        id: u64,
        kind: PolarizerKind,
        axis_deg: f64,
        local_y: f64,
        local_z: f64,
    },
    SourceBody {
        id: u64,
    },
    SourceLens {
        id: u64,
        color: Rgb,
    },
    BenchTable,
    PostMetal,
}

#[derive(Debug, Clone, Copy)]
struct CamHit {
    t: f64,
    pos: Vec3,
    normal: Vec3,
    mat: CamMat,
}

/// Accumulate one stochastic spectral path-tracing sample pass (`sample_idx = 0, 1, 2, ...`) into `accum_hdr`.
/// When `hq == false` (interactive draft), skips expensive jitter/spectral split for 60 FPS orbiting.
#[allow(clippy::too_many_arguments)]
pub fn accumulate_raytrace_pass(
    world: &RaytraceWorld3D,
    cam: &Camera3D,
    settings: &Render3DSettings,
    width: u32,
    height: u32,
    sample_idx: u32,
    hq: bool,
    accum_hdr: &mut [[f32; 3]],
) {
    let w = width.max(16) as usize;
    let h = height.max(16) as usize;
    debug_assert_eq!(accum_hdr.len(), w * h);
    let aspect = w as f64 / h as f64;
    let (eye, forward, right, up) = cam.basis();
    let half_h = (cam.fov_y_deg.to_radians() * 0.5).tan();
    let half_w = half_h * aspect;
    let focus_dist = (cam.target - eye).norm().max(15.0);
    let dof_r = if hq {
        (settings.dof_aperture_mm as f64 * 0.5).clamp(0.0, 25.0)
    } else {
        0.0
    };

    let n_threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
        .clamp(1, 16)
        .min(h);
    let rows_per_chunk = h.div_ceil(n_threads);
    let max_bounces = if hq {
        settings.max_camera_bounces.clamp(2, 12)
    } else {
        settings.max_camera_bounces.clamp(2, 4)
    };
    let use_spectral = hq && settings.spectral_rt && settings.chromatic_glass;
    let use_rgb_disp = hq && !settings.spectral_rt && settings.chromatic_glass;

    std::thread::scope(|s| {
        for (chunk_idx, chunk) in accum_hdr.chunks_mut(rows_per_chunk * w).enumerate() {
            let y_start = chunk_idx * rows_per_chunk;
            s.spawn(move || {
                let rows_here = chunk.len() / w;
                for dy in 0..rows_here {
                    let py = y_start + dy;
                    let row_off = dy * w;
                    for px in 0..w {
                        let pix_hash = ((px as u64).wrapping_mul(73856093))
                            ^ ((py as u64).wrapping_mul(19349663))
                            ^ ((sample_idx as u64).wrapping_mul(83492791));
                        let mut rng = FastRng::new(pix_hash);

                        let (jx, jy) = if hq && sample_idx > 0 {
                            let sx = (((px as u64 * 2654435761) ^ (py as u64 * 2246822519))
                                & 0xFFFF) as f64
                                / 65536.0;
                            let sy = (((px as u64 * 3266489917) ^ (py as u64 * 668265263))
                                & 0xFFFF) as f64
                                / 65536.0;
                            r2_sample(sample_idx, sx, sy)
                        } else {
                            (0.5, 0.5)
                        };

                        let u = (px as f64 + jx) / (w as f64);
                        let v = (py as f64 + jy) / (h as f64);
                        let sx = (2.0 * u - 1.0) * half_w;
                        let sy = (1.0 - 2.0 * v) * half_h;
                        let mut ro = eye;
                        let mut rd = (forward + right * sx + up * sy).normalized();

                        // Optional physical thin-lens macro Depth-of-Field bokeh
                        if dof_r > 0.05 && sample_idx > 0 {
                            let focal_pt = eye + rd * (focus_dist / rd.dot(forward).max(0.1));
                            let r_disk = dof_r * rng.next_f64().sqrt();
                            let theta = rng.next_f64() * std::f64::consts::TAU;
                            ro = eye + right * (r_disk * theta.cos()) + up * (r_disk * theta.sin());
                            rd = (focal_pt - ro).normalized();
                        }

                        let col = trace_cam_ray(
                            world,
                            ro,
                            rd,
                            world.ambient,
                            settings,
                            0,
                            max_bounces,
                            use_spectral,
                            use_rgb_disp,
                            None,
                            hq,
                            &mut rng,
                        );
                        let slot = &mut chunk[row_off + px];
                        if sample_idx == 0 {
                            *slot = [col.0 as f32, col.1 as f32, col.2 as f32];
                        } else {
                            slot[0] += col.0 as f32;
                            slot[1] += col.1 as f32;
                            slot[2] += col.2 as f32;
                        }
                    }
                }
            });
        }
    });
}

/// Tone-map an accumulated HDR buffer (`accum_hdr / samples`) with optional separable physical HDR optical bloom.
pub fn resolve_hdr_to_rgba(
    accum_hdr: &[[f32; 3]],
    width: u32,
    height: u32,
    samples: u32,
    settings: &Render3DSettings,
) -> Vec<u8> {
    let w = width.max(16) as usize;
    let h = height.max(16) as usize;
    let inv_s = 1.0 / (samples.max(1) as f32);
    let exp = settings.exposure.clamp(0.15, 5.0);
    let bloom = settings.bloom_strength.clamp(0.0, 1.5);

    let bloom_buf: Option<(usize, usize, Vec<[f32; 3]>)> = if bloom > 0.01 && w >= 64 && h >= 64 {
        // Half-res separable Gaussian HDR bloom on bright highlights & caustics (~1.5 ms!)
        let bw = (w / 2).max(16);
        let bh = (h / 2).max(16);
        let mut bright = vec![[0.0_f32; 3]; bw * bh];
        for by in 0..bh {
            let sy = (by * 2).min(h - 1);
            for bx in 0..bw {
                let sx = (bx * 2).min(w - 1);
                let p = accum_hdr[sy * w + sx];
                let r = p[0] * inv_s * exp;
                let g = p[1] * inv_s * exp;
                let b = p[2] * inv_s * exp;
                let lum = 0.2126 * r + 0.7152 * g + 0.0722 * b;
                let knee = ((lum - 0.72) / (lum + 0.55)).max(0.0);
                if knee > 0.0 {
                    bright[by * bw + bx] = [r * knee, g * knee, b * knee];
                }
            }
        }
        // 3 cascaded separable passes give a wide silky photographic bloom glow
        let b1 = blur_rgb_grid_3x3(&bright, bw, bh);
        let b2 = blur_rgb_grid_3x3(&b1, bw, bh);
        let b3 = blur_rgb_grid_3x3(&b2, bw, bh);
        Some((bw, bh, b3))
    } else {
        None
    };

    let mut out = vec![0u8; w * h * 4];
    for y in 0..h {
        let row = y * w;
        for x in 0..w {
            let p = accum_hdr[row + x];
            let mut r = (p[0] * inv_s * exp) as f64;
            let mut g = (p[1] * inv_s * exp) as f64;
            let mut b = (p[2] * inv_s * exp) as f64;
            if let Some((bw, bh, ref bbuf)) = bloom_buf {
                let bx = (x / 2).min(bw - 1);
                let by = (y / 2).min(bh - 1);
                let bp = bbuf[by * bw + bx];
                let bm = bloom as f64;
                r += bp[0] as f64 * bm;
                g += bp[1] as f64 * bm;
                b += bp[2] as f64 * bm;
            }
            let idx = (row + x) * 4;
            out[idx] = linear_to_srgb_u8(r);
            out[idx + 1] = linear_to_srgb_u8(g);
            out[idx + 2] = linear_to_srgb_u8(b);
            out[idx + 3] = 255;
        }
    }
    out
}

/// Convenience single-call RGBA renderer (`1 spp` for draft or `settings.target_spp` for HQ).
pub fn render_raytraced_rgba(
    world: &RaytraceWorld3D,
    cam: &Camera3D,
    settings: &Render3DSettings,
    width: u32,
    height: u32,
    hq: bool,
) -> Vec<u8> {
    let spp = if hq {
        settings.target_spp.clamp(1, 256)
    } else {
        1
    };
    let mut accum = vec![[0.0_f32; 3]; (width.max(16) as usize) * (height.max(16) as usize)];
    for s in 0..spp {
        accumulate_raytrace_pass(world, cam, settings, width, height, s, hq, &mut accum);
    }
    resolve_hdr_to_rgba(&accum, width, height, spp, settings)
}

/// Render a standalone high-quality 3D spectral path-traced PNG byte buffer (for GUI Export & CLI `--3d`).
pub fn render_scene_3d_png(
    scene: &Scene,
    trace3d: &TraceResult3D,
    cam: &Camera3D,
    settings: &Render3DSettings,
    width: u32,
    height: u32,
) -> Result<Vec<u8>, String> {
    let world = RaytraceWorld3D::build_with_settings(scene, trace3d, settings);
    let rgba = render_raytraced_rgba(&world, cam, settings, width, height, true);
    let img = RgbaImage::from_raw(width, height, rgba)
        .ok_or_else(|| "Failed to assemble 3D RGBA image".to_string())?;
    let mut out = Cursor::new(Vec::new());
    img.write_to(&mut out, ImageFormat::Png)
        .map_err(|e| format!("3D PNG encode error: {e}"))?;
    Ok(out.into_inner())
}

#[allow(clippy::too_many_arguments)]
fn trace_cam_ray(
    world: &RaytraceWorld3D,
    ro: Vec3,
    rd: Vec3,
    medium: Material,
    settings: &Render3DSettings,
    depth: u32,
    max_depth: u32,
    use_spectral: bool,
    use_rgb_disp: bool,
    mono_lambda_nm: Option<f64>,
    hq: bool,
    rng: &mut FastRng,
) -> Rgb {
    let show_table = settings.show_bench_table && settings.backdrop.has_table();
    let show_posts = show_table && !settings.backdrop.flush_on_table();
    let hit = world.intersect_scene(ro, rd, show_table, show_posts, settings.show_emitters);
    let t_max = hit.map(|h| h.t).unwrap_or(1400.0);

    // Volumetric 3D optical laser beam glow along [0, t_max] (visible directly, in mirrors, & inside glass!)
    let beam_glow = if settings.show_beams && depth <= 2 {
        eval_volumetric_beams(world, ro, rd, t_max, settings.beam_brightness as f64)
    } else {
        Rgb::ZERO
    };

    let Some(hit) = hit else {
        return sample_studio_env(rd, settings.backdrop).add(beam_glow);
    };

    // Subtle physical Beer-Lambert tint for rays traveling inside optical glass
    let medium_atten = if medium != world.ambient {
        let tint = glass_absorption(medium, settings.backdrop);
        Rgb(
            (-tint.0 * hit.t).exp(),
            (-tint.1 * hit.t).exp(),
            (-tint.2 * hit.t).exp(),
        )
    } else {
        Rgb::WHITE
    };

    let shaded = match hit.mat {
        CamMat::OpticalGlass {
            side_a,
            side_b,
            coating,
            bevel_highlight,
            ..
        } => {
            if depth >= max_depth {
                sample_studio_env(rd, settings.backdrop)
            } else {
                shade_glass(
                    world,
                    rd,
                    &hit,
                    side_a,
                    side_b,
                    coating,
                    bevel_highlight,
                    settings,
                    depth,
                    max_depth,
                    use_spectral,
                    use_rgb_disp,
                    mono_lambda_nm,
                    hq,
                    rng,
                )
            }
        }

        CamMat::MirrorFront { reflectivity, .. } => {
            let n = face_forward(hit.normal, rd);
            let r_dir = rd.reflect(n).normalized();
            let refl_col = if depth < max_depth {
                trace_cam_ray(
                    world,
                    hit.pos + r_dir * 1e-4,
                    r_dir,
                    medium,
                    settings,
                    depth + 1,
                    max_depth,
                    false,
                    false,
                    mono_lambda_nm,
                    hq,
                    rng,
                )
            } else {
                sample_studio_env(r_dir, settings.backdrop)
            };
            let fresnel = 0.86 + 0.14 * (1.0 - (-rd.dot(n)).clamp(0.0, 1.0)).powi(5);
            let mirror_tint = Rgb(0.95, 0.97, 1.0);
            let spec_hi = studio_specular(n, rd, 180.0, settings.backdrop).scale(0.55);
            refl_col
                .mul(mirror_tint)
                .scale(reflectivity.clamp(0.15, 0.99) * fresnel)
                .add(spec_hi)
        }

        CamMat::RimMetal { .. } => {
            let n = face_forward(hit.normal, rd);
            shade_anodized_metal(
                world,
                hit.pos,
                n,
                rd,
                Rgb(0.13, 0.16, 0.21),
                0.35,
                64.0,
                settings.backdrop,
                hq,
                rng,
            )
        }

        CamMat::BeamSplitter {
            reflectivity,
            edge_dist,
            ..
        } => {
            let n = face_forward(hit.normal, rd);
            let r_dir = rd.reflect(n).normalized();
            let refl = reflectivity.clamp(0.05, 0.95);
            let frame_mix = if edge_dist < 1.6 { 0.72 } else { 0.0 };
            let (c_r, c_t) = if depth < max_depth {
                (
                    trace_cam_ray(
                        world,
                        hit.pos + r_dir * 1e-4,
                        r_dir,
                        medium,
                        settings,
                        depth + 1,
                        max_depth,
                        false,
                        false,
                        mono_lambda_nm,
                        hq,
                        rng,
                    ),
                    trace_cam_ray(
                        world,
                        hit.pos + rd * 1e-4,
                        rd,
                        medium,
                        settings,
                        depth + 1,
                        max_depth,
                        false,
                        false,
                        mono_lambda_nm,
                        hq,
                        rng,
                    ),
                )
            } else {
                (
                    sample_studio_env(r_dir, settings.backdrop),
                    sample_studio_env(rd, settings.backdrop),
                )
            };
            let dichroic = Rgb(0.08, 0.30, 0.44).scale(0.22 + frame_mix);
            c_r.scale(refl * 0.88)
                .add(c_t.scale((1.0 - refl) * 0.92))
                .add(dichroic)
                .add(studio_specular(n, rd, 120.0, settings.backdrop).scale(0.45))
        }

        CamMat::DetectorFace {
            tex_idx,
            local_y,
            local_z,
            half_y,
            half_z,
            ..
        } => {
            let n = face_forward(hit.normal, rd);
            let edge = (half_y - local_y.abs()).min(half_z - local_z.abs());
            if edge < 1.4 {
                Rgb(0.14, 0.78, 0.56).scale(0.85)
            } else {
                let spot = world.detector_texs[tex_idx].sample(local_y, local_z);
                let cross = if local_y.abs() < 0.32 || local_z.abs() < 0.32 {
                    Rgb(0.05, 0.16, 0.13)
                } else {
                    Rgb::ZERO
                };
                let silicon = shade_anodized_metal(
                    world,
                    hit.pos,
                    n,
                    rd,
                    Rgb(0.020, 0.030, 0.036),
                    0.18,
                    36.0,
                    settings.backdrop,
                    hq,
                    rng,
                );
                silicon.add(cross).add(spot.scale(1.65))
            }
        }

        CamMat::ApertureBaffle { .. } => {
            let n = face_forward(hit.normal, rd);
            shade_anodized_metal(
                world,
                hit.pos,
                n,
                rd,
                Rgb(0.045, 0.052, 0.068),
                0.16,
                28.0,
                settings.backdrop,
                hq,
                rng,
            )
        }

        CamMat::GratingFace {
            local_y,
            disp_world,
            ..
        } => {
            let n = face_forward(hit.normal, rd);
            let trans = if depth < max_depth {
                trace_cam_ray(
                    world,
                    hit.pos + rd * 1e-4,
                    rd,
                    medium,
                    settings,
                    depth + 1,
                    max_depth,
                    false,
                    false,
                    mono_lambda_nm,
                    hq,
                    rng,
                )
            } else {
                sample_studio_env(rd, settings.backdrop)
            };
            let view_sin = rd.dot(disp_world).abs();
            let lam_irid = 430.0 + (view_sin * 260.0 + (local_y * 2.5).sin().abs() * 35.0);
            let irid = wavelength_to_linear_rgb(lam_irid.clamp(400.0, 690.0));
            let groove = 0.78 + 0.22 * (local_y * 3.8).sin().abs();
            trans
                .scale(0.58)
                .add(irid.scale(0.28 * groove))
                .add(studio_specular(n, rd, 90.0, settings.backdrop).scale(0.45))
        }

        CamMat::WaveplateFace {
            kind,
            axis_deg,
            local_y,
            local_z,
            ..
        } => {
            let n = face_forward(hit.normal, rd);
            let trans = if depth < max_depth {
                trace_cam_ray(
                    world,
                    hit.pos + rd * 1e-4,
                    rd,
                    medium,
                    settings,
                    depth + 1,
                    max_depth,
                    false,
                    false,
                    mono_lambda_nm,
                    hq,
                    rng,
                )
            } else {
                sample_studio_env(rd, settings.backdrop)
            };
            let (s, c) = axis_deg.to_radians().sin_cos();
            let perp = (-local_y * s + local_z * c).abs();
            let line = if (perp * 0.45).fract() < 0.09 {
                0.28
            } else {
                0.0
            };
            let tint = match kind {
                PolarizerKind::LinearPolarizer => Rgb(0.85, 0.62, 0.14),
                PolarizerKind::QuarterWavePlate => Rgb(0.56, 0.36, 0.92),
                PolarizerKind::HalfWavePlate => Rgb(0.84, 0.36, 0.68),
            };
            trans
                .scale(0.72)
                .add(tint.scale(0.18 + line))
                .add(studio_specular(n, rd, 110.0, settings.backdrop).scale(0.40))
        }

        CamMat::SourceBody { .. } => {
            let n = face_forward(hit.normal, rd);
            shade_anodized_metal(
                world,
                hit.pos,
                n,
                rd,
                Rgb(0.08, 0.10, 0.14),
                0.45,
                72.0,
                settings.backdrop,
                hq,
                rng,
            )
        }

        CamMat::SourceLens { color, .. } => color.scale(2.1),

        CamMat::PostMetal => {
            let n = face_forward(hit.normal, rd);
            shade_anodized_metal(
                world,
                hit.pos,
                n,
                rd,
                Rgb(0.20, 0.24, 0.30),
                0.55,
                84.0,
                settings.backdrop,
                hq,
                rng,
            )
        }

        CamMat::BenchTable => shade_table_surface(
            world,
            &hit,
            rd,
            medium,
            settings,
            depth,
            max_depth,
            mono_lambda_nm,
            hq,
            rng,
        ),
    };

    shaded.mul(medium_atten).add(beam_glow)
}

#[allow(clippy::too_many_arguments)]
fn shade_glass(
    world: &RaytraceWorld3D,
    rd: Vec3,
    hit: &CamHit,
    side_a: Material,
    side_b: Material,
    coating: Coating,
    bevel_highlight: f64,
    settings: &Render3DSettings,
    depth: u32,
    max_depth: u32,
    use_spectral: bool,
    use_rgb_disp: bool,
    mono_lambda_nm: Option<f64>,
    hq: bool,
    rng: &mut FastRng,
) -> Rgb {
    let entering_a = rd.dot(hit.normal) < 0.0;
    let (mat_in, mat_out, n_face) = if entering_a {
        (side_b, side_a, hit.normal)
    } else {
        (side_a, side_b, -hit.normal)
    };

    // Continuous 390-700 nm Hero-Wavelength Spectral Path Tracing on primary glass hit!
    if use_spectral && mono_lambda_nm.is_none() && depth == 0 {
        // 5 stratified continuous spectral bands in HQ (3 in draft) -> silky-smooth dispersion inside crystal glass!
        let n_bands = if hq { 5 } else { 3 };
        let inv_n = 1.0 / n_bands as f64;
        let span = 300.0 * inv_n;
        let mut acc = Rgb::ZERO;
        for bi in 0..n_bands {
            let lo = 395.0 + bi as f64 * span;
            let lam = lo + rng.next_f64() * span;
            let w_spec = Rgb::from_arr(spectral_cie_rgb(lam)).scale(inv_n);
            let c = shade_glass_single_lambda(
                world,
                rd,
                hit,
                mat_in,
                mat_out,
                n_face,
                coating,
                bevel_highlight,
                settings,
                depth,
                max_depth,
                lam,
                hq,
                rng,
            );
            acc = acc.add(c.mul(w_spec));
        }
        return acc;
    }

    // Legacy discrete 3-channel F-e-C RGB dispersion mode
    if use_rgb_disp && mono_lambda_nm.is_none() && depth == 0 {
        let mut out = [0.0_f64; 3];
        let lambdas = [LAMBDA_C, LAMBDA_E, LAMBDA_F];
        for (ch, &lam) in lambdas.iter().enumerate() {
            let c = shade_glass_single_lambda(
                world,
                rd,
                hit,
                mat_in,
                mat_out,
                n_face,
                coating,
                bevel_highlight,
                settings,
                depth,
                max_depth,
                lam,
                hq,
                rng,
            );
            out[ch] = match ch {
                0 => c.0,
                1 => c.1,
                _ => c.2,
            };
        }
        return Rgb(out[0], out[1], out[2]);
    }

    let lam = mono_lambda_nm.unwrap_or(LAMBDA_D);
    shade_glass_single_lambda(
        world,
        rd,
        hit,
        mat_in,
        mat_out,
        n_face,
        coating,
        bevel_highlight,
        settings,
        depth,
        max_depth,
        lam,
        hq,
        rng,
    )
}

#[allow(clippy::too_many_arguments)]
fn shade_glass_single_lambda(
    world: &RaytraceWorld3D,
    rd: Vec3,
    hit: &CamHit,
    mat_in: Material,
    mat_out: Material,
    n_face: Vec3,
    coating: Coating,
    bevel_highlight: f64,
    settings: &Render3DSettings,
    depth: u32,
    max_depth: u32,
    lambda_nm: f64,
    hq: bool,
    rng: &mut FastRng,
) -> Rgb {
    let n1 = mat_in.refractive_index(lambda_nm);
    let n2 = mat_out.refractive_index(lambda_nm);
    let cos_i = (-rd.dot(n_face)).clamp(0.0, 1.0);
    let (rs, rp, cos_t_opt, _) = fresnel_full(n1, n2, cos_i);
    let r_dir = rd.reflect(n_face).normalized();
    let bevel_spec = if bevel_highlight > 0.0 {
        let base_s = studio_specular(n_face, rd, 90.0, settings.backdrop);
        let rim = if settings.backdrop == StudioBackdrop::BrightStudio {
            // Crisp ground-glass chamfer glint with subtle dark specular edge contrast
            Rgb(0.55, 0.58, 0.62)
        } else {
            Rgb(0.45, 0.62, 0.78)
        };
        base_s.add(rim).scale(bevel_highlight * 0.45)
    } else {
        Rgb::ZERO
    };

    let Some(cos_t) = cos_t_opt else {
        // Real Total Internal Reflection inside solid crystal glass (mirrors floor caustics & studio light!)
        let tir_col = trace_cam_ray(
            world,
            hit.pos + r_dir * 1e-4,
            r_dir,
            mat_in,
            settings,
            depth + 1,
            max_depth,
            false,
            false,
            Some(lambda_nm),
            hq,
            rng,
        );
        return tir_col.mul(Rgb(0.97, 0.985, 1.0)).add(bevel_spec);
    };

    let fresnel_r = (0.5 * (rs + rp)).clamp(0.02, 0.98);
    let vis_r = match coating {
        Coating::Uncoated => fresnel_r.max(0.045),
        Coating::IdealAR | Coating::ResidualAR { .. } => (fresnel_r * 0.55).max(0.04),
    };
    let eta = n1 / n2;
    let t_dir = (rd * eta + n_face * (eta * cos_i - cos_t)).normalized();

    // Split reflection + refraction deterministically up to depth <= 4 (eliminates 100% of colored
    // Fresnel speckle noise inside crystal prisms!), importance-sampling only very deep bounces >= 5.
    let base_col = if depth <= 4 || !hq {
        let refr_col = if (1.0 - vis_r) > 0.012 {
            trace_cam_ray(
                world,
                hit.pos + t_dir * 1e-4,
                t_dir,
                mat_out,
                settings,
                depth + 1,
                max_depth,
                false,
                false,
                Some(lambda_nm),
                hq,
                rng,
            )
        } else {
            Rgb::ZERO
        };
        let refl_col = if depth + 1 < max_depth && (depth <= 2 || vis_r > 0.035) {
            trace_cam_ray(
                world,
                hit.pos + r_dir * 1e-4,
                r_dir,
                mat_in,
                settings,
                depth + 1,
                max_depth,
                false,
                false,
                Some(lambda_nm),
                hq,
                rng,
            )
        } else {
            sample_studio_env(r_dir, settings.backdrop)
        };
        refr_col.scale(1.0 - vis_r).add(refl_col.scale(vis_r))
    } else if rng.next_f64() < vis_r {
        trace_cam_ray(
            world,
            hit.pos + r_dir * 1e-4,
            r_dir,
            mat_in,
            settings,
            depth + 1,
            max_depth,
            false,
            false,
            Some(lambda_nm),
            hq,
            rng,
        )
    } else {
        trace_cam_ray(
            world,
            hit.pos + t_dir * 1e-4,
            t_dir,
            mat_out,
            settings,
            depth + 1,
            max_depth,
            false,
            false,
            Some(lambda_nm),
            hq,
            rng,
        )
    };

    let ar_tint = match coating {
        Coating::IdealAR => Rgb(0.04, 0.20, 0.22).scale((1.0 - cos_i).powi(3) * 0.35),
        Coating::ResidualAR { .. } => Rgb(0.12, 0.10, 0.24).scale((1.0 - cos_i).powi(3) * 0.32),
        Coating::Uncoated => Rgb::ZERO,
    };
    let rim_glow = if settings.backdrop == StudioBackdrop::BrightStudio {
        Rgb::ZERO
    } else {
        glass_edge_tint(mat_out, mat_in).scale((1.0 - cos_i).powi(3) * 0.32)
    };
    let spec = studio_specular(n_face, rd, 260.0, settings.backdrop).scale(0.45);
    base_col
        .add(rim_glow)
        .add(ar_tint)
        .add(spec)
        .add(bevel_spec)
}

#[allow(clippy::too_many_arguments)]
fn shade_table_surface(
    world: &RaytraceWorld3D,
    hit: &CamHit,
    rd: Vec3,
    medium: Material,
    settings: &Render3DSettings,
    depth: u32,
    max_depth: u32,
    mono_lambda_nm: Option<f64>,
    hq: bool,
    rng: &mut FastRng,
) -> Rgb {
    let p = hit.pos;
    let n = Vec3::Z;

    // Sample real continuous-spectrum photon-mapped caustics at EVERY recursion depth
    // (so rainbow caustics on the floor ALSO reflect & refract up inside the glass prism!)
    let photon_caustic = if settings.caustics_enabled {
        world.caustic_map.sample(p.x, p.y)
    } else {
        Rgb::ZERO
    };

    match settings.backdrop {
        StudioBackdrop::BrightStudio => {
            // High-key matte photographic studio paper sweep + dramatic velvet-black gobo split shadow!
            let base = Rgb(0.86, 0.87, 0.89);

            // Crisp studio spotlight shadow aligned with the primary optical collimator
            let mut key_dir = world.studio_key_dir;
            if hq {
                let jx = (rng.next_f64() - 0.5) * 0.020;
                let jy = (rng.next_f64() - 0.5) * 0.020;
                key_dir = (key_dir + Vec3::new(jx, jy, 0.0)).normalized();
            }
            let obj_shadow = match world.intersect_scene(
                p + n * 0.08,
                key_dir,
                false,
                false,
                settings.show_emitters,
            ) {
                Some(sh_hit) => match sh_hit.mat {
                    // Crystal glass casts a deep crisp charcoal outline with subtle refractive sheen
                    CamMat::OpticalGlass { .. } => {
                        let ndl = sh_hit.normal.dot(key_dir).abs().clamp(0.0, 1.0);
                        0.008 + 0.042 * ndl.powi(4)
                    }
                    _ => 0.012,
                },
                None => 1.0,
            };

            // Studio dramatic diagonal gobo barn-door shadow divider (matches reference photography!)
            let gobo_vis = if settings.gobo_shadow {
                let signed_d = (p.x - world.gobo_anchor.x) * world.gobo_normal.x
                    + (p.y - world.gobo_anchor.y) * world.gobo_normal.y;
                // Crisp dramatic studio penumbra (~8 mm wide) slicing cleanly past the prism base
                let t = ((signed_d + 3.5) / 8.0).clamp(0.0, 1.0);
                let smooth = t * t * (3.0 - 2.0 * t);
                1.0 - smooth * 0.996
            } else {
                1.0
            };

            // Deep velvet-black shadow half (0.003 floor ambient) so rainbow caustics BLAZE!
            let lit = 0.003 + 0.98 * obj_shadow * gobo_vis;
            let diffuse = base.scale(lit);

            // Subtle matte paper sheen only on the illuminated half
            let cos_v = (-rd.dot(n)).clamp(0.0, 1.0);
            let paper_refl = if depth == 0 && max_depth >= 2 && cos_v < 0.52 && gobo_vis > 0.1 {
                let r_dir = rd.reflect(n).normalized();
                let f_r = 0.012 + 0.055 * (1.0 - cos_v).powi(4);
                trace_cam_ray(
                    world,
                    p + n * 0.06,
                    r_dir,
                    medium,
                    settings,
                    depth + 1,
                    max_depth.min(2),
                    false,
                    false,
                    mono_lambda_nm,
                    false,
                    rng,
                )
                .scale(f_r * gobo_vis)
            } else {
                Rgb::ZERO
            };

            diffuse.add(paper_refl).add(photon_caustic.scale(1.65))
        }

        StudioBackdrop::Darkroom => {
            // Velvet matte obsidian darkroom slate table for ultra-high-contrast spectral caustics
            let base = Rgb(0.018, 0.022, 0.030);
            let mut key_dir = Vec3::new(-0.28, 0.24, 0.93).normalized();
            if hq {
                key_dir = (key_dir
                    + Vec3::new(
                        (rng.next_f64() - 0.5) * 0.12,
                        (rng.next_f64() - 0.5) * 0.12,
                        0.0,
                    ))
                .normalized();
            }
            let sh = if world
                .intersect_scene(p + n * 0.08, key_dir, false, false, settings.show_emitters)
                .is_some()
            {
                0.28
            } else {
                1.0
            };
            let cos_v = (-rd.dot(n)).clamp(0.0, 1.0);
            let refl = if depth == 0 && max_depth >= 2 {
                let r_dir = rd.reflect(n).normalized();
                let f_r = 0.04 + 0.22 * (1.0 - cos_v).powi(3);
                trace_cam_ray(
                    world,
                    p + n * 0.06,
                    r_dir,
                    medium,
                    settings,
                    depth + 1,
                    max_depth.min(2),
                    false,
                    false,
                    mono_lambda_nm,
                    false,
                    rng,
                )
                .scale(f_r)
            } else {
                Rgb::ZERO
            };
            let beam_glow = table_beam_bounce(world, p, settings);
            base.scale(0.35 + 0.85 * sh)
                .add(refl)
                .add(beam_glow)
                .add(photon_caustic.scale(1.40))
        }

        StudioBackdrop::Breadboard | StudioBackdrop::Void => {
            let edge_x = (p.x - world.table_min_x).min(world.table_max_x - p.x);
            let edge_y = (p.y - world.table_min_y).min(world.table_max_y - p.y);
            let edge = edge_x.min(edge_y);

            let pitch = 25.0;
            let gx = ((p.x / pitch).rem_euclid(1.0) - 0.5) * pitch;
            let gy = ((p.y / pitch).rem_euclid(1.0) - 0.5) * pitch;
            let hole_r = gx.hypot(gy);

            let mut base = Rgb(0.026, 0.034, 0.048);
            if edge < 2.2 {
                base = Rgb(0.09, 0.14, 0.20);
            } else if hole_r < 2.2 {
                base = Rgb(0.005, 0.007, 0.011);
            } else if hole_r < 3.0 {
                base = Rgb(0.070, 0.088, 0.115);
            } else if gx.abs() < 0.25 || gy.abs() < 0.25 {
                base = Rgb(0.036, 0.048, 0.068);
            }
            if p.y.abs() < 0.45 && hole_r >= 2.2 {
                base = base.add(Rgb(0.02, 0.08, 0.14));
            }

            let mut key_dir = Vec3::new(-0.22, -0.32, 0.92).normalized();
            if hq {
                key_dir = (key_dir
                    + Vec3::new(
                        (rng.next_f64() - 0.5) * 0.09,
                        (rng.next_f64() - 0.5) * 0.09,
                        0.0,
                    ))
                .normalized();
            }
            let in_shadow = world
                .intersect_scene(p + n * 0.05, key_dir, false, true, settings.show_emitters)
                .is_some();
            let light_mul = if in_shadow { 0.34 } else { 1.0 };

            let caustic_glow = table_beam_bounce(world, p, settings);
            let cos_v = (-rd.dot(n)).clamp(0.0, 1.0);
            let table_refl = if depth == 0 && max_depth >= 2 && hole_r >= 2.2 {
                let r_dir = rd.reflect(n).normalized();
                let f_r = 0.04 + 0.22 * (1.0 - cos_v).powi(3);
                trace_cam_ray(
                    world,
                    p + n * 0.05,
                    r_dir,
                    medium,
                    settings,
                    depth + 1,
                    max_depth.min(2),
                    false,
                    false,
                    mono_lambda_nm,
                    false,
                    rng,
                )
                .scale(f_r)
            } else {
                Rgb::ZERO
            };

            let diff = base.scale(0.38 + 0.85 * light_mul * key_dir.z);
            let spec = studio_specular(n, rd, 32.0, settings.backdrop).scale(0.18 * light_mul);
            diff.add(spec)
                .add(table_refl)
                .add(caustic_glow)
                .add(photon_caustic.scale(0.85))
        }
    }
}

fn table_beam_bounce(world: &RaytraceWorld3D, p: Vec3, settings: &Render3DSettings) -> Rgb {
    let mut caustic_glow = Rgb::ZERO;
    if settings.show_beams {
        let glow_r = 44.0_f64;
        let glow_r_sq = glow_r * glow_r;
        for b in &world.beams {
            if p.x < b.aabb_min.x - glow_r
                || p.x > b.aabb_max.x + glow_r
                || p.y < b.aabb_min.y - glow_r
                || p.y > b.aabb_max.y + glow_r
            {
                continue;
            }
            let s = ((p - b.start).dot(b.dir)).clamp(0.0, b.len);
            let q = b.start + b.dir * s;
            let d2 = (p - q).norm_sq();
            if d2 >= glow_r_sq {
                continue;
            }
            let win = (1.0 - d2 / glow_r_sq).powi(2);
            let g = b.intensity * win * 14.0 / (d2 + 160.0);
            if g > 1e-4 {
                caustic_glow = caustic_glow.add(b.color.scale(g));
            }
        }
    }
    caustic_glow
}

#[allow(clippy::too_many_arguments)]
fn shade_anodized_metal(
    world: &RaytraceWorld3D,
    pos: Vec3,
    n: Vec3,
    rd: Vec3,
    albedo: Rgb,
    spec_strength: f64,
    shininess: f64,
    backdrop: StudioBackdrop,
    hq: bool,
    rng: &mut FastRng,
) -> Rgb {
    let mut key_dir = Vec3::new(-0.22, -0.32, 0.92).normalized();
    if hq {
        key_dir = (key_dir
            + Vec3::new(
                (rng.next_f64() - 0.5) * 0.08,
                (rng.next_f64() - 0.5) * 0.08,
                0.0,
            ))
        .normalized();
    }
    let fill_dir = Vec3::new(0.60, 0.45, 0.65).normalized();
    let ndl1 = n.dot(key_dir).max(0.0);
    let ndl2 = n.dot(fill_dir).max(0.0);
    let shadow = if ndl1 > 0.05
        && world
            .intersect_scene(pos + n * 0.05, key_dir, false, false, false)
            .is_some()
    {
        0.45
    } else {
        1.0
    };
    let diffuse = albedo.scale(0.28 + 0.95 * ndl1 * shadow + 0.35 * ndl2);
    let spec = studio_specular(n, rd, shininess, backdrop).scale(spec_strength * shadow);
    diffuse.add(spec)
}

fn studio_specular(n: Vec3, rd: Vec3, shininess: f64, backdrop: StudioBackdrop) -> Rgb {
    let v = -rd;
    let key_dir = match backdrop {
        StudioBackdrop::BrightStudio => Vec3::new(-0.36, 0.28, 0.89).normalized(),
        _ => Vec3::new(-0.22, -0.32, 0.92).normalized(),
    };
    let rim_dir = Vec3::new(0.55, 0.50, 0.66).normalized();
    let h1 = (key_dir + v).normalized();
    let h2 = (rim_dir + v).normalized();
    let s1 = n.dot(h1).max(0.0).powf(shininess);
    let s2 = n.dot(h2).max(0.0).powf(shininess * 0.7);
    match backdrop {
        StudioBackdrop::BrightStudio => Rgb(1.0, 1.0, 1.0)
            .scale(s1 * 1.2)
            .add(Rgb(0.82, 0.86, 0.92).scale(s2 * 0.5)),
        _ => Rgb(0.95, 0.98, 1.0)
            .scale(s1)
            .add(Rgb(0.45, 0.78, 1.0).scale(s2 * 0.5)),
    }
}

fn sample_studio_env(rd: Vec3, backdrop: StudioBackdrop) -> Rgb {
    match backdrop {
        StudioBackdrop::BrightStudio => {
            // High-contrast studio glassware photography cyclorama: sleek silvery-grey overhead
            // ceiling + flanking black negative-fill studio flags + crisp asymmetric key softbox
            // so both vertical facets and the top triangle gleam with authentic Leica macro contrast!
            let up = rd.z.clamp(-1.0, 1.0);
            let mut col = if up >= 0.0 {
                Rgb(0.54, 0.56, 0.60).lerp(Rgb(0.16, 0.18, 0.22), up.powf(0.58))
            } else {
                Rgb(0.38, 0.40, 0.44).lerp(Rgb(0.025, 0.030, 0.038), (-up).powf(0.55))
            };
            // Flanking velvet-black negative-fill studio cards (defines crisp crystal bevels!)
            if rd.x > 0.20 && rd.z > -0.25 && rd.z < 0.62 {
                let fx = ((rd.x - 0.20) * 3.2).clamp(0.0, 1.0);
                let fz = ((0.62 - rd.z) * 3.2).min((rd.z + 0.25) * 4.0).clamp(0.0, 1.0);
                col = col.lerp(Rgb(0.012, 0.015, 0.020), fx * fz * 0.94);
            }
            if rd.x < -0.26 && rd.y > -0.35 && rd.z > -0.20 && rd.z < 0.62 {
                let fx = ((-rd.x - 0.26) * 3.0).clamp(0.0, 1.0);
                let fz = ((0.62 - rd.z) * 3.2).min((rd.z + 0.20) * 4.0).clamp(0.0, 1.0);
                col = col.lerp(Rgb(0.03, 0.035, 0.044), fx * fz * 0.90);
            }
            // Crisp overhead studio softbox shifted left-overhead (gives top triangle silver gradient!)
            if rd.z > 0.35 {
                let px = rd.x / rd.z;
                let py = rd.y / rd.z;
                if (-1.45..=-0.18).contains(&px) && (-0.55..=0.85).contains(&py) {
                    let ex = ((px + 1.45).min(-0.18 - px) * 3.5).clamp(0.0, 1.0);
                    let ey = ((py + 0.55).min(0.85 - py) * 3.5).clamp(0.0, 1.0);
                    col = col.add(Rgb(1.25, 1.28, 1.32).scale(ex * ey));
                }
                // Secondary crisp silver rim kicker strip on far right
                if (0.85..=1.55).contains(&px) && (-0.8..=0.8).contains(&py) {
                    let ex = ((px - 0.85).min(1.55 - px) * 4.0).clamp(0.0, 1.0);
                    let ey = ((py + 0.8).min(0.8 - py) * 3.0).clamp(0.0, 1.0);
                    col = col.add(Rgb(0.88, 0.92, 0.98).scale(ex * ey * 0.85));
                }
            }
            col
        }
        _ => {
            let up = rd.z.clamp(-1.0, 1.0);
            let base = if up >= 0.0 {
                Rgb(0.018, 0.026, 0.044).lerp(Rgb(0.008, 0.012, 0.022), up.powf(0.6))
            } else {
                Rgb(0.016, 0.022, 0.036).lerp(Rgb(0.006, 0.009, 0.016), (-up).powf(0.6))
            };
            let mut light = Rgb::ZERO;
            if rd.z > 0.35 {
                let px = rd.x / rd.z;
                let py = rd.y / rd.z;
                if (-1.1..=0.55).contains(&px) && (-0.75..=0.15).contains(&py) {
                    let ex = ((px + 1.1).min(0.55 - px) * 3.5).clamp(0.0, 1.0);
                    let ey = ((py + 0.75).min(0.15 - py) * 3.5).clamp(0.0, 1.0);
                    light = light.add(Rgb(0.85, 0.93, 1.0).scale(ex * ey * 0.95));
                }
                if (0.75..=1.55).contains(&px) && (0.25..=1.05).contains(&py) {
                    let ex = ((px - 0.75).min(1.55 - px) * 3.5).clamp(0.0, 1.0);
                    let ey = ((py - 0.25).min(1.05 - py) * 3.5).clamp(0.0, 1.0);
                    light = light.add(Rgb(0.28, 0.72, 1.0).scale(ex * ey * 0.70));
                }
            }
            base.add(light)
        }
    }
}

fn glass_absorption(mat: Material, backdrop: StudioBackdrop) -> Rgb {
    if backdrop == StudioBackdrop::BrightStudio {
        // Water-white optical laboratory crystal glass (negligible color cast!)
        return Rgb(0.0005, 0.0004, 0.0003);
    }
    match mat {
        Material::NBk7 => Rgb(0.0038, 0.0014, 0.0008),
        Material::NF2 => Rgb(0.0045, 0.0022, 0.0010),
        Material::NSf11 => Rgb(0.0045, 0.0024, 0.0010),
        Material::NLak9 => Rgb(0.0032, 0.0018, 0.0012),
        Material::FusedSilica | Material::CaF2 => Rgb(0.0015, 0.0010, 0.0008),
        Material::Diamond => Rgb(0.0010, 0.0008, 0.0005),
        Material::Water => Rgb(0.0060, 0.0018, 0.0008),
        _ => Rgb(0.0030, 0.0015, 0.0010),
    }
}

fn glass_edge_tint(mat_out: Material, mat_in: Material) -> Rgb {
    let m = if matches!(mat_out, Material::Vacuum | Material::Air) {
        mat_in
    } else {
        mat_out
    };
    match m {
        Material::NSf11 | Material::NF2 => Rgb(0.32, 0.62, 1.0),
        Material::Diamond => Rgb(0.75, 0.90, 1.0),
        Material::NLak9 => Rgb(0.42, 0.78, 0.98),
        _ => Rgb(0.25, 0.76, 0.98),
    }
}

#[inline]
fn face_forward(n: Vec3, rd: Vec3) -> Vec3 {
    if rd.dot(n) < 0.0 {
        n
    } else {
        -n
    }
}

/// Analytical ray-to-3D-segment closest approach volumetric laser glow along ray `ro + t*rd`, `t in [0, t_max]`.
fn eval_volumetric_beams(
    world: &RaytraceWorld3D,
    ro: Vec3,
    rd: Vec3,
    t_max: f64,
    brightness: f64,
) -> Rgb {
    if world.beams.is_empty() || brightness <= 1e-4 {
        return Rgb::ZERO;
    }
    if !ray_hits_aabb(ro, rd, world.beams_aabb_min, world.beams_aabb_max, t_max) {
        return Rgb::ZERO;
    }

    let mut acc = Rgb::ZERO;
    for b in &world.beams {
        if !ray_hits_aabb(ro, rd, b.aabb_min, b.aabb_max, t_max) {
            continue;
        }
        let w0 = ro - b.start;
        let dot_d = rd.dot(b.dir);
        let d_ro = w0.dot(rd);
        let d_bd = w0.dot(b.dir);
        let denom = 1.0 - dot_d * dot_d;

        let (mut t, mut s) = if denom > 1e-7 {
            let inv = 1.0 / denom;
            ((dot_d * d_bd - d_ro) * inv, (d_bd - dot_d * d_ro) * inv)
        } else {
            (0.0, d_bd)
        };

        if s < 0.0 {
            s = 0.0;
            t = (-d_ro).clamp(0.0, t_max);
        } else if s > b.len {
            s = b.len;
            t = ((b.dir * b.len - w0).dot(rd)).clamp(0.0, t_max);
        } else if t < 0.0 {
            t = 0.0;
            s = d_bd.clamp(0.0, b.len);
        } else if t > t_max {
            t = t_max;
            s = ((w0 + rd * t_max).dot(b.dir)).clamp(0.0, b.len);
        }

        let diff = (ro + rd * t) - (b.start + b.dir * s);
        let d2 = diff.norm_sq();
        let cutoff = b.halo_r_sq * 10.5;
        if d2 >= cutoff {
            continue;
        }

        let core = (-d2 / b.core_r_sq).exp();
        let win = (1.0 - d2 / cutoff).powi(2);
        let halo_denom = 1.0 + d2 / b.halo_r_sq;
        let halo = 0.28 * win / (halo_denom * halo_denom);
        let k = b.intensity * brightness;
        let c = b
            .color
            .scale((core + halo) * k)
            .add(Rgb::WHITE.scale(core * core * k * 0.22));
        acc = acc.add(c);
    }
    acc
}

#[inline]
fn ray_hits_aabb(ro: Vec3, rd: Vec3, bmin: Vec3, bmax: Vec3, t_max: f64) -> bool {
    let mut tmin = 0.0_f64;
    let mut tmax = t_max;
    let axes = [
        (ro.x, rd.x, bmin.x, bmax.x),
        (ro.y, rd.y, bmin.y, bmax.y),
        (ro.z, rd.z, bmin.z, bmax.z),
    ];
    for (o, d, lo, hi) in axes {
        if d.abs() < 1e-12 {
            if o < lo || o > hi {
                return false;
            }
        } else {
            let inv = 1.0 / d;
            let mut t1 = (lo - o) * inv;
            let mut t2 = (hi - o) * inv;
            if t1 > t2 {
                std::mem::swap(&mut t1, &mut t2);
            }
            tmin = tmin.max(t1);
            tmax = tmax.min(t2);
            if tmin > tmax {
                return false;
            }
        }
    }
    true
}

#[inline]
fn ray_hits_sphere(ro: Vec3, rd: Vec3, center: Vec3, radius_sq: f64, best_t: f64) -> bool {
    let oc = center - ro;
    let proj = oc.dot(rd);
    if proj < 0.0 && oc.norm_sq() > radius_sq {
        return false;
    }
    let d2 = oc.norm_sq() - proj * proj;
    if d2 > radius_sq {
        return false;
    }
    let thc = (radius_sq - d2).sqrt();
    (proj - thc) < best_t
}

impl RaytraceWorld3D {
    fn intersect_scene(
        &self,
        ro: Vec3,
        rd: Vec3,
        include_table: bool,
        include_posts: bool,
        include_emitters: bool,
    ) -> Option<CamHit> {
        let mut best: Option<CamHit> = None;
        let mut best_t = f64::INFINITY;

        // 1. Optical Elements (exact analytical 3D surfaces!)
        for el in &self.elements {
            if !ray_hits_sphere(ro, rd, el.bound_center, el.bound_radius_sq, best_t) {
                continue;
            }
            if let Some(hit) = intersect_render_element(ro, rd, el, self.ambient) {
                if hit.t < best_t {
                    best_t = hit.t;
                    best = Some(hit);
                }
            }
        }

        // 2. Emitter Housings
        if include_emitters {
            for src in &self.sources {
                if !ray_hits_sphere(ro, rd, src.bound_center, src.bound_radius_sq, best_t) {
                    continue;
                }
                if let Some(hit) = intersect_render_source(ro, rd, src) {
                    if hit.t < best_t {
                        best_t = hit.t;
                        best = Some(hit);
                    }
                }
            }
        }

        // 3. Brushed-Steel Vertical Optical Posts & Pedestal Flanges
        if include_posts {
            for el in &self.elements {
                if let Some((t, pos, n)) = intersect_vertical_post(
                    ro,
                    rd,
                    el.post_xy.0,
                    el.post_xy.1,
                    el.post_bottom_z,
                    el.post_top_z,
                    2.6,
                    best_t,
                ) {
                    best_t = t;
                    best = Some(CamHit {
                        t,
                        pos,
                        normal: n,
                        mat: CamMat::PostMetal,
                    });
                }
            }
            if include_emitters {
                for src in &self.sources {
                    if let Some((t, pos, n)) = intersect_vertical_post(
                        ro,
                        rd,
                        src.post_xy.0,
                        src.post_xy.1,
                        self.table_z,
                        src.post_top_z,
                        2.4,
                        best_t,
                    ) {
                        best_t = t;
                        best = Some(CamHit {
                            t,
                            pos,
                            normal: n,
                            mat: CamMat::PostMetal,
                        });
                    }
                }
            }
        }

        // 4. Studio Tabletop / Optical Breadboard Plane
        if include_table && rd.z.abs() > 1e-10 {
            let t = (self.table_z - ro.z) / rd.z;
            if t > EPS_T && t < best_t {
                let p = ro + rd * t;
                let on_table = if self.infinite_table {
                    p.x.abs() <= 4000.0 && p.y.abs() <= 4000.0
                } else {
                    p.x >= self.table_min_x
                        && p.x <= self.table_max_x
                        && p.y >= self.table_min_y
                        && p.y <= self.table_max_y
                };
                if on_table {
                    best = Some(CamHit {
                        t,
                        pos: p,
                        normal: Vec3::Z,
                        mat: CamMat::BenchTable,
                    });
                }
            }
        }

        best
    }
}

#[allow(clippy::too_many_arguments)]
fn intersect_vertical_post(
    ro: Vec3,
    rd: Vec3,
    cx: f64,
    cy: f64,
    z0: f64,
    z1: f64,
    r_post: f64,
    best_t: f64,
) -> Option<(f64, Vec3, Vec3)> {
    if z1 <= z0 + 0.5 {
        return None;
    }
    let ox = ro.x - cx;
    let oy = ro.y - cy;
    let a = rd.x * rd.x + rd.y * rd.y;
    let mut res: Option<(f64, Vec3, Vec3)> = None;
    let mut cur_t = best_t;

    if a > 1e-12 {
        let b = 2.0 * (ox * rd.x + oy * rd.y);
        let c = ox * ox + oy * oy - r_post * r_post;
        let disc = b * b - 4.0 * a * c;
        if disc >= 0.0 {
            let t = (-b - disc.sqrt()) / (2.0 * a);
            if t > EPS_T && t < cur_t {
                let p = ro + rd * t;
                if p.z >= z0 && p.z <= z1 {
                    let n = Vec3::new(p.x - cx, p.y - cy, 0.0).normalized();
                    cur_t = t;
                    res = Some((t, p, n));
                }
            }
        }
        let r_base = 7.5;
        let c_base = ox * ox + oy * oy - r_base * r_base;
        let disc_b = b * b - 4.0 * a * c_base;
        if disc_b >= 0.0 {
            let t = (-b - disc_b.sqrt()) / (2.0 * a);
            if t > EPS_T && t < cur_t {
                let p = ro + rd * t;
                if p.z >= z0 && p.z <= z0 + 3.2 {
                    let n = Vec3::new(p.x - cx, p.y - cy, 0.0).normalized();
                    cur_t = t;
                    res = Some((t, p, n));
                }
            }
        }
    }
    if rd.z.abs() > 1e-10 {
        let z_cap = z0 + 3.2;
        let t = (z_cap - ro.z) / rd.z;
        if t > EPS_T && t < cur_t {
            let p = ro + rd * t;
            let dx = p.x - cx;
            let dy = p.y - cy;
            if dx * dx + dy * dy <= 7.5 * 7.5 {
                res = Some((t, p, Vec3::Z));
            }
        }
    }
    res
}

fn intersect_render_source(ro: Vec3, rd: Vec3, src: &RenderSource) -> Option<CamHit> {
    let lo = src.frame.world_to_local(ro);
    let ld = src.frame.dir_world_to_local(rd);
    let mut best: Option<(f64, Vec3, Vec3, CamMat)> = None;

    let mut consider = |t: f64, pt: Vec3, n: Vec3, mat: CamMat| {
        if best.is_none_or(|b| t < b.0) {
            best = Some((t, pt, n, mat));
        }
    };

    let x_back = -src.length;
    let x_front = -0.6;
    if let Some((t, pt, n)) = intersect_cylinder_rim_3d(lo, ld, x_back, x_front, src.radius) {
        consider(t, pt, n, CamMat::SourceBody { id: src.id });
    }
    if ld.x.abs() > 1e-12 {
        let t_f = (x_front - lo.x) / ld.x;
        if t_f > EPS_T {
            let pt = lo + ld * t_f;
            let r = pt.y.hypot(pt.z);
            if r <= src.radius {
                let mat = if r <= src.radius * 0.72 {
                    CamMat::SourceLens {
                        id: src.id,
                        color: src.glow_color,
                    }
                } else {
                    CamMat::SourceBody { id: src.id }
                };
                consider(t_f, pt, Vec3::X, mat);
            }
        }
        let t_b = (x_back - lo.x) / ld.x;
        if t_b > EPS_T {
            let pt = lo + ld * t_b;
            if pt.y.hypot(pt.z) <= src.radius {
                consider(t_b, pt, -Vec3::X, CamMat::SourceBody { id: src.id });
            }
        }
    }

    best.map(|(t, pt, n, mat)| CamHit {
        t,
        pos: src.frame.local_to_world(pt),
        normal: src.frame.dir_local_to_world(n).normalized(),
        mat,
    })
}

/// Compute subtle micro-bevel chamfer highlight near the 3 vertical ridges and top/bottom edges of a crystal prism.
fn prism_edge_bevel_factor(pt: Vec3, apex_deg: f64, side_length: f64, hz: f64) -> f64 {
    let verts = prism_vertices_local(apex_deg, side_length.max(2.0));
    let mut min_d = (hz - pt.z.abs()).abs();
    for v in &verts {
        let dv = (pt.x - v.x).hypot(pt.y - v.y);
        min_d = min_d.min(dv);
    }
    let bevel_w = 0.85;
    if min_d < bevel_w {
        let u = 1.0 - min_d / bevel_w;
        u * u
    } else {
        0.0
    }
}

fn intersect_render_element(
    ro: Vec3,
    rd: Vec3,
    el: &RenderElement,
    ambient: Material,
) -> Option<CamHit> {
    let lo = el.frame.world_to_local(ro);
    let ld = el.frame.dir_world_to_local(rd);
    let mut best: Option<(f64, Vec3, Vec3, CamMat)> = None;

    let mut consider = |t: f64, pt: Vec3, n: Vec3, mat: CamMat| {
        if best.is_none_or(|b| t < b.0) {
            best = Some((t, pt, n, mat));
        }
    };

    match el.kind {
        ElementKind::Mirror {
            radius,
            conic,
            half_height,
            reflectivity,
            hole_half_height,
        } => {
            let h = half_height.max(0.5);
            if let Some((t, pt, n)) = intersect_conic_asphere_3d(
                lo,
                ld,
                0.0,
                radius,
                conic,
                Asphere::ZERO,
                hole_half_height,
                h,
            ) {
                consider(
                    t,
                    pt,
                    n,
                    CamMat::MirrorFront {
                        id: el.id,
                        reflectivity,
                    },
                );
            }
            let z_edge = conic_sag(h, radius, conic).unwrap_or(0.0);
            if let Some((t, pt, n)) =
                intersect_cylinder_rim_3d(lo, ld, z_edge - 1.6, z_edge + 1.6, h + 0.15)
            {
                consider(t, pt, n, CamMat::RimMetal { id: el.id });
            }
        }

        ElementKind::ThickLens {
            r1,
            k1,
            r2,
            k2,
            thickness,
            half_height,
            material,
            coating,
            a4_front,
            a6_front,
            a4_back,
            a6_back,
        } => {
            let tc = thickness.max(0.2);
            let asph1 = Asphere {
                a4: a4_front,
                a6: a6_front,
            };
            let asph2 = Asphere {
                a4: a4_back,
                a6: a6_back,
            };
            let h = effective_lens_half_height_asph(half_height, r1, k1, asph1, r2, k2, asph2, tc);
            let x1 = -0.5 * tc;
            let x2 = 0.5 * tc;
            if let Some((t, pt, n)) =
                intersect_conic_asphere_3d(lo, ld, x1, r1, k1, asph1, 0.0, h)
            {
                consider(
                    t,
                    pt,
                    n,
                    CamMat::OpticalGlass {
                        id: el.id,
                        side_a: material,
                        side_b: ambient,
                        coating,
                        bevel_highlight: 0.0,
                    },
                );
            }
            if let Some((t, pt, n_mx)) =
                intersect_conic_asphere_3d(lo, ld, x2, r2, k2, asph2, 0.0, h)
            {
                consider(
                    t,
                    pt,
                    -n_mx,
                    CamMat::OpticalGlass {
                        id: el.id,
                        side_a: material,
                        side_b: ambient,
                        coating,
                        bevel_highlight: 0.0,
                    },
                );
            }
            let z1 = conic_asphere_sag(h, r1, k1, asph1).unwrap_or(0.0);
            let z2 = conic_asphere_sag(h, r2, k2, asph2).unwrap_or(0.0);
            if let Some((t, pt, n)) = intersect_cylinder_rim_3d(lo, ld, x1 + z1, x2 + z2, h) {
                consider(t, pt, n, CamMat::RimMetal { id: el.id });
            }
        }

        ElementKind::DoubletLens {
            r1,
            r2,
            r3,
            t1,
            t2,
            half_height,
            mat1,
            mat2,
            coating,
        } => {
            let t1 = t1.max(0.2);
            let t2 = t2.max(0.2);
            let h = effective_lens_half_height(half_height, r1, 0.0, r2, 0.0, t1)
                .min(effective_lens_half_height(half_height, r2, 0.0, r3, 0.0, t2));
            let x1 = -0.5 * (t1 + t2);
            let x2 = x1 + t1;
            let x3 = x2 + t2;

            if let Some((t, pt, n)) =
                intersect_conic_asphere_3d(lo, ld, x1, r1, 0.0, Asphere::ZERO, 0.0, h)
            {
                consider(
                    t,
                    pt,
                    n,
                    CamMat::OpticalGlass {
                        id: el.id,
                        side_a: mat1,
                        side_b: ambient,
                        coating,
                        bevel_highlight: 0.0,
                    },
                );
            }
            if let Some((t, pt, n_mx)) =
                intersect_conic_asphere_3d(lo, ld, x2, r2, 0.0, Asphere::ZERO, 0.0, h)
            {
                consider(
                    t,
                    pt,
                    -n_mx,
                    CamMat::OpticalGlass {
                        id: el.id,
                        side_a: mat1,
                        side_b: mat2,
                        coating,
                        bevel_highlight: 0.0,
                    },
                );
            }
            if let Some((t, pt, n_mx)) =
                intersect_conic_asphere_3d(lo, ld, x3, r3, 0.0, Asphere::ZERO, 0.0, h)
            {
                consider(
                    t,
                    pt,
                    -n_mx,
                    CamMat::OpticalGlass {
                        id: el.id,
                        side_a: mat2,
                        side_b: ambient,
                        coating,
                        bevel_highlight: 0.0,
                    },
                );
            }
            let z1 = conic_sag(h, r1, 0.0).unwrap_or(0.0);
            let z3 = conic_sag(h, r3, 0.0).unwrap_or(0.0);
            if let Some((t, pt, n)) = intersect_cylinder_rim_3d(lo, ld, x1 + z1, x3 + z3, h) {
                consider(t, pt, n, CamMat::RimMetal { id: el.id });
            }
        }

        ElementKind::Prism {
            apex_deg,
            side_length,
            material,
            coating,
        } => {
            let hz = prism_half_z_eff(side_length, el.extrude_half_z);
            if let Some((t, pt, n)) = intersect_prism_3d_h(lo, ld, apex_deg, side_length, hz) {
                let bevel = prism_edge_bevel_factor(pt, apex_deg, side_length, hz);
                consider(
                    t,
                    pt,
                    n,
                    CamMat::OpticalGlass {
                        id: el.id,
                        side_a: material,
                        side_b: ambient,
                        coating,
                        bevel_highlight: bevel,
                    },
                );
            }
        }

        ElementKind::BeamSplitter {
            half_height,
            reflectivity,
        } => {
            let hy = half_height.max(0.5);
            let hz = plate_half_z(hy);
            if let Some((t, pt, n)) = intersect_rect_plate_3d(lo, ld, hy, hz) {
                let edge_dist = (hy - pt.y.abs()).min(hz - pt.z.abs());
                consider(
                    t,
                    pt,
                    n,
                    CamMat::BeamSplitter {
                        id: el.id,
                        reflectivity,
                        edge_dist,
                    },
                );
            }
        }

        ElementKind::Aperture {
            opening_half_height,
            outer_half_height,
        } => {
            let inner = opening_half_height.max(0.0);
            let outer = outer_half_height.max(inner + 0.5);
            if let Some((t, pt, n)) =
                intersect_conic_asphere_3d(lo, ld, 0.0, 0.0, 0.0, Asphere::ZERO, inner, outer)
            {
                consider(t, pt, n, CamMat::ApertureBaffle { id: el.id });
            }
            if let Some((t, pt, n)) = intersect_cylinder_rim_3d(lo, ld, -1.2, 1.2, outer) {
                consider(t, pt, n, CamMat::RimMetal { id: el.id });
            }
        }

        ElementKind::Grating { half_height, .. } => {
            let hy = half_height.max(0.5);
            let hz = plate_half_z(hy);
            if let Some((t, pt, n)) = intersect_rect_plate_3d(lo, ld, hy, hz) {
                consider(
                    t,
                    pt,
                    n,
                    CamMat::GratingFace {
                        id: el.id,
                        local_y: pt.y,
                        disp_world: el.frame.ey,
                    },
                );
            }
        }

        ElementKind::Waveplate {
            half_height,
            kind,
            axis_deg,
        } => {
            let h = half_height.max(0.5);
            if let Some((t, pt, n)) =
                intersect_conic_asphere_3d(lo, ld, 0.0, 0.0, 0.0, Asphere::ZERO, 0.0, h)
            {
                consider(
                    t,
                    pt,
                    n,
                    CamMat::WaveplateFace {
                        id: el.id,
                        kind,
                        axis_deg,
                        local_y: pt.y,
                        local_z: pt.z,
                    },
                );
            }
            if let Some((t, pt, n)) = intersect_cylinder_rim_3d(lo, ld, -1.0, 1.0, h) {
                consider(t, pt, n, CamMat::RimMetal { id: el.id });
            }
        }

        ElementKind::Detector { half_height } => {
            let hy = half_height.max(0.5);
            let hz = plate_half_z(hy);
            if let Some((t, pt, n)) = intersect_rect_plate_3d(lo, ld, hy, hz) {
                if let Some(tex_idx) = el.det_tex_idx {
                    consider(
                        t,
                        pt,
                        n,
                        CamMat::DetectorFace {
                            id: el.id,
                            tex_idx,
                            local_y: pt.y,
                            local_z: pt.z,
                            half_y: hy,
                            half_z: hz,
                        },
                    );
                }
            }
        }
    }

    best.map(|(t, pt, n, mat)| CamHit {
        t,
        pos: el.frame.local_to_world(pt),
        normal: el.frame.dir_local_to_world(n).normalized(),
        mat,
    })
}

/// Sample 3D wireframe polylines for an optical element (used in optional Wireframe / CAD overlay).
pub fn sample_element_wireframe_3d(
    scene: &Scene,
    el: &crate::optics::elements::OpticalElement,
) -> Vec<Vec<Vec3>> {
    let f = scene.element_frame_3d(el);
    let ext = scene.transform_3d(el.id).extrude_half_z;
    let mut loops = Vec::new();
    let circle = |x_pos: f64, r: f64, steps: usize| -> Vec<Vec3> {
        (0..=steps)
            .map(|i| {
                let a = (i as f64) * std::f64::consts::TAU / (steps as f64);
                f.local_to_world(Vec3::new(x_pos, r * a.cos(), r * a.sin()))
            })
            .collect()
    };

    match el.kind {
        ElementKind::Mirror {
            radius,
            conic,
            half_height,
            hole_half_height,
            ..
        } => {
            let h = half_height.max(0.5);
            let z_edge = conic_sag(h, radius, conic).unwrap_or(0.0);
            loops.push(circle(z_edge, h, 36));
            if hole_half_height > 0.2 {
                let z_h = conic_sag(hole_half_height, radius, conic).unwrap_or(0.0);
                loops.push(circle(z_h, hole_half_height, 24));
            }
            for &ang in &[0.0_f64, std::f64::consts::FRAC_PI_2] {
                let (sa, ca) = ang.sin_cos();
                let arc: Vec<Vec3> = (0..=24)
                    .map(|i| {
                        let s = -h + 2.0 * h * (i as f64) / 24.0;
                        let z = conic_sag(s, radius, conic).unwrap_or(0.0);
                        f.local_to_world(Vec3::new(z, s * ca, s * sa))
                    })
                    .collect();
                loops.push(arc);
            }
        }
        ElementKind::ThickLens {
            r1,
            k1,
            r2,
            k2,
            thickness,
            half_height,
            a4_front,
            a6_front,
            a4_back,
            a6_back,
            ..
        } => {
            let tc = thickness.max(0.2);
            let a1 = Asphere {
                a4: a4_front,
                a6: a6_front,
            };
            let a2 = Asphere {
                a4: a4_back,
                a6: a6_back,
            };
            let h = effective_lens_half_height_asph(half_height, r1, k1, a1, r2, k2, a2, tc);
            let x1 = -0.5 * tc;
            let x2 = 0.5 * tc;
            let z1 = conic_asphere_sag(h, r1, k1, a1).unwrap_or(0.0);
            let z2 = conic_asphere_sag(h, r2, k2, a2).unwrap_or(0.0);
            loops.push(circle(x1 + z1, h, 36));
            loops.push(circle(x2 + z2, h, 36));
            for &ang in &[0.0_f64, std::f64::consts::FRAC_PI_2] {
                let (sa, ca) = ang.sin_cos();
                let front: Vec<Vec3> = (0..=20)
                    .map(|i| {
                        let s = -h + 2.0 * h * (i as f64) / 20.0;
                        let z = conic_asphere_sag(s, r1, k1, a1).unwrap_or(0.0);
                        f.local_to_world(Vec3::new(x1 + z, s * ca, s * sa))
                    })
                    .collect();
                let back: Vec<Vec3> = (0..=20)
                    .map(|i| {
                        let s = -h + 2.0 * h * (i as f64) / 20.0;
                        let z = conic_asphere_sag(s, r2, k2, a2).unwrap_or(0.0);
                        f.local_to_world(Vec3::new(x2 + z, s * ca, s * sa))
                    })
                    .collect();
                loops.push(front);
                loops.push(back);
            }
        }
        ElementKind::DoubletLens {
            r1,
            r2,
            r3,
            t1,
            t2,
            half_height,
            ..
        } => {
            let h = effective_lens_half_height(half_height, r1, 0.0, r2, 0.0, t1.max(0.2))
                .min(effective_lens_half_height(
                    half_height,
                    r2,
                    0.0,
                    r3,
                    0.0,
                    t2.max(0.2),
                ));
            let x1 = -0.5 * (t1 + t2);
            let x2 = x1 + t1;
            let x3 = x2 + t2;
            loops.push(circle(x1 + conic_sag(h, r1, 0.0).unwrap_or(0.0), h, 36));
            loops.push(circle(x2 + conic_sag(h, r2, 0.0).unwrap_or(0.0), h, 36));
            loops.push(circle(x3 + conic_sag(h, r3, 0.0).unwrap_or(0.0), h, 36));
        }
        ElementKind::Prism {
            apex_deg,
            side_length,
            ..
        } => {
            let verts = prism_vertices_local(apex_deg, side_length.max(2.0));
            let hz = prism_half_z_eff(side_length, ext);
            for z in [-hz, hz] {
                let mut tri: Vec<Vec3> = verts
                    .iter()
                    .map(|v| f.local_to_world(Vec3::new(v.x, v.y, z)))
                    .collect();
                tri.push(tri[0]);
                loops.push(tri);
            }
            for v in &verts {
                loops.push(vec![
                    f.local_to_world(Vec3::new(v.x, v.y, -hz)),
                    f.local_to_world(Vec3::new(v.x, v.y, hz)),
                ]);
            }
        }
        ElementKind::Aperture {
            opening_half_height,
            outer_half_height,
        } => {
            loops.push(circle(0.0, outer_half_height.max(1.0), 36));
            if opening_half_height > 0.1 {
                loops.push(circle(0.0, opening_half_height, 28));
            }
        }
        ElementKind::Waveplate { half_height, .. } => {
            loops.push(circle(0.0, half_height.max(0.5), 32));
        }
        ElementKind::BeamSplitter { half_height, .. }
        | ElementKind::Grating { half_height, .. }
        | ElementKind::Detector { half_height } => {
            let hy = half_height.max(0.5);
            let hz = plate_half_z(hy);
            loops.push(vec![
                f.local_to_world(Vec3::new(0.0, -hy, -hz)),
                f.local_to_world(Vec3::new(0.0, hy, -hz)),
                f.local_to_world(Vec3::new(0.0, hy, hz)),
                f.local_to_world(Vec3::new(0.0, -hy, hz)),
                f.local_to_world(Vec3::new(0.0, -hy, -hz)),
            ]);
        }
    }
    loops
}
