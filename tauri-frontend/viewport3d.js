import { invoke, setupCanvasDpr, themePalette } from './utils.js';

export class Viewport3DController {
  constructor(rasterCanvas, overlayCanvas, callbacks) {
    this.rasterCanvas = rasterCanvas;
    this.overlayCanvas = overlayCanvas;
    this.offscreen = document.createElement('canvas');
    this.cb = callbacks;
    this.active = false;
    this.wireframeOnly = false;
    this.wireframeOverlay = false;
    this.isBrightStudio = false;
    this.targetSpp = 32;
    this.accumSamples = 0;
    this.inFlight = false;
    this.needsRestart = false;
    this.isDragging = false;
    this.dragMoved = false;
    this.dragMode = 'none';
    this.lastPtr = { x: 0, y: 0 };
    this.rafId = null;
    this.stats = { w: 0, h: 0, spp: 0, target: 32, ms: 0, hits: 0, rays: 0, hq: true };
    this._bindEvents();
  }

  setActive(on) {
    this.active = on;
    if (on) {
      this.triggerRender(true);
      this.refreshOverlay();
    } else if (this.rafId) {
      cancelAnimationFrame(this.rafId);
      this.rafId = null;
    }
  }

  invalidate(restart = true) {
    this.accumSamples = 0;
    if (restart && this.active) {
      this.triggerRender(true);
      this.refreshOverlay();
    }
  }

  async retonemap(bloom, exposure) {
    if (!this.active || this.wireframeOnly || this.accumSamples === 0) return;
    const buf = await invoke('retonemap_3d_frame_cmd', { bloomStrength: bloom, exposure });
    if (buf && buf.byteLength > 32) {
      this._paintPacket(buf);
    }
  }

  _bindEvents() {
    this.rasterCanvas.addEventListener('contextmenu', (e) => e.preventDefault());

    this.rasterCanvas.addEventListener('wheel', async (e) => {
      e.preventDefault();
      if (!this.active) return;
      await invoke('camera_3d_cmd', { action: 'zoom', scroll: -e.deltaY * 1.15 });
      this.triggerRender(false);
      this.refreshOverlay();
    }, { passive: false });

    this.rasterCanvas.addEventListener('mousedown', (e) => {
      if (!this.active) return;
      this.isDragging = true;
      this.dragMoved = false;
      this.lastPtr = { x: e.clientX, y: e.clientY };
      this.dragMode = e.button === 2 || e.button === 1 || e.shiftKey ? 'pan' : 'orbit';
    });

    window.addEventListener('mousemove', async (e) => {
      if (!this.isDragging || !this.active) return;
      const dx = e.clientX - this.lastPtr.x;
      const dy = e.clientY - this.lastPtr.y;
      if (Math.hypot(dx, dy) < 0.5) return;
      this.lastPtr = { x: e.clientX, y: e.clientY };
      this.dragMoved = true;
      const r = this.rasterCanvas.getBoundingClientRect();
      await invoke('camera_3d_cmd', {
        action: this.dragMode,
        dx,
        dy,
        vpH: Math.max(r.height, 100),
      });
      this.triggerRender(false);
      this.refreshOverlay();
    });

    window.addEventListener('mouseup', async (e) => {
      if (!this.isDragging) return;
      const wasClick = !this.dragMoved && e.button === 0 && e.target === this.rasterCanvas;
      this.isDragging = false;
      this.dragMode = 'none';
      if (wasClick) {
        const r = this.rasterCanvas.getBoundingClientRect();
        const u = (e.clientX - r.left) / Math.max(r.width, 1);
        const v = (e.clientY - r.top) / Math.max(r.height, 1);
        const res = await invoke('camera_3d_cmd', { action: 'pick', u, v, aspect: Math.max(r.width, 1) / Math.max(r.height, 1) });
        if (res?.selected) {
          this.cb.onSelect(res.selected);
          this.refreshOverlay();
        }
      }
      if (this.active) this.triggerRender(true);
    });
  }

  triggerRender(hq = true) {
    if (!this.active) return;
    if (this.wireframeOnly) {
      const { ctx, w, h } = setupCanvasDpr(this.rasterCanvas);
      ctx.fillStyle = themePalette().stageBg;
      ctx.fillRect(0, 0, w, h);
      this.refreshOverlay();
      return;
    }
    if (this.inFlight) {
      this.needsRestart = true;
      return;
    }
    this._stepRender(hq);
  }

  async _stepRender(hq) {
    if (!this.active || this.wireframeOnly) return;
    this.inFlight = true;
    this.needsRestart = false;
    try {
      const rect = this.rasterCanvas.getBoundingClientRect();
      const cssW = Math.max(rect.width, 120);
      const cssH = Math.max(rect.height, 90);
      const scale = hq ? Math.min(1, 960 / cssW) : Math.min(0.4, 360 / cssW);
      const rw = Math.max(96, Math.min(1280, Math.round(cssW * scale)));
      const rh = Math.max(64, Math.min(900, Math.round(cssH * scale)));
      const buf = await invoke('render_3d_frame_cmd', { width: rw, height: rh, hq: hq && !this.isDragging });
      if (buf && buf.byteLength > 32) {
        this._paintPacket(buf);
      }
    } finally {
      this.inFlight = false;
      const moreSpp = !this.isDragging && this.accumSamples < this.targetSpp;
      if (this.active && !this.wireframeOnly && (this.needsRestart || moreSpp)) {
        this.rafId = requestAnimationFrame(() => this.triggerRender(!this.isDragging));
      }
    }
  }

  _paintPacket(rawBuf) {
    const buf = rawBuf instanceof ArrayBuffer ? rawBuf : new Uint8Array(rawBuf).buffer;
    const view = new DataView(buf);
    const rw = view.getUint32(0, true);
    const rh = view.getUint32(4, true);
    const spp = view.getUint32(8, true);
    const target = view.getUint32(12, true);
    const ms = view.getFloat32(16, true);
    const hits = view.getUint32(20, true);
    const rays = view.getUint32(24, true);
    const hq = view.getUint32(28, true) !== 0;
    this.accumSamples = spp;
    this.targetSpp = target;
    this.stats = { w: rw, h: rh, spp, target, ms, hits, rays, hq };

    const pixels = new Uint8ClampedArray(buf, 32, rw * rh * 4);
    if (this.offscreen.width !== rw || this.offscreen.height !== rh) {
      this.offscreen.width = rw;
      this.offscreen.height = rh;
    }
    const octx = this.offscreen.getContext('2d');
    octx.putImageData(new ImageData(pixels, rw, rh), 0, 0);

    const { ctx, w, h } = setupCanvasDpr(this.rasterCanvas);
    ctx.imageSmoothingEnabled = true;
    ctx.drawImage(this.offscreen, 0, 0, w, h);
    this.cb.onStatsUpdate(this.stats);
  }

  async refreshOverlay() {
    if (!this.active) return;
    const rect = this.overlayCanvas.getBoundingClientRect();
    const w = Math.max(Math.round(rect.width), 100);
    const h = Math.max(Math.round(rect.height), 80);
    const ov = await invoke('get_3d_overlay_cmd', { width: w, height: h });
    this._drawOverlay(ov);
    this.cb.onOverlayAnalysis(ov.analysis3d, ov.caustic_hits);
  }

  _drawOverlay(ov) {
    const pal = themePalette();
    const { ctx, w, h } = setupCanvasDpr(this.overlayCanvas);
    ctx.clearRect(0, 0, w, h);

    if (this.wireframeOnly && ov.rays3d) {
      for (const [a, b, rgb, isGhost, rel] of ov.rays3d) {
        ctx.strokeStyle = `rgba(${rgb[0]},${rgb[1]},${rgb[2]},${isGhost ? rel * 0.35 : rel * 0.85})`;
        ctx.lineWidth = isGhost ? 0.9 : 1.4;
        ctx.beginPath(); ctx.moveTo(a[0] * w, a[1] * h); ctx.lineTo(b[0] * w, b[1] * h); ctx.stroke();
      }
    }

    if (ov.element_wires) {
      for (const [isSel, col, polys] of ov.element_wires) {
        if (!this.wireframeOnly && !this.wireframeOverlay && this.isBrightStudio && !isSel) continue;
        if (this.isBrightStudio && !this.wireframeOnly && !this.wireframeOverlay) continue;
        ctx.strokeStyle = isSel ? 'rgba(251,191,36,0.75)' : `rgb(${col[0]},${col[1]},${col[2]})`;
        ctx.lineWidth = isSel ? 1.8 : 1.1;
        for (const pts of polys) {
          if (pts.length < 2) continue;
          ctx.beginPath();
          pts.forEach(([u, v], i) => (i === 0 ? ctx.moveTo(u * w, v * h) : ctx.lineTo(u * w, v * h)));
          ctx.stroke();
        }
      }
    }

    if (ov.best_focus_uv && (!this.isBrightStudio || this.wireframeOverlay)) {
      const fx = ov.best_focus_uv[0] * w, fy = ov.best_focus_uv[1] * h;
      ctx.strokeStyle = pal.amber;
      ctx.lineWidth = 1.3;
      ctx.beginPath(); ctx.arc(fx, fy, 5.5, 0, Math.PI * 2); ctx.stroke();
      ctx.beginPath();
      ctx.moveTo(fx - 8, fy); ctx.lineTo(fx + 8, fy);
      ctx.moveTo(fx, fy - 8); ctx.lineTo(fx, fy + 8);
      ctx.stroke();
    }

    // Bottom-right 3D Axis Triad
    const ox = w - 42, oy = h - 42, len = 24;
    ctx.fillStyle = pal.light ? 'rgba(255,255,255,0.82)' : 'rgba(12,17,27,0.82)';
    ctx.strokeStyle = pal.border;
    ctx.lineWidth = 1;
    ctx.beginPath(); ctx.arc(ox, oy, 30, 0, Math.PI * 2); ctx.fill(); ctx.stroke();
    ctx.font = 'bold 10px "JetBrains Mono", monospace';
    ctx.textAlign = 'center';
    for (const [label, [sx, sy], rgb] of ov.axis_triad || []) {
      const css = `rgb(${rgb[0]},${rgb[1]},${rgb[2]})`;
      ctx.strokeStyle = css;
      ctx.fillStyle = css;
      ctx.lineWidth = 1.8;
      ctx.beginPath(); ctx.moveTo(ox, oy); ctx.lineTo(ox + sx * len, oy + sy * len); ctx.stroke();
      ctx.fillText(label, ox + sx * len * 1.24, oy + sy * len * 1.24 + 3);
    }
    ctx.textAlign = 'left';
  }
}
