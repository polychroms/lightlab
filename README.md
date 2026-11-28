# LightLab

Precision 2D scientific optics simulator written in Rust (`f64` physics + `eframe`/`egui`).

## Physics & Scientific Capabilities

- **Exact Sellmeier / Ciddor Dispersion**: Published glass dispersion models for `N-BK7`, `N-F2`, `N-SF11`, `Fused Silica (SiO2)`, `N-LAK9`, `CaF2`, `Water`, `Diamond`, `Air (STP)`, `Vacuum`, plus custom Cauchy `(n_d, V_d)`.
- **Exact Conic & Thick-Optics Geometry**: Double-precision (`f64`) ray intersection with spherical, parabolic ($K=-1$), elliptical, and hyperbolic conic surfaces; real thick singlet lenses, 3-surface cemented achromatic doublets, dispersive/TIR prisms, flat & conic mirrors, beam splitters, aperture stops, transmission/reflection diffraction gratings, and detector screens.
- **Exact Snell, TIR, Fresnel & Polarization**: Full vector Snell's law, Total Internal Reflection, exact $R_s$/$R_p$ Fresnel reflectances (reproducing Brewster's angle $R_p = 0$), configurable AR coatings, optional secondary Fresnel ghost ray tracing, and per-ray Optical Path Length ($\text{OPL} = \sum n_k d_k$) tracking.
- **Gaussian Paraxial ABCD Matrix Solver**: Exact $2\times 2$ ray transfer matrix with $\det(ABCD) = 1$, EFL, BFL, FFL, principal planes ($H_1, H_2$), focal points ($F_1, F_2$), afocal angular magnification, and Fraunhofer $F$–$d$–$C$ chromatic focal shift.
- **Ray-Traced Aberration & Wavefront Diagnostics**: Closed-form weighted least-squares best focus finder, RMS/GEO spot radius ($\mu\text{m}$), working $f/\#$ & NA, diffraction-limited Airy radius ($1.22\lambda f/\#$), Longitudinal & Transverse Spherical Aberration (LSA/TSA), Longitudinal Chromatic Aberration (LCA), exit-pupil reference sphere Wavefront OPD (PV/RMS waves) & Maréchal Strehl ratio, Transverse Ray Fan, Wavefront OPD plot, Detector Irradiance histogram, and clipboard Report/CSV/JSON export.

## Build, Test & Package

```bash
cargo test
./packaging/build-appimage.sh
```

The AppImage is generated at `dist/LightLab-0.2.0-x86_64.AppImage`.
