import { Bench2DController } from './canvas2d.js';
import {
  drawDetectorIrradiance,
  drawDispersionPlot,
  drawFresnelPlot,
  drawOpdPlot,
  drawRayFanPlot,
  drawSpotDiagram3d,
} from './plots.js';
import { invoke } from './utils.js';
import { Viewport3DController } from './viewport3d.js';

const $ = (id) => document.getElementById(id);

const ADD_TEMPLATES = {
  beam: () => ({
    isSource: true,
    name: 'Collimated Beam',
    pos: [-110, 0],
    angle: 0,
    kind: { Collimated: { beam_width: 30, ray_count: 13 } },
  }),
  point: () => ({
    isSource: true,
    name: 'Point Source',
    pos: [-110, 0],
    angle: 0,
    kind: { PointFan: { half_angle_deg: 18, ray_count: 15 } },
  }),
  laser: () => ({
    isSource: true,
    name: 'Laser Ray',
    pos: [-110, 0],
    angle: 0,
    kind: 'SingleRay',
  }),
  lens: () => ({
    isSource: false,
    name: 'Thick Lens',
    pos: [20, 0],
    angle: 0,
    kind: {
      ThickLens: {
        r1: 100, k1: 0, r2: -100, k2: 0, thickness: 8, half_height: 24,
        material: 'NBk7', coating: 'IdealAR', a4_front: 0, a6_front: 0, a4_back: 0, a6_back: 0,
      },
    },
  }),
  doublet: () => ({
    isSource: false,
    name: 'Achromat Doublet',
    pos: [20, 0],
    angle: 0,
    kind: {
      DoubletLens: { r1: 61.5, r2: -33.5, r3: -129.71, t1: 6.5, t2: 2.5, half_height: 20, mat1: 'NBk7', mat2: 'NF2', coating: 'IdealAR' },
    },
  }),
  flat_mirror: () => ({
    isSource: false,
    name: 'Flat Mirror',
    pos: [50, 0],
    angle: 45,
    kind: { Mirror: { radius: 0, conic: 0, half_height: 28, reflectivity: 0.99, hole_half_height: 0 } },
  }),
  parabolic: () => ({
    isSource: false,
    name: 'Parabolic Mirror',
    pos: [80, 0],
    angle: 0,
    kind: { Mirror: { radius: -200, conic: -1, half_height: 40, reflectivity: 0.99, hole_half_height: 0 } },
  }),
  prism: () => ({
    isSource: false,
    name: '60° Prism',
    pos: [20, 0],
    angle: 0,
    kind: { Prism: { apex_deg: 60, side_length: 60, material: 'NSf11', coating: 'Uncoated' } },
  }),
  splitter: () => ({
    isSource: false,
    name: '50/50 Splitter',
    pos: [30, 0],
    angle: -45,
    kind: { BeamSplitter: { half_height: 26, reflectivity: 0.5 } },
  }),
  aperture: () => ({
    isSource: false,
    name: 'Aperture Stop',
    pos: [-30, 0],
    angle: 0,
    kind: { Aperture: { opening_half_height: 12, outer_half_height: 36 } },
  }),
  grating: () => ({
    isSource: false,
    name: '600 l/mm Grating',
    pos: [0, 0],
    angle: 0,
    kind: { Grating: { half_height: 28, lines_per_mm: 600, max_order: 2, mode: 'Transmission' } },
  }),
  polarizer: () => ({
    isSource: false,
    name: 'Linear Polarizer',
    pos: [15, 0],
    angle: 0,
    kind: { Waveplate: { half_height: 22, kind: 'LinearPolarizer', axis_deg: 0 } },
  }),
  qwp: () => ({
    isSource: false,
    name: 'λ/4 Waveplate',
    pos: [35, 0],
    angle: 0,
    kind: { Waveplate: { half_height: 22, kind: 'QuarterWavePlate', axis_deg: 45 } },
  }),
  detector: () => ({
    isSource: false,
    name: 'Detector',
    pos: [110, 0],
    angle: 0,
    kind: { Detector: { half_height: 25 } },
  }),
};

class LightLabStudioApp {
  constructor() {
    this.snap = null;
    this.presets = [];
    this.materials = [];
    this.viewMode = '2d';
    this.activeTab = 'paraxial';
    this.sceneSyncPending = false;
    this.latestStats3d = null;
    this.bench2d = new Bench2DController($('canvas-2d'), {
      onSelect: (sel) => this.selectItem(sel),
      onMoveOrRotate: (item, pos, ang, pushUndo) => this.handleCanvasTransform(item, pos, ang, pushUndo),
      onHudUpdate: (cursorMm, hoverIdx) => this.update2dProbeHud(cursorMm, hoverIdx),
    });
    this.vp3d = new Viewport3DController($('canvas-3d-raster'), $('canvas-3d-overlay'), {
      onSelect: (sel) => this.selectItem(sel),
      onStatsUpdate: (stats) => this.update3dTelemetryHud(stats),
      onOverlayAnalysis: (a3d, hits) => {
        if (this.snap) {
          this.snap.analysis3d = a3d;
          this.snap.caustic_hits = hits;
          if (this.activeTab === 'detector') this.renderTabs();
        }
      },
    });
  }

  async init() {
    this._applySavedTheme();
    this._wireUiEvents();
    const initial = await invoke('init_studio');
    this.presets = initial.presets || [];
    this.materials = initial.materials || [];
    this._populatePresetSelect();
    $('version-badge').textContent = `v${initial.version}`;
    $('about-title').textContent = `LightLab v${initial.version}`;

    this._applySnapshot(initial, true);
    if (initial.start_3d) {
      this.setViewMode('3d');
    } else {
      this.bench2d.fitScene();
      this.bench2d.draw();
    }
  }

  _applySavedTheme() {
    const saved = localStorage.getItem('lightlab_liquid_glass_theme') || 'dark';
    this.setTheme(saved, false);
  }

  setTheme(theme, redraw = true) {
    const next = theme === 'light' ? 'light' : 'dark';
    document.documentElement.setAttribute('data-theme', next);
    localStorage.setItem('lightlab_liquid_glass_theme', next);
    $('btn-theme-toggle').textContent = next === 'light' ? '🌙 Dark Glass' : '☀ Light Glass';
    if (redraw) {
      this.bench2d.draw();
      this.renderTabs();
      if (this.viewMode === '3d') this.vp3d.refreshOverlay();
    }
  }

  _populatePresetSelect() {
    const sel = $('preset-select');
    sel.innerHTML = '';
    const groups = new Map();
    for (const p of this.presets) {
      if (!groups.has(p.category)) groups.set(p.category, []);
      groups.get(p.category).push(p);
    }
    for (const [cat, items] of groups) {
      const og = document.createElement('optgroup');
      og.label = cat;
      for (const p of items) {
        const opt = document.createElement('option');
        opt.value = p.id;
        opt.textContent = p.name;
        opt.title = p.summary;
        og.appendChild(opt);
      }
      sel.appendChild(og);
    }
    const customOpt = document.createElement('option');
    customOpt.value = 'custom';
    customOpt.textContent = 'Custom Optical Bench';
    sel.appendChild(customOpt);
  }

  _applySnapshot(snap, refit2d = false) {
    const prevPreset = this.snap?.active_preset_id;
    this.snap = snap;
    $('preset-select').value = this.presets.some((p) => p.id === snap.active_preset_id) ? snap.active_preset_id : 'custom';
    $('btn-undo').disabled = !snap.can_undo;
    $('btn-redo').disabled = !snap.can_redo;
    $('ambient-select').value = typeof snap.scene.settings.ambient === 'string' ? snap.scene.settings.ambient : 'Vacuum';
    $('max-bounces-input').value = snap.scene.settings.max_bounces;

    const ghostBtn = document.querySelector('#hud-2d-controls [data-ov="ghosts"]');
    if (ghostBtn) ghostBtn.classList.toggle('active', !!snap.scene.settings.trace_fresnel_ghosts);

    this.bench2d.setSnapshot(snap, refit2d || prevPreset !== snap.active_preset_id);
    this._sync3dControlsFromSnap();
    this._renderHierarchy();
    this._renderInspector();
    this.renderTabs();
    this._updateStatusBar();
    this._update2dTopRightTelemetry();

    if (this.viewMode === '3d') {
      this.vp3d.invalidate(true);
    }
  }

  _sync3dControlsFromSnap() {
    const rset = this.snap?.render3d_settings;
    const tcfg = this.snap?.trace3d_cfg;
    if (!rset || !tcfg) return;
    this.vp3d.wireframeOnly = !!rset.wireframe_only;
    this.vp3d.wireframeOverlay = !!rset.wireframe_overlay;
    this.vp3d.isBrightStudio = rset.backdrop === 'BrightStudio';
    this.vp3d.targetSpp = rset.target_spp;

    $('rt-mode-pt').classList.toggle('active', !rset.wireframe_only);
    $('rt-mode-wire').classList.toggle('active', !!rset.wireframe_only);
    document.querySelectorAll('[data-studio]').forEach((b) => b.classList.toggle('active', b.dataset.studio === rset.backdrop));
    $('rt-caustics').checked = !!rset.caustics_enabled;
    $('rt-spectral').checked = !!rset.spectral_rt;
    $('rt-gobo').checked = !!rset.gobo_shadow;
    $('rt-beams').checked = !!rset.show_beams;
    $('rt-emitters').checked = !!rset.show_emitters;
    $('rt-wire').checked = !!rset.wireframe_overlay;
    document.querySelectorAll('.spp-btn').forEach((b) => b.classList.toggle('active', Number(b.dataset.spp) === rset.target_spp));
    $('rt-bloom').value = rset.bloom_strength.toFixed(2);
    $('rt-dof').value = rset.dof_aperture_mm.toFixed(1);
    $('rt-ev').value = rset.exposure.toFixed(2);
    $('rt-bounces').value = rset.max_camera_bounces;
    document.querySelectorAll('.pupil-btn').forEach((b) => b.classList.toggle('active', Number(b.dataset.rings) === tcfg.pupil_rings));
    $('rt-pupil-pattern').textContent = tcfg.pattern === 'CircularHex' ? 'Hex' : 'Cross';
    document.querySelectorAll('.photon-btn').forEach((b) => b.classList.toggle('active', Number(b.dataset.photons) === rset.caustic_photons));
  }

  setViewMode(mode) {
    this.viewMode = mode;
    const is3d = mode === '3d';
    $('mode-2d-btn').classList.toggle('active', !is3d);
    $('mode-3d-btn').classList.toggle('active', is3d);
    $('tools-2d-group').classList.toggle('hidden', is3d);
    $('view-2d').classList.toggle('hidden', is3d);
    $('view-3d').classList.toggle('hidden', !is3d);
    $('btn-exp-png').textContent = is3d ? '💾 Save 3D Raytraced .PNG' : '💾 Save Raster .PNG';

    this.vp3d.setActive(is3d);
    if (!is3d) {
      this.bench2d.draw();
    } else {
      this.update3dTelemetryHud(this.latestStats3d || { w: 0, h: 0, spp: 0, target: this.snap.render3d_settings.target_spp, ms: 0, hits: this.snap.caustic_hits, rays: this.snap.analysis3d.segment_count, hq: true });
    }
    this._renderInspector();
    this.renderTabs();
    this._updateStatusBar();
  }

  async commitScene(pushUndo = true, statusMsg = null, selected = undefined) {
    const nextSnap = await invoke('update_scene_cmd', {
      scene: this.snap.scene,
      pushUndo,
      statusMsg,
      selected: selected === undefined ? this.snap.selected : selected,
    });
    this._applySnapshot(nextSnap, false);
  }

  async selectItem(sel) {
    const nextSnap = await invoke('set_selected_cmd', { selected: sel });
    this._applySnapshot(nextSnap, false);
  }

  async handleCanvasTransform(item, pos, ang, pushUndo) {
    const sc = this.snap.scene;
    const target = item.kind === 'source'
      ? sc.sources.find((s) => s.id === item.id)
      : sc.elements.find((e) => e.id === item.id);
    if (!target) return;
    if (pos) target.position = pos;
    if (ang !== null) target.angle_deg = ang;

    if (this.sceneSyncPending) return;
    this.sceneSyncPending = true;
    requestAnimationFrame(async () => {
      this.sceneSyncPending = false;
      await this.commitScene(pushUndo);
    });
  }

  addComponent(key) {
    const tmplFn = ADD_TEMPLATES[key];
    if (!tmplFn || !this.snap) return;
    const t = tmplFn();
    const sc = this.snap.scene;
    const id = sc.next_id;
    sc.next_id += 1;
    let sel;
    if (t.isSource) {
      sc.sources.push({
        id,
        name: t.name,
        enabled: true,
        position: { x: t.pos[0], y: t.pos[1] },
        angle_deg: t.angle,
        kind: t.kind,
        spectrum: { Monochromatic: { lambda_nm: 587.5618 } },
        polarization: 'Unpolarized',
        power_mw: 10.0,
      });
      sel = { kind: 'source', id };
    } else {
      sc.elements.push({
        id,
        name: t.name,
        enabled: true,
        position: { x: t.pos[0], y: t.pos[1] },
        angle_deg: t.angle,
        kind: t.kind,
      });
      sel = { kind: 'element', id };
    }
    this.commitScene(true, `Added ${t.name}`, sel);
  }

  duplicateSelected() {
    const sel = this.snap?.selected;
    if (!sel) return;
    const sc = this.snap.scene;
    const id = sc.next_id;
    sc.next_id += 1;
    if (sel.kind === 'source') {
      const orig = sc.sources.find((s) => s.id === sel.id);
      if (!orig) return;
      const copy = structuredClone(orig);
      copy.id = id;
      copy.name = `${copy.name} Copy`;
      copy.position.x += 12;
      copy.position.y += 12;
      sc.sources.push(copy);
    } else {
      const orig = sc.elements.find((e) => e.id === sel.id);
      if (!orig) return;
      const copy = structuredClone(orig);
      copy.id = id;
      copy.name = `${copy.name} Copy`;
      copy.position.x += 15;
      copy.position.y += 12;
      sc.elements.push(copy);
    }
    this.commitScene(true, 'Duplicated item.', { kind: sel.kind, id });
  }

  deleteSelected() {
    const sel = this.snap?.selected;
    if (!sel) return;
    const sc = this.snap.scene;
    if (sel.kind === 'source') sc.sources = sc.sources.filter((s) => s.id !== sel.id);
    else sc.elements = sc.elements.filter((e) => e.id !== sel.id);
    this.commitScene(true, 'Removed component.', null);
  }

  async push3dSettings(rebuildWorld = false) {
    this._sync3dControlsFromSnap();
    const res = await invoke('set_3d_config_cmd', {
      render3dSettings: this.snap.render3d_settings,
      trace3dCfg: this.snap.trace3d_cfg,
      rebuildWorld,
    });
    this.snap.render3d_settings = res.render3d_settings;
    this.snap.trace3d_cfg = res.trace3d_cfg;
    this.snap.analysis3d = res.analysis3d;
    this.snap.caustic_hits = res.caustic_hits;
    this._sync3dControlsFromSnap();
    this.vp3d.invalidate(true);
    if (this.activeTab === 'detector') this.renderTabs();
  }

  _wireUiEvents() {
    window.addEventListener('resize', () => {
      this.bench2d.draw();
      this.renderTabs();
      if (this.viewMode === '3d') this.vp3d.triggerRender(true);
    });

    $('btn-theme-toggle').addEventListener('click', () => {
      const cur = document.documentElement.getAttribute('data-theme');
      this.setTheme(cur === 'light' ? 'dark' : 'light', true);
    });

    $('btn-tutorial').addEventListener('click', () => invoke('open_external_url_cmd', { url: this.snap?.tutorial_url || 'https://youtu.be/pj4tZ_srBxA' }));
    $('about-tutorial-btn').addEventListener('click', () => invoke('open_external_url_cmd', { url: this.snap?.tutorial_url || 'https://youtu.be/pj4tZ_srBxA' }));
    $('about-github-btn').addEventListener('click', () => invoke('open_external_url_cmd', { url: this.snap?.github_url || 'https://github.com/polychroms/lightlab' }));

    $('mode-2d-btn').addEventListener('click', () => this.setViewMode('2d'));
    $('mode-3d-btn').addEventListener('click', () => this.setViewMode('3d'));

    $('preset-select').addEventListener('change', async (e) => {
      if (e.target.value === 'custom') return;
      const next = await invoke('load_preset_cmd', { presetId: e.target.value });
      this._applySnapshot(next, true);
      if (next.active_preset_id === 'studio_prism_caustic') {
        this.setViewMode('3d');
      }
    });

    $('btn-undo').addEventListener('click', async () => this._applySnapshot(await invoke('undo_cmd')));
    $('btn-redo').addEventListener('click', async () => this._applySnapshot(await invoke('redo_cmd')));

    $('tool-select-btn').addEventListener('click', () => this._set2dTool('select'));
    $('tool-measure-btn').addEventListener('click', () => this._set2dTool('measure'));

    document.querySelectorAll('#hud-2d-controls [data-ov]').forEach((btn) => {
      btn.addEventListener('click', () => {
        const key = btn.dataset.ov;
        if (key === 'ghosts') {
          this.snap.scene.settings.trace_fresnel_ghosts = !this.snap.scene.settings.trace_fresnel_ghosts;
          this.commitScene(true);
        } else {
          this.bench2d.overlays[key] = !this.bench2d.overlays[key];
          btn.classList.toggle('active', this.bench2d.overlays[key]);
          this.bench2d.draw();
        }
      });
    });
    $('btn-2d-fit').addEventListener('click', () => { this.bench2d.fitScene(); this.bench2d.draw(); });

    $('btn-autofocus').addEventListener('click', async () => {
      try { this._applySnapshot(await invoke('optimize_cmd', { kind: 'autofocus' })); }
      catch (err) { this._setStatus(String(err)); }
    });

    const optMenu = $('optimize-menu');
    $('btn-optimize-menu').addEventListener('click', (e) => {
      e.stopPropagation();
      optMenu.classList.toggle('hidden');
    });
    document.addEventListener('click', () => optMenu.classList.add('hidden'));
    optMenu.querySelectorAll('[data-opt]').forEach((item) => {
      item.addEventListener('click', async () => {
        optMenu.classList.add('hidden');
        try { this._applySnapshot(await invoke('optimize_cmd', { kind: item.dataset.opt })); }
        catch (err) { this._setStatus(String(err)); }
      });
    });

    $('add-components-grid').querySelectorAll('[data-add]').forEach((btn) => {
      btn.addEventListener('click', () => this.addComponent(btn.dataset.add));
    });
    $('btn-duplicate').addEventListener('click', () => this.duplicateSelected());
    $('btn-delete').addEventListener('click', () => this.deleteSelected());

    $('ambient-select').addEventListener('change', (e) => {
      this.snap.scene.settings.ambient = e.target.value;
      this.commitScene(true);
    });
    $('max-bounces-input').addEventListener('change', (e) => {
      this.snap.scene.settings.max_bounces = Math.max(1, Math.min(64, Number(e.target.value) || 8));
      this.commitScene(true);
    });

    // Telemetry tabs
    document.querySelectorAll('[data-tab]').forEach((tabBtn) => {
      tabBtn.addEventListener('click', () => {
        this.activeTab = tabBtn.dataset.tab;
        document.querySelectorAll('[data-tab]').forEach((b) => b.classList.toggle('active', b === tabBtn));
        ['paraxial', 'plots', 'material', 'detector'].forEach((t) => $(`tab-${t}`).classList.toggle('hidden', t !== this.activeTab));
        this.renderTabs();
      });
    });

    // 3D Studio HUD controls
    $('rt-mode-pt').addEventListener('click', () => { this.snap.render3d_settings.wireframe_only = false; this.push3dSettings(false); });
    $('rt-mode-wire').addEventListener('click', () => { this.snap.render3d_settings.wireframe_only = true; this.push3dSettings(false); });
    $('btn-toggle-rt-drawer').addEventListener('click', () => {
      const dr = $('rt-drawer');
      const hidden = dr.classList.toggle('hidden');
      $('btn-toggle-rt-drawer').textContent = hidden ? '▸ RT' : '▾ RT';
    });

    document.querySelectorAll('[data-cam3d]').forEach((btn) => {
      btn.addEventListener('click', async () => {
        const p = btn.dataset.cam3d;
        await invoke('camera_3d_cmd', p === 'fit' ? { action: 'fit' } : { action: 'preset', preset: p });
        this.vp3d.invalidate(true);
      });
    });

    document.querySelectorAll('[data-studio]').forEach((btn) => {
      btn.addEventListener('click', () => {
        const b = btn.dataset.studio;
        const r = this.snap.render3d_settings;
        r.backdrop = b;
        if (b === 'BrightStudio') { r.show_emitters = false; r.gobo_shadow = true; r.caustics_enabled = true; }
        else if (b === 'Breadboard') { r.show_emitters = true; r.gobo_shadow = false; }
        this.push3dSettings(true);
      });
    });

    $('rt-caustics').addEventListener('change', (e) => { this.snap.render3d_settings.caustics_enabled = e.target.checked; this.push3dSettings(true); });
    $('rt-spectral').addEventListener('change', (e) => { this.snap.render3d_settings.spectral_rt = e.target.checked; this.push3dSettings(false); });
    $('rt-gobo').addEventListener('change', (e) => { this.snap.render3d_settings.gobo_shadow = e.target.checked; this.push3dSettings(false); });
    $('rt-beams').addEventListener('change', (e) => { this.snap.render3d_settings.show_beams = e.target.checked; this.push3dSettings(false); });
    $('rt-emitters').addEventListener('change', (e) => { this.snap.render3d_settings.show_emitters = e.target.checked; this.push3dSettings(false); });
    $('rt-wire').addEventListener('change', (e) => { this.snap.render3d_settings.wireframe_overlay = e.target.checked; this.push3dSettings(false); });

    document.querySelectorAll('.spp-btn').forEach((b) => {
      b.addEventListener('click', () => { this.snap.render3d_settings.target_spp = Number(b.dataset.spp); this.push3dSettings(false); });
    });
    document.querySelectorAll('.pupil-btn').forEach((b) => {
      b.addEventListener('click', () => { this.snap.trace3d_cfg.pupil_rings = Number(b.dataset.rings); this.push3dSettings(true); });
    });
    $('rt-pupil-pattern').addEventListener('click', () => {
      this.snap.trace3d_cfg.pattern = this.snap.trace3d_cfg.pattern === 'CircularHex' ? 'CrossAxes' : 'CircularHex';
      this.push3dSettings(true);
    });
    document.querySelectorAll('.photon-btn').forEach((b) => {
      b.addEventListener('click', () => { this.snap.render3d_settings.caustic_photons = Number(b.dataset.photons); this.push3dSettings(true); });
    });

    $('rt-bloom').addEventListener('change', (e) => {
      const val = Math.max(0, Math.min(1.5, Number(e.target.value) || 0));
      this.snap.render3d_settings.bloom_strength = val;
      this.vp3d.retonemap(val, this.snap.render3d_settings.exposure);
    });
    $('rt-ev').addEventListener('change', (e) => {
      const val = Math.max(0.2, Math.min(4, Number(e.target.value) || 1));
      this.snap.render3d_settings.exposure = val;
      this.vp3d.retonemap(this.snap.render3d_settings.bloom_strength, val);
    });
    $('rt-dof').addEventListener('change', (e) => {
      this.snap.render3d_settings.dof_aperture_mm = Math.max(0, Math.min(20, Number(e.target.value) || 0));
      this.push3dSettings(false);
    });
    $('rt-bounces').addEventListener('change', (e) => {
      this.snap.render3d_settings.max_camera_bounces = Math.max(3, Math.min(12, Number(e.target.value) || 8));
      this.push3dSettings(false);
    });

    // Modals
    $('btn-export').addEventListener('click', () => this._openModal('modal-export'));
    $('btn-about').addEventListener('click', () => this._openModal('modal-about'));
    $('btn-json').addEventListener('click', () => {
      $('json-textarea').value = JSON.stringify(this.snap.scene, null, 2);
      $('json-error').classList.add('hidden');
      this._openModal('modal-json');
    });

    document.querySelectorAll('.modal-close').forEach((b) => b.addEventListener('click', () => this._closeModals()));
    $('modal-backdrop').addEventListener('click', (e) => { if (e.target === $('modal-backdrop')) this._closeModals(); });

    $('btn-json-copy').addEventListener('click', async () => {
      await navigator.clipboard.writeText($('json-textarea').value);
      this._setStatus('Copied scene JSON to clipboard.');
    });
    $('btn-json-apply').addEventListener('click', async () => {
      try {
        const next = await invoke('load_json_cmd', { jsonStr: $('json-textarea').value });
        this._applySnapshot(next, true);
        this._closeModals();
      } catch (err) {
        const el = $('json-error');
        el.textContent = String(err);
        el.classList.remove('hidden');
      }
    });

    document.querySelectorAll('[data-exp]').forEach((btn) => {
      btn.addEventListener('click', async () => {
        try {
          const out = await invoke('export_cmd', {
            kind: btn.dataset.exp,
            pathStem: $('exp-stem').value,
            width: Math.max(320, Number($('exp-w').value) || 1600),
            height: Math.max(240, Number($('exp-h').value) || 900),
            is3d: this.viewMode === '3d',
            writeToDisk: btn.dataset.disk === '1',
          });
          if (out.text != null) await navigator.clipboard.writeText(out.text);
          $('export-feedback').textContent = out.message;
          this._setStatus(out.message);
        } catch (err) {
          $('export-feedback').textContent = String(err);
        }
      });
    });

    // Global keyboard shortcuts
    window.addEventListener('keydown', async (e) => {
      if (['INPUT', 'TEXTAREA', 'SELECT'].includes(document.activeElement?.tagName)) return;
      if (e.key === 'Escape') { this._closeModals(); return; }
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'z') { e.preventDefault(); this._applySnapshot(await invoke('undo_cmd')); return; }
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'y') { e.preventDefault(); this._applySnapshot(await invoke('redo_cmd')); return; }
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'd') { e.preventDefault(); this.duplicateSelected(); return; }
      if (e.key === 'Delete' || e.key === 'Backspace') { this.deleteSelected(); return; }
      if (e.key === '3') { this.setViewMode(this.viewMode === '3d' ? '2d' : '3d'); return; }
      if (e.key.toLowerCase() === 'q') { this._set2dTool('select'); return; }
      if (e.key.toLowerCase() === 'm') { this._set2dTool('measure'); return; }
      if (e.key.toLowerCase() === 'w' && this.viewMode === '2d') {
        const wBtn = document.querySelector('#hud-2d-controls [data-ov="waves"]');
        wBtn?.click();
        return;
      }
      if (e.key.toLowerCase() === 'f') {
        if (this.viewMode === '3d') { await invoke('camera_3d_cmd', { action: 'fit' }); this.vp3d.invalidate(true); }
        else { this.bench2d.fitScene(); this.bench2d.draw(); }
        return;
      }
      if (this.snap?.selected) {
        const step = e.shiftKey ? 5 : 1;
        const sel = this.snap.selected;
        const item = sel.kind === 'source'
          ? this.snap.scene.sources.find((s) => s.id === sel.id)
          : this.snap.scene.elements.find((x) => x.id === sel.id);
        if (!item) return;
        let mutated = false;
        if (e.key === 'ArrowLeft') { item.position.x -= step; mutated = true; }
        if (e.key === 'ArrowRight') { item.position.x += step; mutated = true; }
        if (e.key === 'ArrowUp') { item.position.y += step; mutated = true; }
        if (e.key === 'ArrowDown') { item.position.y -= step; mutated = true; }
        if (e.key === '[') { item.angle_deg -= step; mutated = true; }
        if (e.key === ']') { item.angle_deg += step; mutated = true; }
        if (mutated) { e.preventDefault(); this.commitScene(true); }
      }
    });
  }

  _set2dTool(t) {
    this.bench2d.tool = t;
    $('tool-select-btn').classList.toggle('active', t === 'select');
    $('tool-measure-btn').classList.toggle('active', t === 'measure');
  }

  _openModal(id) {
    $('modal-backdrop').classList.remove('hidden');
    ['modal-export', 'modal-json', 'modal-about'].forEach((m) => $(m).classList.toggle('hidden', m !== id));
  }

  _closeModals() {
    $('modal-backdrop').classList.add('hidden');
  }

  _setStatus(msg) {
    $('status-message').textContent = msg;
  }

  _updateStatusBar() {
    const sc = this.snap.scene;
    $('status-message').textContent = this.snap.status_msg || sc.description;
    if (this.viewMode === '2d') {
      const an = this.snap.analysis;
      $('status-telemetry').textContent = `Segs: ${an.segment_count}${an.truncated ? ' [CAPPED]' : ''} · Ambient: ${this._matName(sc.settings.ambient)} · Zoom: ${this.bench2d.pxPerMm.toFixed(2)} px/mm`;
    } else {
      const a3 = this.snap.analysis3d;
      $('status-telemetry').textContent = `3D Segs: ${a3.segment_count}${a3.truncated ? ' [CAPPED]' : ''} · Ambient: ${this._matName(sc.settings.ambient)} · Cam Dist: ${this.snap.camera3d.distance.toFixed(0)} mm`;
    }
  }

  _matName(m) {
    if (typeof m === 'string') return m;
    if (m?.Custom) return `Custom(${m.Custom.nd.toFixed(2)})`;
    return 'Vacuum';
  }

  _update2dTopRightTelemetry() {
    const an = this.snap?.analysis;
    const parts = [];
    if (an?.paraxial?.efl_mm != null) parts.push(`EFL ${an.paraxial.efl_mm >= 0 ? '+' : ''}${an.paraxial.efl_mm.toFixed(2)} mm`);
    else if (an?.paraxial?.afocal_angular_mag != null) parts.push(`Afocal ${an.paraxial.afocal_angular_mag.toFixed(2)}×`);
    if (an?.focus) {
      parts.push(`RMS ${an.focus.rms_spot_radius_um.toFixed(2)} μm`);
      if (an.focus.strehl_ratio != null) parts.push(`Strehl ${an.focus.strehl_ratio.toFixed(3)}`);
    }
    if (an?.detector?.hit_count > 0) parts.push(`Det ${an.detector.total_power_mw.toFixed(2)} mW (${an.detector.throughput_pct.toFixed(0)}%)`);
    const el = $('hud-2d-telemetry');
    el.textContent = parts.join('  ·  ');
    el.classList.toggle('hidden', parts.length === 0);
  }

  update2dProbeHud(cursorMm, rayIdx) {
    const lines = [];
    if (cursorMm) lines.push(`Cursor  x ${cursorMm.x >= 0 ? '+' : ''}${cursorMm.x.toFixed(2)} mm   y ${cursorMm.y >= 0 ? '+' : ''}${cursorMm.y.toFixed(2)} mm`);
    if (rayIdx !== null && this.snap?.rays[rayIdx]) {
      const r = this.snap.rays[rayIdx];
      const ang = (Math.atan2(r.y1 - r.y0, r.x1 - r.x0) * 180) / Math.PI;
      lines.push(`Ray${r.is_ghost ? ' [Ghost]' : ''}: λ=${r.lambda_nm.toFixed(2)}nm | n=${r.n_medium.toFixed(5)} | θ=${ang >= 0 ? '+' : ''}${ang.toFixed(3)}° | P=${r.power_mw.toFixed(4)}mW (DoP ${r.dop.toFixed(2)}, S3 ${r.docp >= 0 ? '+' : ''}${r.docp.toFixed(2)}) | OPL=${r.opl_end_mm.toFixed(4)}mm | b=${r.bounce}`);
    }
    const el = $('hud-2d-probe');
    el.textContent = lines.join('\n');
    el.classList.toggle('hidden', lines.length === 0);
  }

  update3dTelemetryHud(st) {
    this.latestStats3d = st;
    const a3 = this.snap?.analysis3d;
    const el = $('hud-3d-telemetry');
    const tag = this.snap.render3d_settings.wireframe_only
      ? '3D WIREFRAME'
      : st.hq
        ? `SPECTRAL PT  ${st.w}×${st.h}  SPP ${st.spp}/${st.target} (${st.ms.toFixed(0)}ms)`
        : `3D DRAFT  ${st.w}×${st.h} (${st.ms.toFixed(1)} ms)`;
    let html = `<div style="color:var(--accent-cyan);font-weight:700">${tag}</div>`;
    html += `<div>3D Rays: ${a3?.segment_count ?? st.rays} · Caustic Hits: ${Math.floor((st.hits || this.snap.caustic_hits) / 1000)}k</div>`;
    if (a3?.focus) {
      const p = a3.focus.best_focus_pos;
      html += `<div>3D Focus: (${p.x.toFixed(2)}, ${p.y.toFixed(2)}, ${p.z.toFixed(2)}) mm</div>`;
      html += `<div style="color:var(--accent-amber)">3D RMS Spot: ${a3.focus.rms_spot_radius_um.toFixed(2)} μm · NA ${a3.focus.marginal_na.toFixed(3)}</div>`;
      if (a3.focus.strehl_ratio != null) html += `<div style="color:var(--accent-emerald)">3D Strehl: ${a3.focus.strehl_ratio.toFixed(4)}</div>`;
    }
    if (a3?.detector) {
      html += `<div style="color:var(--accent-emerald)">3D Sensor: ${a3.detector.hit_count} hits · ${a3.detector.throughput_pct.toFixed(2)}% · ${a3.detector.rms_spot_radius_um.toFixed(2)} μm</div>`;
    }
    el.innerHTML = html;
  }

  _renderHierarchy() {
    const sel = this.snap.selected;
    const renderGroup = (container, items, kind) => {
      container.innerHTML = '';
      for (const item of items) {
        const row = document.createElement('div');
        row.className = 'hier-item' + (sel && sel.kind === kind && sel.id === item.id ? ' selected' : '');
        const chk = document.createElement('input');
        chk.type = 'checkbox';
        chk.checked = !!item.enabled;
        chk.addEventListener('click', (e) => e.stopPropagation());
        chk.addEventListener('change', () => {
          item.enabled = chk.checked;
          this.commitScene(true);
        });
        const nm = document.createElement('span');
        nm.className = 'hier-name';
        nm.textContent = item.name;
        const del = document.createElement('button');
        del.className = 'hier-del';
        del.textContent = '×';
        del.title = 'Delete';
        del.addEventListener('click', (e) => {
          e.stopPropagation();
          if (kind === 'source') this.snap.scene.sources = this.snap.scene.sources.filter((x) => x.id !== item.id);
          else this.snap.scene.elements = this.snap.scene.elements.filter((x) => x.id !== item.id);
          const nextSel = sel && sel.kind === kind && sel.id === item.id ? null : sel;
          this.commitScene(true, 'Removed component.', nextSel);
        });
        row.append(chk, nm, del);
        row.addEventListener('click', () => this.selectItem({ kind, id: item.id }));
        container.appendChild(row);
      }
    };
    renderGroup($('sources-list'), this.snap.scene.sources, 'source');
    renderGroup($('elements-list'), this.snap.scene.elements, 'element');
    $('selection-actions').classList.toggle('hidden', !sel);
  }

  _numInput(val, step, min, max, onChange) {
    const inp = document.createElement('input');
    inp.type = 'number';
    inp.className = 'glass-input num';
    inp.step = String(step);
    if (min != null) inp.min = String(min);
    if (max != null) inp.max = String(max);
    inp.value = Number.isFinite(val) ? String(Number(val.toPrecision(7))) : '0';
    inp.addEventListener('change', () => {
      let v = parseFloat(inp.value);
      if (!Number.isFinite(v)) v = 0;
      if (min != null) v = Math.max(min, v);
      if (max != null) v = Math.min(max, v);
      onChange(v);
    });
    return inp;
  }

  _makePair(l1, el1, l2, el2) {
    const d = document.createElement('div');
    d.className = 'insp-pair';
    const s1 = document.createElement('span'); s1.className = 'insp-label'; s1.textContent = l1;
    const s2 = document.createElement('span'); s2.className = 'insp-label'; s2.textContent = l2;
    d.append(s1, el1, s2, el2);
    return d;
  }

  _makeRow(lbl, ctrl) {
    const d = document.createElement('div');
    d.className = 'insp-grid-row';
    const s = document.createElement('span'); s.className = 'insp-label'; s.textContent = lbl;
    d.append(s, ctrl);
    return d;
  }

  _renderInspector() {
    const body = $('inspector-body');
    const title = $('inspector-title');
    const accent = $('inspector-accent');
    const sel = this.snap?.selected;
    body.innerHTML = '';
    if (!sel) {
      title.textContent = 'COMPONENT INSPECTOR';
      accent.className = 'accent-bar cyan';
      body.innerHTML = '<p class="muted-note">Click any optical element or light source on the bench to edit exact parameters.</p>';
      return;
    }

    const sc = this.snap.scene;
    const t3Key = String(sel.id);
    const t3 = sc.transforms_3d[t3Key] || { z_mm: 0, pitch_deg: 0, extrude_half_z: 0 };
    const show3d = this.viewMode === '3d' || t3.z_mm !== 0 || t3.pitch_deg !== 0 || t3.extrude_half_z !== 0;

    if (sel.kind === 'source') {
      const src = sc.sources.find((s) => s.id === sel.id);
      if (!src) return;
      title.textContent = 'LIGHT SOURCE INSPECTOR';
      accent.className = 'accent-bar amber';

      const nameIn = document.createElement('input');
      nameIn.className = 'glass-input';
      nameIn.value = src.name;
      nameIn.addEventListener('change', () => { src.name = nameIn.value; this.commitScene(true); });
      body.appendChild(this._makeRow('Name:', nameIn));

      body.appendChild(this._makePair(
        'x (mm):', this._numInput(src.position.x, 0.5, null, null, (v) => { src.position.x = v; this.commitScene(true); }),
        'y:', this._numInput(src.position.y, 0.5, null, null, (v) => { src.position.y = v; this.commitScene(true); }),
      ));
      if (show3d) {
        body.appendChild(this._makePair(
          'z (3D):', this._numInput(t3.z_mm, 0.5, null, null, (v) => { sc.transforms_3d[t3Key] = { ...t3, z_mm: v }; this.commitScene(true); }),
          'Pitch °:', this._numInput(t3.pitch_deg, 0.25, -89, 89, (v) => { sc.transforms_3d[t3Key] = { ...t3, pitch_deg: v }; this.commitScene(true); }),
        ));
      }
      body.appendChild(this._makePair(
        'Angle °:', this._numInput(src.angle_deg, 0.2, -360, 360, (v) => { src.angle_deg = v; this.commitScene(true); }),
        'Power mW:', this._numInput(src.power_mw, 0.2, 0.01, 10000, (v) => { src.power_mw = v; this.commitScene(true); }),
      ));

      const specSel = document.createElement('select');
      specSel.className = 'glass-select sm';
      [['mono', 'Monochromatic'], ['fdc', 'Fraunhofer F-d-C (3λ)'], ['vis7', 'Visible Spectrum (7λ)']].forEach(([val, lbl]) => {
        const o = document.createElement('option'); o.value = val; o.textContent = lbl; specSel.appendChild(o);
      });
      specSel.value = src.spectrum === 'FraunhoferFDC' ? 'fdc' : src.spectrum === 'Visible7' ? 'vis7' : 'mono';
      specSel.addEventListener('change', () => {
        src.spectrum = specSel.value === 'fdc' ? 'FraunhoferFDC' : specSel.value === 'vis7' ? 'Visible7' : { Monochromatic: { lambda_nm: 587.5618 } };
        this.commitScene(true);
      });
      body.appendChild(this._makeRow('Spectrum:', specSel));

      if (src.spectrum?.Monochromatic) {
        const lamRow = document.createElement('div');
        lamRow.className = 'row-gap';
        lamRow.style.marginBottom = '6px';
        const lLbl = document.createElement('span'); lLbl.className = 'insp-label'; lLbl.textContent = 'λ (nm):';
        const lIn = this._numInput(src.spectrum.Monochromatic.lambda_nm, 0.5, 250, 1600, (v) => {
          src.spectrum.Monochromatic.lambda_nm = v; this.commitScene(true);
        });
        lamRow.append(lLbl, lIn);
        for (const [tag, w] of [['F', 486.1327], ['d', 587.5618], ['C', 656.2725]]) {
          const b = document.createElement('button');
          b.className = 'glass-btn xs';
          b.textContent = tag;
          b.addEventListener('click', () => { src.spectrum.Monochromatic.lambda_nm = w; this.commitScene(true); });
          lamRow.appendChild(b);
        }
        body.appendChild(lamRow);
      }

      const polSel = document.createElement('select');
      polSel.className = 'glass-select sm';
      [
        ['Unpolarized', 'Unpolarized (50/50)'],
        ['PPolarized', 'p-Polarized (0° TM)'],
        ['SPolarized', 's-Polarized (90° TE)'],
        ['LinearAngle', 'Linear (Custom Angle)'],
        ['CircularRight', 'Circular Right (RCP)'],
        ['CircularLeft', 'Circular Left (LCP)'],
      ].forEach(([val, lbl]) => {
        const o = document.createElement('option'); o.value = val; o.textContent = lbl; polSel.appendChild(o);
      });
      polSel.value = typeof src.polarization === 'string' ? src.polarization : 'LinearAngle';
      polSel.addEventListener('change', () => {
        src.polarization = polSel.value === 'LinearAngle' ? { LinearAngle: { deg: 45 } } : polSel.value;
        this.commitScene(true);
      });
      body.appendChild(this._makeRow('Polarization:', polSel));
      if (src.polarization?.LinearAngle) {
        body.appendChild(this._makeRow(
          'Pol Angle (°):',
          this._numInput(src.polarization.LinearAngle.deg, 0.5, -180, 180, (v) => {
            src.polarization.LinearAngle.deg = v;
            this.commitScene(true);
          }),
        ));
      }

      if (src.kind?.Collimated) {
        body.appendChild(this._makePair(
          'Width mm:', this._numInput(src.kind.Collimated.beam_width, 0.4, 0.5, 250, (v) => { src.kind.Collimated.beam_width = v; this.commitScene(true); }),
          'Rays:', this._numInput(src.kind.Collimated.ray_count, 1, 1, 151, (v) => { src.kind.Collimated.ray_count = Math.round(v); this.commitScene(true); }),
        ));
      } else if (src.kind?.PointFan) {
        body.appendChild(this._makePair(
          'Half Cone °:', this._numInput(src.kind.PointFan.half_angle_deg, 0.2, 0.2, 85, (v) => { src.kind.PointFan.half_angle_deg = v; this.commitScene(true); }),
          'Rays:', this._numInput(src.kind.PointFan.ray_count, 1, 1, 151, (v) => { src.kind.PointFan.ray_count = Math.round(v); this.commitScene(true); }),
        ));
      }
      return;
    }

    const el = sc.elements.find((e) => e.id === sel.id);
    if (!el) return;
    title.textContent = 'OPTICAL ELEMENT INSPECTOR';
    accent.className = 'accent-bar cyan';

    const nameIn = document.createElement('input');
    nameIn.className = 'glass-input';
    nameIn.value = el.name;
    nameIn.addEventListener('change', () => { el.name = nameIn.value; this.commitScene(true); });
    body.appendChild(this._makeRow('Name:', nameIn));

    body.appendChild(this._makePair(
      'x (mm):', this._numInput(el.position.x, 0.5, null, null, (v) => { el.position.x = v; this.commitScene(true); }),
      'y:', this._numInput(el.position.y, 0.5, null, null, (v) => { el.position.y = v; this.commitScene(true); }),
    ));
    if (show3d) {
      body.appendChild(this._makePair(
        'z (3D):', this._numInput(t3.z_mm, 0.5, null, null, (v) => { sc.transforms_3d[t3Key] = { ...t3, z_mm: v }; this.commitScene(true); }),
        'Pitch °:', this._numInput(t3.pitch_deg, 0.25, -89, 89, (v) => { sc.transforms_3d[t3Key] = { ...t3, pitch_deg: v }; this.commitScene(true); }),
      ));
      if (el.kind?.Prism) {
        body.appendChild(this._makeRow(
          '3D Half-Height Z:',
          this._numInput(t3.extrude_half_z, 1.0, 0, 120, (v) => { sc.transforms_3d[t3Key] = { ...t3, extrude_half_z: v }; this.commitScene(true); }),
        ));
      }
    }

    const rotRow = document.createElement('div');
    rotRow.className = 'row-gap';
    rotRow.style.marginBottom = '6px';
    const rLbl = document.createElement('span'); rLbl.className = 'insp-label'; rLbl.textContent = 'Rot °:';
    rotRow.append(rLbl, this._numInput(el.angle_deg, 0.2, null, null, (v) => { el.angle_deg = v; this.commitScene(true); }));
    for (const deg of [0, 45, -45, 90]) {
      const b = document.createElement('button');
      b.className = 'glass-btn xs';
      b.textContent = `${deg}°`;
      b.addEventListener('click', () => { el.angle_deg = deg; this.commitScene(true); });
      rotRow.appendChild(b);
    }
    body.appendChild(rotRow);

    const k = el.kind;
    if (k.ThickLens) {
      const l = k.ThickLens;
      body.appendChild(this._radiusRow('Front R1:', l.r1, (v) => { l.r1 = v; this.commitScene(true); }));
      body.appendChild(this._radiusRow('Back R2:', l.r2, (v) => { l.r2 = v; this.commitScene(true); }));
      body.appendChild(this._makePair(
        'Conic K1:', this._numInput(l.k1, 0.02, -8, 4, (v) => { l.k1 = v; this.commitScene(true); }),
        'K2:', this._numInput(l.k2, 0.02, -8, 4, (v) => { l.k2 = v; this.commitScene(true); }),
      ));
      body.appendChild(this._makePair(
        'Thick t:', this._numInput(l.thickness, 0.2, 0.5, 120, (v) => { l.thickness = v; this.commitScene(true); }),
        'Semi-Ap:', this._numInput(l.half_height, 0.4, 1, 150, (v) => { l.half_height = v; this.commitScene(true); }),
      ));
      const det = document.createElement('details');
      det.className = 'asph-details';
      det.innerHTML = '<summary>Even-Asphere Terms (A₄, A₆)</summary>';
      det.appendChild(this._makePair(
        'F A4:', this._numInput(l.a4_front, 1e-8, null, null, (v) => { l.a4_front = v; this.commitScene(true); }),
        'F A6:', this._numInput(l.a6_front, 1e-12, null, null, (v) => { l.a6_front = v; this.commitScene(true); }),
      ));
      det.appendChild(this._makePair(
        'B A4:', this._numInput(l.a4_back, 1e-8, null, null, (v) => { l.a4_back = v; this.commitScene(true); }),
        'B A6:', this._numInput(l.a6_back, 1e-12, null, null, (v) => { l.a6_back = v; this.commitScene(true); }),
      ));
      body.appendChild(det);
      body.appendChild(this._materialPicker('Glass:', l.material, (m) => { l.material = m; this.commitScene(true); }));
      body.appendChild(this._coatingPicker(l.coating, (c) => { l.coating = c; this.commitScene(true); }));

      const optBtns = document.createElement('div');
      optBtns.className = 'row-gap';
      optBtns.style.marginTop = '4px';
      const b1 = document.createElement('button'); b1.className = 'glass-btn compact'; b1.textContent = '✨ Optimize Bending';
      b1.addEventListener('click', async () => this._applySnapshot(await invoke('optimize_cmd', { kind: 'bending' })));
      const b2 = document.createElement('button'); b2.className = 'glass-btn compact'; b2.textContent = '✨ Optimize Asphere';
      b2.addEventListener('click', async () => this._applySnapshot(await invoke('optimize_cmd', { kind: 'asphere' })));
      optBtns.append(b1, b2);
      body.appendChild(optBtns);
    } else if (k.DoubletLens) {
      const d = k.DoubletLens;
      body.appendChild(this._radiusRow('Front R1:', d.r1, (v) => { d.r1 = v; this.commitScene(true); }));
      body.appendChild(this._radiusRow('Mid R2:', d.r2, (v) => { d.r2 = v; this.commitScene(true); }));
      body.appendChild(this._radiusRow('Back R3:', d.r3, (v) => { d.r3 = v; this.commitScene(true); }));
      body.appendChild(this._makePair(
        't1:', this._numInput(d.t1, 0.1, 0.5, 60, (v) => { d.t1 = v; this.commitScene(true); }),
        't2:', this._numInput(d.t2, 0.1, 0.5, 60, (v) => { d.t2 = v; this.commitScene(true); }),
      ));
      body.appendChild(this._makeRow('Semi-Ap:', this._numInput(d.half_height, 0.4, 1, 120, (v) => { d.half_height = v; this.commitScene(true); })));
      body.appendChild(this._materialPicker('Glass 1:', d.mat1, (m) => { d.mat1 = m; this.commitScene(true); }));
      body.appendChild(this._materialPicker('Glass 2:', d.mat2, (m) => { d.mat2 = m; this.commitScene(true); }));
      body.appendChild(this._coatingPicker(d.coating, (c) => { d.coating = c; this.commitScene(true); }));
    } else if (k.Mirror) {
      const m = k.Mirror;
      body.appendChild(this._radiusRow('Radius R:', m.radius, (v) => { m.radius = v; this.commitScene(true); }));
      body.appendChild(this._makePair(
        'Conic K:', this._numInput(m.conic, 0.02, -12, 5, (v) => { m.conic = v; this.commitScene(true); }),
        'Semi-Ap:', this._numInput(m.half_height, 0.4, 1, 200, (v) => { m.half_height = v; this.commitScene(true); }),
      ));
      body.appendChild(this._makePair(
        'Hole r:', this._numInput(m.hole_half_height, 0.2, 0, 150, (v) => { m.hole_half_height = v; this.commitScene(true); }),
        'Reflect R:', this._numInput(m.reflectivity, 0.005, 0, 1, (v) => { m.reflectivity = v; this.commitScene(true); }),
      ));
    } else if (k.Prism) {
      const p = k.Prism;
      body.appendChild(this._makePair(
        'Apex °:', this._numInput(p.apex_deg, 0.2, 10, 140, (v) => { p.apex_deg = v; this.commitScene(true); }),
        'Side mm:', this._numInput(p.side_length, 0.5, 5, 200, (v) => { p.side_length = v; this.commitScene(true); }),
      ));
      body.appendChild(this._materialPicker('Glass:', p.material, (m) => { p.material = m; this.commitScene(true); }));
      body.appendChild(this._coatingPicker(p.coating, (c) => { p.coating = c; this.commitScene(true); }));
    } else if (k.BeamSplitter) {
      const b = k.BeamSplitter;
      body.appendChild(this._makePair(
        'Semi-H:', this._numInput(b.half_height, 0.4, 2, 150, (v) => { b.half_height = v; this.commitScene(true); }),
        'Reflect R:', this._numInput(b.reflectivity, 0.01, 0, 1, (v) => { b.reflectivity = v; this.commitScene(true); }),
      ));
    } else if (k.Aperture) {
      const a = k.Aperture;
      body.appendChild(this._makePair(
        'Open Ap:', this._numInput(a.opening_half_height, 0.2, 0.2, 150, (v) => { a.opening_half_height = v; this.commitScene(true); }),
        'Outer:', this._numInput(a.outer_half_height, 0.5, 2, 200, (v) => { a.outer_half_height = v; this.commitScene(true); }),
      ));
    } else if (k.Grating) {
      const g = k.Grating;
      body.appendChild(this._makePair(
        'l/mm:', this._numInput(g.lines_per_mm, 5, 10, 3600, (v) => { g.lines_per_mm = v; this.commitScene(true); }),
        '±Order:', this._numInput(g.max_order, 1, 0, 4, (v) => { g.max_order = Math.round(v); this.commitScene(true); }),
      ));
      const mSel = document.createElement('select'); mSel.className = 'glass-select sm';
      [['Transmission', 'Transmission'], ['Reflection', 'Reflection']].forEach(([v, t]) => {
        const o = document.createElement('option'); o.value = v; o.textContent = t; mSel.appendChild(o);
      });
      mSel.value = g.mode;
      mSel.addEventListener('change', () => { g.mode = mSel.value; this.commitScene(true); });
      body.appendChild(this._makePair('Semi-H:', this._numInput(g.half_height, 0.4, 2, 120, (v) => { g.half_height = v; this.commitScene(true); }), 'Mode:', mSel));
    } else if (k.Waveplate) {
      const w = k.Waveplate;
      const wSel = document.createElement('select'); wSel.className = 'glass-select sm';
      [['LinearPolarizer', 'Linear Polarizer (Malus)'], ['QuarterWavePlate', 'Quarter-Wave (λ/4)'], ['HalfWavePlate', 'Half-Wave (λ/2)']].forEach(([v, t]) => {
        const o = document.createElement('option'); o.value = v; o.textContent = t; wSel.appendChild(o);
      });
      wSel.value = w.kind;
      wSel.addEventListener('change', () => { w.kind = wSel.value; this.commitScene(true); });
      body.appendChild(this._makeRow('Type:', wSel));
      body.appendChild(this._makePair(
        'Axis °:', this._numInput(w.axis_deg, 0.5, -180, 180, (v) => { w.axis_deg = v; this.commitScene(true); }),
        'Semi-H:', this._numInput(w.half_height, 0.4, 2, 120, (v) => { w.half_height = v; this.commitScene(true); }),
      ));
    } else if (k.Detector) {
      const dt = k.Detector;
      body.appendChild(this._makeRow('Semi-H (mm):', this._numInput(dt.half_height, 0.5, 1, 250, (v) => { dt.half_height = v; this.commitScene(true); })));
    }

    const shape = this.snap.element_shapes.find((s) => s.id === el.id);
    if (shape?.specs_lines?.length) {
      const sp = document.createElement('div');
      sp.className = 'specs-inline';
      sp.innerHTML = `<div style="font-size:10.5px;font-weight:700;color:var(--accent-cyan)">${shape.kind_name} — Live Physics</div>`;
      for (const line of shape.specs_lines) {
        const d = document.createElement('div'); d.className = 'mono-line'; d.textContent = line; sp.appendChild(d);
      }
      body.appendChild(sp);
    }
  }

  _radiusRow(label, val, onChange) {
    const row = document.createElement('div');
    row.className = 'row-gap';
    row.style.marginBottom = '6px';
    const lbl = document.createElement('span'); lbl.className = 'insp-label'; lbl.textContent = label;
    const isFlat = Math.abs(val) < 1e-6 || Math.abs(val) >= 1e7;
    const chk = document.createElement('input'); chk.type = 'checkbox'; chk.checked = isFlat;
    const flatLbl = document.createElement('span'); flatLbl.className = 'insp-label'; flatLbl.textContent = 'Flat';
    chk.addEventListener('change', () => onChange(chk.checked ? 0 : 100));
    row.append(lbl, chk, flatLbl);
    if (!isFlat) {
      row.appendChild(this._numInput(val, 0.5, -5000, 5000, (v) => onChange(Math.abs(v) < 2 ? (v < 0 ? -2 : 2) : v)));
    }
    return row;
  }

  _materialPicker(label, curMat, onChange) {
    const wrap = document.createElement('div');
    const sel = document.createElement('select'); sel.className = 'glass-select sm';
    for (const m of this.materials) {
      const o = document.createElement('option');
      o.value = typeof m.variant === 'string' ? m.variant : 'NBk7';
      o.textContent = m.name;
      sel.appendChild(o);
    }
    const cust = document.createElement('option'); cust.value = '__custom'; cust.textContent = 'Custom Glass';
    sel.appendChild(cust);
    sel.value = typeof curMat === 'string' ? curMat : '__custom';
    sel.addEventListener('change', () => {
      onChange(sel.value === '__custom' ? { Custom: { nd: 1.55, abbe_vd: 50 } } : sel.value);
    });
    wrap.appendChild(this._makeRow(label, sel));
    if (curMat?.Custom) {
      wrap.appendChild(this._makePair(
        'n_d:', this._numInput(curMat.Custom.nd, 0.002, 1, 4, (v) => onChange({ Custom: { ...curMat.Custom, nd: v } })),
        'V_d:', this._numInput(curMat.Custom.abbe_vd, 0.5, 10, 200, (v) => onChange({ Custom: { ...curMat.Custom, abbe_vd: v } })),
      ));
    }
    return wrap;
  }

  _coatingPicker(cur, onChange) {
    const wrap = document.createElement('div');
    const sel = document.createElement('select'); sel.className = 'glass-select sm';
    [['Uncoated', 'Uncoated (Exact Fresnel)'], ['IdealAR', 'Ideal AR (0% R)'], ['ResidualAR', 'AR Coated (0.5% R)']].forEach(([v, t]) => {
      const o = document.createElement('option'); o.value = v; o.textContent = t; sel.appendChild(o);
    });
    sel.value = typeof cur === 'string' ? cur : 'ResidualAR';
    sel.addEventListener('change', () => onChange(sel.value === 'ResidualAR' ? { ResidualAR: { reflectance: 0.005 } } : sel.value));
    wrap.appendChild(this._makeRow('Coating:', sel));
    if (cur?.ResidualAR) {
      wrap.appendChild(this._makeRow(
        'Residual R (%):',
        this._numInput(cur.ResidualAR.reflectance * 100, 0.05, 0, 50, (pct) => onChange({ ResidualAR: { reflectance: pct * 0.01 } })),
      ));
    }
    return wrap;
  }

  _esc(str) {
    return String(str).replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));
  }

  renderTabs() {
    if (!this.snap) return;
    if (this.activeTab === 'paraxial') this._renderParaxialTab();
    else if (this.activeTab === 'plots') this._renderPlotsTab();
    else if (this.activeTab === 'material') this._renderMaterialTab();
    else this._renderDetectorTab();
  }

  _kvCard(title, barCls, badges, rows, matrixText = null) {
    const badgeHtml = badges.map(([txt, cls]) => `<span class="glass-pill ${cls}">${this._esc(txt)}</span>`).join(' ');
    const rowsHtml = rows.map(([k, v]) => `<div class="kv-k">${this._esc(k)}</div><div class="kv-v">${this._esc(v)}</div>`).join('');
    return `<section class="glass-card">
      <div class="card-head"><span class="accent-bar ${barCls}"></span><h3>${this._esc(title)}</h3></div>
      ${badgeHtml ? `<div class="wrap-btns">${badgeHtml}</div>` : ''}
      ${matrixText ? `<div class="matrix-box">${this._esc(matrixText)}</div>` : ''}
      <div class="kv-table">${rowsHtml}</div>
    </section>`;
  }

  _renderParaxialTab() {
    const an = this.snap.analysis;
    const parts = [];
    if (an.paraxial) {
      const p = an.paraxial;
      const det = p.abcd.a * p.abcd.d - p.abcd.b * p.abcd.c;
      const fmtSign = (x) => `${x >= 0 ? '+' : ''}${x.toFixed(6)}`;
      const mat = `┌ ${fmtSign(p.abcd.a)}  ${p.abcd.b >= 0 ? '+' : ''}${p.abcd.b.toFixed(5)} mm ┐\n└ ${fmtSign(p.abcd.c)}  ${fmtSign(p.abcd.d)}    ┘  det = ${det.toFixed(9)}`;
      const rows = [];
      if (p.efl_mm != null) rows.push(['Effective Focal Length (EFL)', `${p.efl_mm.toFixed(4)} mm`]);
      if (p.bfl_mm != null) rows.push(['Back Focal Length (BFL)', `${p.bfl_mm.toFixed(4)} mm`]);
      if (p.ffl_mm != null) rows.push(['Front Focal Length (FFL)', `${p.ffl_mm.toFixed(4)} mm`]);
      if (p.h1_world_x != null && p.h2_world_x != null) rows.push(['Principal Planes H1 / H2', `${p.h1_world_x.toFixed(3)} / ${p.h2_world_x.toFixed(3)} mm`]);
      if (p.f2_world_x != null) rows.push(['Paraxial Back Focus F2', `${p.f2_world_x.toFixed(4)} mm`]);
      if (p.afocal_angular_mag != null) rows.push(['Afocal Angular Mag (D)', `${p.afocal_angular_mag >= 0 ? '+' : ''}${p.afocal_angular_mag.toFixed(4)}×`]);
      if (p.paraxial_lca_fc_mm != null) rows.push(['Paraxial LCA (F2_C − F2_F)', `${p.paraxial_lca_fc_mm >= 0 ? '+' : ''}${p.paraxial_lca_fc_mm.toFixed(4)} mm`]);
      if (p.efl_f_d_c) rows.push(['EFL (F / d / C)', p.efl_f_d_c.map((x) => x.toFixed(2)).join(' / ')]);
      parts.push(this._kvCard(`PARAXIAL ABCD MATRIX (λ = ${p.lambda_nm.toFixed(1)} nm · ${p.element_count} el)`, 'cyan', [], rows, mat));
    } else {
      parts.push('<section class="glass-card"><div class="card-head"><span class="accent-bar cyan"></span><h3>PARAXIAL GAUSSIAN OPTICS</h3></div><p class="muted-note">No coaxial lens/doublet/curved mirror on optical axis.</p></section>');
    }

    if (an.focus) {
      const f = an.focus;
      const badges = [];
      if (f.diffraction_limited != null) badges.push([f.diffraction_limited ? 'DIFFRACTION-LIMITED' : 'ABERRATION-LIMITED', f.diffraction_limited ? 'pill-emerald' : 'pill-amber']);
      if (f.strehl_ratio != null) badges.push([`STREHL ${f.strehl_ratio.toFixed(4)}`, 'pill-cyan']);
      const rows = [
        ['Best Focus (x, y)', `(${f.best_focus_pos.x.toFixed(4)}, ${f.best_focus_pos.y.toFixed(4)}) mm`],
        ['RMS Spot Radius', `${f.rms_spot_radius_um.toFixed(3)} μm`],
        ['GEO Max Spot Radius', `${f.geo_spot_radius_um.toFixed(3)} μm`],
      ];
      if (f.f_number != null) rows.push(['Working f/# & NA', `f/${f.f_number.toFixed(2)} (NA ${f.marginal_na.toFixed(4)})`]);
      if (f.airy_radius_um != null) rows.push(['Airy Disk Radius', `${f.airy_radius_um.toFixed(3)} μm`]);
      if (f.lsa_mm != null) rows.push(['Longitudinal Spherical (LSA)', `${f.lsa_mm >= 0 ? '+' : ''}${f.lsa_mm.toFixed(4)} mm`]);
      if (f.tsa_um != null) rows.push(['Transverse Spherical (TSA)', `${f.tsa_um.toFixed(2)} μm`]);
      if (f.ray_lca_fc_mm != null) rows.push(['Ray Chromatic LCA (C−F)', `${f.ray_lca_fc_mm >= 0 ? '+' : ''}${f.ray_lca_fc_mm.toFixed(4)} mm`]);
      if (f.opd_pv_waves != null && f.opd_rms_waves != null) rows.push(['Wavefront OPD (PV / RMS)', `${f.opd_pv_waves.toFixed(4)} / ${f.opd_rms_waves.toFixed(4)} λ`]);
      parts.push(this._kvCard(`EXACT FOCUS & WAVEFRONT (${f.ray_count} RAYS)`, 'amber', badges, rows));
    }
    $('tab-paraxial').innerHTML = parts.join('');
  }

  _renderPlotsTab() {
    drawRayFanPlot($('plot-ray-fan'), this.snap.analysis.ray_fan);
    drawOpdPlot($('plot-opd'), this.snap.analysis.ray_fan);
    const det = this.snap.analysis.detector;
    $('wrap-det-irrad-1').classList.toggle('hidden', !det);
    if (det) drawDetectorIrradiance($('plot-det-irrad-1'), det);
  }

  _renderMaterialTab() {
    drawDispersionPlot($('plot-dispersion'), this.snap.dispersion_plot);
    drawFresnelPlot($('plot-fresnel-ext'), this.snap.fresnel_ext);
    drawFresnelPlot($('plot-fresnel-int'), this.snap.fresnel_int);
  }

  _renderDetectorTab() {
    const det3 = this.viewMode === '3d' ? this.snap.analysis3d?.detector : null;
    $('detector-3d-metrics').innerHTML = det3 ? this._kvCard(`3D SENSOR — ${det3.detector_name}`, 'cyan', [], [
      ['3D Ray Hits', String(det3.hit_count)],
      ['3D Power / Throughput', `${det3.total_power_mw.toFixed(4)} mW (${det3.throughput_pct.toFixed(2)}%)`],
      ['Centroid (y, z)', `(${det3.centroid_y_mm.toFixed(4)}, ${det3.centroid_z_mm.toFixed(4)}) mm`],
      ['3D RMS / GEO Spot', `${det3.rms_spot_radius_um.toFixed(2)} / ${det3.geo_spot_radius_um.toFixed(2)} μm`],
      ['3D OPL Spread', `${det3.opl_spread_um.toFixed(3)} μm`],
    ]) : '';
    $('wrap-spot-3d').classList.toggle('hidden', !det3);
    if (det3) drawSpotDiagram3d($('plot-spot-3d'), det3);

    const det = this.snap.analysis.detector;
    $('detector-2d-metrics').innerHTML = det ? this._kvCard(`SENSOR — ${det.detector_name}`, 'emerald', [], [
      ['Ray Hits', String(det.hit_count)],
      ['Incoherent Power', `${det.total_power_mw.toFixed(4)} mW (${det.throughput_pct.toFixed(2)}%)`],
      ['Coherent Phasor Power', `${det.coherent_power_mw.toFixed(4)} mW`],
      ...(det.fringe_visibility != null ? [['Fringe Visibility V', det.fringe_visibility.toFixed(4)]] : []),
      ['Stokes [S0..S3]', `[${det.stokes.map((v) => v.toFixed(2)).join(', ')}]`],
      ['DoP / DoLP / DoCP', `${det.dop.toFixed(3)} / ${det.dolp.toFixed(3)} / ${det.docp.toFixed(3)}`],
      ['Centroid y', `${det.centroid_y_mm.toFixed(5)} mm`],
      ['RMS / GEO Spot', `${det.rms_spot_radius_um.toFixed(2)} / ${det.geo_spot_radius_um.toFixed(2)} μm`],
      ['OPL Spread (ΔOPL)', `${det.opl_spread_um.toFixed(3)} μm`],
    ]) : '<section class="glass-card"><div class="card-head"><span class="accent-bar emerald"></span><h3>DETECTOR TELEMETRY</h3></div><p class="muted-note">No active Detector in scene. Click "+ Detector" or "🎯 Autofocus".</p></section>';
    $('wrap-det-irrad-2').classList.toggle('hidden', !det);
    if (det) drawDetectorIrradiance($('plot-det-irrad-2'), det);
  }
}

window.addEventListener('DOMContentLoaded', () => {
  const app = new LightLabStudioApp();
  app.init().catch((err) => {
    $('status-message').textContent = `Init error: ${err}`;
  });
});
