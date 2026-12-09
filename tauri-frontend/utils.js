export function invoke(cmd, args = {}) {
  if (!window.__TAURI__ || !window.__TAURI__.core) {
    return Promise.reject(new Error('Tauri IPC runtime unavailable'));
  }
  return window.__TAURI__.core.invoke(cmd, args);
}

export function isLightTheme() {
  return document.documentElement.getAttribute('data-theme') === 'light';
}

export function themePalette() {
  const light = isLightTheme();
  return {
    light,
    stageBg: light ? '#eef3fa' : '#070b14',
    plotBg: light ? 'rgba(246, 249, 255, 0.85)' : '#090c12',
    border: light ? 'rgba(30, 50, 82, 0.16)' : '#263146',
    gridMinor: light ? 'rgba(30, 55, 92, 0.065)' : 'rgba(120, 145, 180, 0.06)',
    gridMajor: light ? 'rgba(30, 55, 92, 0.15)' : 'rgba(130, 160, 200, 0.14)',
    axis: light ? 'rgba(30, 64, 115, 0.30)' : 'rgba(150, 180, 220, 0.25)',
    textPrimary: light ? '#0f172a' : '#e8f0fa',
    textSecondary: light ? '#334155' : '#a8b8d0',
    textMuted: light ? '#64748b' : '#70829e',
    cyan: light ? '#0284c7' : '#38bdf8',
    emerald: light ? '#059669' : '#34d399',
    amber: light ? '#d97706' : '#fbbf24',
    rose: light ? '#dc2626' : '#f87171',
    violet: light ? '#7c3aed' : '#a78bfa',
    sourceFill: light ? 'rgba(219, 229, 244, 0.94)' : 'rgba(26, 36, 52, 0.90)',
    mirrorCol: light ? 'rgba(30, 58, 108, 0.90)' : 'rgba(218, 235, 252, 0.95)',
    lensStroke: light ? '#0284c7' : '#7dc8f8',
  };
}

export function setupCanvasDpr(canvas, minH = 0) {
  const rect = canvas.getBoundingClientRect();
  const dpr = Math.max(window.devicePixelRatio || 1, 1);
  const cssW = Math.max(Math.floor(rect.width), 100);
  const cssH = Math.max(Math.floor(minH || rect.height), 60);
  const targetW = Math.floor(cssW * dpr);
  const targetH = Math.floor(cssH * dpr);
  if (canvas.width !== targetW || canvas.height !== targetH) {
    canvas.width = targetW;
    canvas.height = targetH;
  }
  const ctx = canvas.getContext('2d');
  ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
  return { ctx, w: cssW, h: cssH, dpr };
}

export function wavelengthToCss(lambdaNm, alpha = 1.0) {
  const l = Math.max(380, Math.min(750, lambdaNm));
  let r = 0;
  let g = 0;
  let b = 0;
  if (l < 440) {
    r = -(l - 440) / 60;
    b = 1;
  } else if (l < 490) {
    g = (l - 440) / 50;
    b = 1;
  } else if (l < 510) {
    g = 1;
    b = -(l - 510) / 20;
  } else if (l < 580) {
    r = (l - 510) / 70;
    g = 1;
  } else if (l < 645) {
    r = 1;
    g = -(l - 645) / 65;
  } else {
    r = 1;
  }
  let factor = 1.0;
  if (l < 420) factor = 0.3 + 0.7 * (l - 380) / 40;
  else if (l > 700) factor = 0.3 + 0.7 * (750 - l) / 50;
  const gamma = 0.8;
  const ir = Math.round(255 * Math.pow(r * factor, gamma));
  const ig = Math.round(255 * Math.pow(g * factor, gamma));
  const ib = Math.round(255 * Math.pow(b * factor, gamma));
  return `rgba(${ir},${ig},${ib},${alpha})`;
}
