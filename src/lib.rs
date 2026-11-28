pub mod optics;
pub mod presets;
pub mod ui;

#[cfg(test)]
mod tests {
    use crate::optics::analysis::analyze_optics;
    use crate::optics::elements::{
        Coating, ElementKind, GratingMode, LightSource, OpticalElement, PolarizationMode, Scene,
        SimulationSettings, SourceKind, SpectrumMode,
    };
    use crate::optics::material::{brewster_angle_rad, critical_angle_rad, fresnel_reflectance, Material};
    use crate::optics::paraxial::{analyze_system_paraxial, element_paraxial};
    use crate::optics::tracer::trace_scene;
    use crate::optics::{Vec2, LAMBDA_D};
    use crate::presets::build_preset;

    #[test]
    fn sellmeier_glasses_match_schott_datasheets() {
        // N-BK7: n_d = 1.51680, V_d = 64.17
        assert!((Material::NBk7.nd() - 1.51680).abs() < 2e-5);
        assert!((Material::NBk7.abbe_vd().unwrap() - 64.17).abs() < 0.05);

        // N-SF11 (Schott N-series): n_d = 1.78472, V_d = 25.68
        assert!((Material::NSf11.nd() - 1.78472).abs() < 3e-5);
        assert!((Material::NSf11.abbe_vd().unwrap() - 25.68).abs() < 0.05);

        // N-F2 (Schott): n_d = 1.62005, V_d = 36.43
        assert!((Material::NF2.nd() - 1.62005).abs() < 3e-5);
        assert!((Material::NF2.abbe_vd().unwrap() - 36.43).abs() < 0.05);

        // Fused Silica (Malitson 1965): n_d = 1.45846, V_d = 67.82
        assert!((Material::FusedSilica.nd() - 1.45846).abs() < 3e-5);
        assert!((Material::FusedSilica.abbe_vd().unwrap() - 67.82).abs() < 0.05);

        // CaF2 (Malitson 1963): n_d = 1.43385, V_d = 95.00
        assert!((Material::CaF2.nd() - 1.43385).abs() < 5e-5);
        assert!((Material::CaF2.abbe_vd().unwrap() - 95.00).abs() < 0.10);

        // Custom Cauchy reproduces exact nd and Abbe number
        let custom = Material::Custom { nd: 1.60, abbe_vd: 45.0 };
        assert!((custom.nd() - 1.60).abs() < 1e-12);
        assert!((custom.abbe_vd().unwrap() - 45.0).abs() < 1e-10);
    }

    #[test]
    fn fresnel_brewster_and_tir_exact() {
        let n1 = 1.0;
        let n2 = Material::NBk7.nd();
        let theta_b = brewster_angle_rad(n1, n2);
        let (rs, rp, cos_t) = fresnel_reflectance(n1, n2, theta_b.cos());
        assert!(cos_t.is_some());
        assert!(rp < 1e-15, "Rp at Brewster angle must be 0, got {rp}");
        assert!(rs > 0.10, "Rs at Brewster angle must remain significant");

        // Normal incidence R = ((n1 - n2)/(n1 + n2))^2
        let (rs0, rp0, _) = fresnel_reflectance(n1, n2, 1.0);
        let expected_r0 = ((n1 - n2) / (n1 + n2)).powi(2);
        assert!((rs0 - expected_r0).abs() < 1e-14);
        assert!((rp0 - expected_r0).abs() < 1e-14);

        // Critical angle & TIR
        let theta_c = critical_angle_rad(n2, n1).unwrap();
        let (rs_tir, rp_tir, ct_tir) = fresnel_reflectance(n2, n1, (theta_c + 1e-4).cos());
        assert!(ct_tir.is_none());
        assert_eq!(rs_tir, 1.0);
        assert_eq!(rp_tir, 1.0);
    }

    #[test]
    fn thick_lens_lensmaker_and_abcd_det_exact() {
        let lens = OpticalElement {
            id: 1,
            name: "Test".into(),
            enabled: true,
            position: Vec2::new(10.0, 0.0),
            angle_deg: 0.0,
            kind: ElementKind::ThickLens {
                r1: 100.0,
                k1: 0.0,
                r2: -80.0,
                k2: 0.0,
                thickness: 12.0,
                half_height: 25.0,
                material: Material::NBk7,
                coating: Coating::IdealAR,
            },
        };
        let n = Material::NBk7.nd();
        let expected_phi =
            (n - 1.0) * (1.0 / 100.0 - 1.0 / (-80.0) + (n - 1.0) * 12.0 / (n * 100.0 * (-80.0)));
        let expected_efl = 1.0 / expected_phi;

        let p = element_paraxial(&lens, Material::Vacuum, LAMBDA_D).unwrap();
        assert!((p.abcd.det() - 1.0).abs() < 1e-13);
        assert!((p.efl_mm.unwrap() - expected_efl).abs() < 1e-11);
    }

    #[test]
    fn parabolic_mirror_has_zero_spherical_aberration_and_zero_opd() {
        let scene = build_preset("parabolic_mirror");
        let trace = trace_scene(&scene);
        let analysis = analyze_optics(&scene, &trace);
        let focus = analysis.focus.expect("parabolic mirror must focus");

        // Mirror at x = 80, R = -200 => exact focus at x = 80 - 100 = -20.0 mm
        assert!(
            (focus.best_focus_pos.x - (-20.0)).abs() < 1e-9,
            "expected x = -20.0, got {}",
            focus.best_focus_pos.x
        );
        assert!(
            focus.rms_spot_radius_um < 1e-6,
            "parabolic mirror RMS spot must be ~0 um, got {}",
            focus.rms_spot_radius_um
        );
        assert!(
            focus.opd_pv_waves.unwrap() < 1e-6,
            "parabolic mirror OPD PV must be ~0 waves, got {:?}",
            focus.opd_pv_waves
        );
        assert!(
            (focus.strehl_ratio.unwrap() - 1.0).abs() < 1e-6,
            "parabolic mirror Strehl must be 1.0"
        );
    }

    #[test]
    fn prism_minimum_deviation_matches_exact_formula() {
        // Equilateral 60 deg N-SF11 prism at d-line:
        // delta_min = 2 * asin(n * sin(30 deg)) - 60 deg.
        // Incidence angle at minimum deviation: theta_i = asin(n * sin(30 deg)).
        let n = Material::NSf11.nd();
        let alpha = 60.0_f64.to_radians();
        let theta_i = (n * (0.5 * alpha).sin()).asin();
        let expected_delta = 2.0 * theta_i - alpha;

        // Left face of equilateral prism (bottom-left to top) has outward normal pointing at 150 deg (angle 30 deg above -x).
        // Wait: inward normal points at -30 deg; ray entering at incidence theta_i below that inward normal has angle (theta_i - 30 deg).
        let ray_angle_deg = (theta_i - 30.0_f64.to_radians()).to_degrees();

        let scene = Scene {
            name: "Prism Min Dev Test".into(),
            description: String::new(),
            settings: SimulationSettings {
                trace_fresnel_ghosts: false,
                ..Default::default()
            },
            sources: vec![LightSource {
                id: 1,
                name: "Laser".into(),
                enabled: true,
                // Aim slightly above centroid (0, +8 mm) so the ray enters cleanly through the left prism face.
                position: Vec2::new(-80.0, 8.0 - 80.0 * ray_angle_deg.to_radians().tan()),
                angle_deg: ray_angle_deg,
                kind: SourceKind::SingleRay,
                spectrum: SpectrumMode::Monochromatic {
                    lambda_nm: LAMBDA_D,
                },
                polarization: PolarizationMode::Unpolarized,
                power_mw: 1.0,
            }],
            elements: vec![OpticalElement {
                id: 2,
                name: "Prism".into(),
                enabled: true,
                position: Vec2::ZERO,
                angle_deg: 0.0,
                kind: ElementKind::Prism {
                    apex_deg: 60.0,
                    side_length: 80.0,
                    material: Material::NSf11,
                    coating: Coating::IdealAR,
                },
            }],
            next_id: 5,
        };

        let trace = trace_scene(&scene);
        let exit = trace
            .segments
            .iter()
            .find(|s| s.is_terminal && !s.is_ghost)
            .expect("exit ray");
        let in_dir = Vec2::from_angle(ray_angle_deg.to_radians());
        let actual_delta = in_dir.dot(exit.dir).clamp(-1.0, 1.0).acos();
        assert!(
            (actual_delta - expected_delta).abs() < 1e-10,
            "prism min deviation mismatch: actual={}, expected={}",
            actual_delta.to_degrees(),
            expected_delta.to_degrees()
        );
    }

    #[test]
    fn grating_equation_exact() {
        // Normal incidence on 600 lines/mm transmission grating at lambda = 587.5618 nm:
        // sin(theta_1) = 1 * 587.5618e-6 * 600 = 0.35253708.
        let g = 600.0;
        let scene = Scene {
            name: "Grating Test".into(),
            description: String::new(),
            settings: SimulationSettings::default(),
            sources: vec![LightSource {
                id: 1,
                name: "Laser".into(),
                enabled: true,
                position: Vec2::new(-50.0, 0.0),
                angle_deg: 0.0,
                kind: SourceKind::SingleRay,
                spectrum: SpectrumMode::Monochromatic {
                    lambda_nm: LAMBDA_D,
                },
                polarization: PolarizationMode::Unpolarized,
                power_mw: 1.0,
            }],
            elements: vec![OpticalElement {
                id: 2,
                name: "Grating".into(),
                enabled: true,
                position: Vec2::ZERO,
                angle_deg: 0.0,
                kind: ElementKind::Grating {
                    half_height: 20.0,
                    lines_per_mm: g,
                    max_order: 2,
                    mode: GratingMode::Transmission,
                },
            }],
            next_id: 5,
        };

        let trace = trace_scene(&scene);
        let expected_sin1 = LAMBDA_D * 1e-6 * g;
        let expected_sin2 = 2.0 * expected_sin1;
        let mut found_1 = false;
        let mut found_2 = false;
        let mut power_sum = 0.0;
        for seg in trace.segments.iter().filter(|s| s.is_terminal) {
            power_sum += seg.total_power_mw();
            if (seg.dir.y - expected_sin1).abs() < 1e-11 {
                found_1 = true;
            }
            if (seg.dir.y - expected_sin2).abs() < 1e-11 {
                found_2 = true;
            }
        }
        assert!(found_1, "missing exact +1 diffraction order");
        assert!(found_2, "missing exact +2 diffraction order");
        assert!((power_sum - 1.0).abs() < 1e-12, "grating must conserve energy");
    }

    #[test]
    fn achromatic_doublet_strongly_reduces_chromatic_aberration() {
        let singlet = build_preset("biconvex_aberration");
        let doublet = build_preset("achromatic_doublet");

        let p_singlet = analyze_system_paraxial(&singlet, LAMBDA_D).unwrap();
        let p_doublet = analyze_system_paraxial(&doublet, LAMBDA_D).unwrap();

        let lca_singlet = p_singlet.paraxial_lca_fc_mm.unwrap().abs();
        let lca_doublet = p_doublet.paraxial_lca_fc_mm.unwrap().abs();
        assert!(
            lca_singlet > 1.2,
            "singlet should have noticeable LCA (>1.2mm), got {lca_singlet}"
        );
        assert!(
            lca_doublet < 0.15,
            "achromatic doublet should have tiny LCA (<0.15mm), got {lca_doublet}"
        );
    }

    #[test]
    fn keplerian_telescope_is_afocal_with_3x_magnification() {
        let scope = build_preset("keplerian_telescope");
        let p = analyze_system_paraxial(&scope, LAMBDA_D).unwrap();
        assert!(
            p.abcd.c.abs() < 5e-4,
            "Keplerian telescope should be nearly afocal (C ~ 0), got C = {}",
            p.abcd.c
        );
        assert!(
            (p.abcd.d - (-3.0)).abs() < 0.05,
            "Keplerian telescope angular mag D should be ~ -3.0, got {}",
            p.abcd.d
        );
        assert!((p.abcd.det() - 1.0).abs() < 1e-12);
    }

    #[test]
    fn michelson_interferometer_equal_arms_zero_opl_difference() {
        let scene = build_preset("michelson_interferometer");
        let trace = trace_scene(&scene);
        let analysis = analyze_optics(&scene, &trace);
        let det = analysis.detector.expect("interferometer detector");
        assert_eq!(det.hit_count, 2, "two recombined beams should hit detector");
        assert!(
            det.opl_spread_um < 1e-6,
            "equal-arm interferometer must have ~0 OPL spread, got {} um",
            det.opl_spread_um
        );
        // 50/50 split twice => each arm carries 25% => 50% total power at output port
        assert!((det.throughput_pct - 50.0).abs() < 1e-6);
    }

    #[test]
    fn brewster_plate_zero_p_reflection() {
        let scene = build_preset("brewster_tir");
        let trace = trace_scene(&scene);
        // Source 1 is p-polarized at exact Brewster's angle on N-BK7 slab -> zero ghost rays from source 1!
        let src1_ghosts = trace
            .segments
            .iter()
            .filter(|s| s.source_id == 1 && s.is_ghost)
            .count();
        assert_eq!(
            src1_ghosts, 0,
            "p-polarized ray at Brewster angle should produce zero Fresnel ghost reflections"
        );
    }
}
