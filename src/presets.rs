use crate::optics::elements::{
    Coating, ElementKind, GratingMode, LightSource, OpticalElement, PolarizationMode, Scene,
    SimulationSettings, SourceKind, SpectrumMode,
};
use crate::optics::material::Material;
use crate::optics::{Vec2, LAMBDA_D};

pub struct PresetInfo {
    pub id: &'static str,
    pub name: &'static str,
    pub summary: &'static str,
}

pub const PRESETS: &[PresetInfo] = &[
    PresetInfo {
        id: "biconvex_aberration",
        name: "1. Thick Biconvex Lens (Spherical + Chromatic)",
        summary: "N-BK7 f~100 mm singlet with Fraunhofer F-d-C wavelengths showing real spherical & chromatic aberration.",
    },
    PresetInfo {
        id: "achromatic_doublet",
        name: "2. Fraunhofer Achromatic Doublet (N-BK7 / N-F2)",
        summary: "Cemented crown+flint doublet engineered so F (486 nm) and C (656 nm) foci coincide to < 0.05 mm.",
    },
    PresetInfo {
        id: "parabolic_mirror",
        name: "3. Parabolic Reflector (Zero Spherical Aberration)",
        summary: "Conic K = -1 parabolic mirror focusing collimated light to an exact point (OPD = 0, Strehl = 1.0).",
    },
    PresetInfo {
        id: "dispersive_prism",
        name: "4. N-SF11 Dispersive Prism Spectrometer",
        summary: "60 deg dense flint prism splitting 7-wavelength white light via exact Sellmeier dispersion.",
    },
    PresetInfo {
        id: "brewster_tir",
        name: "5. Total Internal Reflection & Brewster Plate",
        summary: "p-polarized laser probing exact Brewster's angle (Rp = 0) on N-BK7 slab and TIR in a 90 deg Porro prism.",
    },
    PresetInfo {
        id: "keplerian_telescope",
        name: "6. Keplerian 3x Beam Expander / Telescope",
        summary: "Afocal two-lens system (f1 = 150 mm, f2 = 50 mm) with ABCD C ~ 0 and exact -3x angular magnification.",
    },
    PresetInfo {
        id: "grating_spectrometer",
        name: "7. Diffraction Grating Spectrometer (600 l/mm)",
        summary: "Transmission grating resolving polychromatic light into m = 0, +/-1, +/-2 diffraction orders.",
    },
    PresetInfo {
        id: "michelson_interferometer",
        name: "8. Beamsplitter Interferometer (OPL Probe)",
        summary: "50/50 beam splitter and dual mirrors recombining paths onto a detector with exact OPL spread readout.",
    },
];

pub fn build_preset(id: &str) -> Scene {
    match id {
        "achromatic_doublet" => preset_achromatic_doublet(),
        "parabolic_mirror" => preset_parabolic_mirror(),
        "dispersive_prism" => preset_dispersive_prism(),
        "brewster_tir" => preset_brewster_tir(),
        "keplerian_telescope" => preset_keplerian_telescope(),
        "grating_spectrometer" => preset_grating_spectrometer(),
        "michelson_interferometer" => preset_michelson_interferometer(),
        _ => preset_biconvex_aberration(),
    }
}

fn preset_biconvex_aberration() -> Scene {
    Scene {
        name: "Thick Biconvex Lens (N-BK7)".into(),
        description: "Compare spherical & chromatic aberration against Preset 2 (Achromatic Doublet). Try sliding the Detector or switching Conic K.".into(),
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
    }
}

fn preset_achromatic_doublet() -> Scene {
    // Fraunhofer cemented doublet (N-BK7 crown + N-F2 flint), thick-lens tuned for EFL ~ 100 mm
    // and F-line (486.13 nm) = C-line (656.27 nm) paraxial back focus (|LCA| < 0.05 mm) + low spherical aberration.
    Scene {
        name: "Fraunhofer Achromatic Doublet".into(),
        description: "Cemented N-BK7 + N-F2 doublet: F (486 nm) and C (656 nm) converge to the same focus while spherical aberration is minimized.".into(),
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
    }
}

fn preset_parabolic_mirror() -> Scene {
    Scene {
        name: "Parabolic Mirror (K = -1)".into(),
        description: "Change Conic K from -1.0 (parabola, exact point focus, Strehl = 1.0) to 0.0 (sphere) to measure spherical aberration and caustic formation.".into(),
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
            },
        }],
        next_id: 10,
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
            name: "White Narrow Beam".into(),
            enabled: true,
            position: Vec2::new(-110.0, -25.0),
            angle_deg: 18.0,
            kind: SourceKind::Collimated {
                beam_width: 4.0,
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
                position: Vec2::new(130.0, -55.0),
                angle_deg: -35.0,
                kind: ElementKind::Detector { half_height: 55.0 },
            },
        ],
        next_id: 10,
    }
}

fn preset_brewster_tir() -> Scene {
    // Brewster angle for Air/Vacuum -> N-BK7 at d-line: atan(1.5168) = 56.6038 deg.
    // Tilt slab by 56.6038 deg so horizontal p-polarized laser hits at exact Brewster's angle (Rp = 0, no reflection!).
    Scene {
        name: "Brewster Window & Porro TIR".into(),
        description: "Top: p-polarized laser hits N-BK7 slab at exact Brewster's angle (56.604 deg, Rp = 0 -> zero ghost!). Switch polarization to s-Pol to see reflection appear. Bottom: 90 deg Porro prism retroreflection via Total Internal Reflection.".into(),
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
    }
}

fn preset_keplerian_telescope() -> Scene {
    // Two N-BK7 symmetric biconvex thick lenses:
    // Objective: R1=+153.5, R2=-153.5, t=6.0 -> EFL ~ 150 mm, H1/H2 ~ +-2.0 mm.
    // Eyepiece:  R1=+50.5,  R2=-50.5,  t=5.0 -> EFL ~ 50 mm,  H1/H2 ~ +-1.7 mm.
    // Spacing H2(obj) to H1(eye) = EFL1 + EFL2 -> afocal (ABCD C ~ 0, angular mag ~ -3x).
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
    }
}

fn preset_michelson_interferometer() -> Scene {
    Scene {
        name: "Michelson Interferometer".into(),
        description: "50/50 beam splitter splits laser into two equal arms (100 mm each) and recombines on Detector. Shift Mirror 1 by 0.01 mm and inspect exact OPL spread!".into(),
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
    }
}
