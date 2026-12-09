import { setupCanvasDpr, themePalette, wavelengthToCss } from './utils.js';

function allocPlotBox(canvas, height, title) {
  const pal = themePalette();
  const { ctx, w, h } = setupCanvasDpr(canvas, height);
  ctx.clearRect(0, 0, w, h);
  ctx.fillStyle = pal.plotBg;
  ctx.strokeStyle = pal.border;
  ctx.lineWidth = 1;
  ctx.beginPath();
  ctx.roundRect(0.5, 0.5, w - 1, h - 1, 8);
  ctx.fill();
  ctx.stroke();

  ctx.fillStyle = pal.textPrimary;
  ctx.font = '600 11px system-ui, sans-serif';
  ctx.fillText(title, 9, 15);

  const plot = { x: 46, y: 23, w: Math.max(w - 56, 40), h: Math.max(h - 42, 30) };
  return { ctx, pal, plot };
}

function drawCenteredAxes(ctx, pal, plot, maxAbs, unit) {
  const cy = plot.y + plot.h * 0.5;
  const cx = plot.x + plot.w * 0.5;
  ctx.strokeStyle = pal.border;
  ctx.lineWidth = 1;
  ctx.beginPath();
  ctx.moveTo(plot.x, cy); ctx.lineTo(plot.x + plot.w, cy);
  ctx.moveTo(cx, plot.y); ctx.lineTo(cx, plot.y + plot.h);
  ctx.stroke();

  const fmt = (v) => (Math.abs(v) >= 100 ? v.toFixed(0) : Math.abs(v) >= 10 ? v.toFixed(1) : v.toFixed(2));
  ctx.fillStyle = pal.textSecondary;
  ctx.font = '9.5px "JetBrains Mono", monospace';
  ctx.textAlign = 'right';
  ctx.fillText((maxAbs >= 0 ? '+' : '') + fmt(maxAbs), plot.x - 4, plot.y + 8);
  ctx.fillText(`0${unit}`, plot.x - 4, cy + 3);
  ctx.fillText(fmt(-maxAbs), plot.x - 4, plot.y + plot.h);
  ctx.textAlign = 'left';
  ctx.fillText('-1', plot.x, plot.y + plot.h + 12);
  ctx.textAlign = 'center';
  ctx.fillText('0', cx, plot.y + plot.h + 12);
  ctx.textAlign = 'right';
  ctx.fillText('+1', plot.x + plot.w, plot.y + plot.h + 12);
  ctx.textAlign = 'left';
}

export function drawRayFanPlot(canvas, samples) {
  const { ctx, pal, plot } = allocPlotBox(canvas, 145, 'Transverse Ray Fan — Δy (μm) vs Pupil p');
  if (!samples || samples.length < 2) {
    ctx.fillStyle = pal.textMuted;
    ctx.textAlign = 'center';
    ctx.fillText('Need focusing multi-ray beam', plot.x + plot.w * 0.5, plot.y + plot.h * 0.5);
    return;
  }
  const maxAbs = Math.max(1, ...samples.map((s) => Math.abs(s.dy_um))) * 1.12;
  drawCenteredAxes(ctx, pal, plot, maxAbs, 'μm');

  const lams = [...new Set(samples.map((s) => Math.round(s.lambda_nm * 2) / 2))];
  for (const lam of lams) {
    const pts = samples
      .filter((s) => Math.abs(s.lambda_nm - lam) < 0.6)
      .map((s) => ({
        x: plot.x + ((s.pupil + 1) * 0.5) * plot.w,
        y: Math.max(plot.y, Math.min(plot.y + plot.h, plot.y + plot.h * 0.5 - (s.dy_um / maxAbs) * (plot.h * 0.5))),
      }))
      .sort((a, b) => a.x - b.x);
    ctx.strokeStyle = wavelengthToCss(lam, 0.94);
    ctx.fillStyle = wavelengthToCss(lam, 0.94);
    ctx.lineWidth = 1.7;
    if (pts.length >= 2) {
      ctx.beginPath();
      pts.forEach((p, i) => (i === 0 ? ctx.moveTo(p.x, p.y) : ctx.lineTo(p.x, p.y)));
      ctx.stroke();
    }
    for (const p of pts) {
      ctx.beginPath(); ctx.arc(p.x, p.y, 2.2, 0, Math.PI * 2); ctx.fill();
    }
  }
}

export function drawOpdPlot(canvas, samples) {
  const { ctx, pal, plot } = allocPlotBox(canvas, 145, 'Wavefront OPD (waves λ) [±0.25λ Rayleigh]');
  if (!samples || samples.length < 3) {
    ctx.fillStyle = pal.textMuted;
    ctx.textAlign = 'center';
    ctx.fillText('Need ≥ 3 focusing rays', plot.x + plot.w * 0.5, plot.y + plot.h * 0.5);
    return;
  }
  const maxAbs = Math.max(0.5, ...samples.map((s) => Math.abs(s.opd_waves))) * 1.15;
  drawCenteredAxes(ctx, pal, plot, maxAbs, 'λ');

  if (maxAbs >= 0.25) {
    ctx.strokeStyle = pal.emerald;
    ctx.globalAlpha = 0.42;
    for (const sign of [-1, 1]) {
      const y = plot.y + plot.h * 0.5 - ((sign * 0.25) / maxAbs) * (plot.h * 0.5);
      ctx.beginPath(); ctx.moveTo(plot.x, y); ctx.lineTo(plot.x + plot.w, y); ctx.stroke();
    }
    ctx.globalAlpha = 1;
  }

  const lams = [...new Set(samples.map((s) => Math.round(s.lambda_nm * 2) / 2))];
  for (const lam of lams) {
    const pts = samples
      .filter((s) => Math.abs(s.lambda_nm - lam) < 0.6)
      .map((s) => ({
        x: plot.x + ((s.pupil + 1) * 0.5) * plot.w,
        y: Math.max(plot.y, Math.min(plot.y + plot.h, plot.y + plot.h * 0.5 - (s.opd_waves / maxAbs) * (plot.h * 0.5))),
      }))
      .sort((a, b) => a.x - b.x);
    ctx.strokeStyle = wavelengthToCss(lam, 0.94);
    ctx.fillStyle = wavelengthToCss(lam, 0.94);
    ctx.lineWidth = 1.7;
    if (pts.length >= 2) {
      ctx.beginPath();
      pts.forEach((p, i) => (i === 0 ? ctx.moveTo(p.x, p.y) : ctx.lineTo(p.x, p.y)));
      ctx.stroke();
    }
    for (const p of pts) {
      ctx.beginPath(); ctx.arc(p.x, p.y, 2.0, 0, Math.PI * 2); ctx.fill();
    }
  }
}

export function drawDetectorIrradiance(canvas, det) {
  const { ctx, pal, plot } = allocPlotBox(canvas, 142, `Detector Profile: ${det.detector_name}`);
  const bins = det?.irradiance_bins || [];
  if (!bins.length || det.hit_count === 0) {
    ctx.fillStyle = pal.textMuted;
    ctx.textAlign = 'center';
    ctx.fillText('No rays hitting detector', plot.x + plot.w * 0.5, plot.y + plot.h * 0.5);
    return;
  }
  const maxP = Math.max(1e-9, ...bins.map((b) => Math.max(b[1], b[2])));
  const barW = Math.max(1.5, plot.w / bins.length);
  const cohPts = [];
  bins.forEach(([_, pInc, pCoh, lam], i) => {
    const x0 = plot.x + i * barW;
    if (pInc > 0) {
      const bh = (pInc / maxP) * plot.h;
      ctx.fillStyle = wavelengthToCss(lam, 0.78);
      ctx.fillRect(x0, plot.y + plot.h - bh, Math.max(1, barW - 0.5), bh);
    }
    cohPts.push({ x: x0 + 0.5 * barW, y: Math.max(plot.y, plot.y + plot.h - (pCoh / maxP) * plot.h) });
  });

  if (Math.abs(det.coherent_power_mw - det.total_power_mw) > 1e-5 && cohPts.length >= 2) {
    ctx.strokeStyle = pal.amber;
    ctx.lineWidth = 1.5;
    ctx.beginPath();
    cohPts.forEach((p, i) => (i === 0 ? ctx.moveTo(p.x, p.y) : ctx.lineTo(p.x, p.y)));
    ctx.stroke();
  }

  ctx.strokeStyle = pal.border;
  ctx.beginPath(); ctx.moveTo(plot.x, plot.y + plot.h); ctx.lineTo(plot.x + plot.w, plot.y + plot.h); ctx.stroke();
  ctx.fillStyle = pal.textSecondary;
  ctx.font = '9.5px "JetBrains Mono", monospace';
  ctx.fillText(`${bins[0][0].toFixed(2)} mm`, plot.x, plot.y + plot.h + 12);
  ctx.textAlign = 'right';
  ctx.fillText(`${bins[bins.length - 1][0].toFixed(2)} mm`, plot.x + plot.w, plot.y + plot.h + 12);
  ctx.fillText(`${maxP.toFixed(2)}mW`, plot.x - 4, plot.y + 8);
  ctx.textAlign = 'left';
}

export function drawDispersionPlot(canvas, d) {
  const { ctx, pal, plot } = allocPlotBox(canvas, 150, `Sellmeier Dispersion — ${d.material_name} n(λ)`);
  const mapPt = (lam, n) => ({
    x: plot.x + ((lam - 380) / 400) * plot.w,
    y: plot.y + plot.h - ((n - d.n_min) / (d.n_max - d.n_min)) * plot.h,
  });

  ctx.strokeStyle = pal.border;
  ctx.beginPath(); ctx.moveTo(plot.x, plot.y + plot.h); ctx.lineTo(plot.x + plot.w, plot.y + plot.h); ctx.stroke();

  ctx.font = '9.5px "JetBrains Mono", monospace';
  for (const [lbl, w, n, rgb] of d.fdc_markers) {
    const p = mapPt(w, n);
    ctx.strokeStyle = pal.gridMajor;
    ctx.beginPath(); ctx.moveTo(p.x, plot.y); ctx.lineTo(p.x, plot.y + plot.h); ctx.stroke();
    ctx.fillStyle = `rgb(${rgb[0]},${rgb[1]},${rgb[2]})`;
    ctx.beginPath(); ctx.arc(p.x, p.y, 2.8, 0, Math.PI * 2); ctx.fill();
    ctx.fillStyle = pal.textMuted;
    ctx.fillText(lbl, p.x + 2, plot.y + 9);
  }

  for (let i = 1; i < d.points.length; i += 1) {
    const p0 = mapPt(d.points[i - 1][0], d.points[i - 1][1]);
    const p1 = mapPt(d.points[i][0], d.points[i][1]);
    ctx.strokeStyle = wavelengthToCss(d.points[i - 1][0], 0.96);
    ctx.lineWidth = 2.1;
    ctx.beginPath(); ctx.moveTo(p0.x, p0.y); ctx.lineTo(p1.x, p1.y); ctx.stroke();
  }

  ctx.fillStyle = pal.textSecondary;
  ctx.textAlign = 'right';
  ctx.fillText(d.n_max.toFixed(4), plot.x - 4, plot.y + 8);
  ctx.fillText(d.n_min.toFixed(4), plot.x - 4, plot.y + plot.h);
  ctx.textAlign = 'left';
  ctx.fillText('380 nm', plot.x, plot.y + plot.h + 12);
  ctx.textAlign = 'right';
  ctx.fillText('780 nm', plot.x + plot.w, plot.y + plot.h + 12);
  ctx.textAlign = 'left';
}

export function drawFresnelPlot(canvas, f) {
  const { ctx, pal, plot } = allocPlotBox(canvas, 150, `Fresnel — ${f.title} (Rs Cyan, Rp Amber)`);
  ctx.strokeStyle = pal.border;
  ctx.beginPath(); ctx.moveTo(plot.x, plot.y + plot.h); ctx.lineTo(plot.x + plot.w, plot.y + plot.h); ctx.stroke();
  ctx.font = '9.5px "JetBrains Mono", monospace';

  if (f.brewster_deg > 0.5 && f.brewster_deg < 89.5) {
    const bx = plot.x + (f.brewster_deg / 90) * plot.w;
    ctx.strokeStyle = pal.emerald;
    ctx.beginPath(); ctx.moveTo(bx, plot.y); ctx.lineTo(bx, plot.y + plot.h); ctx.stroke();
    ctx.fillStyle = pal.emerald;
    ctx.fillText(`θB ${f.brewster_deg.toFixed(1)}°`, bx + 2, plot.y + plot.h - 10);
  }
  if (f.critical_deg != null) {
    const cx = plot.x + (f.critical_deg / 90) * plot.w;
    ctx.strokeStyle = pal.violet;
    ctx.beginPath(); ctx.moveTo(cx, plot.y); ctx.lineTo(cx, plot.y + plot.h); ctx.stroke();
    ctx.fillStyle = pal.violet;
    ctx.fillText(`θc ${f.critical_deg.toFixed(1)}°`, cx + 2, plot.y + 10);
  }

  const drawCurve = (pts, col) => {
    ctx.strokeStyle = col;
    ctx.lineWidth = 1.8;
    ctx.beginPath();
    pts.forEach(([deg, val], i) => {
      const x = plot.x + (deg / 90) * plot.w;
      const y = plot.y + plot.h - val * plot.h;
      if (i === 0) ctx.moveTo(x, y); else ctx.lineTo(x, y);
    });
    ctx.stroke();
  };
  drawCurve(f.rs, pal.cyan);
  drawCurve(f.rp, pal.amber);

  ctx.fillStyle = pal.textSecondary;
  ctx.textAlign = 'right';
  ctx.fillText('100%', plot.x - 4, plot.y + 8);
  ctx.fillText('0%', plot.x - 4, plot.y + plot.h);
  ctx.textAlign = 'left';
  ctx.fillText('0°', plot.x, plot.y + plot.h + 12);
  ctx.textAlign = 'center';
  ctx.fillText('45°', plot.x + plot.w * 0.5, plot.y + plot.h + 12);
  ctx.textAlign = 'right';
  ctx.fillText('90°', plot.x + plot.w, plot.y + plot.h + 12);
  ctx.textAlign = 'left';
}

export function drawSpotDiagram3d(canvas, det3) {
  const { ctx, pal, plot } = allocPlotBox(canvas, 168, '3D Sensor Spot Diagram — (Δy, Δz)');
  const hits = det3?.spot_hits || [];
  if (!hits.length) {
    ctx.fillStyle = pal.textMuted;
    ctx.textAlign = 'center';
    ctx.fillText('No 3D rays hitting detector', plot.x + plot.w * 0.5, plot.y + plot.h * 0.5);
    return;
  }
  const side = Math.min(plot.w, plot.h);
  const cx = plot.x + plot.w * 0.5, cy = plot.y + plot.h * 0.5;
  const sqX = cx - side * 0.5, sqY = cy - side * 0.5;
  ctx.strokeStyle = pal.border;
  ctx.strokeRect(sqX, sqY, side, side);
  ctx.beginPath(); ctx.moveTo(sqX, cy); ctx.lineTo(sqX + side, cy); ctx.moveTo(cx, sqY); ctx.lineTo(cx, sqY + side); ctx.stroke();

  const maxR = Math.max(0.005, ...hits.map((h) => Math.hypot(h.local_y_mm - det3.centroid_y_mm, h.local_z_mm - det3.centroid_z_mm))) * 1.25;
  const halfPx = side * 0.48;
  const rmsPx = Math.max(1.5, Math.min(halfPx, ((det3.rms_spot_radius_um * 1e-3) / maxR) * halfPx));
  ctx.strokeStyle = pal.amber;
  ctx.lineWidth = 1.2;
  ctx.beginPath(); ctx.arc(cx, cy, rmsPx, 0, Math.PI * 2); ctx.stroke();

  for (const h of hits) {
    const sx = cx + ((h.local_y_mm - det3.centroid_y_mm) / maxR) * halfPx;
    const sy = cy - ((h.local_z_mm - det3.centroid_z_mm) / maxR) * halfPx;
    ctx.fillStyle = wavelengthToCss(h.lambda_nm, 0.92);
    ctx.beginPath(); ctx.arc(sx, sy, 2.3, 0, Math.PI * 2); ctx.fill();
  }
  ctx.fillStyle = pal.textSecondary;
  ctx.font = '9.5px "JetBrains Mono", monospace';
  ctx.fillText(maxR < 1 ? `±${(maxR * 1000).toFixed(1)} μm` : `±${maxR.toFixed(2)} mm`, sqX + side + 6, sqY + 10);
  ctx.fillStyle = pal.amber;
  ctx.fillText(`RMS ${det3.rms_spot_radius_um.toFixed(1)}μm`, sqX + side + 6, sqY + 24);
}
