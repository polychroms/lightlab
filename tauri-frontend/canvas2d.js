import { setupCanvasDpr, themePalette } from './utils.js';

export class Bench2DController {
  constructor(canvas, callbacks) {
    this.canvas = canvas;
    this.cb = callbacks;
    this.center = { x: 20, y: 0 };
    this.pxPerMm = 2.8;
    this.tool = 'select';
    this.overlays = {
      grid: true,
      cardinal: true,
      waves: false,
      normals: false,
      ghosts: true,
      snap: true,
    };
    this.rulerPts = null;
    this.snapshot = null;
    this.drag = { mode: 'none', item: null, offset: { x: 0, y: 0 }, startMoved: false };
    this.pointerCss = null;
    this.hoveredRay = null;
    this._bindEvents();
  }

  setSnapshot(snap, fit = false) {
    this.snapshot = snap;
    if (fit) this.fitScene();
    this.draw();
  }

  worldToScreen(wx, wy, w, h) {
    return {
      x: w * 0.5 + (wx - this.center.x) * this.pxPerMm,
      y: h * 0.5 - (wy - this.center.y) * this.pxPerMm,
    };
  }

  screenToWorld(sx, sy, w, h) {
    return {
      x: this.center.x + (sx - w * 0.5) / this.pxPerMm,
      y: this.center.y - (sy - h * 0.5) / this.pxPerMm,
    };
  }

  fitScene() {
    if (!this.snapshot) return;
    const rect = this.canvas.getBoundingClientRect();
    const w = Math.max(rect.width, 200);
    const h = Math.max(rect.height, 200);
    const sc = this.snapshot.scene;
    let minX = Infinity, maxX = -Infinity, minY = Infinity, maxY = -Infinity;
    const include = (x, y, pad) => {
      minX = Math.min(minX, x - pad);
      maxX = Math.max(maxX, x + pad);
      minY = Math.min(minY, y - pad);
      maxY = Math.max(maxY, y + pad);
    };
    for (const s of sc.sources) include(s.position.x, s.position.y, 25);
    const shapesById = new Map(this.snapshot.element_shapes.map((s) => [s.id, s]));
    for (const e of sc.elements) {
      const sh = shapesById.get(e.id);
      include(e.position.x, e.position.y, sh ? sh.visual_radius : 25);
    }
    const f = this.snapshot.analysis?.focus;
    if (f && f.marginal_na > 0.02 && Math.abs(f.best_focus_pos.x) < 400 && Math.abs(f.best_focus_pos.y) < 400) {
      include(f.best_focus_pos.x, f.best_focus_pos.y, 25);
    }
    if (!Number.isFinite(minX)) {
      this.center = { x: 0, y: 0 };
      this.pxPerMm = 2.8;
      return;
    }
    this.center = { x: 0.5 * (minX + maxX), y: 0.5 * (minY + maxY) };
    const spanX = Math.max(maxX - minX, 60);
    const spanY = Math.max(maxY - minY, 60);
    this.pxPerMm = Math.max(0.25, Math.min(45, Math.min((w * 0.80) / spanX, (h * 0.78) / spanY)));
  }

  _bindEvents() {
    const cssPos = (ev) => {
      const r = this.canvas.getBoundingClientRect();
      return { x: ev.clientX - r.left, y: ev.clientY - r.top, w: r.width, h: r.height };
    };

    this.canvas.addEventListener('contextmenu', (e) => e.preventDefault());

    this.canvas.addEventListener('wheel', (e) => {
      e.preventDefault();
      if (!this.snapshot) return;
      const p = cssPos(e);
      const before = this.screenToWorld(p.x, p.y, p.w, p.h);
      const factor = Math.exp(-e.deltaY * 0.0018);
      this.pxPerMm = Math.max(0.2, Math.min(85, this.pxPerMm * factor));
      const after = this.screenToWorld(p.x, p.y, p.w, p.h);
      this.center.x += before.x - after.x;
      this.center.y += before.y - after.y;
      this.draw();
    }, { passive: false });

    this.canvas.addEventListener('dblclick', () => {
      this.fitScene();
      this.draw();
    });

    this.canvas.addEventListener('mousedown', (e) => {
      if (!this.snapshot) return;
      const p = cssPos(e);
      this.pointerCss = { x: p.x, y: p.y };
      if (e.button === 1 || e.button === 2 || e.shiftKey) {
        this.drag = { mode: 'pan', lastX: p.x, lastY: p.y };
        return;
      }
      if (e.button !== 0) return;

      if (this.tool === 'measure') {
        const wpt = this._snapMeasure(this.screenToWorld(p.x, p.y, p.w, p.h));
        this.drag = { mode: 'measure' };
        this.rulerPts = [wpt, { ...wpt }];
        this.draw();
        return;
      }

      const handle = this._rotationHandleScreen(p.w, p.h);
      if (handle && Math.hypot(handle.x - p.x, handle.y - p.y) <= 13) {
        this.drag = { mode: 'rotate', item: this.snapshot.selected, startMoved: false };
        return;
      }

      const hit = this._pickItem(p.x, p.y, p.w, p.h);
      if (hit) {
        const wRaw = this.screenToWorld(p.x, p.y, p.w, p.h);
        this.drag = {
          mode: 'move',
          item: hit.item,
          offset: { x: hit.pos.x - wRaw.x, y: hit.pos.y - wRaw.y },
          startMoved: false,
        };
        this.cb.onSelect(hit.item);
      } else {
        this.drag = { mode: 'pan', lastX: p.x, lastY: p.y };
        if (this.snapshot.selected) {
          this.cb.onSelect(null);
        }
      }
    });

    window.addEventListener('mousemove', (e) => {
      if (!this.snapshot) return;
      const p = cssPos(e);
      const inside = p.x >= 0 && p.y >= 0 && p.x <= p.w && p.y <= p.h;
      this.pointerCss = inside ? { x: p.x, y: p.y } : null;

      if (this.drag.mode === 'pan') {
        const dx = p.x - this.drag.lastX;
        const dy = p.y - this.drag.lastY;
        this.drag.lastX = p.x;
        this.drag.lastY = p.y;
        this.center.x -= dx / this.pxPerMm;
        this.center.y += dy / this.pxPerMm;
        this.draw();
        return;
      }

      if (this.drag.mode === 'measure') {
        const w2 = this._snapMeasure(this.screenToWorld(p.x, p.y, p.w, p.h));
        if (this.rulerPts) this.rulerPts[1] = w2;
        this.draw();
        return;
      }

      if (this.drag.mode === 'move' && this.drag.item) {
        const w = this.screenToWorld(p.x, p.y, p.w, p.h);
        let nx = w.x + this.drag.offset.x;
        let ny = w.y + this.drag.offset.y;
        if (this.overlays.snap) {
          nx = Math.round(nx * 2) * 0.5;
          ny = Math.abs(ny) < 2.2 ? 0.0 : Math.round(ny * 2) * 0.5;
        }
        const pushUndo = !this.drag.startMoved;
        this.drag.startMoved = true;
        this.cb.onMoveOrRotate(this.drag.item, { x: nx, y: ny }, null, pushUndo);
        return;
      }

      if (this.drag.mode === 'rotate' && this.drag.item) {
        const origin = this._getItemPos(this.drag.item);
        if (origin) {
          const w = this.screenToWorld(p.x, p.y, p.w, p.h);
          const dx = w.x - origin.x;
          const dy = w.y - origin.y;
          if (Math.hypot(dx, dy) > 1e-4) {
            let deg = (Math.atan2(dy, dx) * 180) / Math.PI;
            if (this.overlays.snap) deg = Math.round(deg * 2) * 0.5;
            const pushUndo = !this.drag.startMoved;
            this.drag.startMoved = true;
            this.cb.onMoveOrRotate(this.drag.item, null, deg, pushUndo);
          }
        }
        return;
      }

      if (inside) {
        this.hoveredRay = this._findHoveredRay(p.x, p.y, p.w, p.h);
        this.draw();
      }
    });

    window.addEventListener('mouseup', () => {
      if (this.drag.mode === 'measure' && this.rulerPts) {
        const a = this.rulerPts[0], b = this.rulerPts[1];
        if (Math.hypot(b.x - a.x, b.y - a.y) < 0.05) {
          this.rulerPts = null;
          this.draw();
        }
      }
      this.drag = { mode: 'none', item: null, offset: { x: 0, y: 0 }, startMoved: false };
    });
  }

  _getItemPos(item) {
    if (!item || !this.snapshot) return null;
    if (item.kind === 'source') {
      const s = this.snapshot.scene.sources.find((x) => x.id === item.id);
      return s ? s.position : null;
    }
    const e = this.snapshot.scene.elements.find((x) => x.id === item.id);
    return e ? e.position : null;
  }

  _getItemAngle(item) {
    if (!item || !this.snapshot) return 0;
    if (item.kind === 'source') {
      const s = this.snapshot.scene.sources.find((x) => x.id === item.id);
      return s ? s.angle_deg : 0;
    }
    const e = this.snapshot.scene.elements.find((x) => x.id === item.id);
    return e ? e.angle_deg : 0;
  }

  _snapMeasure(raw) {
    if (!this.snapshot) return raw;
    const tol = 9 / this.pxPerMm;
    let bestD = tol;
    let best = raw;
    const chk = (x, y) => {
      const d = Math.hypot(x - raw.x, y - raw.y);
      if (d < bestD) { bestD = d; best = { x, y }; }
    };
    chk(0, 0);
    for (const s of this.snapshot.scene.sources) chk(s.position.x, s.position.y);
    for (const e of this.snapshot.scene.elements) chk(e.position.x, e.position.y);
    const f = this.snapshot.analysis?.focus;
    if (f) chk(f.best_focus_pos.x, f.best_focus_pos.y);
    const p = this.snapshot.analysis?.paraxial;
    if (p?.f2_world_x != null) chk(p.f2_world_x, 0);
    if (p?.f1_world_x != null) chk(p.f1_world_x, 0);
    return best;
  }

  _rotationHandleScreen(w, h) {
    const sel = this.snapshot?.selected;
    if (!sel) return null;
    const pos = this._getItemPos(sel);
    if (!pos) return null;
    const ang = (this._getItemAngle(sel) * Math.PI) / 180;
    const dist = Math.max(sel.kind === 'source' ? 12 : 14, (sel.kind === 'source' ? 36 : 38) / this.pxPerMm);
    return this.worldToScreen(pos.x + Math.cos(ang) * dist, pos.y + Math.sin(ang) * dist, w, h);
  }

  _pickItem(sx, sy, w, h) {
    const pt = this.screenToWorld(sx, sy, w, h);
    const tol = 14 / this.pxPerMm;
    let best = null;
    for (const s of this.snapshot.scene.sources) {
      const d = Math.hypot(pt.x - s.position.x, pt.y - s.position.y);
      const rad = Math.max(
        s.kind.Collimated ? Math.max(6, 0.5 * s.kind.Collimated.beam_width) : 8,
        tol,
      );
      if (d <= rad && (!best || d < best.d)) {
        best = { d, item: { kind: 'source', id: s.id }, pos: { ...s.position } };
      }
    }
    const shapes = new Map(this.snapshot.element_shapes.map((x) => [x.id, x]));
    for (const e of this.snapshot.scene.elements) {
      const sh = shapes.get(e.id);
      const vr = sh ? sh.visual_radius : 20;
      const rad = Math.max(vr, tol * 1.4);
      const d = Math.hypot(pt.x - e.position.x, pt.y - e.position.y);
      if (d <= rad && (!best || d < best.d)) {
        best = { d, item: { kind: 'element', id: e.id }, pos: { ...e.position } };
      }
    }
    return best;
  }

  _findHoveredRay(sx, sy, w, h) {
    let bestD = 7.5;
    let bestIdx = null;
    const rays = this.snapshot.rays;
    for (let i = 0; i < rays.length; i += 1) {
      const r = rays[i];
      const a = this.worldToScreen(r.x0, r.y0, w, h);
      const b = this.worldToScreen(r.x1, r.y1, w, h);
      const dx = b.x - a.x;
      const dy = b.y - a.y;
      const lenSq = dx * dx + dy * dy;
      let d;
      if (lenSq < 1e-6) d = Math.hypot(sx - a.x, sy - a.y);
      else {
        const t = Math.max(0, Math.min(1, ((sx - a.x) * dx + (sy - a.y) * dy) / lenSq));
        d = Math.hypot(sx - (a.x + dx * t), sy - (a.y + dy * t));
      }
      if (d < bestD) { bestD = d; bestIdx = i; }
    }
    return bestIdx;
  }

  draw() {
    const snap = this.snapshot;
    const pal = themePalette();
    const { ctx, w, h } = setupCanvasDpr(this.canvas);
    ctx.fillStyle = pal.stageBg;
    ctx.fillRect(0, 0, w, h);

    if (!snap) return;
    if (this.overlays.grid) this._drawGrid(ctx, w, h, pal);
    this._drawAxes(ctx, w, h, pal);
    this._drawElements(ctx, w, h, pal);
    this._drawSources(ctx, w, h, pal);
    this._drawRays(ctx, w, h, pal);
    this._drawDetectorHits(ctx, w, h);
    if (this.overlays.normals) this._drawNormals(ctx, w, h, pal);
    if (this.overlays.cardinal) this._drawCardinal(ctx, w, h, pal);
    if (this.rulerPts) this._drawRuler(ctx, w, h, pal);
    if (this.tool === 'select') this._drawRotHandle(ctx, w, h, pal);
    this._drawScaleBar(ctx, w, h, pal);
    this.cb.onHudUpdate(this.pointerCss ? this.screenToWorld(this.pointerCss.x, this.pointerCss.y, w, h) : null, this.hoveredRay);
  }

  _drawGrid(ctx, w, h, pal) {
    const rawStep = 65 / this.pxPerMm;
    const pow10 = Math.pow(10, Math.floor(Math.log10(rawStep)));
    const mult = rawStep / pow10;
    const major = mult < 1.5 ? pow10 : mult < 3.5 ? 2 * pow10 : mult < 7.5 ? 5 * pow10 : 10 * pow10;
    const minor = major * 0.2;
    const tl = this.screenToWorld(0, 0, w, h);
    const br = this.screenToWorld(w, h, w, h);

    ctx.strokeStyle = pal.gridMinor;
    ctx.lineWidth = 1;
    ctx.beginPath();
    for (let x = Math.floor(tl.x / minor) * minor; x <= br.x; x += minor) {
      const sx = this.worldToScreen(x, 0, w, h).x;
      ctx.moveTo(sx, 0); ctx.lineTo(sx, h);
    }
    for (let y = Math.floor(br.y / minor) * minor; y <= tl.y; y += minor) {
      const sy = this.worldToScreen(0, y, w, h).y;
      ctx.moveTo(0, sy); ctx.lineTo(w, sy);
    }
    ctx.stroke();

    ctx.strokeStyle = pal.gridMajor;
    ctx.fillStyle = pal.textMuted;
    ctx.font = '10px "JetBrains Mono", monospace';
    ctx.beginPath();
    for (let xm = Math.floor(tl.x / major) * major; xm <= br.x; xm += major) {
      const sx = this.worldToScreen(xm, 0, w, h).x;
      ctx.moveTo(sx, 0); ctx.lineTo(sx, h);
      if (sx > 410 && sx < w - 30) {
        ctx.fillText(major >= 1 ? xm.toFixed(0) : xm.toFixed(1), sx + 3, 13);
      }
    }
    for (let ym = Math.floor(br.y / major) * major; ym <= tl.y; ym += major) {
      const sy = this.worldToScreen(0, ym, w, h).y;
      ctx.moveTo(0, sy); ctx.lineTo(w, sy);
      if (sy > 52 && sy < h - 38) {
        ctx.fillText(major >= 1 ? ym.toFixed(0) : ym.toFixed(1), 6, sy - 3);
      }
    }
    ctx.stroke();
  }

  _drawAxes(ctx, w, h, pal) {
    const o = this.worldToScreen(0, 0, w, h);
    ctx.save();
    ctx.strokeStyle = pal.axis;
    ctx.lineWidth = 1.1;
    if (o.y >= 0 && o.y <= h) {
      ctx.setLineDash([8, 6]);
      ctx.beginPath(); ctx.moveTo(0, o.y); ctx.lineTo(w, o.y); ctx.stroke();
    }
    ctx.setLineDash([]);
    if (o.x >= 0 && o.x <= w) {
      ctx.globalAlpha = 0.45;
      ctx.beginPath(); ctx.moveTo(o.x, 0); ctx.lineTo(o.x, h); ctx.stroke();
    }
    ctx.restore();
  }

  _drawElements(ctx, w, h, pal) {
    const shapes = new Map(this.snapshot.element_shapes.map((s) => [s.id, s]));
    const sel = this.snapshot.selected;
    for (const el of this.snapshot.scene.elements) {
      const sh = shapes.get(el.id);
      if (!sh) continue;
      const isSel = sel && sel.kind === 'element' && sel.id === el.id;
      const alpha = el.enabled ? 1 : 0.35;
      const strokeCss = isSel
        ? pal.amber
        : sh.kind_tag === 'mirror'
          ? pal.mirrorCol
          : `rgba(${sh.accent[0]},${sh.accent[1]},${sh.accent[2]},${alpha})`;

      for (const poly of sh.polys) {
        if (poly.pts.length < 3) continue;
        ctx.beginPath();
        poly.pts.forEach(([x, y], idx) => {
          const s = this.worldToScreen(x, y, w, h);
          if (idx === 0) ctx.moveTo(s.x, s.y);
          else ctx.lineTo(s.x, s.y);
        });
        ctx.closePath();
        const [r, g, b, a] = poly.tint;
        ctx.fillStyle = `rgba(${r},${g},${b},${(a / 255) * alpha * (pal.light ? 1.45 : 1)})`;
        ctx.fill();
        ctx.strokeStyle = isSel ? pal.amber : pal.lensStroke;
        ctx.lineWidth = isSel ? 2.1 : 1.5;
        ctx.stroke();
      }

      for (const line of sh.polylines) {
        if (line.length < 2) continue;
        if (sh.kind_tag === 'detector' || sh.kind_tag === 'waveplate' || sh.kind_tag === 'splitter') {
          ctx.beginPath();
          line.forEach(([x, y], idx) => {
            const s = this.worldToScreen(x, y, w, h);
            if (idx === 0) ctx.moveTo(s.x, s.y);
            else ctx.lineTo(s.x, s.y);
          });
          ctx.strokeStyle = `rgba(${sh.accent[0]},${sh.accent[1]},${sh.accent[2]},${0.25 * alpha})`;
          ctx.lineWidth = 5.5;
          ctx.stroke();
        }
        ctx.save();
        if (sh.kind_tag === 'splitter') ctx.setLineDash([6, 4]);
        ctx.beginPath();
        line.forEach(([x, y], idx) => {
          const s = this.worldToScreen(x, y, w, h);
          if (idx === 0) ctx.moveTo(s.x, s.y);
          else ctx.lineTo(s.x, s.y);
        });
        ctx.strokeStyle = strokeCss;
        ctx.lineWidth = sh.kind_tag === 'aperture' ? 4.2 : isSel ? 3.2 : 2.5;
        ctx.stroke();
        ctx.restore();
      }

      if (sh.ticks.length) {
        ctx.beginPath();
        for (const tk of sh.ticks) {
          const a = this.worldToScreen(tk.a[0], tk.a[1], w, h);
          const b = this.worldToScreen(tk.b[0], tk.b[1], w, h);
          ctx.moveTo(a.x, a.y);
          ctx.lineTo(b.x, b.y);
        }
        ctx.strokeStyle = strokeCss;
        ctx.lineWidth = 1.1;
        ctx.stroke();
      }

      const lbl = this.worldToScreen(el.position.x, el.position.y + sh.visual_radius * 0.95, w, h);
      ctx.fillStyle = isSel ? pal.amber : pal.textSecondary;
      ctx.font = '11px system-ui, sans-serif';
      ctx.textAlign = 'center';
      ctx.fillText(el.name, lbl.x, lbl.y - 5);
    }
    ctx.textAlign = 'left';
  }

  _drawSources(ctx, w, h, pal) {
    const sel = this.snapshot.selected;
    for (const s of this.snapshot.scene.sources) {
      const isSel = sel && sel.kind === 'source' && sel.id === s.id;
      const ang = (s.angle_deg * Math.PI) / 180;
      const dx = Math.cos(ang), dy = Math.sin(ang);
      const px = -dy, py = dx;
      const halfW = s.kind.Collimated ? Math.max(3, 0.5 * s.kind.Collimated.beam_width) : 4.5;
      const back = Math.max(3, Math.min(14, 10 / this.pxPerMm));
      const pTop = this.worldToScreen(s.position.x + px * halfW, s.position.y + py * halfW, w, h);
      const pBot = this.worldToScreen(s.position.x - px * halfW, s.position.y - py * halfW, w, h);
      const bTop = this.worldToScreen(s.position.x + px * halfW - dx * back, s.position.y + py * halfW - dy * back, w, h);
      const bBot = this.worldToScreen(s.position.x - px * halfW - dx * back, s.position.y - py * halfW - dy * back, w, h);
      const c = this.worldToScreen(s.position.x, s.position.y, w, h);
      const tip = this.worldToScreen(s.position.x + dx * back * 0.85, s.position.y + dy * back * 0.85, w, h);

      ctx.beginPath();
      ctx.moveTo(bBot.x, bBot.y); ctx.lineTo(pBot.x, pBot.y); ctx.lineTo(pTop.x, pTop.y); ctx.lineTo(bTop.x, bTop.y);
      ctx.closePath();
      ctx.fillStyle = pal.sourceFill;
      ctx.fill();
      const accent = !s.enabled ? '#64748b' : isSel ? pal.amber : pal.cyan;
      ctx.strokeStyle = accent;
      ctx.lineWidth = isSel ? 2.1 : 1.4;
      ctx.stroke();

      ctx.beginPath(); ctx.moveTo(c.x, c.y); ctx.lineTo(tip.x, tip.y); ctx.stroke();
      ctx.beginPath(); ctx.arc(c.x, c.y, 3, 0, Math.PI * 2); ctx.fillStyle = accent; ctx.fill();

      ctx.fillStyle = pal.textSecondary;
      ctx.font = '11px system-ui, sans-serif';
      ctx.textAlign = 'center';
      ctx.fillText(s.name, c.x, Math.min(pTop.y, pBot.y) - 6);
    }
    ctx.textAlign = 'left';
  }

  _drawRays(ctx, w, h, pal) {
    const rays = this.snapshot.rays;
    let maxP = 1e-9;
    for (const r of rays) if (r.power_mw > maxP) maxP = r.power_mw;
    const wfStep = Math.max(4, Math.min(60, 26 / this.pxPerMm));

    for (let i = 0; i < rays.length; i += 1) {
      const r = rays[i];
      const p0 = this.worldToScreen(r.x0, r.y0, w, h);
      const p1 = this.worldToScreen(r.x1, r.y1, w, h);
      const pNorm = Math.max(0.12, Math.min(1, Math.sqrt(r.power_mw / maxP)));
      const [cr, cg, cb] = r.rgb;
      const darkBoost = pal.light ? 0.88 : 1.0;
      const rr = Math.round(cr * darkBoost), gg = Math.round(cg * darkBoost), bb = Math.round(cb * darkBoost);

      if (this.hoveredRay === i) {
        ctx.strokeStyle = pal.light ? 'rgba(15,23,42,0.45)' : 'rgba(255,255,255,0.5)';
        ctx.lineWidth = 4.8;
        ctx.beginPath(); ctx.moveTo(p0.x, p0.y); ctx.lineTo(p1.x, p1.y); ctx.stroke();
        ctx.strokeStyle = `rgb(${rr},${gg},${bb})`;
        ctx.lineWidth = 2.2;
        ctx.beginPath(); ctx.moveTo(p0.x, p0.y); ctx.lineTo(p1.x, p1.y); ctx.stroke();
      } else if (r.is_ghost) {
        ctx.strokeStyle = `rgba(${rr},${gg},${bb},${pNorm * 0.42})`;
        ctx.lineWidth = 1.0;
        ctx.beginPath(); ctx.moveTo(p0.x, p0.y); ctx.lineTo(p1.x, p1.y); ctx.stroke();
      } else {
        ctx.strokeStyle = `rgba(${rr},${gg},${bb},${pNorm * (pal.light ? 0.24 : 0.22)})`;
        ctx.lineWidth = 3.8;
        ctx.beginPath(); ctx.moveTo(p0.x, p0.y); ctx.lineTo(p1.x, p1.y); ctx.stroke();
        ctx.strokeStyle = `rgba(${rr},${gg},${bb},${0.5 + 0.5 * pNorm})`;
        ctx.lineWidth = 1.5;
        ctx.beginPath(); ctx.moveTo(p0.x, p0.y); ctx.lineTo(p1.x, p1.y); ctx.stroke();

        if (this.overlays.waves && r.opl_end_mm > r.opl_start_mm + 1e-6) {
          const dx = r.x1 - r.x0, dy = r.y1 - r.y0;
          const len = Math.hypot(dx, dy);
          if (len > 1e-6) {
            const ux = dx / len, uy = dy / len;
            const px = -uy, py = ux;
            const tick = Math.max(0.4, 3 / this.pxPerMm);
            const nMed = Math.max(1, r.n_medium);
            let k = Math.ceil(r.opl_start_mm / wfStep) * wfStep;
            ctx.strokeStyle = pal.light ? 'rgba(14,116,144,0.55)' : 'rgba(235,248,255,0.52)';
            ctx.lineWidth = 1.1;
            ctx.beginPath();
            while (k < r.opl_end_mm) {
              const dist = (k - r.opl_start_mm) / nMed;
              const wx = r.x0 + ux * dist, wy = r.y0 + uy * dist;
              const wa = this.worldToScreen(wx - px * tick, wy - py * tick, w, h);
              const wb = this.worldToScreen(wx + px * tick, wy + py * tick, w, h);
              ctx.moveTo(wa.x, wa.y); ctx.lineTo(wb.x, wb.y);
              k += wfStep;
            }
            ctx.stroke();
          }
        }
      }
    }
  }

  _drawDetectorHits(ctx, w, h) {
    for (const hit of this.snapshot.detector_hits) {
      const p = this.worldToScreen(hit.x, hit.y, w, h);
      ctx.fillStyle = `rgba(${hit.rgb[0]},${hit.rgb[1]},${hit.rgb[2]},0.92)`;
      ctx.beginPath(); ctx.arc(p.x, p.y, 2.8, 0, Math.PI * 2); ctx.fill();
    }
  }

  _drawNormals(ctx, w, h, pal) {
    const len = Math.max(4, 12 / this.pxPerMm);
    ctx.strokeStyle = pal.amber;
    ctx.lineWidth = 1.1;
    ctx.beginPath();
    for (const n of this.snapshot.normals) {
      const p0 = this.worldToScreen(n.x, n.y, w, h);
      const p1 = this.worldToScreen(n.x + n.nx * len, n.y + n.ny * len, w, h);
      ctx.moveTo(p0.x, p0.y); ctx.lineTo(p1.x, p1.y);
    }
    ctx.stroke();
  }

  _drawCardinal(ctx, w, h, pal) {
    const p = this.snapshot.analysis?.paraxial;
    ctx.font = '10px "JetBrains Mono", monospace';
    if (p) {
      ctx.save();
      ctx.setLineDash([4, 4]);
      ctx.strokeStyle = pal.light ? 'rgba(37,99,235,0.48)' : 'rgba(130,175,255,0.48)';
      ctx.fillStyle = pal.light ? '#2563eb' : '#82afff';
      for (const [lbl, x] of [['H1', p.h1_world_x], ['H2', p.h2_world_x]]) {
        if (x != null && Math.abs(x) < 3000) {
          const top = this.worldToScreen(x, 38, w, h);
          const bot = this.worldToScreen(x, -38, w, h);
          ctx.beginPath(); ctx.moveTo(top.x, top.y); ctx.lineTo(bot.x, bot.y); ctx.stroke();
          ctx.fillText(lbl, top.x + 3, top.y);
        }
      }
      ctx.restore();

      ctx.strokeStyle = pal.cyan;
      ctx.fillStyle = pal.cyan;
      ctx.lineWidth = 1.4;
      for (const [lbl, x] of [['F1', p.f1_world_x], ['F2', p.f2_world_x]]) {
        if (x != null && Math.abs(x) < 3000) {
          const pt = this.worldToScreen(x, 0, w, h);
          ctx.beginPath();
          ctx.moveTo(pt.x - 5.5, pt.y); ctx.lineTo(pt.x + 5.5, pt.y);
          ctx.moveTo(pt.x, pt.y - 5.5); ctx.lineTo(pt.x, pt.y + 5.5);
          ctx.stroke();
          ctx.textAlign = 'center';
          ctx.fillText(lbl, pt.x, pt.y + 15);
        }
      }
    }
    const f = this.snapshot.analysis?.focus;
    if (f) {
      const pt = this.worldToScreen(f.best_focus_pos.x, f.best_focus_pos.y, w, h);
      ctx.strokeStyle = pal.amber;
      ctx.fillStyle = pal.amber;
      ctx.lineWidth = 1.6;
      ctx.beginPath(); ctx.arc(pt.x, pt.y, 6.5, 0, Math.PI * 2); ctx.stroke();
      ctx.beginPath();
      ctx.moveTo(pt.x - 4, pt.y); ctx.lineTo(pt.x + 4, pt.y);
      ctx.moveTo(pt.x, pt.y - 4); ctx.lineTo(pt.x, pt.y + 4);
      ctx.stroke();
      ctx.textAlign = 'center';
      ctx.fillText(`Best Focus (${f.best_focus_pos.x.toFixed(2)} mm)`, pt.x, pt.y - 10);
    }
    ctx.textAlign = 'left';
  }

  _drawRuler(ctx, w, h, pal) {
    const [a, b] = this.rulerPts;
    const pa = this.worldToScreen(a.x, a.y, w, h);
    const pb = this.worldToScreen(b.x, b.y, w, h);
    ctx.save();
    ctx.strokeStyle = pal.emerald;
    ctx.lineWidth = 1.8;
    ctx.setLineDash([6, 4]);
    ctx.beginPath(); ctx.moveTo(pa.x, pa.y); ctx.lineTo(pb.x, pb.y); ctx.stroke();
    ctx.setLineDash([]);
    ctx.fillStyle = pal.emerald;
    ctx.beginPath(); ctx.arc(pa.x, pa.y, 4, 0, Math.PI * 2); ctx.fill();
    ctx.beginPath(); ctx.arc(pb.x, pb.y, 4, 0, Math.PI * 2); ctx.fill();

    const dx = b.x - a.x, dy = b.y - a.y, dist = Math.hypot(dx, dy);
    if (dist > 1e-4) {
      const ang = (Math.atan2(dy, dx) * 180) / Math.PI;
      const text = `L = ${dist.toFixed(3)} mm (Δx ${dx >= 0 ? '+' : ''}${dx.toFixed(2)}, Δy ${dy >= 0 ? '+' : ''}${dy.toFixed(2)}) θ = ${ang >= 0 ? '+' : ''}${ang.toFixed(2)}°`;
      ctx.font = '10.5px "JetBrains Mono", monospace';
      const tw = ctx.measureText(text).width + 14;
      const mx = 0.5 * (pa.x + pb.x), my = 0.5 * (pa.y + pb.y) - 16;
      ctx.fillStyle = pal.light ? 'rgba(255,255,255,0.88)' : 'rgba(12,18,32,0.86)';
      ctx.strokeStyle = pal.emerald;
      ctx.lineWidth = 1.1;
      ctx.beginPath(); ctx.roundRect(mx - tw / 2, my - 11, tw, 22, 7); ctx.fill(); ctx.stroke();
      ctx.fillStyle = pal.textPrimary;
      ctx.textAlign = 'center';
      ctx.fillText(text, mx, my + 4);
    }
    ctx.restore();
  }

  _drawRotHandle(ctx, w, h, pal) {
    const sel = this.snapshot?.selected;
    if (!sel) return;
    const handle = this._rotationHandleScreen(w, h);
    const origin = this._getItemPos(sel);
    if (!handle || !origin) return;
    const so = this.worldToScreen(origin.x, origin.y, w, h);
    ctx.strokeStyle = pal.amber;
    ctx.lineWidth = 1.3;
    ctx.beginPath(); ctx.moveTo(so.x, so.y); ctx.lineTo(handle.x, handle.y); ctx.stroke();
    ctx.fillStyle = pal.amber;
    ctx.beginPath(); ctx.arc(handle.x, handle.y, 5.5, 0, Math.PI * 2); ctx.fill();
    ctx.strokeStyle = '#000';
    ctx.lineWidth = 1.2;
    ctx.stroke();
  }

  _drawScaleBar(ctx, w, h, pal) {
    const rawMm = 90 / this.pxPerMm;
    const pow10 = Math.pow(10, Math.floor(Math.log10(rawMm)));
    const mult = rawMm / pow10;
    const barMm = mult < 1.5 ? pow10 : mult < 3.5 ? 2 * pow10 : mult < 7.5 ? 5 * pow10 : 10 * pow10;
    const barPx = barMm * this.pxPerMm;
    const yBar = h - 14, x1 = w - 16, x0 = x1 - barPx;
    ctx.strokeStyle = pal.textSecondary;
    ctx.lineWidth = 1.6;
    ctx.beginPath();
    ctx.moveTo(x0, yBar); ctx.lineTo(x1, yBar);
    ctx.moveTo(x0, yBar - 4); ctx.lineTo(x0, yBar + 4);
    ctx.moveTo(x1, yBar - 4); ctx.lineTo(x1, yBar + 4);
    ctx.stroke();
    ctx.fillStyle = pal.textSecondary;
    ctx.font = '10px "JetBrains Mono", monospace';
    ctx.textAlign = 'center';
    ctx.fillText(barMm >= 1 ? `${barMm.toFixed(0)} mm` : `${barMm.toFixed(2)} mm`, 0.5 * (x0 + x1), yBar - 6);
    ctx.textAlign = 'left';
  }
}
