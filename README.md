# LightLab

Precision 2D & 3D scientific optics studio and headless CLI written in Rust (`f64` physics + Obsidian Glass `eframe`/`egui` GUI).

## Capabilities

- **Exact Sellmeier / Ciddor Dispersion**: Published glass dispersion & group-index $n_g(\lambda)$ models for `N-BK7`, `N-F2`, `N-SF11`, `Fused Silica (SiO2)`, `N-LAK9`, `CaF2`, `Water`, `Diamond`, `Air (STP)`, `Vacuum`, plus custom Cauchy `(n_d, V_d)`.
- **Conic, Even-Asphere & Cassegrain Geometry**: Double-precision (`f64`) analytical & Newton-Raphson ray intersection for spherical, parabolic ($K=-1$), elliptical, and hyperbolic conics, even-asphere polynomials ($A_4 y^4 + A_6 y^6$), Cassegrain central-bore mirrors, thick singlets, 3-surface cemented achromatic doublets, dispersive/TIR prisms, beam splitters, aperture stops, transmission/reflection gratings, waveplates/polarizers, and detectors.
- **Real 3D Mode & Physically-Based Raytracer**: True 3D skew-ray optical tracer with out-of-plane `z` & `pitch` transforms, circular hex/cross pupils, 2D `(Δy, Δz)` detector spot diagrams, and a multi-threaded per-pixel 3D raytracer (Fresnel glass refraction, HQ RGB dispersion, curved mirror reflections, anodized M6 breadboard, and volumetric laser beams).
- **Full 4×4 Mueller-Stokes Polarization & Coherent Interferometry**: Tracks $[S_0, S_1, S_2, S_3]$ across dielectric Fresnel interfaces (Brewster $R_p = 0$, TIR Fresnel-rhomb phase retardance), Linear Polarizers (exact Malus's law), $\lambda/4$ & $\lambda/2$ Waveplates (optical isolators), and coherent phasor superposition on Detectors ($\text{OPL} = \sum n_k d_k$).
- **ABCD Paraxial Solver & Built-In Optical Optimizer**: Cascaded $2\times 2$ Gaussian matrix ($\det = 1$, EFL, BFL, FFL, $H_1/H_2$, $F_1/F_2$, Cassegrain two-mirror support), closed-form minimum-RMS best focus, Airy diffraction limit, LSA/TSA, Fraunhofer $F$–$d$–$C$ LCA, Wavefront OPD & Maréchal Strehl ratio, plus one-click **Coddington Lens Bending** and **Aspheric ($K_1, A_4, A_6$)** optimizers.
- **Obsidian Glass Studio GUI**: 13 categorized presets, 2D Bench & 3D Raytrace toggle (`3`), Undo/Redo (`Ctrl+Z`/`Ctrl+Y`), interactive Ruler/Protractor (`M`), iso-OPL Wavefront crests (`W`), Dispersion $n(\lambda)$ & Fresnel $R_s/R_p(\theta)$ plots, and direct `.svg` / `.png` / `.csv` / `.txt` / `.json` export.
- **Ergonomic Headless CLI**: Compose benches, inspect glass datasheets, optimize lenses, print 2D/3D reports or JSON, and render publication-ready vector `.svg` or raytraced 3D `.png` diagrams without a display server.

## Quick CLI Examples

```bash
lightlab                                  # Launch Obsidian Glass Studio GUI
lightlab --help                           # Full CLI reference
lightlab --list-presets                   # List all 13 scientific presets
lightlab --list-glasses                   # Optical glass datasheet table
lightlab --glass-info nbk7                # Detailed Sellmeier & group index table
lightlab -p cassegrain --report           # Headless Cassegrain telescope report
lightlab -p periscope_3d --3d --export-png periscope_3d.png
lightlab -p 1 --optimize bending --optimize asphere --report --export-svg asphere.svg
lightlab -p prism --export-png prism.png --size 1920x1080
```

## Build, Test & Package AppImage

```bash
cargo clippy --all-targets -- -D warnings
cargo test --release
./packaging/build-appimage.sh
```

The AppImage is generated at `dist/LightLab-2.0.0-x86_64.AppImage`.
