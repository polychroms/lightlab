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

let activeSelectMenu = null;

function closeActiveLiquidSelect() {
  if (!activeSelectMenu) return;
  activeSelectMenu.menu.remove();
  activeSelectMenu.trigger.classList.remove('open');
  activeSelectMenu.trigger.setAttribute('aria-expanded', 'false');
  activeSelectMenu = null;
}

if (typeof window !== 'undefined') {
  window.addEventListener('resize', closeActiveLiquidSelect);
  document.addEventListener('click', (e) => {
    if (activeSelectMenu && !activeSelectMenu.menu.contains(e.target) && !activeSelectMenu.trigger.contains(e.target)) {
      closeActiveLiquidSelect();
    }
  });
  document.addEventListener('keydown', (e) => {
    if (e.key === 'Escape') closeActiveLiquidSelect();
  });
}

/** Upgrade a native <select> into a cross-platform Liquid Glass frosted dropdown popover. */
export function mountLiquidSelect(selectEl) {
  if (!selectEl) return selectEl;
  let wrap = selectEl.nextElementSibling;
  if (!wrap || !wrap.classList.contains('lg-select')) {
    wrap = document.createElement('div');
    wrap.className = selectEl.classList.contains('sm') ? 'lg-select sm' : 'lg-select';
    const trigger = document.createElement('button');
    trigger.type = 'button';
    trigger.className = 'lg-select-trigger';
    trigger.setAttribute('aria-haspopup', 'listbox');
    trigger.setAttribute('aria-expanded', 'false');

    const lbl = document.createElement('span');
    lbl.className = 'lg-select-label';
    const caret = document.createElement('span');
    caret.className = 'lg-select-caret';
    caret.textContent = '▾';
    trigger.append(lbl, caret);
    wrap.appendChild(trigger);

    selectEl.classList.add('lg-hidden-native');
    selectEl.after(wrap);

    const syncLabel = () => {
      const opt = selectEl.selectedOptions[0] || selectEl.options[0];
      lbl.textContent = opt ? opt.textContent : '';
      trigger.title = opt?.title || selectEl.title || lbl.textContent;
    };

    const nativeValDesc = Object.getOwnPropertyDescriptor(HTMLSelectElement.prototype, 'value');
    if (nativeValDesc) {
      Object.defineProperty(selectEl, 'value', {
        get() { return nativeValDesc.get.call(this); },
        set(v) { nativeValDesc.set.call(this, v); syncLabel(); },
        configurable: true,
      });
    }
    selectEl._syncLiquid = syncLabel;

    trigger.addEventListener('click', (e) => {
      e.stopPropagation();
      if (activeSelectMenu?.select === selectEl) {
        closeActiveLiquidSelect();
        return;
      }
      closeActiveLiquidSelect();

      const menu = document.createElement('div');
      menu.className = 'glass-menu lg-select-menu';
      menu.setAttribute('role', 'listbox');

      const addOpt = (opt) => {
        const b = document.createElement('button');
        b.type = 'button';
        b.className = 'lg-select-opt' + (opt.value === selectEl.value ? ' active' : '');
        b.textContent = opt.textContent;
        if (opt.title) b.title = opt.title;
        b.addEventListener('click', (ev) => {
          ev.stopPropagation();
          const changed = selectEl.value !== opt.value;
          selectEl.value = opt.value;
          closeActiveLiquidSelect();
          if (changed) selectEl.dispatchEvent(new Event('change', { bubbles: true }));
        });
        menu.appendChild(b);
      };

      for (const child of selectEl.children) {
        if (child.tagName === 'OPTGROUP') {
          const h = document.createElement('div');
          h.className = 'lg-select-group';
          h.textContent = child.label;
          menu.appendChild(h);
          for (const opt of child.children) addOpt(opt);
        } else if (child.tagName === 'OPTION') {
          addOpt(child);
        }
      }

      document.body.appendChild(menu);
      const tr = trigger.getBoundingClientRect();
      const maxH = Math.min(360, window.innerHeight - 24);
      const minW = Math.max(tr.width, 190);
      menu.style.minWidth = `${minW}px`;
      menu.style.maxHeight = `${maxH}px`;
      const menuW = Math.max(menu.getBoundingClientRect().width, minW);
      const spaceBelow = window.innerHeight - tr.bottom - 10;
      const spaceAbove = tr.top - 10;
      const menuH = Math.min(menu.scrollHeight + 12, maxH);
      const top = spaceBelow >= menuH || spaceBelow >= spaceAbove
        ? Math.min(window.innerHeight - menuH - 8, tr.bottom + 5)
        : Math.max(8, tr.top - menuH - 5);
      const left = Math.max(8, Math.min(window.innerWidth - menuW - 8, tr.left));
      menu.style.top = `${top}px`;
      menu.style.left = `${left}px`;

      trigger.classList.add('open');
      trigger.setAttribute('aria-expanded', 'true');
      activeSelectMenu = { select: selectEl, trigger, menu };
      const cur = menu.querySelector('.lg-select-opt.active');
      if (cur) cur.scrollIntoView({ block: 'nearest' });
    });

    syncLabel();
  } else if (selectEl._syncLiquid) {
    selectEl._syncLiquid();
  }
  return selectEl;
}

