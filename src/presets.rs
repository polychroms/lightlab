use std::collections::BTreeMap;

use crate::optics::elements::{
    Coating, ElementKind, GratingMode, LightSource, OpticalElement, PolarizationMode,
    PolarizerKind, Scene, SimulationSettings, SourceKind, SpectrumMode, Transform3D,
};
use crate::optics::material::Material;
use crate::optics::{Vec2, LAMBDA_D};

pub struct PresetInfo {
    pub id: &'static str,
    pub category: &'static str,
    pub name: &'static str,
    pub summary: &'static str,
}

pub const PRESETS: &[PresetInfo] = &[
    PresetInfo {
        id: "biconvex_aberration",
        category: "Lenses & Aberrations",
        name: "1. Thick Biconvex Singlet (Spherical + Chromatic)",
        summary: "N-BK7 f~100 mm singlet with Fraunhofer F-d-C wavelengths showing real spherical & chromatic aberration.",
    },
    PresetInfo {
        id: "achromatic_doublet",
        category: "Lenses & Aberrations",
        name: "2. Fraunhofer Achromatic Doublet (N-BK7 / N-F2)",
        summary: "Cemented crown+flint doublet engineered so F (486 nm) and C (656 nm) foci coincide to < 0.01 mm.",
    },
    PresetInfo {
        id: "aspheric_collimator",
        category: "Lenses & Aberrations",
        name: "3. Aspheric Laser Singlet (Diffraction-Limited)",
        summary: "High-NA N-LAK9 aspheric singlet eliminating spherical aberration via conic + A4 polynomial sag.",
    },
    PresetInfo {
        id: "parabolic_mirror",
        category: "Reflectors & Telescopes",
        name: "4. Parabolic Reflector (Zero Spherical Aberration)",
        summary: "Conic K = -1 parabolic mirror focusing collimated light to an exact point (OPD = 0, Strehl = 1.0).",
    },
    PresetInfo {
        id: "cassegrain_telescope",
        category: "Reflectors & Telescopes",
        name: "5. Cassegrain Reflecting Telescope (f = 360 mm)",
        summary: "Parabolic primary (K1=-1, central hole) + hyperbolic secondary (K2=-4) giving zero spherical aberration.",
    },
    PresetInfo {
        id: "newtonian_telescope",
        category: "Reflectors & Telescopes",
        name: "6. Newtonian Reflector + 45° Diagonal",
        summary: "Parabolic primary mirror folded 90 deg by a flat secondary mirror to a side focal sensor.",
    },
    PresetInfo {
        id: "keplerian_telescope",
        category: "Reflectors & Telescopes",
        name: "7. Keplerian 3x Beam Expander / Telescope",
        summary: "Afocal two-lens system (f1 = 150 mm, f2 = 50 mm) with ABCD C ~ 0 and exact -3x angular magnification.",
    },
    PresetInfo {
        id: "dispersive_prism",
        category: "Spectroscopy & Dispersion",
        name: "8. N-SF11 Dispersive Prism Spectrometer",
        summary: "60 deg dense flint prism splitting 7-wavelength white light via exact Sellmeier dispersion.",
    },
    PresetInfo {
        id: "grating_spectrometer",
        category: "Spectroscopy & Dispersion",
        name: "9. Diffraction Grating Spectrometer (600 l/mm)",
        summary: "Transmission grating resolving polychromatic light into m = 0, +/-1, +/-2 diffraction orders.",
    },
    PresetInfo {
        id: "brewster_tir",
        category: "Polarization & Interferometry",
        name: "10. Brewster Window & Porro TIR Retroreflector",
        summary: "p-polarized laser at exact Brewster's angle (Rp = 0) on N-BK7 plate + 90 deg TIR Porro prism.",
    },
    PresetInfo {
        id: "malus_isolator",
        category: "Polarization & Interferometry",
        name: "11. Malus's Law (3-Polarizer) & Quarter-Wave Isolator",
        summary: "Top: 0° -> 45° -> 90° polarizers transmitting 12.5%. Bottom: Polarizer + λ/4 plate + Mirror optical isolator.",
    },
    PresetInfo {
        id: "michelson_interferometer",
        category: "Polarization & Interferometry",
        name: "12. Michelson Interferometer (Coherent Phasor)",
        summary: "50/50 beam splitter and dual mirrors recombining paths onto a detector with coherent phase interference.",
    },
    PresetInfo {
        id: "periscope_3d",
        category: "3D Out-of-Plane Optics",
        name: "13. 3D Optical Periscope & Elevated Asphere",
        summary: "True 3D out-of-plane bench: 45° pitched mirrors lift a 532 nm beam +44 mm in Z into an elevated hyperbolic asphere.",
    },
    PresetInfo {
        id: "studio_prism_caustic",
        category: "3D Out-of-Plane Optics",
        name: "14. Studio Crystal Prism & Rainbow Caustic (Photo RT)",
        summary: "Tall upright N-SF11 crystal prism on a dramatic studio tabletop with photon-mapped continuous spectral rainbow caustics & internal reflections.",
    },
];

/// Resolve preset by exact ID, 1-based index ("1".."12"), or case-insensitive substring.
pub fn resolve_preset_id(query: &str) -> Option<&'static str> {
    let q = query.trim().to_ascii_lowercase();
    if let Ok(idx) = q.parse::<usize>() {
        if (1..=PRESETS.len()).contains(&idx) {
            return Some(PRESETS[idx - 1].id);
        }
    }
    if let Some(p) = PRESETS.iter().find(|p| p.id == q) {
        return Some(p.id);
    }
    let q_norm = q.replace('-', "_");
    PRESETS
        .iter()
        .find(|p| p.id.contains(&q_norm) || p.name.to_ascii_lowercase().contains(&q))
        .map(|p| p.id)
}

pub fn build_preset(id: &str) -> Scene {
    match id {
        "achromatic_doublet" => preset_achromatic_doublet(),
        "aspheric_collimator" => preset_aspheric_collimator(),
        "parabolic_mirror" => preset_parabolic_mirror(),
        "cassegrain_telescope" => preset_cassegrain_telescope(),
        "newtonian_telescope" => preset_newtonian_telescope(),
        "keplerian_telescope" => preset_keplerian_telescope(),
        "dispersive_prism" => preset_dispersive_prism(),
        "grating_spectrometer" => preset_grating_spectrometer(),
        "brewster_tir" => preset_brewster_tir(),
        "malus_isolator" => preset_malus_isolator(),
        "michelson_interferometer" => preset_michelson_interferometer(),
        "periscope_3d" => preset_periscope_3d(),
        "studio_prism_caustic" => preset_studio_prism_caustic(),
        _ => preset_biconvex_aberration(),
    }
}

fn preset_biconvex_aberration() -> Scene {
    Scene {
        name: "Thick Biconvex Lens (N-BK7)".into(),
        description: "Compare spherical & chromatic aberration against Preset 2 (Achromat) or click 'Optimize Bending / Asphere'!".into(),
        settings: SimulationSettings {
            trace_fresnel_ghosts: false,
            ..Default::default()
        },
        sources: vec![LightSource {
            id: 1,
            name: "Collimated F-d-C".into(),
            enabled: true,
            position: Vec2::new(-90.0, 0.0),
            angle_deg: 0.0,
            kind: SourceKind::Collimated {
                beam_width: 36.0,
                ray_count: 15,
            },
            spectrum: SpectrumMode::FraunhoferFDC,
            polarization: PolarizationMode::Unpolarized,
            power_mw: 10.0,
        }],
        elements: vec![
            OpticalElement {
                id: 2,
                name: "N-BK7 Biconvex (f~100mm)".into(),
                enabled: true,
                position: Vec2::new(0.0, 0.0),
                angle_deg: 0.0,
                kind: ElementKind::ThickLens {
                    r1: 100.0,
                    k1: 0.0,
                    r2: -100.0,
                    k2: 0.0,
                    thickness: 8.0,
                    half_height: 24.0,
                    material: Material::NBk7,
                    coating: Coating::IdealAR,
                    a4_front: 0.0,
                    a6_front: 0.0,
                    a4_back: 0.0,
                    a6_back: 0.0,
                },
            },
            OpticalElement {
                id: 3,
                name: "Focal Plane Sensor".into(),
                enabled: true,
                position: Vec2::new(97.0, 0.0),
                angle_deg: 0.0,
                kind: ElementKind::Detector { half_height: 20.0 },
            },
        ],
        next_id: 10,
        transforms_3d: BTreeMap::new(),
    }
}

fn preset_achromatic_doublet() -> Scene {
    Scene {
        name: "Fraunhofer Achromatic Doublet".into(),
        description: "Cemented N-BK7 + N-F2 doublet: F (486 nm) and C (656 nm) converge to the exact same paraxial focus.".into(),
        settings: SimulationSettings {
            trace_fresnel_ghosts: false,
            ..Default::default()
        },
        sources: vec![LightSource {
            id: 1,
            name: "Collimated F-d-C".into(),
            enabled: true,
            position: Vec2::new(-90.0, 0.0),
            angle_deg: 0.0,
            kind: SourceKind::Collimated {
                beam_width: 32.0,
                ray_count: 15,
            },
            spectrum: SpectrumMode::FraunhoferFDC,
            polarization: PolarizationMode::Unpolarized,
            power_mw: 10.0,
        }],
        elements: vec![
            OpticalElement {
                id: 2,
                name: "N-BK7 / N-F2 Achromat".into(),
                enabled: true,
                position: Vec2::new(0.0, 0.0),
                angle_deg: 0.0,
                kind: ElementKind::DoubletLens {
                    r1: 61.5,
                    r2: -33.50,
                    r3: -129.71,
                    t1: 6.5,
                    t2: 2.5,
                    half_height: 20.0,
                    mat1: Material::NBk7,
                    mat2: Material::NF2,
                    coating: Coating::IdealAR,
                },
            },
            OpticalElement {
                id: 3,
                name: "Focal Plane Sensor".into(),
                enabled: true,
                position: Vec2::new(100.06, 0.0),
                angle_deg: 0.0,
                kind: ElementKind::Detector { half_height: 18.0 },
            },
        ],
        next_id: 10,
        transforms_3d: BTreeMap::new(),
    }
}

fn preset_aspheric_collimator() -> Scene {
    // Plano-convex hyperboloid singlet: a plano-convex lens with flat front (R1=0) and hyperbolic back
    // OR convex front with K1 = -n^2? Wait: for collimated light entering a FLAT front face (no refraction!)
    // and exiting a convex/hyperbolic? No: entering a hyperbolic front face of index n from vacuum focuses
    // inside glass, whereas a plano-convex with flat front and hyperbolic back R2 = -(n-1)*f, K2 = -n^2
    // focuses collimated light in air with ZERO spherical aberration at ANY aperture!!
    // Check: n = N-LAK9 nd = 1.691002 => K2 = -n^2 = -2.859488, R2 = -(n - 1)*60 = -41.4601 mm -> exact f = 60 mm, Strehl = 1.0000!
    let n = Material::NLak9.nd();
    let f = 60.0;
    let r2 = -(n - 1.0) * f;
    let k2 = -(n * n);
    Scene {
        name: "Diffraction-Perfect Hyperbolic Asphere".into(),
        description: "Exact Cartesian oval / hyperbolic plano-convex singlet (K2 = -n^2): focuses f/1.5 beam with ZERO spherical aberration (Strehl = 1.000)! Set K2 = 0 to compare.".into(),
        settings: SimulationSettings {
            trace_fresnel_ghosts: false,
            ..Default::default()
        },
        sources: vec![LightSource {
            id: 1,
            name: "f/1.5 Laser Beam".into(),
            enabled: true,
            position: Vec2::new(-70.0, 0.0),
            angle_deg: 0.0,
            kind: SourceKind::Collimated {
                beam_width: 40.0,
                ray_count: 21,
            },
            spectrum: SpectrumMode::Monochromatic {
                lambda_nm: LAMBDA_D,
            },
            polarization: PolarizationMode::Unpolarized,
            power_mw: 10.0,
        }],
        elements: vec![
            OpticalElement {
                id: 2,
                name: "N-LAK9 Asphere (f=60mm)".into(),
                enabled: true,
                position: Vec2::new(0.0, 0.0),
                angle_deg: 0.0,
                kind: ElementKind::ThickLens {
                    r1: 0.0,
                    k1: 0.0,
                    r2,
                    k2,
                    thickness: 9.0,
                    half_height: 24.0,
                    material: Material::NLak9,
                    coating: Coating::IdealAR,
                    a4_front: 0.0,
                    a6_front: 0.0,
                    a4_back: 0.0,
                    a6_back: 0.0,
                },
            },
            OpticalElement {
                id: 3,
                name: "Exact Focus Sensor".into(),
                enabled: true,
                position: Vec2::new(64.5, 0.0),
                angle_deg: 0.0,
                kind: ElementKind::Detector { half_height: 16.0 },
            },
        ],
        next_id: 10,
        transforms_3d: BTreeMap::new(),
    }
}

fn preset_parabolic_mirror() -> Scene {
    Scene {
        name: "Parabolic Mirror (K = -1)".into(),
        description: "Change Conic K from -1.0 (parabola, exact point focus, Strehl = 1.0) to 0.0 (sphere) to measure spherical aberration.".into(),
        settings: SimulationSettings::default(),
        sources: vec![LightSource {
            id: 1,
            name: "Collimated He-Ne (588nm)".into(),
            enabled: true,
            position: Vec2::new(-120.0, 0.0),
            angle_deg: 0.0,
            kind: SourceKind::Collimated {
                beam_width: 80.0,
                ray_count: 21,
            },
            spectrum: SpectrumMode::Monochromatic {
                lambda_nm: LAMBDA_D,
            },
            polarization: PolarizationMode::Unpolarized,
            power_mw: 10.0,
        }],
        elements: vec![OpticalElement {
            id: 2,
            name: "Parabolic Mirror (f=100mm)".into(),
            enabled: true,
            position: Vec2::new(80.0, 0.0),
            angle_deg: 0.0,
            kind: ElementKind::Mirror {
                radius: -200.0,
                conic: -1.0,
                half_height: 50.0,
                reflectivity: 0.99,
                hole_half_height: 0.0,
            },
        }],
        next_id: 10,
        transforms_3d: BTreeMap::new(),
    }
}

fn preset_cassegrain_telescope() -> Scene {
    // Classical Cassegrain telescope:
    // Primary at x = +80, R1 = -240 (f1 = 120 mm), K1 = -1.0 (paraboloid), central hole = 10 mm.
    // Secondary at x = 0, R2 = -120 (f2 = -60 mm), K2 = -((m+1)/(m-1))^2 = -4.0 (hyperboloid for m = 3).
    // Exact EFL = 360 mm, Cassegrain focus at x = +120 mm (40 mm behind primary vertex), zero spherical aberration!
    Scene {
        name: "Classical Cassegrain Telescope (f = 360 mm)".into(),
        description: "Parabolic primary (K1=-1) + hyperbolic secondary (K2=-4, m=3x) folding 360 mm EFL into an 80 mm tube with Strehl = 1.000!".into(),
        settings: SimulationSettings::default(),
        sources: vec![
            LightSource {
                id: 1,
                name: "Starlight Upper Pupil".into(),
                enabled: true,
                position: Vec2::new(-120.0, 32.0),
                angle_deg: 0.0,
                kind: SourceKind::Collimated {
                    beam_width: 24.0,
                    ray_count: 9,
                },
                spectrum: SpectrumMode::Monochromatic {
                    lambda_nm: LAMBDA_D,
                },
                polarization: PolarizationMode::Unpolarized,
                power_mw: 5.0,
            },
            LightSource {
                id: 2,
                name: "Starlight Lower Pupil".into(),
                enabled: true,
                position: Vec2::new(-120.0, -32.0),
                angle_deg: 0.0,
                kind: SourceKind::Collimated {
                    beam_width: 24.0,
                    ray_count: 9,
                },
                spectrum: SpectrumMode::Monochromatic {
                    lambda_nm: LAMBDA_D,
                },
                polarization: PolarizationMode::Unpolarized,
                power_mw: 5.0,
            },
        ],
        elements: vec![
            OpticalElement {
                id: 3,
                name: "Hyperbolic Secondary (K=-4)".into(),
                enabled: true,
                position: Vec2::new(0.0, 0.0),
                angle_deg: 0.0,
                kind: ElementKind::Mirror {
                    radius: -120.0,
                    conic: -4.0,
                    half_height: 16.5,
                    reflectivity: 0.99,
                    hole_half_height: 0.0,
                },
            },
            OpticalElement {
                id: 4,
                name: "Parabolic Primary (K=-1)".into(),
                enabled: true,
                position: Vec2::new(80.0, 0.0),
                angle_deg: 0.0,
                kind: ElementKind::Mirror {
                    radius: -240.0,
                    conic: -1.0,
                    half_height: 48.0,
                    reflectivity: 0.99,
                    hole_half_height: 10.0,
                },
            },
            OpticalElement {
                id: 5,
                name: "Cassegrain Focal Plane".into(),
                enabled: true,
                position: Vec2::new(120.0, 0.0),
                angle_deg: 0.0,
                kind: ElementKind::Detector { half_height: 16.0 },
            },
        ],
        next_id: 10,
        transforms_3d: BTreeMap::new(),
    }
}

fn preset_newtonian_telescope() -> Scene {
    // Parabolic primary at x = 100, R = -320 (f = 160 mm -> primary focus at x = -60).
    // 45 deg Newtonian flat secondary at x = -10, y = 0 folds focus 50 mm UP to (x = -10, y = +50)!
    Scene {
        name: "Newtonian Reflector Telescope".into(),
        description: "f = 160 mm parabolic primary mirror folded by a 45° diagonal flat secondary to an exact diffraction-free side focus at (-10, +50) mm.".into(),
        settings: SimulationSettings::default(),
        sources: vec![
            LightSource {
                id: 1,
                name: "Upper Starlight".into(),
                enabled: true,
                position: Vec2::new(-120.0, 30.0),
                angle_deg: 0.0,
                kind: SourceKind::Collimated {
                    beam_width: 20.0,
                    ray_count: 7,
                },
                spectrum: SpectrumMode::Monochromatic {
                    lambda_nm: LAMBDA_D,
                },
                polarization: PolarizationMode::Unpolarized,
                power_mw: 5.0,
            },
            LightSource {
                id: 2,
                name: "Lower Starlight".into(),
                enabled: true,
                position: Vec2::new(-120.0, -30.0),
                angle_deg: 0.0,
                kind: SourceKind::Collimated {
                    beam_width: 20.0,
                    ray_count: 7,
                },
                spectrum: SpectrumMode::Monochromatic {
                    lambda_nm: LAMBDA_D,
                },
                polarization: PolarizationMode::Unpolarized,
                power_mw: 5.0,
            },
        ],
        elements: vec![
            OpticalElement {
                id: 3,
                name: "Parabolic Primary (f=160mm)".into(),
                enabled: true,
                position: Vec2::new(100.0, 0.0),
                angle_deg: 0.0,
                kind: ElementKind::Mirror {
                    radius: -320.0,
                    conic: -1.0,
                    half_height: 48.0,
                    reflectivity: 0.99,
                    hole_half_height: 0.0,
                },
            },
            OpticalElement {
                id: 4,
                name: "Newtonian Diagonal (45°)".into(),
                enabled: true,
                position: Vec2::new(-10.0, 0.0),
                angle_deg: 45.0,
                kind: ElementKind::Mirror {
                    radius: 0.0,
                    conic: 0.0,
                    half_height: 25.5,
                    reflectivity: 0.99,
                    hole_half_height: 0.0,
                },
            },
            OpticalElement {
                id: 5,
                name: "Side Focus Sensor".into(),
                enabled: true,
                position: Vec2::new(-10.0, 50.0),
                angle_deg: 90.0,
                kind: ElementKind::Detector { half_height: 16.0 },
            },
        ],
        next_id: 10,
        transforms_3d: BTreeMap::new(),
    }
}

fn preset_dispersive_prism() -> Scene {
    Scene {
        name: "N-SF11 Dispersive Prism".into(),
        description: "60 deg N-SF11 dense flint prism (V_d = 25.68) splitting 7 visible wavelengths via exact Sellmeier dispersion.".into(),
        settings: SimulationSettings {
            trace_fresnel_ghosts: true,
            ..Default::default()
        },
        sources: vec![LightSource {
            id: 1,
            name: "White Pencil Beam".into(),
            enabled: true,
            position: Vec2::new(-95.0, -44.2),
            angle_deg: 35.0,
            kind: SourceKind::Collimated {
                beam_width: 2.0,
                ray_count: 3,
            },
            spectrum: SpectrumMode::Visible7,
            polarization: PolarizationMode::Unpolarized,
            power_mw: 10.0,
        }],
        elements: vec![
            OpticalElement {
                id: 2,
                name: "N-SF11 60° Prism".into(),
                enabled: true,
                position: Vec2::new(0.0, 0.0),
                angle_deg: 0.0,
                kind: ElementKind::Prism {
                    apex_deg: 60.0,
                    side_length: 75.0,
                    material: Material::NSf11,
                    coating: Coating::Uncoated,
                },
            },
            OpticalElement {
                id: 3,
                name: "Spectrum Screen".into(),
                enabled: true,
                position: Vec2::new(125.0, -64.0),
                angle_deg: -35.0,
                kind: ElementKind::Detector { half_height: 45.0 },
            },
        ],
        next_id: 10,
        transforms_3d: BTreeMap::new(),
    }
}

fn preset_brewster_tir() -> Scene {
    Scene {
        name: "Brewster Window & Porro TIR".into(),
        description: "Top: p-polarized laser hits N-BK7 slab at exact Brewster's angle (56.604 deg, Rp = 0 -> zero ghost!). Bottom: 90 deg Porro prism retroreflection via TIR.".into(),
        settings: SimulationSettings {
            trace_fresnel_ghosts: true,
            ..Default::default()
        },
        sources: vec![
            LightSource {
                id: 1,
                name: "Brewster Laser (p-Pol)".into(),
                enabled: true,
                position: Vec2::new(-120.0, 40.0),
                angle_deg: 0.0,
                kind: SourceKind::SingleRay,
                spectrum: SpectrumMode::Monochromatic {
                    lambda_nm: LAMBDA_D,
                },
                polarization: PolarizationMode::PPolarized,
                power_mw: 10.0,
            },
            LightSource {
                id: 2,
                name: "Porro TIR Beam".into(),
                enabled: true,
                position: Vec2::new(-120.0, -32.0),
                angle_deg: 0.0,
                kind: SourceKind::Collimated {
                    beam_width: 10.0,
                    ray_count: 5,
                },
                spectrum: SpectrumMode::Monochromatic { lambda_nm: 532.0 },
                polarization: PolarizationMode::Unpolarized,
                power_mw: 10.0,
            },
        ],
        elements: vec![
            OpticalElement {
                id: 3,
                name: "N-BK7 Brewster Plate".into(),
                enabled: true,
                position: Vec2::new(0.0, 40.0),
                angle_deg: 56.6038,
                kind: ElementKind::ThickLens {
                    r1: 0.0,
                    k1: 0.0,
                    r2: 0.0,
                    k2: 0.0,
                    thickness: 14.0,
                    half_height: 30.0,
                    material: Material::NBk7,
                    coating: Coating::Uncoated,
                    a4_front: 0.0,
                    a6_front: 0.0,
                    a4_back: 0.0,
                    a6_back: 0.0,
                },
            },
            OpticalElement {
                id: 4,
                name: "Porro 90° TIR Prism".into(),
                enabled: true,
                position: Vec2::new(15.0, -45.0),
                angle_deg: -90.0,
                kind: ElementKind::Prism {
                    apex_deg: 90.0,
                    side_length: 55.0,
                    material: Material::NBk7,
                    coating: Coating::IdealAR,
                },
            },
            OpticalElement {
                id: 5,
                name: "Brewster Detector".into(),
                enabled: true,
                position: Vec2::new(95.0, 40.0),
                angle_deg: 0.0,
                kind: ElementKind::Detector { half_height: 30.0 },
            },
        ],
        next_id: 10,
        transforms_3d: BTreeMap::new(),
    }
}

fn preset_malus_isolator() -> Scene {
    Scene {
        name: "Malus's Law & Quarter-Wave Optical Isolator".into(),
        description: "Top: Unpolarized 10 mW through 0° -> 45° -> 90° polarizers transmits 1.25 mW (12.5%); disable middle 45° polarizer to see 0 mW extinction! Bottom: 0° Polarizer + 45° λ/4 Waveplate + Mirror blocks 100% of back-reflected light.".into(),
        settings: SimulationSettings::default(),
        sources: vec![
            LightSource {
                id: 1,
                name: "Malus Test Beam (10 mW)".into(),
                enabled: true,
                position: Vec2::new(-120.0, 35.0),
                angle_deg: 0.0,
                kind: SourceKind::Collimated {
                    beam_width: 14.0,
                    ray_count: 5,
                },
                spectrum: SpectrumMode::Monochromatic { lambda_nm: 532.0 },
                polarization: PolarizationMode::Unpolarized,
                power_mw: 10.0,
            },
            LightSource {
                id: 2,
                name: "Isolator Laser (p-Pol)".into(),
                enabled: true,
                position: Vec2::new(-120.0, -35.0),
                angle_deg: 0.0,
                kind: SourceKind::SingleRay,
                spectrum: SpectrumMode::Monochromatic { lambda_nm: 632.8 },
                polarization: PolarizationMode::PPolarized,
                power_mw: 10.0,
            },
        ],
        elements: vec![
            OpticalElement {
                id: 3,
                name: "Pol 1 (0° p-Axis)".into(),
                enabled: true,
                position: Vec2::new(-50.0, 35.0),
                angle_deg: 0.0,
                kind: ElementKind::Waveplate {
                    half_height: 18.0,
                    kind: PolarizerKind::LinearPolarizer,
                    axis_deg: 0.0,
                },
            },
            OpticalElement {
                id: 4,
                name: "Pol 2 (45° Bridge)".into(),
                enabled: true,
                position: Vec2::new(10.0, 35.0),
                angle_deg: 0.0,
                kind: ElementKind::Waveplate {
                    half_height: 18.0,
                    kind: PolarizerKind::LinearPolarizer,
                    axis_deg: 45.0,
                },
            },
            OpticalElement {
                id: 5,
                name: "Pol 3 (90° s-Analyzer)".into(),
                enabled: true,
                position: Vec2::new(70.0, 35.0),
                angle_deg: 0.0,
                kind: ElementKind::Waveplate {
                    half_height: 18.0,
                    kind: PolarizerKind::LinearPolarizer,
                    axis_deg: 90.0,
                },
            },
            OpticalElement {
                id: 6,
                name: "Malus Power Meter".into(),
                enabled: true,
                position: Vec2::new(120.0, 35.0),
                angle_deg: 0.0,
                kind: ElementKind::Detector { half_height: 20.0 },
            },
            // Optical isolator on bottom rail (y = -35)
            OpticalElement {
                id: 7,
                name: "Isolator Polarizer (0°)".into(),
                enabled: true,
                position: Vec2::new(-45.0, -35.0),
                angle_deg: 0.0,
                kind: ElementKind::Waveplate {
                    half_height: 18.0,
                    kind: PolarizerKind::LinearPolarizer,
                    axis_deg: 0.0,
                },
            },
            OpticalElement {
                id: 8,
                name: "λ/4 Waveplate (45°)".into(),
                enabled: true,
                position: Vec2::new(20.0, -35.0),
                angle_deg: 0.0,
                kind: ElementKind::Waveplate {
                    half_height: 18.0,
                    kind: PolarizerKind::QuarterWavePlate,
                    axis_deg: 45.0,
                },
            },
            OpticalElement {
                id: 9,
                name: "Retro Mirror".into(),
                enabled: true,
                position: Vec2::new(90.0, -35.0),
                angle_deg: 0.0,
                kind: ElementKind::Mirror {
                    radius: 0.0,
                    conic: 0.0,
                    half_height: 18.0,
                    reflectivity: 1.0,
                    hole_half_height: 0.0,
                },
            },
        ],
        next_id: 15,
        transforms_3d: BTreeMap::new(),
    }
}

fn preset_keplerian_telescope() -> Scene {
    Scene {
        name: "Keplerian 3x Telescope".into(),
        description: "Afocal 3x beam reducer / Keplerian telescope: check the ABCD matrix (C ~ 0, D ~ -3.0x angular magnification).".into(),
        settings: SimulationSettings {
            trace_fresnel_ghosts: false,
            ..Default::default()
        },
        sources: vec![LightSource {
            id: 1,
            name: "Collimated Input".into(),
            enabled: true,
            position: Vec2::new(-140.0, 0.0),
            angle_deg: 0.0,
            kind: SourceKind::Collimated {
                beam_width: 36.0,
                ray_count: 11,
            },
            spectrum: SpectrumMode::Monochromatic {
                lambda_nm: LAMBDA_D,
            },
            polarization: PolarizationMode::Unpolarized,
            power_mw: 10.0,
        }],
        elements: vec![
            OpticalElement {
                id: 2,
                name: "Objective (f=150mm)".into(),
                enabled: true,
                position: Vec2::new(-80.0, 0.0),
                angle_deg: 0.0,
                kind: ElementKind::ThickLens {
                    r1: 153.97,
                    k1: 0.0,
                    r2: -153.97,
                    k2: 0.0,
                    thickness: 6.0,
                    half_height: 26.0,
                    material: Material::NBk7,
                    coating: Coating::IdealAR,
                    a4_front: 0.0,
                    a6_front: 0.0,
                    a4_back: 0.0,
                    a6_back: 0.0,
                },
            },
            OpticalElement {
                id: 3,
                name: "Eyepiece (f=50mm)".into(),
                enabled: true,
                position: Vec2::new(123.68, 0.0),
                angle_deg: 0.0,
                kind: ElementKind::ThickLens {
                    r1: 50.83,
                    k1: 0.0,
                    r2: -50.83,
                    k2: 0.0,
                    thickness: 5.0,
                    half_height: 16.0,
                    material: Material::NBk7,
                    coating: Coating::IdealAR,
                    a4_front: 0.0,
                    a6_front: 0.0,
                    a4_back: 0.0,
                    a6_back: 0.0,
                },
            },
            OpticalElement {
                id: 4,
                name: "Output Sensor".into(),
                enabled: true,
                position: Vec2::new(200.0, 0.0),
                angle_deg: 0.0,
                kind: ElementKind::Detector { half_height: 25.0 },
            },
        ],
        next_id: 10,
        transforms_3d: BTreeMap::new(),
    }
}

fn preset_grating_spectrometer() -> Scene {
    Scene {
        name: "Diffraction Grating (600 l/mm)".into(),
        description: "Transmission grating separating F-d-C wavelengths into m = 0, +/-1, +/-2 orders via sin(theta_m) = sin(theta_i) + m*lambda*G.".into(),
        settings: SimulationSettings {
            trace_fresnel_ghosts: false,
            ..Default::default()
        },
        sources: vec![LightSource {
            id: 1,
            name: "Slit Beam F-d-C".into(),
            enabled: true,
            position: Vec2::new(-110.0, 0.0),
            angle_deg: 0.0,
            kind: SourceKind::Collimated {
                beam_width: 3.0,
                ray_count: 3,
            },
            spectrum: SpectrumMode::FraunhoferFDC,
            polarization: PolarizationMode::Unpolarized,
            power_mw: 10.0,
        }],
        elements: vec![
            OpticalElement {
                id: 2,
                name: "600 l/mm Grating".into(),
                enabled: true,
                position: Vec2::new(-20.0, 0.0),
                angle_deg: 0.0,
                kind: ElementKind::Grating {
                    half_height: 30.0,
                    lines_per_mm: 600.0,
                    max_order: 2,
                    mode: GratingMode::Transmission,
                },
            },
            OpticalElement {
                id: 3,
                name: "Spectrometer Array".into(),
                enabled: true,
                position: Vec2::new(110.0, 0.0),
                angle_deg: 0.0,
                kind: ElementKind::Detector { half_height: 110.0 },
            },
        ],
        next_id: 10,
        transforms_3d: BTreeMap::new(),
    }
}

fn preset_michelson_interferometer() -> Scene {
    Scene {
        name: "Michelson Interferometer".into(),
        description: "50/50 beam splitter recombines two 100 mm arms coherently on Detector. Nudge Mirror 2 with Shift+Arrows (0.05 mm) or edit x to watch Coherent Power oscillate!".into(),
        settings: SimulationSettings {
            max_bounces: 16,
            ..Default::default()
        },
        sources: vec![LightSource {
            id: 1,
            name: "He-Ne Laser (632.8 nm)".into(),
            enabled: true,
            position: Vec2::new(-110.0, 0.0),
            angle_deg: 0.0,
            kind: SourceKind::SingleRay,
            spectrum: SpectrumMode::Monochromatic { lambda_nm: 632.8 },
            polarization: PolarizationMode::Unpolarized,
            power_mw: 10.0,
        }],
        elements: vec![
            OpticalElement {
                id: 2,
                name: "50/50 Beam Splitter".into(),
                enabled: true,
                position: Vec2::new(0.0, 0.0),
                angle_deg: -45.0,
                kind: ElementKind::BeamSplitter {
                    half_height: 30.0,
                    reflectivity: 0.5,
                },
            },
            OpticalElement {
                id: 3,
                name: "Mirror 1 (Fixed Arm)".into(),
                enabled: true,
                position: Vec2::new(100.0, 0.0),
                angle_deg: 0.0,
                kind: ElementKind::Mirror {
                    radius: 0.0,
                    conic: 0.0,
                    half_height: 22.0,
                    reflectivity: 1.0,
                    hole_half_height: 0.0,
                },
            },
            OpticalElement {
                id: 4,
                name: "Mirror 2 (Scan Arm)".into(),
                enabled: true,
                position: Vec2::new(0.0, 100.0),
                angle_deg: 90.0,
                kind: ElementKind::Mirror {
                    radius: 0.0,
                    conic: 0.0,
                    half_height: 22.0,
                    reflectivity: 1.0,
                    hole_half_height: 0.0,
                },
            },
            OpticalElement {
                id: 5,
                name: "Interferometer Photodiode".into(),
                enabled: true,
                position: Vec2::new(0.0, -90.0),
                angle_deg: 90.0,
                kind: ElementKind::Detector { half_height: 25.0 },
            },
        ],
        next_id: 10,
        transforms_3d: BTreeMap::new(),
    }
}

fn preset_periscope_3d() -> Scene {
    let n = Material::NLak9.refractive_index(532.0);
    let f = 60.0;
    let r2 = -(n - 1.0) * f;
    let k2 = -(n * n);
    let mut transforms_3d = BTreeMap::new();
    transforms_3d.insert(1, Transform3D { z_mm: -18.0, pitch_deg: 0.0, extrude_half_z: 0.0 });
    transforms_3d.insert(2, Transform3D { z_mm: -18.0, pitch_deg: -45.0, extrude_half_z: 0.0 });
    transforms_3d.insert(3, Transform3D { z_mm: 26.0, pitch_deg: -45.0, extrude_half_z: 0.0 });
    transforms_3d.insert(4, Transform3D { z_mm: 26.0, pitch_deg: 0.0, extrude_half_z: 0.0 });
    transforms_3d.insert(5, Transform3D { z_mm: 26.0, pitch_deg: 0.0, extrude_half_z: 0.0 });

    Scene {
        name: "3D Optical Periscope & Elevated Asphere".into(),
        description: "True 3D out-of-plane bench: switch to 3D mode (key [3]) to see 45° pitched mirrors lift a 532 nm beam +44 mm in Z into an elevated hyperbolic lens!".into(),
        settings: SimulationSettings {
            trace_fresnel_ghosts: false,
            ..Default::default()
        },
        sources: vec![LightSource {
            id: 1,
            name: "Lower 532nm Beam (z=-18)".into(),
            enabled: true,
            position: Vec2::new(-95.0, 0.0),
            angle_deg: 0.0,
            kind: SourceKind::Collimated {
                beam_width: 16.0,
                ray_count: 13,
            },
            spectrum: SpectrumMode::Monochromatic { lambda_nm: 532.0 },
            polarization: PolarizationMode::Unpolarized,
            power_mw: 10.0,
        }],
        elements: vec![
            OpticalElement {
                id: 2,
                name: "Lower Periscope Mirror (-45° pitch)".into(),
                enabled: true,
                position: Vec2::new(-25.0, 0.0),
                angle_deg: 0.0,
                kind: ElementKind::Mirror {
                    radius: 0.0,
                    conic: 0.0,
                    half_height: 18.0,
                    reflectivity: 0.99,
                    hole_half_height: 0.0,
                },
            },
            OpticalElement {
                id: 3,
                name: "Upper Periscope Mirror (-45° pitch)".into(),
                enabled: true,
                position: Vec2::new(-25.0, 0.0),
                angle_deg: 0.0,
                kind: ElementKind::Mirror {
                    radius: 0.0,
                    conic: 0.0,
                    half_height: 18.0,
                    reflectivity: 0.99,
                    hole_half_height: 0.0,
                },
            },
            OpticalElement {
                id: 4,
                name: "Elevated N-LAK9 Asphere (z=+26)".into(),
                enabled: true,
                position: Vec2::new(35.0, 0.0),
                angle_deg: 0.0,
                kind: ElementKind::ThickLens {
                    r1: 0.0,
                    k1: 0.0,
                    r2,
                    k2,
                    thickness: 8.0,
                    half_height: 20.0,
                    material: Material::NLak9,
                    coating: Coating::IdealAR,
                    a4_front: 0.0,
                    a6_front: 0.0,
                    a4_back: 0.0,
                    a6_back: 0.0,
                },
            },
            OpticalElement {
                id: 5,
                name: "Elevated 3D Sensor (z=+26)".into(),
                enabled: true,
                position: Vec2::new(99.0, 0.0),
                angle_deg: 0.0,
                kind: ElementKind::Detector { half_height: 16.0 },
            },
        ],
        next_id: 10,
        transforms_3d,
    }
}

fn preset_studio_prism_caustic() -> Scene {
    // Tall slender upright 60 deg Schott N-F2 flint crystal prism standing flush on a studio sweep.
    // Flat back face at +Y, front vertical ridge pointing toward the camera (angle = 182 deg).
    // Collimated studio white beam enters along 232 deg (from upper-right toward lower-left,
    // aligned with the dramatic diagonal gobo shadow): primary refraction blazes a 10.7 deg
    // continuous Sellmeier rainbow diagonally down-right across the velvet-black shadow, while
    // internal Fresnel reflection exits out the right face as an achromatic horizontal white ribbon!
    let mut transforms_3d = BTreeMap::new();
    transforms_3d.insert(
        2,
        Transform3D {
            z_mm: 0.0,
            pitch_deg: 0.0,
            extrude_half_z: 54.0,
        },
    );

    Scene {
        name: "Studio Crystal Prism & Rainbow Caustic".into(),
        description: "Continuous-spectrum photon-mapped rainbow caustic + achromatic internal Fresnel ribbon + multi-bounce spectral crystal glass path tracing on a high-contrast studio tabletop.".into(),
        settings: SimulationSettings {
            trace_fresnel_ghosts: true,
            max_bounces: 14,
            ..Default::default()
        },
        sources: vec![LightSource {
            id: 1,
            name: "Studio White Collimator".into(),
            enabled: true,
            position: Vec2::new(105.0, 134.0),
            angle_deg: 232.0,
            kind: SourceKind::Collimated {
                beam_width: 24.0,
                ray_count: 7,
            },
            spectrum: SpectrumMode::Visible7,
            polarization: PolarizationMode::Unpolarized,
            power_mw: 20.0,
        }],
        elements: vec![OpticalElement {
            id: 2,
            name: "N-F2 Crystal Prism (108mm Tall)".into(),
            enabled: true,
            position: Vec2::new(0.0, 0.0),
            angle_deg: 182.0,
            kind: ElementKind::Prism {
                apex_deg: 60.0,
                side_length: 38.0,
                material: Material::NF2,
                coating: Coating::Uncoated,
            },
        }],
        next_id: 10,
        transforms_3d,
    }
}
