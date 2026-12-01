use std::io::Cursor;

use image::{ImageFormat, RgbaImage};

use crate::optics::elements::{Coating, ElementKind, Frame3D, PolarizerKind, Scene, SourceKind};
use crate::optics::geometry::{
    conic_asphere_sag, conic_sag, effective_lens_half_height, effective_lens_half_height_asph,
    prism_vertices_local, Asphere, EPS_T,
};
use crate::optics::material::{fresnel_full, Material};
use crate::optics::tracer3d::{
    intersect_conic_asphere_3d, intersect_cylinder_rim_3d, intersect_prism_3d,
    intersect_rect_plate_3d, plate_half_z, prism_half_z, TraceResult3D,
};
use crate::optics::{wavelength_to_rgb, Vec3, LAMBDA_C, LAMBDA_D, LAMBDA_E, LAMBDA_F};

// ============================================================================
// ORBIT 3D CAMERA
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CameraPreset3D {
    Isometric,
    TopDown,
    SideXZ,
    FrontYZ,
}

#[derive(Debug, Clone, Copy)]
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
            let pad = element_bound_radius(&e.kind).max(15.0);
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

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Render3DSettings {
    pub show_bench_table: bool,
    pub chromatic_glass: bool,
    pub show_beams: bool,
    pub beam_brightness: f32,
    pub max_camera_bounces: u32,
    pub wireframe_overlay: bool,
    pub wireframe_only: bool,
}

impl Default for Render3DSettings {
    fn default() -> Self {
        Self {
            show_bench_table: true,
            chromatic_glass: true,
            show_beams: true,
            beam_brightness: 1.0,
            max_camera_bounces: 5,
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

// ============================================================================
// PRECOMPUTED 3D RAYTRACING WORLD
// ============================================================================

const DET_TEX_RES: usize = 64;
const MAX_VOL_BEAMS: usize = 720;

#[derive(Debug, Clone, Copy)]
struct Rgb(f64, f64, f64);

impl Rgb {
    const ZERO: Self = Self(0.0, 0.0, 0.0);
    const WHITE: Self = Self(1.0, 1.0, 1.0);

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

#[derive(Debug, Clone)]
struct DetectorTex {
    element_id: u64,
    half_y: f64,
    half_z: f64,
    pixels: Vec<Rgb>, // DET_TEX_RES * DET_TEX_RES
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
    pub table_z: f64,
    pub table_min_x: f64,
    pub table_max_x: f64,
    pub table_min_y: f64,
    pub table_max_y: f64,
}

impl RaytraceWorld3D {
    pub fn build(scene: &Scene, trace3d: &TraceResult3D) -> Self {
        let mut min_x = f64::INFINITY;
        let mut max_x = f64::NEG_INFINITY;
        let mut min_y = f64::INFINITY;
        let mut max_y = f64::NEG_INFINITY;
        let mut lowest_z = 0.0_f64;

        for s in &scene.sources {
            if !s.enabled {
                continue;
            }
            let f = scene.source_frame_3d(s);
            min_x = min_x.min(f.origin.x - 20.0);
            max_x = max_x.max(f.origin.x + 20.0);
            min_y = min_y.min(f.origin.y - 20.0);
            max_y = max_y.max(f.origin.y + 20.0);
            let r = source_housing_radius(&s.kind);
            lowest_z = lowest_z.min(f.origin.z - r);
        }
        for e in &scene.elements {
            if !e.enabled {
                continue;
            }
            let f = scene.element_frame_3d(e);
            let r = element_bound_radius(&e.kind);
            let hz = element_vertical_half(&e.kind);
            min_x = min_x.min(f.origin.x - r);
            max_x = max_x.max(f.origin.x + r);
            min_y = min_y.min(f.origin.y - r);
            max_y = max_y.max(f.origin.y + r);
            lowest_z = lowest_z.min(f.origin.z - hz);
        }

        if !min_x.is_finite() {
            min_x = -120.0;
            max_x = 120.0;
            min_y = -80.0;
            max_y = 80.0;
        }
        let table_z = (lowest_z - 16.0).min(-28.0);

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
            let br = element_bound_radius(&el.kind) + 3.0;
            let hz = element_vertical_half(&el.kind);
            let det_tex_idx = detector_texs.iter().position(|d| d.element_id == el.id);
            // If another element sits directly below this elevated element (e.g. 3D periscope upper mirror),
            // offset the support post to the back edge so it never passes through the lower optic or vertical beam!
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
                crate::optics::elements::SpectrumMode::Visible7 => Rgb(1.0, 0.96, 0.90),
                crate::optics::elements::SpectrumMode::FraunhoferFDC => Rgb(0.85, 0.95, 1.0),
                crate::optics::elements::SpectrumMode::Monochromatic { lambda_nm } => {
                    wavelength_to_linear_rgb(lambda_nm)
                }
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

        // Pack volumetric 3D optical ray segments, keeping ALL bounces & wavelengths evenly represented!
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
            // Evenly subsample across all primary bounces & spectral lines so exit rainbows are never dropped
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
        // Scale per-ray intensity smoothly so single lasers glow crisply while dense 37-ray cones stay sharp & colorful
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

        let pad_xy = 68.0;
        Self {
            ambient: scene.settings.ambient,
            elements,
            sources,
            detector_texs,
            beams,
            beams_aabb_min,
            beams_aabb_max,
            table_z,
            table_min_x: min_x - pad_xy,
            table_max_x: max_x + pad_xy,
            table_min_y: min_y - pad_xy,
            table_max_y: max_y + pad_xy,
        }
    }

    /// Exact 3D raycast picking to select an optical element or source by clicking in the 3D viewport.
    pub fn pick(&self, cam: &Camera3D, u: f64, v: f64, aspect: f64) -> Option<Picked3D> {
        let (ro, rd) = cam.generate_ray(u, v, aspect);
        let hit = self.intersect_scene(ro, rd, false, false)?;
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

fn element_bound_radius(kind: &ElementKind) -> f64 {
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
            let hz = prism_half_z(side_length);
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

fn element_vertical_half(kind: &ElementKind) -> f64 {
    match *kind {
        ElementKind::Mirror { half_height, .. }
        | ElementKind::ThickLens { half_height, .. }
        | ElementKind::DoubletLens { half_height, .. }
        | ElementKind::Waveplate { half_height, .. } => half_height.max(4.0),
        ElementKind::Aperture {
            outer_half_height, ..
        } => outer_half_height.max(4.0),
        ElementKind::Prism { side_length, .. } => prism_half_z(side_length),
        ElementKind::BeamSplitter { half_height, .. }
        | ElementKind::Grating { half_height, .. }
        | ElementKind::Detector { half_height } => plate_half_z(half_height),
    }
}

// ============================================================================
// REAL PER-PIXEL MULTI-THREADED 3D RAYTRACER (std::thread::scope)
// ============================================================================

#[derive(Debug, Clone, Copy)]
enum CamMat {
    OpticalGlass {
        id: u64,
        side_a: Material,
        side_b: Material,
        coating: Coating,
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

/// Render a real raytraced 3D RGBA8 buffer using parallel CPU threads (`std::thread::scope`).
pub fn render_raytraced_rgba(
    world: &RaytraceWorld3D,
    cam: &Camera3D,
    settings: &Render3DSettings,
    width: u32,
    height: u32,
    hq: bool,
) -> Vec<u8> {
    let w = width.max(16) as usize;
    let h = height.max(16) as usize;
    let mut out = vec![0u8; w * h * 4];
    let aspect = w as f64 / h as f64;
    let (eye, forward, right, up) = cam.basis();
    let half_h = (cam.fov_y_deg.to_radians() * 0.5).tan();
    let half_w = half_h * aspect;

    let n_threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
        .clamp(1, 16)
        .min(h);
    let rows_per_chunk = h.div_ceil(n_threads);
    let max_bounces = if hq {
        settings.max_camera_bounces.clamp(2, 8)
    } else {
        settings.max_camera_bounces.clamp(2, 4)
    };
    let use_dispersion = hq && settings.chromatic_glass;

    std::thread::scope(|s| {
        for (chunk_idx, chunk) in out.chunks_mut(rows_per_chunk * w * 4).enumerate() {
            let y_start = chunk_idx * rows_per_chunk;
            s.spawn(move || {
                let rows_here = chunk.len() / (w * 4);
                for dy in 0..rows_here {
                    let py = y_start + dy;
                    let v = (py as f64 + 0.5) / (h as f64);
                    let sy = (1.0 - 2.0 * v) * half_h;
                    let row_off = dy * w * 4;
                    for px in 0..w {
                        let u = (px as f64 + 0.5) / (w as f64);
                        let sx = (2.0 * u - 1.0) * half_w;
                        let rd = (forward + right * sx + up * sy).normalized();

                        let col = trace_cam_ray(
                            world,
                            eye,
                            rd,
                            world.ambient,
                            settings,
                            0,
                            max_bounces,
                            use_dispersion,
                            None,
                        );
                        let idx = row_off + px * 4;
                        chunk[idx] = linear_to_srgb_u8(col.0);
                        chunk[idx + 1] = linear_to_srgb_u8(col.1);
                        chunk[idx + 2] = linear_to_srgb_u8(col.2);
                        chunk[idx + 3] = 255;
                    }
                }
            });
        }
    });

    out
}

/// Render a standalone high-quality 3D raytraced PNG byte buffer (for GUI Export & CLI `--3d`).
pub fn render_scene_3d_png(
    scene: &Scene,
    trace3d: &TraceResult3D,
    cam: &Camera3D,
    settings: &Render3DSettings,
    width: u32,
    height: u32,
) -> Result<Vec<u8>, String> {
    let world = RaytraceWorld3D::build(scene, trace3d);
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
    allow_dispersion: bool,
    mono_lambda_nm: Option<f64>,
) -> Rgb {
    let hit = world.intersect_scene(ro, rd, settings.show_bench_table, settings.show_bench_table);
    let t_max = hit.map(|h| h.t).unwrap_or(1400.0);

    // Volumetric 3D optical laser beam glow along [0, t_max] (even inside reflections & refractions!)
    let beam_glow = if settings.show_beams && depth <= 2 {
        eval_volumetric_beams(world, ro, rd, t_max, settings.beam_brightness as f64)
    } else {
        Rgb::ZERO
    };

    let Some(hit) = hit else {
        return sample_studio_env(rd).add(beam_glow);
    };

    // Subtle physical Beer-Lambert tint for rays traveling inside solid optical glass
    let medium_atten = if medium != world.ambient {
        let tint = glass_absorption(medium);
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
            ..
        } => {
            if depth >= max_depth {
                sample_studio_env(rd)
            } else {
                shade_glass(
                    world,
                    ro,
                    rd,
                    &hit,
                    side_a,
                    side_b,
                    coating,
                    settings,
                    depth,
                    max_depth,
                    allow_dispersion,
                    mono_lambda_nm,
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
                    mono_lambda_nm,
                )
            } else {
                sample_studio_env(r_dir)
            };
            let fresnel = 0.86 + 0.14 * (1.0 - (-rd.dot(n)).clamp(0.0, 1.0)).powi(5);
            let mirror_tint = Rgb(0.93, 0.96, 1.0);
            let spec_hi = studio_specular(n, rd, 180.0).scale(0.55);
            refl_col
                .mul(mirror_tint)
                .scale(reflectivity.clamp(0.15, 0.99) * fresnel)
                .add(spec_hi)
        }

        CamMat::RimMetal { .. } => {
            let n = face_forward(hit.normal, rd);
            shade_anodized_metal(world, hit.pos, n, rd, Rgb(0.13, 0.16, 0.21), 0.35, 64.0)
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
                        mono_lambda_nm,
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
                        mono_lambda_nm,
                    ),
                )
            } else {
                (sample_studio_env(r_dir), sample_studio_env(rd))
            };
            let dichroic = Rgb(0.08, 0.30, 0.44).scale(0.22 + frame_mix);
            c_r.scale(refl * 0.88)
                .add(c_t.scale((1.0 - refl) * 0.92))
                .add(dichroic)
                .add(studio_specular(n, rd, 120.0).scale(0.45))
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
                );
                silicon.add(cross).add(spot.scale(1.65))
            }
        }

        CamMat::ApertureBaffle { .. } => {
            let n = face_forward(hit.normal, rd);
            shade_anodized_metal(world, hit.pos, n, rd, Rgb(0.045, 0.052, 0.068), 0.16, 28.0)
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
                    mono_lambda_nm,
                )
            } else {
                sample_studio_env(rd)
            };
            // Subtle iridescent diffraction rainbow sheen across ruled grooves
            let view_sin = rd.dot(disp_world).abs();
            let lam_irid = 430.0 + (view_sin * 260.0 + (local_y * 2.5).sin().abs() * 35.0);
            let irid = wavelength_to_linear_rgb(lam_irid.clamp(400.0, 690.0));
            let groove = 0.78 + 0.22 * (local_y * 3.8).sin().abs();
            trans
                .scale(0.58)
                .add(irid.scale(0.28 * groove))
                .add(studio_specular(n, rd, 90.0).scale(0.45))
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
                    mono_lambda_nm,
                )
            } else {
                sample_studio_env(rd)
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
                .add(studio_specular(n, rd, 110.0).scale(0.40))
        }

        CamMat::SourceBody { .. } => {
            let n = face_forward(hit.normal, rd);
            shade_anodized_metal(world, hit.pos, n, rd, Rgb(0.08, 0.10, 0.14), 0.45, 72.0)
        }

        CamMat::SourceLens { color, .. } => color.scale(2.1),

        CamMat::PostMetal => {
            let n = face_forward(hit.normal, rd);
            shade_anodized_metal(world, hit.pos, n, rd, Rgb(0.20, 0.24, 0.30), 0.55, 84.0)
        }

        CamMat::BenchTable => shade_breadboard_table(
            world,
            &hit,
            rd,
            medium,
            settings,
            depth,
            max_depth,
            mono_lambda_nm,
        ),
    };

    shaded.mul(medium_atten).add(beam_glow)
}

#[allow(clippy::too_many_arguments)]
fn shade_glass(
    world: &RaytraceWorld3D,
    _ro: Vec3,
    rd: Vec3,
    hit: &CamHit,
    side_a: Material,
    side_b: Material,
    coating: Coating,
    settings: &Render3DSettings,
    depth: u32,
    max_depth: u32,
    allow_dispersion: bool,
    mono_lambda_nm: Option<f64>,
) -> Rgb {
    let entering_a = rd.dot(hit.normal) < 0.0;
    let (mat_in, mat_out, n_face) = if entering_a {
        (side_b, side_a, hit.normal)
    } else {
        (side_a, side_b, -hit.normal)
    };

    // Real chromatic R/G/B Sellmeier dispersion on primary glass hits in HQ mode!
    if allow_dispersion && mono_lambda_nm.is_none() && depth == 0 {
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
                settings,
                depth,
                max_depth,
                lam,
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
        world, rd, hit, mat_in, mat_out, n_face, coating, settings, depth, max_depth, lam,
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
    settings: &Render3DSettings,
    depth: u32,
    max_depth: u32,
    lambda_nm: f64,
) -> Rgb {
    let n1 = mat_in.refractive_index(lambda_nm);
    let n2 = mat_out.refractive_index(lambda_nm);
    let cos_i = (-rd.dot(n_face)).clamp(0.0, 1.0);
    let (rs, rp, cos_t_opt, _) = fresnel_full(n1, n2, cos_i);
    let r_dir = rd.reflect(n_face).normalized();

    let Some(cos_t) = cos_t_opt else {
        // Real Total Internal Reflection inside solid glass (prisms, steep lens edges!)
        let tir_col = trace_cam_ray(
            world,
            hit.pos + r_dir * 1e-4,
            r_dir,
            mat_in,
            settings,
            depth + 1,
            max_depth,
            false,
            Some(lambda_nm),
        );
        return tir_col.mul(Rgb(0.95, 0.98, 1.0));
    };

    let fresnel_r = (0.5 * (rs + rp)).clamp(0.03, 0.96);
    let ar_tint = match coating {
        Coating::IdealAR => Rgb(0.05, 0.22, 0.24).scale((1.0 - cos_i).powi(3) * 0.45),
        Coating::ResidualAR { .. } => Rgb(0.14, 0.12, 0.28).scale((1.0 - cos_i).powi(3) * 0.40),
        Coating::Uncoated => Rgb::ZERO,
    };

    // Keep subtle specular edge definition even on AR-coated glass so 3D lens curvature reads clearly
    let vis_r = match coating {
        Coating::Uncoated => fresnel_r.max(0.06),
        Coating::IdealAR | Coating::ResidualAR { .. } => (fresnel_r * 0.55).max(0.045),
    };
    let eta = n1 / n2;
    let t_dir = (rd * eta + n_face * (eta * cos_i - cos_t)).normalized();

    let refr_col = trace_cam_ray(
        world,
        hit.pos + t_dir * 1e-4,
        t_dir,
        mat_out,
        settings,
        depth + 1,
        max_depth,
        false,
        Some(lambda_nm),
    );
    let refl_col = if depth + 1 < max_depth {
        trace_cam_ray(
            world,
            hit.pos + r_dir * 1e-4,
            r_dir,
            mat_in,
            settings,
            depth + 1,
            max_depth,
            false,
            Some(lambda_nm),
        )
    } else {
        sample_studio_env(r_dir)
    };

    let rim_glow = glass_edge_tint(mat_out, mat_in).scale((1.0 - cos_i).powi(3) * 0.42);
    let spec = studio_specular(n_face, rd, 220.0).scale(0.55);
    refr_col
        .scale(1.0 - vis_r)
        .add(refl_col.scale(vis_r))
        .add(rim_glow)
        .add(ar_tint)
        .add(spec)
}

#[allow(clippy::too_many_arguments)]
fn shade_breadboard_table(
    world: &RaytraceWorld3D,
    hit: &CamHit,
    rd: Vec3,
    medium: Material,
    settings: &Render3DSettings,
    depth: u32,
    max_depth: u32,
    mono_lambda_nm: Option<f64>,
) -> Rgb {
    let p = hit.pos;
    let n = Vec3::Z;
    let edge_x = (p.x - world.table_min_x).min(world.table_max_x - p.x);
    let edge_y = (p.y - world.table_min_y).min(world.table_max_y - p.y);
    let edge = edge_x.min(edge_y);

    // Authentic 25 mm metric M6 optical breadboard grid + countersunk holes
    let pitch = 25.0;
    let gx = ((p.x / pitch).rem_euclid(1.0) - 0.5) * pitch;
    let gy = ((p.y / pitch).rem_euclid(1.0) - 0.5) * pitch;
    let hole_r = gx.hypot(gy);

    let mut base = Rgb(0.026, 0.034, 0.048);
    if edge < 2.2 {
        base = Rgb(0.09, 0.14, 0.20);
    } else if hole_r < 2.2 {
        // Dark threaded M6 hole recess
        base = Rgb(0.005, 0.007, 0.011);
    } else if hole_r < 3.0 {
        // Metallic countersunk chamfer ring
        base = Rgb(0.070, 0.088, 0.115);
    } else if gx.abs() < 0.25 || gy.abs() < 0.25 {
        base = Rgb(0.036, 0.048, 0.068);
    }
    // Optical axis line (y = 0)
    if p.y.abs() < 0.45 && hole_r >= 2.2 {
        base = base.add(Rgb(0.02, 0.08, 0.14));
    }

    // Contact shadow ray toward overhead studio key light
    let key_dir = Vec3::new(-0.22, -0.32, 0.92).normalized();
    let in_shadow = world
        .intersect_scene(p + n * 0.05, key_dir, false, true)
        .is_some();
    let light_mul = if in_shadow { 0.34 } else { 1.0 };

    // Smooth windowed spectral illumination on the breadboard directly under glowing laser beams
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

    // Subtle satin anodized breadboard reflection (reflects lenses, mirrors, and glowing beams!)
    let cos_v = (-rd.dot(n)).clamp(0.0, 1.0);
    let table_refl = if depth == 0 && max_depth >= 2 && hole_r >= 2.2 {
        let r_dir = rd.reflect(n).normalized();
        let f_r = 0.04 + 0.22 * (1.0 - cos_v).powi(3);
        let rc = trace_cam_ray(
            world,
            p + n * 0.05,
            r_dir,
            medium,
            settings,
            depth + 1,
            max_depth.min(2),
            false,
            mono_lambda_nm,
        );
        rc.scale(f_r)
    } else {
        Rgb::ZERO
    };

    let diff = base.scale(0.38 + 0.85 * light_mul * key_dir.z);
    let spec = studio_specular(n, rd, 32.0).scale(0.18 * light_mul);
    diff.add(spec).add(table_refl).add(caustic_glow)
}

fn shade_anodized_metal(
    world: &RaytraceWorld3D,
    pos: Vec3,
    n: Vec3,
    rd: Vec3,
    albedo: Rgb,
    spec_strength: f64,
    shininess: f64,
) -> Rgb {
    let key_dir = Vec3::new(-0.22, -0.32, 0.92).normalized();
    let fill_dir = Vec3::new(0.60, 0.45, 0.65).normalized();
    let ndl1 = n.dot(key_dir).max(0.0);
    let ndl2 = n.dot(fill_dir).max(0.0);
    let shadow = if ndl1 > 0.05
        && world
            .intersect_scene(pos + n * 0.05, key_dir, false, false)
            .is_some()
    {
        0.45
    } else {
        1.0
    };
    let diffuse = albedo.scale(0.28 + 0.95 * ndl1 * shadow + 0.35 * ndl2);
    let spec = studio_specular(n, rd, shininess).scale(spec_strength * shadow);
    diffuse.add(spec)
}

fn studio_specular(n: Vec3, rd: Vec3, shininess: f64) -> Rgb {
    let v = -rd;
    let key_dir = Vec3::new(-0.22, -0.32, 0.92).normalized();
    let rim_dir = Vec3::new(0.55, 0.50, 0.66).normalized();
    let h1 = (key_dir + v).normalized();
    let h2 = (rim_dir + v).normalized();
    let s1 = n.dot(h1).max(0.0).powf(shininess);
    let s2 = n.dot(h2).max(0.0).powf(shininess * 0.7);
    Rgb(0.95, 0.98, 1.0)
        .scale(s1)
        .add(Rgb(0.45, 0.78, 1.0).scale(s2 * 0.5))
}

fn sample_studio_env(rd: Vec3) -> Rgb {
    // Deep Obsidian Glass photonics studio dome with crisp overhead studio softboxes
    let up = rd.z.clamp(-1.0, 1.0);
    let base = if up >= 0.0 {
        Rgb(0.018, 0.026, 0.044).lerp(Rgb(0.008, 0.012, 0.022), up.powf(0.6))
    } else {
        Rgb(0.016, 0.022, 0.036).lerp(Rgb(0.006, 0.009, 0.016), (-up).powf(0.6))
    };

    // Overhead studio softbox panels create gorgeous realistic reflections on curved glass & mirrors
    let mut light = Rgb::ZERO;
    if rd.z > 0.35 {
        let px = rd.x / rd.z;
        let py = rd.y / rd.z;
        // Main cool-white studio overhead softbox
        if (-1.1..=0.55).contains(&px) && (-0.75..=0.15).contains(&py) {
            let ex = ((px + 1.1).min(0.55 - px) * 3.5).clamp(0.0, 1.0);
            let ey = ((py + 0.75).min(0.15 - py) * 3.5).clamp(0.0, 1.0);
            light = light.add(Rgb(0.85, 0.93, 1.0).scale(ex * ey * 0.95));
        }
        // Subtle cyan accent strip
        if (0.75..=1.55).contains(&px) && (0.25..=1.05).contains(&py) {
            let ex = ((px - 0.75).min(1.55 - px) * 3.5).clamp(0.0, 1.0);
            let ey = ((py - 0.25).min(1.05 - py) * 3.5).clamp(0.0, 1.0);
            light = light.add(Rgb(0.28, 0.72, 1.0).scale(ex * ey * 0.70));
        }
    }
    base.add(light)
}

fn glass_absorption(mat: Material) -> Rgb {
    match mat {
        Material::NBk7 => Rgb(0.0038, 0.0014, 0.0008),
        Material::NF2 => Rgb(0.0045, 0.0022, 0.0010),
        Material::NSf11 => Rgb(0.0055, 0.0032, 0.0012),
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
        // Minimize ||(ro + t*rd) - (b.start + s*b.dir)||^2 over t in [0, t_max], s in [0, b.len]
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
        // Preserve rich spectral hue while letting focused beam cores brighten smoothly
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

        // 4. Optical Breadboard Table Plane
        if include_table && rd.z.abs() > 1e-10 {
            let t = (self.table_z - ro.z) / rd.z;
            if t > EPS_T && t < best_t {
                let p = ro + rd * t;
                if p.x >= self.table_min_x
                    && p.x <= self.table_max_x
                    && p.y >= self.table_min_y
                    && p.y <= self.table_max_y
                {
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
        // Post shaft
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
        // Pedestal base collar on table (height 3.2 mm, radius 7.5 mm)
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
    // Top cap of pedestal collar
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
    // Front emissive aperture disc + metallic bezel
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
            // Subtle anodized metallic edge rim around the mirror substrate (3.2 mm deep)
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
            if let Some((t, pt, n)) = intersect_prism_3d(lo, ld, apex_deg, side_length) {
                consider(
                    t,
                    pt,
                    n,
                    CamMat::OpticalGlass {
                        id: el.id,
                        side_a: material,
                        side_b: ambient,
                        coating,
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
pub fn sample_element_wireframe_3d(scene: &Scene, el: &crate::optics::elements::OpticalElement) -> Vec<Vec<Vec3>> {
    let f = scene.element_frame_3d(el);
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
            let a1 = Asphere { a4: a4_front, a6: a6_front };
            let a2 = Asphere { a4: a4_back, a6: a6_back };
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
                .min(effective_lens_half_height(half_height, r2, 0.0, r3, 0.0, t2.max(0.2)));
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
            let hz = prism_half_z(side_length);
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
