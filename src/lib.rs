pub mod cli;
pub mod export;
pub mod optics;
pub mod presets;
pub mod render3d;
pub mod tauri_app;
pub mod ui;

#[cfg(test)]
mod tests {
    use crate::cli::{execute_cli, parse_args, CliOutcome};
    use crate::export::{render_scene_png, render_scene_svg};
    use crate::optics::analysis::analyze_optics;
    use crate::optics::elements::{
        Coating, ElementKind, GratingMode, LightSource, OpticalElement, PolarizationMode, Scene,
        SimulationSettings, SourceKind, SpectrumMode,
    };
    use crate::optics::material::{
        brewster_angle_rad, critical_angle_rad, fresnel_reflectance, Material,
    };
    use crate::optics::optimizer::{optimize_scene, OptimizationKind};
    use crate::optics::paraxial::{analyze_system_paraxial, element_paraxial};
    use crate::optics::tracer::trace_scene;
    use crate::optics::{Stokes, Vec2, LAMBDA_D};
    use crate::presets::build_preset;

    #[test]
    fn sellmeier_glasses_match_schott_datasheets() {
        assert!((Material::NBk7.nd() - 1.51680).abs() < 2e-5);
        assert!((Material::NBk7.abbe_vd().unwrap() - 64.17).abs() < 0.05);

        assert!((Material::NSf11.nd() - 1.78472).abs() < 3e-5);
        assert!((Material::NSf11.abbe_vd().unwrap() - 25.68).abs() < 0.05);

        assert!((Material::NF2.nd() - 1.62005).abs() < 3e-5);
        assert!((Material::NF2.abbe_vd().unwrap() - 36.43).abs() < 0.05);

        assert!((Material::FusedSilica.nd() - 1.45846).abs() < 3e-5);
        assert!((Material::FusedSilica.abbe_vd().unwrap() - 67.82).abs() < 0.05);

        assert!((Material::CaF2.nd() - 1.43385).abs() < 5e-5);
        assert!((Material::CaF2.abbe_vd().unwrap() - 95.00).abs() < 0.10);

        // Normal dispersion requires group index n_g > phase index n_d
        assert!(Material::NBk7.group_index(LAMBDA_D) > Material::NBk7.nd());

        let custom = Material::Custom {
            nd: 1.60,
            abbe_vd: 45.0,
        };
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
        assert!(rp < 1e-15);
        assert!(rs > 0.10);

        let (rs0, rp0, _) = fresnel_reflectance(n1, n2, 1.0);
        let expected_r0 = ((n1 - n2) / (n1 + n2)).powi(2);
        assert!((rs0 - expected_r0).abs() < 1e-14);
        assert!((rp0 - expected_r0).abs() < 1e-14);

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
                a4_front: 0.0,
                a6_front: 0.0,
                a4_back: 0.0,
                a6_back: 0.0,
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

        assert!((focus.best_focus_pos.x - (-20.0)).abs() < 1e-9);
        assert!(focus.rms_spot_radius_um < 1e-6);
        assert!(focus.opd_pv_waves.unwrap() < 1e-6);
        assert!((focus.strehl_ratio.unwrap() - 1.0).abs() < 1e-6);
    }

    #[test]
    fn hyperbolic_asphere_singlet_is_diffraction_perfect() {
        let mut scene = build_preset("aspheric_collimator");
        // Disable detector to inspect exact free-space best focus & OPD
        scene.elements[1].enabled = false;
        let trace = trace_scene(&scene);
        let analysis = analyze_optics(&scene, &trace);
        let focus = analysis.focus.expect("asphere focus");
        assert!(
            focus.rms_spot_radius_um < 1e-5,
            "Cartesian hyperbolic plano-convex singlet must have ~0 spherical aberration, got {} um",
            focus.rms_spot_radius_um
        );
        assert!((focus.strehl_ratio.unwrap() - 1.0).abs() < 1e-5);
    }

    #[test]
    fn cassegrain_telescope_efl_360mm_and_zero_spherical_aberration() {
        let mut scene = build_preset("cassegrain_telescope");
        let p = analyze_system_paraxial(&scene, LAMBDA_D).expect("cassegrain paraxial");
        assert!(
            (p.efl_mm.unwrap() - 360.0).abs() < 1e-9,
            "Cassegrain EFL should be 360 mm, got {:?}",
            p.efl_mm
        );
        assert!(
            (p.f2_world_x.unwrap() - 120.0).abs() < 1e-9,
            "Cassegrain paraxial focus should be at x = +120.0 mm, got {:?}",
            p.f2_world_x
        );

        // Verify ray-traced spot at detector (x = 120.0) has zero spherical aberration
        let trace = trace_scene(&scene);
        let analysis = analyze_optics(&scene, &trace);
        let det = analysis.detector.expect("cassegrain detector");
        assert_eq!(det.hit_count, 18);
        assert!(
            det.rms_spot_radius_um < 1e-4,
            "Cassegrain K1=-1, K2=-4 must focus to <0.0001 um spot, got {} um",
            det.rms_spot_radius_um
        );

        // Also check free-space focus finder
        scene.elements[2].enabled = false;
        let tr2 = trace_scene(&scene);
        let an2 = analyze_optics(&scene, &tr2);
        assert!((an2.focus.unwrap().best_focus_pos.x - 120.0).abs() < 1e-6);
    }

    #[test]
    fn malus_three_polarizer_and_quarter_wave_optical_isolator_exact() {
        let mut scene = build_preset("malus_isolator");
        let trace = trace_scene(&scene);
        let analysis = analyze_optics(&scene, &trace);
        let det = analysis.detector.expect("Malus detector");

        // Unpolarized 10 mW -> 0 deg (5 mW) -> 45 deg (2.5 mW) -> 90 deg (1.25 mW = 12.5%!)
        assert!((det.total_power_mw - 1.25).abs() < 1e-9);
        assert!((det.dop - 1.0).abs() < 1e-9);

        // Bottom rail: p-polarized laser -> 0 deg polarizer -> 45 deg QWP -> Mirror -> 45 deg QWP (becomes s-pol!) -> blocked 100% by 0 deg polarizer!
        let leaked_past_isolator = trace
            .segments
            .iter()
            .filter(|s| s.source_id == 2 && s.dir.x < -0.5 && s.end.x < -46.0)
            .count();
        assert_eq!(
            leaked_past_isolator, 0,
            "Quarter-wave optical isolator must block 100% of back-reflected light"
        );

        // Disable middle 45 deg bridge polarizer -> crossed 0 deg & 90 deg polarizers give 0 mW!
        scene.elements[1].enabled = false;
        let trace_crossed = trace_scene(&scene);
        let det_crossed = analyze_optics(&scene, &trace_crossed).detector.unwrap();
        assert_eq!(det_crossed.hit_count, 0);
        assert!(det_crossed.total_power_mw < 1e-12);

        // Direct Stokes QWP circular test
        let s_circ = Stokes::linear_deg(4.0, 0.0)
            .apply_waveplate(45.0, std::f64::consts::FRAC_PI_2);
        assert!(s_circ.docp().abs() > 0.999999);
    }

    #[test]
    fn prism_minimum_deviation_matches_exact_formula() {
        let n = Material::NSf11.nd();
        let alpha = 60.0_f64.to_radians();
        let theta_i = (n * (0.5 * alpha).sin()).asin();
        let expected_delta = 2.0 * theta_i - alpha;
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
            transforms_3d: Default::default(),
        };

        let trace = trace_scene(&scene);
        let exit = trace
            .segments
            .iter()
            .find(|s| s.is_terminal && !s.is_ghost)
            .expect("exit ray");
        let in_dir = Vec2::from_angle(ray_angle_deg.to_radians());
        let actual_delta = in_dir.dot(exit.dir).clamp(-1.0, 1.0).acos();
        assert!((actual_delta - expected_delta).abs() < 1e-10);
    }

    #[test]
    fn grating_equation_exact() {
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
            transforms_3d: Default::default(),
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
        assert!(found_1 && found_2);
        assert!((power_sum - 1.0).abs() < 1e-12);
    }

    #[test]
    fn michelson_coherent_interference_oscillates_with_quarter_wave_mirror_shift() {
        let mut scene = build_preset("michelson_interferometer");
        let trace = trace_scene(&scene);
        let det = analyze_optics(&scene, &trace).detector.unwrap();
        assert_eq!(det.hit_count, 2);
        assert!(det.opl_spread_um < 1e-6);
        assert!((det.throughput_pct - 50.0).abs() < 1e-6);
        let p_equal = det.coherent_power_mw;

        // Shift Mirror 2 by lambda / 4 = 632.8 nm / 4 = 0.0001582 mm -> round-trip OPL changes by lambda / 2!
        // That flips interference between complete constructive (10 mW) and complete destructive (0 mW)!
        scene.elements[2].position.y += 632.8e-6 * 0.25;
        let trace_shifted = trace_scene(&scene);
        let det_shifted = analyze_optics(&scene, &trace_shifted).detector.unwrap();
        let p_shifted = det_shifted.coherent_power_mw;
        assert!(
            (p_equal - p_shifted).abs() > 9.99,
            "Quarter-wave mirror shift must flip coherent Michelson output between 0 and 10 mW: p0={p_equal}, p1={p_shifted}"
        );
    }

    #[test]
    fn optimizer_coddington_bending_and_asphere_crush_spherical_aberration() {
        let mut scene = build_preset("biconvex_aberration");
        scene.sources[0].spectrum = SpectrumMode::Monochromatic {
            lambda_nm: LAMBDA_D,
        };
        let efl_before = analyze_system_paraxial(&scene, LAMBDA_D)
            .unwrap()
            .efl_mm
            .unwrap();

        let bend = optimize_scene(&mut scene, OptimizationKind::LensBending, None).unwrap();
        let efl_after = analyze_system_paraxial(&scene, LAMBDA_D)
            .unwrap()
            .efl_mm
            .unwrap();
        assert!(
            (efl_before - efl_after).abs() < 1e-6,
            "Coddington bending must preserve exact paraxial EFL"
        );
        // Seidel Coddington theoretical limit for N-BK7 (n=1.5168): S_I(opt)/S_I(X=0) = 8.181 / 12.933 = 0.6326!
        assert!(
            bend.final_rms_um < bend.initial_rms_um * 0.68,
            "Coddington bending must reach ~0.63x theoretical Seidel minimum: {} -> {}",
            bend.initial_rms_um,
            bend.final_rms_um
        );

        let asph = optimize_scene(&mut scene, OptimizationKind::LensAsphere, None).unwrap();
        assert!(
            asph.final_rms_um < 0.5,
            "Aspheric optimization must reach sub-micron diffraction limit, got {} um",
            asph.final_rms_um
        );
        assert!(asph.final_strehl.unwrap() > 0.995);
    }

    #[test]
    fn cli_builder_and_svg_png_exporters_work_headlessly() {
        let cfg = parse_args([
            "--empty",
            "--add-source",
            "beam:x=-80,w=30,rays=15,lam=587.5618",
            "--add-lens",
            "x=0,r1=80,r2=-80,t=7,glass=nbk7",
            "--optimize",
            "bending",
            "--autofocus",
            "--headless",
        ])
        .expect("CLI parse");
        assert!(cfg.empty_bench);
        assert_eq!(cfg.optimize.len(), 1);

        let scene = build_preset("dispersive_prism");
        let trace = trace_scene(&scene);
        let analysis = analyze_optics(&scene, &trace);

        let svg = render_scene_svg(&scene, &trace, &analysis, 1280, 720);
        assert!(svg.starts_with("<svg ") && svg.contains("</svg>"));
        assert!(svg.contains("N-SF11"));

        let png = render_scene_png(&scene, &trace, &analysis, 640, 360).expect("PNG render");
        assert!(png.starts_with(&[137, 80, 78, 71, 13, 10, 26, 10])); // PNG magic header

        // Verify --list-presets exits cleanly
        let list_cfg = parse_args(["--list-presets"]).unwrap();
        assert!(matches!(execute_cli(list_cfg), Ok(CliOutcome::ExitSuccess)));
    }

    #[test]
    fn real_3d_skew_rays_parabolic_cassegrain_periscope_and_raytraced_png() {
        use crate::optics::tracer3d::{analyze_optics_3d, trace_scene_3d, Trace3DConfig};
        use crate::render3d::{render_scene_3d_png, Camera3D, Render3DSettings};

        // 1. 3D Circular Parabolic Mirror (37-ray 3D hex pupil -> exact 3D point (-20, 0, 0), Strehl = 1.0)
        let para = build_preset("parabolic_mirror");
        let tr_p = trace_scene_3d(&para, Trace3DConfig::default());
        let an_p = analyze_optics_3d(&para, &tr_p);
        let fp = an_p.focus.expect("3D parabolic focus");
        assert_eq!(fp.ray_count, 37);
        assert!((fp.best_focus_pos.x - (-20.0)).abs() < 1e-8);
        assert!(fp.best_focus_pos.y.abs() < 1e-8);
        assert!(fp.best_focus_pos.z.abs() < 1e-8);
        assert!(fp.rms_spot_radius_um < 1e-5);
        assert!((fp.strehl_ratio.unwrap() - 1.0).abs() < 1e-6);

        // 2. 3D Cassegrain Telescope: 3D circular beams bounce off parabolic primary -> hyperbolic secondary -> through central bore!
        let cass = build_preset("cassegrain_telescope");
        let tr_c = trace_scene_3d(&cass, Trace3DConfig::default());
        let an_c = analyze_optics_3d(&cass, &tr_c);
        let dc = an_c.detector.expect("3D cassegrain detector");
        assert!(dc.hit_count >= 50, "expected >=50 3D skew rays through central bore, got {}", dc.hit_count);
        assert!(dc.rms_spot_radius_um < 1e-4, "Cassegrain 3D RMS must be ~0, got {}", dc.rms_spot_radius_um);

        // 3. 3D Out-of-Plane Periscope & Elevated Hyperbolic Asphere (z = -18 -> +26 mm!)
        let peri = build_preset("periscope_3d");
        let tr_3d = trace_scene_3d(&peri, Trace3DConfig::default());
        let an_3d = analyze_optics_3d(&peri, &tr_3d);
        let d3 = an_3d.detector.expect("3D periscope detector");
        assert_eq!(d3.hit_count, 37);
        assert!(
            d3.rms_spot_radius_um < 1e-4,
            "Elevated hyperbolic asphere after 3D periscope must focus to 0 um, got {}",
            d3.rms_spot_radius_um
        );
        let f3 = an_3d.focus.expect("3D periscope focus");
        assert!((f3.best_focus_pos.x - 99.0).abs() < 1e-4);
        assert!((f3.best_focus_pos.z - 26.0).abs() < 1e-4);

        // 4. Real per-pixel 3D raytraced PNG render (glass refraction, mirror reflection, volumetric beams)
        let mut cam = Camera3D::default();
        cam.fit_scene(&peri);
        let quick_set = Render3DSettings {
            target_spp: 2,
            caustic_photons: 12_000,
            ..Default::default()
        };
        let png = render_scene_3d_png(&peri, &tr_3d, &cam, &quick_set, 320, 180)
            .expect("3D raytraced PNG");
        assert!(png.starts_with(&[137, 80, 78, 71, 13, 10, 26, 10]));
        assert!(png.len() > 2_000);

        // 5. Continuous CIE 1931 spectral white-balance + Studio Crystal Prism spectral photon-mapped caustics
        use crate::render3d::{spectral_cie_rgb, RaytraceWorld3D};
        let mut sum = [0.0_f64; 3];
        let n_lam = 310;
        for i in 0..n_lam {
            let lam = 390.0 + (i as f64 + 0.5);
            let c = spectral_cie_rgb(lam);
            sum[0] += c[0];
            sum[1] += c[1];
            sum[2] += c[2];
        }
        for ch in sum {
            let avg = ch / n_lam as f64;
            assert!(
                (avg - 1.0).abs() < 0.03,
                "CIE spectral integral must white-balance to ~1.0, got {avg}"
            );
        }

        let studio_scene = build_preset("studio_prism_caustic");
        let studio_trace = trace_scene_3d(&studio_scene, Trace3DConfig::default());
        let mut studio_set = Render3DSettings::studio_photo();
        studio_set.caustic_photons = 32_000;
        studio_set.target_spp = 4;
        let world = RaytraceWorld3D::build_with_settings(&studio_scene, &studio_trace, &studio_set);
        assert!(
            world.caustic_map.photon_hits > 10_000,
            "Studio crystal prism must deposit >10k real spectral caustic photons, got {}",
            world.caustic_map.photon_hits
        );
        assert!(world.caustic_map.total_energy > 1.0);
        let mut hero_cam = Camera3D::default();
        hero_cam.fit_studio_hero(&studio_scene);
        let studio_png =
            render_scene_3d_png(&studio_scene, &studio_trace, &hero_cam, &studio_set, 320, 180)
                .expect("Studio crystal prism caustic PNG");
        assert!(studio_png.starts_with(&[137, 80, 78, 71, 13, 10, 26, 10]));
        assert!(studio_png.len() > 3_000);
    }

    #[test]
    fn tauri_liquid_glass_session_bridge_and_3d_packets_work() {
        use crate::tauri_app::TauriSession;
        let mut sess = TauriSession::new(None);
        let init = sess.snapshot(true);
        assert_eq!(init.presets.len(), 14);
        assert!(!init.materials.is_empty());
        assert!(!init.element_shapes.is_empty());
        assert!(!init.rays.is_empty());

        let init_rms = init.analysis.focus.expect("singlet focus").rms_spot_radius_um;
        sess.optimize("asphere").expect("optimize asphere via TauriSession");
        let after_opt = sess.snapshot(false);
        let opt_rms = after_opt.analysis.focus.expect("opt focus").rms_spot_radius_um;
        assert!(opt_rms < init_rms * 0.05);
        assert!(after_opt.can_undo);
        sess.undo();
        assert!(sess.snapshot(false).can_redo);

        sess.load_preset_id("studio_prism_caustic");
        assert!(sess.start_3d);
        let pkt = sess.render_3d_packet(160, 120, false);
        assert_eq!(pkt.len(), 32 + 160 * 120 * 4);
        let rw = u32::from_le_bytes(pkt[0..4].try_into().unwrap());
        let rh = u32::from_le_bytes(pkt[4..8].try_into().unwrap());
        let spp = u32::from_le_bytes(pkt[8..12].try_into().unwrap());
        assert_eq!((rw, rh, spp), (160, 120, 1));
        let re = sess.retonemap_3d_packet(0.45, 1.15);
        assert_eq!(re.len(), 32 + 160 * 120 * 4);
        let ov = sess.build_overlay_3d(800, 600);
        assert_eq!(ov.axis_triad.len(), 3);
    }
}
