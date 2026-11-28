(function () {
  const MODE = window.__DESKDECK_MODE__ || "flyout";
  const ICONS = window.__DESKDECK_ICONS__ || {};
  let state = null;
  let recordingAction = null;
  let toastTimer = null;
  let lastAppliedTheme = null;

  const HOTKEY_META = [
    { key: "toggle_flyout", title: "Toggle Quick Panel", desc: "Open or hide the taskbar flyout widget" },
    { key: "cycle_profile", title: "Cycle Profile", desc: "Step through Desktop, Gaming, Competitive, Cinema, and Night modes" },
    { key: "toggle_game_mode", title: "Toggle Game Mode", desc: "Switch between your Gaming and Desktop hardware profiles" },
    { key: "toggle_hdr", title: "Toggle Windows HDR", desc: "Switch native Windows HDR on or off (same as Win+Alt+B)" },
    { key: "brightness_up", title: "Brightness Up", desc: "Increase display brightness by step" },
    { key: "brightness_down", title: "Brightness Down", desc: "Decrease display brightness by step" },
    { key: "toggle_oled_dim", title: "Toggle OLED Extra Dim", desc: "Turn late-night black dimming overlay on or off" },
    { key: "toggle_night_light", title: "Toggle Windows Night Light", desc: "Switch Windows warm night color temperature on or off" },
    { key: "toggle_mic_mute", title: "Toggle Microphone Mute", desc: "Mute or unmute active Windows microphone" },
    { key: "cycle_dpi", title: "Cycle Mouse DPI", desc: "Step through your DPI presets" },
    { key: "open_ghub", title: "Open Mouse Companion App", desc: "Launch installed mouse companion software" }
  ];

  function syncSliderFill(el) {
    if (!el) return;
    const min = Number(el.min || 0);
    const max = Number(el.max || 100);
    const val = Number(el.value || 0);
    const pct = max > min ? ((val - min) / (max - min)) * 100 : 0;
    el.style.setProperty("--fill", `${Math.max(0, Math.min(100, pct))}%`);
  }

  function syncAllSliderFills(root = document) {
    root.querySelectorAll('input[type="range"].slider').forEach(syncSliderFill);
  }

  // ===================== ANTIGRAVITY CUSTOM DROPDOWNS =====================
  let activeSelectMenu = null;
  let activeSelectWrap = null;

  function closeCustomSelect() {
    if (activeSelectMenu) {
      activeSelectMenu.remove();
      activeSelectMenu = null;
    }
    if (activeSelectWrap) {
      activeSelectWrap.classList.remove("open");
      activeSelectWrap = null;
    }
  }

  function syncCustomSelect(sel) {
    if (!sel) return;
    let wrap = sel._agWrap;
    if (!wrap) {
      wrap = document.createElement("div");
      wrap.className = "ag-select";
      if (sel.style.width) wrap.style.width = sel.style.width;
      if (sel.style.flex) wrap.style.flex = sel.style.flex;
      if (sel.style.minWidth) wrap.style.minWidth = sel.style.minWidth;

      const trig = document.createElement("button");
      trig.type = "button";
      trig.className = "ag-select-trigger";
      trig.innerHTML = `<span class="ag-select-label"></span><span class="ag-select-chev"><span class="ic sm">${renderIconSvg("chevron_down")}</span></span>`;
      wrap.appendChild(trig);
      sel.parentNode.insertBefore(wrap, sel.nextSibling);
      sel._agWrap = wrap;
      sel._agLabel = trig.querySelector(".ag-select-label");

      trig.onclick = (e) => {
        e.stopPropagation();
        if (activeSelectWrap === wrap) {
          closeCustomSelect();
          return;
        }
        closeCustomSelect();
        const menu = document.createElement("div");
        menu.className = "ag-select-menu";
        const opts = Array.from(sel.options);
        opts.forEach((opt) => {
          const item = document.createElement("button");
          item.type = "button";
          const isSel = opt.value === sel.value;
          item.className = "ag-select-option" + (isSel ? " selected" : "");
          item.innerHTML = `<span>${escapeHtml(opt.textContent)}</span><span class="ic sm" style="opacity:${isSel ? 1 : 0}">${isSel ? renderIconSvg("check") : ""}</span>`;
          item.onclick = (ev) => {
            ev.stopPropagation();
            sel.value = opt.value;
            sel._agLabel.textContent = opt.textContent;
            closeCustomSelect();
            sel.dispatchEvent(new Event("change", { bubbles: true }));
          };
          menu.appendChild(item);
        });
        document.body.appendChild(menu);
        const rect = trig.getBoundingClientRect();
        const menuW = Math.max(rect.width, 176);
        menu.style.width = `${Math.min(menuW, window.innerWidth - 16)}px`;
        const menuH = Math.min(menu.scrollHeight || 160, 240);
        const spaceBelow = window.innerHeight - rect.bottom - 10;
        const top = spaceBelow >= menuH ? rect.bottom + 5 : Math.max(8, rect.top - menuH - 5);
        const left = Math.min(rect.left, window.innerWidth - menu.offsetWidth - 8);
        menu.style.top = `${top}px`;
        menu.style.left = `${Math.max(8, left)}px`;

        wrap.classList.add("open");
        activeSelectWrap = wrap;
        activeSelectMenu = menu;
      };
    }
    const chosen = sel.options[sel.selectedIndex];
    sel._agLabel.textContent = chosen ? chosen.textContent : "Select...";
  }

  function syncAllCustomSelects(root = document) {
    root.querySelectorAll("select.select").forEach(syncCustomSelect);
  }

  // ===================== ANTIGRAVITY CUSTOM TOOLTIPS =====================
  function initCustomTooltips() {
    const tipEl = document.getElementById("ag-tooltip");
    if (!tipEl) return;
    let timer = null;
    let currentTarget = null;

    function upgradeTitles(root = document) {
      root.querySelectorAll("[title]").forEach((el) => {
        const raw = el.getAttribute("title");
        if (!raw) return;
        el.removeAttribute("title");
        const m = raw.match(/^(.*?)\s*\(([^()]+)\)\s*$/);
        if (m) {
          el.dataset.tip = m[1].trim();
          el.dataset.kbd = m[2].trim();
        } else {
          el.dataset.tip = raw;
        }
      });
    }
    upgradeTitles();

    function hideTip() {
      clearTimeout(timer);
      currentTarget = null;
      tipEl.classList.remove("show");
    }

    document.addEventListener("mouseover", (e) => {
      const target = e.target.closest("[data-tip]");
      if (!target || target === currentTarget) return;
      clearTimeout(timer);
      currentTarget = target;
      timer = setTimeout(() => {
        if (!currentTarget) return;
        const text = currentTarget.dataset.tip;
        const kbd = currentTarget.dataset.kbd;
        tipEl.innerHTML = kbd
          ? `<span>${escapeHtml(text)}</span><span class="ag-tooltip-kbd">${escapeHtml(kbd)}</span>`
          : `<span>${escapeHtml(text)}</span>`;
        const r = currentTarget.getBoundingClientRect();
        tipEl.style.left = "0px";
        tipEl.style.top = "0px";
        const tw = tipEl.offsetWidth;
        const th = tipEl.offsetHeight;
        let left = r.left + r.width / 2 - tw / 2;
        left = Math.max(8, Math.min(window.innerWidth - tw - 8, left));
        let top = r.bottom + 7;
        if (top + th > window.innerHeight - 8) {
          top = Math.max(8, r.top - th - 7);
        }
        tipEl.style.left = `${Math.round(left)}px`;
        tipEl.style.top = `${Math.round(top)}px`;
        tipEl.classList.add("show");
      }, 220);
    });

    document.addEventListener("mouseout", (e) => {
      if (currentTarget && !currentTarget.contains(e.relatedTarget)) {
        hideTip();
      }
    });
    document.addEventListener("mousedown", hideTip);
    document.addEventListener("keydown", hideTip);
  }

  function renderIconSvg(name) {
    const inner = ICONS[name];
    if (!inner) return "";
    return `<svg viewBox="0 0 24 24" aria-hidden="true">${inner}</svg>`;
  }

  function hydrateIcons(root = document) {
    root.querySelectorAll("[data-ic]").forEach((el) => {
      const k = el.getAttribute("data-ic");
      if (el.dataset.icRendered !== k) {
        el.innerHTML = renderIconSvg(k);
        el.dataset.icRendered = k;
      }
    });
  }

  function setIcon(el, key) {
    if (!el || el.dataset.icRendered === key) return;
    el.setAttribute("data-ic", key);
    el.innerHTML = renderIconSvg(key);
    el.dataset.icRendered = key;
  }

  function ipc(cmd, payload = {}) {
    if (window.ipc && typeof window.ipc.postMessage === "function") {
      window.ipc.postMessage(JSON.stringify({ cmd, ...payload }));
    }
  }

  function showToast(msg) {
    const el = document.getElementById("toast");
    if (!el) return;
    el.textContent = msg;
    el.classList.add("show");
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => el.classList.remove("show"), 1800);
  }

  function resolveTheme(pref) {
    if (pref === "system") {
      return window.matchMedia("(prefers-color-scheme: light)").matches ? "light" : "dark";
    }
    return pref === "light" ? "light" : "dark";
  }

  // Zero-lag 1-frame theme swap (suppresses CSS transitions during flip)
  function applyTheme(cfg) {
    const resolved = resolveTheme(cfg.theme);
    const themeChanged = lastAppliedTheme !== null && lastAppliedTheme !== resolved;
    if (themeChanged) {
      document.documentElement.classList.add("no-transitions");
    }
    document.documentElement.setAttribute("data-theme", resolved);
    document.documentElement.setAttribute("data-contrast", cfg.contrast || "default");
    if (cfg.accent && /^#[0-9A-Fa-f]{6}$/.test(cfg.accent)) {
      document.documentElement.style.setProperty("--accent", cfg.accent);
      const prev = document.getElementById("accent-preview");
      if (prev) prev.style.background = cfg.accent;
    }
    const themeIc = document.getElementById("fly-theme-ic");
    if (themeIc) setIcon(themeIc, resolved === "dark" ? "sun" : "moon");

    if (themeChanged) {
      void document.documentElement.offsetHeight;
      requestAnimationFrame(() => document.documentElement.classList.remove("no-transitions"));
    }
    lastAppliedTheme = resolved;
  }

  function renderAll(newState) {
    state = newState;
    applyTheme(state.config);
    document.documentElement.setAttribute("data-maximized", state.maximized ? "true" : "false");
    if (MODE === "flyout") {
      renderFlyout();
    } else {
      renderSettings();
    }
  }

  // ===================== FLYOUT RENDERING =====================
  function renderFlyout() {
    const mon = state.monitors[0];
    const cfg = state.config;
    const aud = state.audio;
    const mouse = state.mouse;
    const gms = state.game_mode_status;

    const gmBtn = document.getElementById("btn-flyout-game");
    gmBtn.classList.toggle("active", gms.active);
    document.getElementById("fly-game-label").textContent = gms.active
      ? gms.detected_game && gms.detected_game !== "Manual"
        ? gms.detected_game
        : "Game On"
      : "Game";

    // Active Mode / Profile Switcher Strip
    const pStrip = document.getElementById("fly-profile-strip");
    if (pStrip && cfg.profiles) {
      const shortNames = { desktop: "Desk", gaming: "Game", competitive: "Comp", cinema: "Film", night: "Night" };
      pStrip.innerHTML = cfg.profiles
        .map((p) => {
          const isAct = cfg.active_profile === p.id;
          return `<button class="flyout-prof-btn ${isAct ? "active" : ""}" data-fly-prof="${escapeHtml(p.id)}"><span class="dot"></span>${escapeHtml(shortNames[p.id] || p.name)}</button>`;
        })
        .join("");
    }

    const isHdr = Boolean(state.hdr && state.hdr.enabled);
    document.getElementById("fly-mon-name").textContent = mon
      ? isHdr ? `${mon.name} · HDR` : mon.name
      : "Display";
    const bright = isHdr ? state.hdr.sdr_white_pct : mon ? mon.brightness : 50;
    document.getElementById("fly-bright-val").textContent = `${bright}%`;
    const bSlider = document.getElementById("fly-bright-slider");
    if (document.activeElement !== bSlider) bSlider.value = bright;

    document.querySelectorAll("#fly-bright-presets .chip").forEach((c) => {
      c.classList.toggle("active", Number(c.dataset.bright) === bright);
    });

    const dimBtn = document.getElementById("fly-oled-dim-btn");
    const dimRow = document.getElementById("fly-oled-dim-row");
    dimBtn.classList.toggle("active", cfg.oled_dim_enabled);
    dimRow.classList.toggle("hidden", !cfg.oled_dim_enabled);
    document.getElementById("fly-oled-dim-slider").value = cfg.oled_dim_level;
    document.getElementById("fly-oled-dim-val").textContent = `${cfg.oled_dim_level}%`;

    const hdrBtn = document.getElementById("fly-hdr-btn");
    if (hdrBtn && state.hdr) {
      hdrBtn.classList.toggle("hidden", !state.hdr.supported);
      hdrBtn.classList.toggle("active", state.hdr.enabled);
    }

    const nlBtn = document.getElementById("fly-night-light-btn");
    if (nlBtn && state.night_light) {
      nlBtn.classList.toggle("active", state.night_light.enabled);
    }

    // Audio (Pure functionality)
    const vSlider = document.getElementById("fly-vol-slider");
    if (document.activeElement !== vSlider) vSlider.value = aud.master_volume;
    document.getElementById("fly-vol-val").textContent = aud.master_muted ? "Muted" : `${aud.master_volume}%`;
    document.getElementById("fly-vol-mute").style.color = aud.master_muted ? "var(--dot-danger)" : "";
    setIcon(document.getElementById("fly-vol-ic"), aud.master_muted ? "vol_off" : "vol_up");

    const outSel = document.getElementById("fly-output-select");
    if (document.activeElement !== outSel) {
      outSel.innerHTML = aud.outputs
        .map((d) => `<option value="${escapeHtml(d.id)}" ${d.is_default ? "selected" : ""}>${escapeHtml(d.name)}</option>`)
        .join("");
    }

    const micBtn = document.getElementById("fly-mic-mute");
    micBtn.classList.toggle("muted", aud.mic_muted);
    micBtn.classList.toggle("live", !aud.mic_muted && aud.inputs.length > 0);
    setIcon(document.getElementById("fly-mic-ic"), aud.mic_muted ? "mic_off" : "mic");
    document.getElementById("fly-mic-label").textContent = aud.mic_muted ? "Muted" : "Live";

    // Mouse
    document.getElementById("fly-mouse-name").textContent = mouse.name || "Mouse";
    const batEl = document.getElementById("fly-mouse-bat");
    if (mouse.connected && mouse.battery_pct !== null) {
      batEl.innerHTML = `<span class="dot"></span>${mouse.battery_pct}%${mouse.charging ? " ⚡" : ""}`;
      batEl.className = "badge " + (mouse.battery_pct > 25 ? "ok" : "warn");
    } else if (mouse.connected) {
      batEl.innerHTML = `<span class="dot"></span>${escapeHtml(mouse.brand || "USB")}`;
      batEl.className = "badge accent";
    } else {
      batEl.innerHTML = `<span class="dot"></span>Offline`;
      batEl.className = "badge";
    }

    const hidppRow = document.getElementById("fly-mouse-hidpp-row");
    hidppRow.classList.toggle("hidden", !mouse.hidpp_supported);
    const hzBadge = document.getElementById("fly-mouse-hz");
    if (mouse.hidpp_supported) {
      hzBadge.classList.remove("hidden");
      hzBadge.textContent = mouse.polling_hz ? `${mouse.polling_hz} Hz` : "-- Hz";
      const flyDpis = cfg.dpi_presets.length > 4
        ? [cfg.dpi_presets[0], cfg.dpi_presets[1], cfg.dpi_presets[3] || cfg.dpi_presets[2], cfg.dpi_presets[cfg.dpi_presets.length - 1]]
        : cfg.dpi_presets;
      document.getElementById("fly-dpi-pills").innerHTML = flyDpis
        .map((dpi) => `<button class="chip ${mouse.dpi_x === dpi ? "active" : ""}" data-dpi="${dpi}">${dpi}</button>`)
        .join("");
    } else {
      hzBadge.classList.add("hidden");
    }

    // Auto-appearing Controller Pill (only visible when connected!)
    const ctrlStrip = document.getElementById("fly-controller-strip");
    const ctrl = state.controllers && state.controllers[0];
    if (ctrlStrip) {
      if (ctrl) {
        ctrlStrip.classList.remove("hidden");
        document.getElementById("fly-ctrl-name").textContent = ctrl.name;
        const cBat = document.getElementById("fly-ctrl-bat");
        cBat.innerHTML = `<span class="dot"></span>${ctrl.battery_pct !== null ? ctrl.battery_pct + "%" : ctrl.wired ? "Wired" : "Connected"}`;
        cBat.className = "badge " + (ctrl.battery_pct !== null && ctrl.battery_pct <= 25 ? "warn" : "ok");
      } else {
        ctrlStrip.classList.add("hidden");
      }
    }

    syncAllSliderFills();
    syncAllCustomSelects();
  }

  // ===================== SETTINGS RENDERING =====================
  function renderSettings() {
    const cfg = state.config;
    const aud = state.audio;
    const xm6 = aud.xm6;
    const mouse = state.mouse;
    const gm = cfg.game_mode;
    const gms = state.game_mode_status;

    setIcon(document.getElementById("win-max-ic"), state.maximized ? "restore" : "maximize");
    document.getElementById("nav-gm-dot").classList.toggle("hidden", !gms.active);

    // Sidebar live micro-readouts & top Game Mode quick pill
    const sbGmPill = document.getElementById("sb-gm-pill");
    sbGmPill.className = "badge " + (gms.active ? "ok" : "");
    sbGmPill.innerHTML = `<span class="dot"></span>${gms.active ? "Active" : gm.auto_detect ? "Auto" : "Off"}`;
    const activeProfObj = (cfg.profiles || []).find((p) => p.id === cfg.active_profile) || (cfg.profiles || [])[0];
    const navProf = document.getElementById("nav-meta-profile");
    if (navProf && activeProfObj) navProf.textContent = activeProfObj.name;
    document.getElementById("nav-meta-audio").textContent = aud.master_muted ? "Muted" : `${aud.master_volume}%`;
    document.getElementById("nav-meta-display").textContent = state.hdr?.enabled
      ? `HDR ${state.hdr.sdr_white_pct}%`
      : state.monitors[0]
        ? `${state.monitors[0].brightness}%`
        : "--";
    document.getElementById("nav-meta-mouse").textContent =
      mouse.connected && mouse.battery_pct !== null ? `${mouse.battery_pct}%` : mouse.connected ? mouse.brand : "--";

    // Auto-appearing sidebar Controller Pill (invisible when no controller is connected)
    const sbCtrl = document.getElementById("sb-controller-pill");
    const ctrl = state.controllers && state.controllers[0];
    if (sbCtrl) {
      if (ctrl) {
        sbCtrl.classList.remove("hidden");
        document.getElementById("sb-ctrl-name").textContent = ctrl.name;
        const cBat = document.getElementById("sb-ctrl-bat");
        cBat.innerHTML = `<span class="dot"></span>${ctrl.battery_pct !== null ? ctrl.battery_pct + "%" : ctrl.wired ? "Wired" : "On"}`;
        cBat.className = "badge " + (ctrl.battery_pct !== null && ctrl.battery_pct <= 25 ? "warn" : "ok");
      } else {
        sbCtrl.classList.add("hidden");
      }
    }

    // --- Profiles Tab ---
    const profGrid = document.getElementById("profiles-grid");
    if (profGrid && cfg.profiles) {
      profGrid.innerHTML = cfg.profiles
        .map((p) => {
          const isAct = cfg.active_profile === p.id;
          const tags = [];
          if (p.brightness !== null && p.brightness !== undefined) tags.push(`${p.brightness}% Bright`);
          if (p.hdr === true) tags.push("HDR");
          if (p.vibrance !== null && p.vibrance !== undefined && state.vibrance?.supported && p.vibrance !== 50) tags.push(`${p.vibrance}% Vib`);
          if (p.night_light) tags.push("Night Light");
          if (p.mouse_polling_hz) tags.push(`${p.mouse_polling_hz >= 1000 ? p.mouse_polling_hz / 1000 + "K" : p.mouse_polling_hz} Hz`);
          if (p.audio_mode === "stereo_safe") tags.push("Pure Stereo");
          return `
            <button class="profile-card ${isAct ? "active" : ""}" data-prof-id="${escapeHtml(p.id)}">
              <div class="profile-card-head">
                <span class="profile-card-title">
                  <span class="ic sm" data-ic="${escapeHtml(p.icon || "layers")}"></span>
                  <span>${escapeHtml(p.name)}</span>
                </span>
                ${isAct ? `<span class="badge accent" style="height:20px;font-size:10.5px;"><span class="dot"></span>Active</span>` : ""}
              </div>
              <div class="profile-card-desc">${escapeHtml(p.desc)}</div>
              <div class="profile-card-meta">${tags.map((t) => `<span class="profile-tag">${escapeHtml(t)}</span>`).join("")}</div>
            </button>`;
        })
        .join("");
      hydrateIcons(profGrid);
    }

    if (activeProfObj) {
      document.getElementById("prof-edit-heading").textContent = `Customize ${activeProfObj.name} Profile`;
      const peBright = document.getElementById("pe-bright");
      if (document.activeElement !== peBright) peBright.value = activeProfObj.brightness ?? 65;
      document.getElementById("pe-bright-val").textContent = `${peBright.value}%`;

      const vibRow = document.getElementById("pe-vib-row");
      vibRow.classList.toggle("hidden", !state.vibrance?.supported);
      const peVib = document.getElementById("pe-vib");
      if (document.activeElement !== peVib) peVib.value = activeProfObj.vibrance ?? 50;
      document.getElementById("pe-vib-val").textContent = `${peVib.value}%`;

      document.getElementById("pe-sharp").value = activeProfObj.sharpness !== null && activeProfObj.sharpness !== undefined ? String(activeProfObj.sharpness) : "";
      document.getElementById("pe-color").value = activeProfObj.color_preset !== null && activeProfObj.color_preset !== undefined ? String(activeProfObj.color_preset) : "";
      const hdrRow = document.getElementById("pe-hdr-row");
      if (hdrRow) hdrRow.classList.toggle("hidden", !state.hdr?.supported);
      document.getElementById("pe-hdr").value =
        activeProfObj.hdr === true ? "true" : activeProfObj.hdr === false ? "false" : "";
      document.getElementById("pe-nl-toggle").classList.toggle("on", Boolean(activeProfObj.night_light));
      document.getElementById("pe-dim-toggle").classList.toggle("on", Boolean(activeProfObj.oled_dim));
      document.getElementById("pe-dpi").value = activeProfObj.mouse_dpi ? String(activeProfObj.mouse_dpi) : "";
      document.getElementById("pe-hz").value = activeProfObj.mouse_polling_hz ? String(activeProfObj.mouse_polling_hz) : "";
      document.getElementById("pe-audio").value = activeProfObj.audio_mode || "keep";

      const pePower = document.getElementById("pe-power");
      const plans = state.power?.plans || [];
      pePower.innerHTML =
        `<option value="">Keep Windows plan</option>` +
        plans.map((pl) => `<option value="${escapeHtml(pl.guid)}">${escapeHtml(pl.name)}</option>`).join("");
      pePower.value = activeProfObj.power_plan_guid || "";
    }

    // Sidebar width & zoom readouts
    if (cfg.sidebar_width) {
      document.documentElement.style.setProperty("--sidebar-w", `${cfg.sidebar_width}px`);
    }
    const zPct = `${Math.round((cfg.ui_zoom || 1.0) * 100)}%`;
    document.getElementById("btn-sidebar-zoom").textContent = zPct;
    document.getElementById("set-zoom-val").textContent = zPct;
    document.getElementById("menu-chk-startup").innerHTML = state.startup_enabled ? renderIconSvg("check") : "";
    document.getElementById("menu-chk-contrast").innerHTML = cfg.contrast === "strong" ? renderIconSvg("check") : "";
    const aiBadge = document.getElementById("search-ai-badge");
    if (aiBadge) {
      aiBadge.textContent = cfg.gemini_api_key ? "Google Decisions API Ready" : "Local Fuzzy Search";
    }

    const parts = [];
    if (state.monitors[0]) parts.push(state.monitors[0].name);
    if (xm6.detected) parts.push(xm6.device_name);
    if (mouse.connected) parts.push(mouse.name);
    document.getElementById("titlebar-devices").textContent = parts.length ? parts.join(" · ") : "Plug & Play Hardware Hub";

    // --- Audio ---
    document.getElementById("set-bt-section-title").textContent = xm6.detected
      ? `${xm6.device_name} · Bluetooth LE Audio`
      : "Bluetooth LE Audio";

    const modeEl = document.getElementById("set-xm6-mode");
    modeEl.innerHTML = `<span class="dot"></span>${escapeHtml(xm6.mode_label)}`;
    modeEl.className = "badge " + (xm6.device_supports_le_audio ? "ok" : xm6.is_mic_safe_stereo ? "accent" : "warn");

    const pcEl = document.getElementById("set-xm6-pc-ready");
    const pcOk = xm6.pc_le_audio_driver_ready && xm6.windows_le_audio_enabled;
    pcEl.innerHTML = `<span class="dot"></span>${pcOk ? "Ready" : "Check Drivers"}`;
    pcEl.className = "badge " + (pcOk ? "ok" : "warn");

    const devEl = document.getElementById("set-xm6-dev-le");
    devEl.innerHTML = `<span class="dot"></span>${xm6.device_supports_le_audio ? "LE Audio Active" : "Classic Only"}`;
    devEl.className = "badge " + (xm6.device_supports_le_audio ? "ok" : "warn");

    const hfEl = document.getElementById("set-xm6-hf-badge");
    const hfBtn = document.getElementById("btn-toggle-hf");
    if (xm6.hands_free_state === "disabled") {
      hfEl.innerHTML = `<span class="dot"></span>Disabled`;
      hfEl.className = "badge accent";
      hfBtn.textContent = "Enable Mic";
      hfBtn.disabled = false;
    } else if (xm6.hands_free_state === "enabled") {
      hfEl.innerHTML = `<span class="dot"></span>Enabled`;
      hfEl.className = "badge warn";
      hfBtn.textContent = "Disable Mic";
      hfBtn.disabled = false;
    } else {
      hfEl.innerHTML = `<span class="dot"></span>Not Present`;
      hfEl.className = "badge";
      hfBtn.disabled = true;
    }

    const outSel = document.getElementById("set-output-select");
    if (document.activeElement !== outSel) {
      outSel.innerHTML = aud.outputs
        .map((d) => `<option value="${escapeHtml(d.id)}" ${d.is_default ? "selected" : ""}>${escapeHtml(d.name)}</option>`)
        .join("");
    }
    const inSel = document.getElementById("set-input-select");
    if (document.activeElement !== inSel) {
      inSel.innerHTML = aud.inputs.length
        ? aud.inputs
            .map((d) => `<option value="${escapeHtml(d.id)}" ${d.is_default ? "selected" : ""}>${escapeHtml(d.name)}</option>`)
            .join("")
        : `<option value="">No active microphone</option>`;
    }

    const sv = document.getElementById("set-vol-slider");
    if (document.activeElement !== sv) sv.value = aud.master_volume;
    document.getElementById("set-vol-val").textContent = aud.master_muted ? "Muted" : `${aud.master_volume}%`;
    document.getElementById("set-vol-desc").textContent = aud.default_output_name;

    const sm = document.getElementById("set-mic-mute");
    sm.classList.toggle("muted", aud.mic_muted);
    sm.classList.toggle("live", !aud.mic_muted && aud.inputs.length > 0);
    sm.textContent = aud.mic_muted ? "Muted" : "Live";

    // --- Display ---
    const monBox = document.getElementById("set-monitors-list");
    if (!state.monitors.length) {
      monBox.innerHTML = `<div class="setting-row"><div class="setting-info"><div class="setting-title">No DDC/CI monitors detected</div></div></div>`;
    } else {
      monBox.innerHTML = state.monitors
        .map((m) => {
          const sharpRow =
            m.sharpness !== null && m.sharpness !== undefined
              ? `
        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-title">${escapeHtml(m.name)} — Sharpness</div>
            <div class="setting-desc">Hardware VCP 0x87 edge crispness (4 Cinema · 5 Default · 6–7 FPS)</div>
          </div>
          <div class="setting-control" style="width:240px;">
            <input type="range" min="0" max="${m.max_sharpness || 10}" value="${m.sharpness}" class="slider mon-sharp" data-id="${escapeHtml(m.id)}" />
            <span class="val-num">${m.sharpness}</span>
          </div>
        </div>`
              : "";
          const colorRow =
            m.color_preset !== null && m.color_preset !== undefined
              ? `
        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-title">${escapeHtml(m.name)} — Color Tone</div>
            <div class="setting-desc">Hardware monitor color temperature (VCP 0x14)</div>
          </div>
          <div class="setting-control">
            <div class="segmented mon-color-seg" data-id="${escapeHtml(m.id)}">
              <button data-cp="4" class="${m.color_preset === 4 ? "active" : ""}">Warm</button>
              <button data-cp="5" class="${m.color_preset === 5 ? "active" : ""}">Normal</button>
              <button data-cp="7" class="${m.color_preset === 7 ? "active" : ""}">Cool</button>
              <button data-cp="11" class="${m.color_preset === 11 ? "active" : ""}">User</button>
            </div>
          </div>
        </div>`
              : "";
          const isHdr = Boolean(state.hdr && state.hdr.enabled);
          const dispBright = isHdr ? state.hdr.sdr_white_pct : m.brightness;
          const brightDesc = isHdr
            ? `${m.width}×${m.height} · HDR Active — controlling Windows SDR Content Brightness`
            : `${m.width}×${m.height} · Hardware DDC/CI ${m.ddc_supported ? "Active" : "Unavailable"}`;
          return `
        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-title">${escapeHtml(m.name)} — ${isHdr ? "HDR Brightness" : "Brightness"}</div>
            <div class="setting-desc">${brightDesc}</div>
          </div>
          <div class="setting-control" style="width:240px;">
            <input type="range" min="0" max="100" value="${dispBright}" class="slider mon-bright" data-id="${escapeHtml(m.id)}" />
            <span class="val-num">${dispBright}%</span>
          </div>
        </div>
        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-title">${escapeHtml(m.name)} — Contrast</div>
            <div class="setting-desc">Hardware VCP 0x12 contrast level (50% default)</div>
          </div>
          <div class="setting-control" style="width:240px;">
            <input type="range" min="0" max="100" value="${m.contrast}" class="slider mon-contrast" data-id="${escapeHtml(m.id)}" />
            <span class="val-num">${m.contrast}%</span>
          </div>
        </div>${sharpRow}${colorRow}`;
        })
        .join("");
    }

    // Windows Native HDR
    const hdrSec = document.getElementById("hdr-section");
    if (hdrSec && state.hdr) {
      hdrSec.classList.toggle("hidden", !state.hdr.supported);
      if (state.hdr.supported) {
        document.getElementById("set-hdr-toggle").classList.toggle("on", state.hdr.enabled);
        const hb = document.getElementById("set-hdr-badge");
        hb.className = "badge " + (state.hdr.enabled ? "accent" : "");
        hb.innerHTML = `<span class="dot"></span>${state.hdr.enabled ? "HDR Active" : "SDR"}`;
      }
    }

    // NVIDIA Digital Vibrance
    const vibSec = document.getElementById("vibrance-section");
    if (vibSec && state.vibrance) {
      vibSec.classList.toggle("hidden", !state.vibrance.supported);
      if (state.vibrance.supported) {
        const vSl = document.getElementById("set-vib-slider");
        if (document.activeElement !== vSl) vSl.value = state.vibrance.level;
        document.getElementById("set-vib-val").textContent = `${state.vibrance.level}%`;
        document.querySelectorAll("#set-vib-presets .chip").forEach((c) => {
          c.classList.toggle("active", Number(c.dataset.vib) === state.vibrance.level);
        });
      }
    }

    // Native Windows Power Pass-Through
    const pwrSec = document.getElementById("power-section");
    if (pwrSec && state.power) {
      pwrSec.classList.toggle("hidden", !state.power.supported);
      if (state.power.supported) {
        const pSel = document.getElementById("set-power-plan");
        if (document.activeElement !== pSel) {
          pSel.innerHTML = state.power.plans
            .map((pl) => `<option value="${escapeHtml(pl.guid)}" ${pl.active ? "selected" : ""}>${escapeHtml(pl.name)}</option>`)
            .join("");
        }
        const tSel = document.getElementById("set-screen-timeout");
        if (document.activeElement !== tSel) {
          const secs = state.power.screen_timeout_sec;
          const std = [60, 180, 300, 600, 900, 1800, 0];
          if (!std.includes(secs)) {
            const label = secs < 60 ? `${secs}s` : `${Math.round(secs / 60)} minutes`;
            if (!tSel.querySelector(`option[value="${secs}"]`)) {
              const opt = document.createElement("option");
              opt.value = String(secs);
              opt.textContent = label;
              tSel.appendChild(opt);
            }
          }
          tSel.value = String(secs);
        }
      }
    }

    if (state.night_light) {
      document.getElementById("set-nl-toggle").classList.toggle("on", state.night_light.enabled);
      const nlSl = document.getElementById("set-nl-slider");
      if (document.activeElement !== nlSl) nlSl.value = state.night_light.strength;
      document.getElementById("set-nl-val").textContent = `${state.night_light.strength}%`;
    }
    document.getElementById("set-oled-toggle").classList.toggle("on", cfg.oled_dim_enabled);
    document.getElementById("set-oled-slider").value = cfg.oled_dim_level;
    document.getElementById("set-oled-val").textContent = `${cfg.oled_dim_level}%`;

    document.querySelectorAll("#set-bright-step button").forEach((b) => {
      b.classList.toggle("active", Number(b.dataset.step) === cfg.brightness_step);
    });

    // Universal Overlapping Utilities (only shown when actually detected!)
    const ovSec = document.getElementById("overlapping-apps-section");
    const ovList = document.getElementById("set-overlapping-list");
    if (state.overlapping_apps && state.overlapping_apps.length) {
      ovSec.classList.remove("hidden");
      ovList.innerHTML = state.overlapping_apps
        .map(
          (a) => `
        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-title">${escapeHtml(a.name)} is running</div>
            <div class="setting-desc">${escapeHtml(a.category)} utility — DeskDeck handles this natively so you can close or uninstall it</div>
          </div>
          <div class="setting-control">
            <button class="btn sm" data-stop-exe="${escapeHtml(a.exe)}" data-stop-name="${escapeHtml(a.name)}">Close ${escapeHtml(a.name)}</button>
          </div>
        </div>`
        )
        .join("");
    } else {
      ovSec.classList.add("hidden");
    }

    // --- Mouse ---
    document.getElementById("set-mouse-name").textContent = mouse.name || "No Mouse Detected";
    document.getElementById("set-mouse-meta").textContent = mouse.connected
      ? mouse.hidpp_supported
        ? `${mouse.brand} · Direct HID++ 2.0 · ${mouse.onboard_mode ? "Onboard Memory Mode" : "Software Mode"}`
        : `${mouse.brand} · Plug & Play HID Mouse`
      : "Plug in any USB or wireless mouse — auto-detected live";

    const mb = document.getElementById("set-mouse-bat");
    if (mouse.connected && mouse.battery_pct !== null) {
      mb.innerHTML = `<span class="dot"></span>${mouse.battery_pct}%${mouse.charging ? " Charging" : ""}`;
      mb.className = "badge " + (mouse.battery_pct > 25 ? "ok" : "warn");
    } else if (mouse.connected) {
      mb.innerHTML = `<span class="dot"></span>${escapeHtml(mouse.brand || "Connected")}`;
      mb.className = "badge accent";
    } else {
      mb.innerHTML = `<span class="dot"></span>Offline`;
      mb.className = "badge";
    }

    const miceList = document.getElementById("set-detected-mice-list");
    if (mouse.detected_mice && mouse.detected_mice.length) {
      miceList.classList.remove("hidden");
      miceList.innerHTML = mouse.detected_mice
        .map(
          (m) =>
            `<span class="badge ${m.hidpp_supported ? "ok" : ""}"><span class="dot"></span>${escapeHtml(m.name)} <span style="opacity:0.55">· ${escapeHtml(m.brand)}</span></span>`
        )
        .join("");
    } else {
      miceList.classList.add("hidden");
    }

    document.getElementById("mouse-hidpp-section").classList.toggle("hidden", !mouse.hidpp_supported);
    if (mouse.hidpp_supported) {
      document.querySelectorAll("#set-mouse-mode button").forEach((b) => {
        b.classList.toggle("active", (b.dataset.onboard === "true") === Boolean(mouse.onboard_mode));
      });
      document.querySelectorAll("#set-mouse-profiles button").forEach((b) => {
        b.classList.toggle("active", Number(b.dataset.slot) === mouse.active_profile);
      });
      document.getElementById("set-dpi-pills").innerHTML = cfg.dpi_presets
        .map((dpi) => `<button class="chip ${mouse.dpi_x === dpi ? "active" : ""}" data-dpi="${dpi}">${dpi}</button>`)
        .join("");
      if (mouse.dpi_x && document.activeElement !== document.getElementById("inp-dpi-x")) {
        document.getElementById("inp-dpi-x").value = mouse.dpi_x;
      }
      if (mouse.dpi_y && document.activeElement !== document.getElementById("inp-dpi-y")) {
        document.getElementById("inp-dpi-y").value = mouse.dpi_y;
      }
      const rates = mouse.supported_polling_hz.length ? mouse.supported_polling_hz : [500, 1000, 2000, 4000, 8000];
      document.getElementById("set-polling-group").innerHTML = rates
        .filter((r) => r >= 250)
        .map((hz) => `<button class="${mouse.polling_hz === hz ? "active" : ""}" data-hz="${hz}">${hz >= 1000 ? hz / 1000 + "K" : hz}</button>`)
        .join("");
      document.querySelectorAll("#set-lod-group button").forEach((b) => {
        b.classList.toggle("active", Number(b.dataset.lod) === mouse.lod);
      });
    }

    const ps = document.getElementById("set-ptr-speed");
    if (document.activeElement !== ps) ps.value = mouse.pointer_speed;
    document.getElementById("set-ptr-val").textContent = mouse.pointer_speed;
    document.getElementById("set-ptr-accel").classList.toggle("on", mouse.enhance_pointer_precision);

    const compBtns = document.getElementById("set-companion-btns");
    if (mouse.companion_apps && mouse.companion_apps.length) {
      document.getElementById("row-companion-apps").classList.remove("hidden");
      compBtns.innerHTML = mouse.companion_apps
        .map((a) => `<button class="btn sm" data-launch-app="${escapeHtml(a.path)}">${escapeHtml(a.name)}</button>`)
        .join("");
    } else {
      document.getElementById("row-companion-apps").classList.add("hidden");
    }

    // --- Game Mode (Unified Profile-Driven) ---
    const gmBadge = document.getElementById("gm-status-badge");
    if (gms.active) {
      gmBadge.className = "badge ok";
      const pName = (cfg.profiles || []).find((p) => p.id === gms.active_profile_id)?.name || "Gaming";
      gmBadge.innerHTML = `<span class="dot"></span>Active · ${escapeHtml(gms.detected_game || "Manual")} (${escapeHtml(pName)})`;
    } else {
      gmBadge.className = "badge";
      gmBadge.innerHTML = `<span class="dot"></span>${gm.auto_detect ? "Watching" : "Off"}`;
    }
    document.getElementById("gm-auto-toggle").classList.toggle("on", gm.auto_detect);
    document.getElementById("gm-restore-toggle").classList.toggle("on", gm.restore_on_exit);
    document.getElementById("gm-auto-comp-toggle").classList.toggle("on", gm.auto_competitive_fps !== false);
    document.getElementById("btn-gm-toggle-now").textContent = gms.active ? "Exit Game Mode" : "Activate Game Mode";

    const defProfSel = document.getElementById("gm-default-prof");
    if (defProfSel && cfg.profiles) {
      defProfSel.innerHTML = cfg.profiles
        .map((p) => `<option value="${escapeHtml(p.id)}">${escapeHtml(p.name)}</option>`)
        .join("");
      defProfSel.value = gm.default_profile || "gaming";
    }

    const compList = document.getElementById("gm-comp-list");
    if (compList) {
      if (gm.competitive_exes && gm.competitive_exes.length) {
        compList.classList.remove("hidden");
        compList.innerHTML = gm.competitive_exes
          .map(
            (exe) =>
              `<span class="badge accent">${escapeHtml(exe)} <button data-rm-comp="${escapeHtml(exe)}" style="border:none;background:none;color:var(--fg-muted);cursor:pointer;margin-left:3px;">×</button></span>`
          )
          .join("");
      } else {
        compList.classList.add("hidden");
      }
    }

    const customList = document.getElementById("gm-custom-list");
    if (gm.custom_exes && gm.custom_exes.length) {
      customList.classList.remove("hidden");
      customList.innerHTML = gm.custom_exes
        .map(
          (exe) =>
            `<span class="badge">${escapeHtml(exe)} <button data-rm-exe="${escapeHtml(exe)}" style="border:none;background:none;color:var(--fg-muted);cursor:pointer;margin-left:3px;">×</button></span>`
        )
        .join("");
    } else {
      customList.classList.add("hidden");
    }

    // --- Keybindings ---
    const hkList = document.getElementById("set-hotkeys-list");
    const hkErrors = state.hotkey_errors || {};
    hkList.innerHTML = HOTKEY_META.map((item) => {
      const val = cfg.hotkeys[item.key] || "";
      const err = hkErrors[item.key];
      const isRec = recordingAction === item.key;
      return `
        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-title">${item.title}</div>
            <div class="setting-desc">${err ? `<span style="color:var(--dot-warn)">${escapeHtml(err)}</span>` : item.desc}</div>
          </div>
          <div class="setting-control">
            <button class="hotkey-pill ${isRec ? "recording" : ""} ${!val && !isRec ? "empty" : ""}" data-hk-action="${item.key}">
              ${isRec ? "Press shortcut..." : val || "Click to set"}
            </button>
            ${val ? `<button class="icon-btn" data-hk-clear="${item.key}" title="Clear" style="width:26px;height:26px;">×</button>` : ""}
          </div>
        </div>`;
    }).join("");

    // --- Appearance ---
    document.querySelectorAll("#set-theme-seg button").forEach((b) => {
      b.classList.toggle("active", b.dataset.themeVal === cfg.theme);
    });
    document.querySelectorAll("#set-contrast-seg button").forEach((b) => {
      b.classList.toggle("active", b.dataset.contrastVal === cfg.contrast);
    });
    document.querySelectorAll("#set-accent-swatches .swatch").forEach((s) => {
      s.classList.toggle("active", s.dataset.color.toLowerCase() === (cfg.accent || "").toLowerCase());
    });
    const hexInp = document.getElementById("inp-accent-hex");
    if (document.activeElement !== hexInp) hexInp.value = cfg.accent || "#2F71E3";

    // --- General ---
    document.getElementById("set-startup-toggle").classList.toggle("on", state.startup_enabled);
    document.getElementById("set-osd-toggle").classList.toggle("on", cfg.show_osd);
    document.getElementById("set-config-path").textContent = state.config_path || "";
    const keyInp = document.getElementById("inp-gemini-key");
    if (keyInp && document.activeElement !== keyInp) {
      keyInp.value = cfg.gemini_api_key || "";
    }

    syncAllSliderFills();
    syncAllCustomSelects();
  }

  function escapeHtml(s) {
    return String(s).replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));
  }

  // ===================== OPTIMISTIC INSTANT EVENT WIRING =====================
  function bindEvents() {
    hydrateIcons(document);
    initCustomTooltips();
    document.addEventListener("click", (e) => {
      if (!e.target.closest(".ag-select") && !e.target.closest(".ag-select-menu")) {
        closeCustomSelect();
      }
    });
    window.addEventListener("resize", closeCustomSelect);
    // Keep every range slider's filled accent progress track synced live as you drag!
    document.addEventListener("input", (e) => {
      if (e.target && e.target.matches('input[type="range"].slider')) {
        syncSliderFill(e.target);
      }
    });

    if (MODE === "flyout") {
      document.getElementById("flyout-root").classList.remove("hidden");

      document.getElementById("btn-flyout-game").onclick = () => ipc("toggle_game_mode");
      document.getElementById("btn-flyout-settings").onclick = () => ipc("open_settings");
      document.getElementById("btn-flyout-theme").onclick = () => {
        const cur = resolveTheme(state?.config?.theme || "dark");
        const next = cur === "dark" ? "light" : "dark";
        if (state) { state.config.theme = next; applyTheme(state.config); }
        ipc("update_config", { patch: { theme: next } });
      };

      document.getElementById("fly-profile-strip").onclick = (e) => {
        const btn = e.target.closest("[data-fly-prof]");
        if (!btn) return;
        const pid = btn.dataset.flyProf;
        if (state) state.config.active_profile = pid;
        renderFlyout();
        ipc("apply_profile", { id: pid });
      };

      const bSlider = document.getElementById("fly-bright-slider");
      bSlider.oninput = (e) => {
        const v = Number(e.target.value);
        syncSliderFill(bSlider);
        document.getElementById("fly-bright-val").textContent = `${v}%`;
        ipc("set_brightness", { monitor_id: "all", value: v });
      };
      bSlider.addEventListener("wheel", (e) => {
        e.preventDefault();
        const delta = e.deltaY < 0 ? 5 : -5;
        const next = Math.max(0, Math.min(100, Number(bSlider.value) + delta));
        bSlider.value = next;
        syncSliderFill(bSlider);
        document.getElementById("fly-bright-val").textContent = `${next}%`;
        ipc("set_brightness", { monitor_id: "all", value: next });
      }, { passive: false });

      document.getElementById("fly-bright-presets").onclick = (e) => {
        const btn = e.target.closest("[data-bright]");
        if (!btn) return;
        const v = Number(btn.dataset.bright);
        bSlider.value = v;
        syncSliderFill(bSlider);
        document.getElementById("fly-bright-val").textContent = `${v}%`;
        document.querySelectorAll("#fly-bright-presets .chip").forEach((c) => c.classList.toggle("active", c === btn));
        ipc("set_brightness", { monitor_id: "all", value: v });
      };

      document.getElementById("fly-hdr-btn").onclick = () => {
        const next = !state.hdr.enabled;
        state.hdr.enabled = next;
        renderFlyout();
        ipc("set_hdr", { enabled: next });
      };
      document.getElementById("fly-night-light-btn").onclick = () => {
        const next = !state.night_light.enabled;
        state.night_light.enabled = next;
        renderFlyout();
        ipc("set_night_light", { enabled: next });
      };
      document.getElementById("fly-oled-dim-btn").onclick = () => {
        const next = !state.config.oled_dim_enabled;
        state.config.oled_dim_enabled = next;
        renderFlyout();
        ipc("set_oled_dim", { enabled: next, level: state.config.oled_dim_level });
      };
      document.getElementById("fly-oled-dim-slider").oninput = (e) => {
        const lvl = Number(e.target.value);
        document.getElementById("fly-oled-dim-val").textContent = `${lvl}%`;
        ipc("set_oled_dim", { enabled: true, level: lvl });
      };

      document.getElementById("fly-vol-slider").oninput = (e) => {
        const v = Number(e.target.value);
        document.getElementById("fly-vol-val").textContent = `${v}%`;
        ipc("set_volume", { is_input: false, value: v });
      };
      document.getElementById("fly-vol-mute").onclick = () => {
        const next = !state.audio.master_muted;
        state.audio.master_muted = next;
        renderFlyout();
        ipc("set_mute", { is_input: false, muted: next });
      };
      document.getElementById("fly-mic-mute").onclick = () => {
        state.audio.mic_muted = !state.audio.mic_muted;
        renderFlyout();
        ipc("toggle_mic_mute");
      };
      document.getElementById("fly-output-select").onchange = (e) => {
        ipc("set_default_audio", { device_id: e.target.value });
      };

      document.getElementById("fly-dpi-pills").onclick = (e) => {
        const btn = e.target.closest("[data-dpi]");
        if (!btn) return;
        const d = Number(btn.dataset.dpi);
        state.mouse.dpi_x = d;
        renderFlyout();
        ipc("set_dpi", { dpi_x: d, dpi_y: d });
      };

      window.addEventListener("keydown", (e) => {
        if (e.key === "Escape") ipc("hide_flyout");
      });
    } else {
      document.getElementById("settings-root").classList.remove("hidden");

      const dragBar = document.getElementById("titlebar-drag");
      dragBar.addEventListener("mousedown", (e) => { if (e.button === 0) ipc("drag_settings"); });
      dragBar.addEventListener("dblclick", () => ipc("toggle_max_settings"));
      document.getElementById("btn-top-search").onclick = () => openSearch();

      // Draggable Antigravity Sidebar Resizer
      const resizer = document.getElementById("sidebar-resizer");
      let resizing = false;
      resizer.addEventListener("mousedown", (e) => {
        if (e.button !== 0) return;
        e.preventDefault();
        resizing = true;
        resizer.classList.add("dragging");
        document.body.style.cursor = "col-resize";
      });
      window.addEventListener("mousemove", (e) => {
        if (!resizing) return;
        if (e.clientX < 130) {
          document.getElementById("settings-body").classList.add("sidebar-collapsed");
          return;
        }
        document.getElementById("settings-body").classList.remove("sidebar-collapsed");
        const w = Math.max(196, Math.min(380, Math.round(e.clientX)));
        document.documentElement.style.setProperty("--sidebar-w", `${w}px`);
        if (state) state.config.sidebar_width = w;
      });
      window.addEventListener("mouseup", () => {
        if (!resizing) return;
        resizing = false;
        resizer.classList.remove("dragging");
        document.body.style.cursor = "";
        if (state?.config?.sidebar_width) {
          ipc("set_sidebar_width", { width: state.config.sidebar_width });
        }
      });
      resizer.addEventListener("dblclick", () => {
        document.documentElement.style.setProperty("--sidebar-w", "264px");
        if (state) state.config.sidebar_width = 264;
        ipc("set_sidebar_width", { width: 264 });
      });

      // ===================== SMART SEARCH / COMPOSER (Ctrl+K + Google Decisions API) =====================
      let searchItems = [];
      let searchIdx = 0;

      function openSearch() {
        closeMenus();
        const bd = document.getElementById("search-backdrop");
        const inp = document.getElementById("search-input");
        const aiBox = document.getElementById("search-ai-box");
        bd.classList.remove("hidden");
        aiBox.classList.add("hidden");
        aiBox.textContent = "";
        inp.value = "";
        renderSearchResults("");
        inp.focus();
      }

      function closeSearch() {
        document.getElementById("search-backdrop").classList.add("hidden");
      }

      function buildCatalog() {
        const items = [
          { title: "Profile: Desktop Mode", sub: "65% brightness, SDR, 50% vibrance, 1K Hz balanced setup", ic: "display", run: () => ipc("apply_profile", { id: "desktop" }) },
          { title: "Profile: Gaming Mode (Story / HDR)", sub: "85% brightness, HDR On, accurate color, 2K Hz polling", ic: "gamepad", run: () => ipc("apply_profile", { id: "gaming" }) },
          { title: "Profile: Competitive Mode (FPS)", sub: "100% brightness, SDR, 70% Digital Vibrance, crisp sharpness, 2K Hz", ic: "crosshair", run: () => ipc("apply_profile", { id: "competitive" }) },
          { title: "Profile: Cinema Mode", sub: "55% brightness, 5000K Warm, HDR On, pure headphone stereo", ic: "film", run: () => ipc("apply_profile", { id: "cinema" }) },
          { title: "Profile: Night Mode", sub: "15% brightness, Windows Night Light On, warm OLED comfort", ic: "moon", run: () => ipc("apply_profile", { id: "night" }) },
          { title: "Toggle Windows HDR", sub: "Native Windows HDR switch (same as Win+Alt+B)", ic: "sun", run: () => ipc("set_hdr", { enabled: !state?.hdr?.enabled }) },
          { title: "Reset Hardware & Profiles to Defaults", sub: "Safe neutral brightness, 50% vibrance, Night Light Off", ic: "rotate_ccw", run: () => ipc("reset_defaults") },
          { title: "Sleep Monitor Now (OLED Standby)", sub: "Put display into instant hardware standby (VCP 0xD6)", ic: "moon", run: () => ipc("sleep_monitors") },
          { title: "Profiles & Modes", sub: "Switch or customize Desktop, Competitive, Cinema & Night", ic: "layers", run: () => selectTab("profiles") },
          { title: "Audio & Bluetooth LE Audio", sub: "Switch output/input, WH-1000XM6 stereo & mic", ic: "audio", run: () => selectTab("audio") },
          { title: "Display, Vibrance & Power", sub: "DDC/CI brightness, sharpness, Digital Vibrance, Night Light, Windows Power", ic: "display", run: () => selectTab("display") },
          { title: "Mouse & HID++ 2.0", sub: "DPI, polling rate, LOD, Host/Onboard mode, acceleration", ic: "mouse", run: () => selectTab("mouse") },
          { title: "Game Mode", sub: "Auto-detect games & restore desktop profile on exit", ic: "gamepad", run: () => selectTab("gamemode") },
          { title: "Shortcuts & Keybindings", sub: "Global hotkeys that work in games", ic: "keyboard", run: () => selectTab("keybindings") },
          { title: "Appearance & Theme", sub: "Dark/Light mode, contrast, zoom, accent color", ic: "palette", run: () => selectTab("appearance") },
          { title: "General & Startup", sub: "Launch at startup, OSD, Decisions API key", ic: "settings", run: () => selectTab("general") },
          { title: "Toggle Windows Night Light", sub: "Warm screen color temperature (Ctrl+Alt+N)", ic: "moon", run: () => ipc("set_night_light", { enabled: !state?.night_light?.enabled }) },
          { title: "Toggle OLED Extra Dim", sub: "Pure-black overlay below 0% brightness", ic: "moon", run: () => ipc("set_oled_dim", { enabled: !state?.config?.oled_dim_enabled, level: state?.config?.oled_dim_level || 30 }) },
          { title: "Toggle Game Mode", sub: "Switch between Gaming and Desktop hardware profiles", ic: "gamepad", run: () => ipc("toggle_game_mode") },
          { title: "Toggle Microphone Mute", sub: "Mute or unmute active Windows microphone", ic: "mic", run: () => ipc("toggle_mic_mute") },
          { title: "Toggle Dark / Light Theme", sub: "Instant 1-frame theme switch", ic: "sun", run: () => {
            const next = resolveTheme(state?.config?.theme || "dark") === "dark" ? "light" : "dark";
            if (state) { state.config.theme = next; applyTheme(state.config); renderSettings(); }
            ipc("update_config", { patch: { theme: next } });
          }},
          { title: "Toggle Mouse Acceleration", sub: "Windows Enhance Pointer Precision", ic: "mouse", run: () => ipc("set_pointer_accel", { enabled: !state?.mouse?.enhance_pointer_precision }) },
          { title: "Open Compact Tray Panel", sub: "Switch to floating taskbar widget", ic: "dock", run: () => ipc("switch_to_flyout") },
          { title: "Rescan Hardware Devices", sub: "Refresh monitors, audio, controllers, and mice", ic: "refresh", run: () => ipc("refresh") },
        ];
        return items;
      }

      function parseDynamicActions(q) {
        const dyn = [];
        const low = q.toLowerCase().trim();
        const bMatch = low.match(/(?:bright|brightness|screen|oled)\s+(\d{1,3})/);
        if (bMatch) {
          const val = Math.max(0, Math.min(100, Number(bMatch[1])));
          dyn.push({ title: `Set Display Brightness to ${val}%`, sub: "Hardware DDC/CI", ic: "sun", run: () => { ipc("set_brightness", { monitor_id: "all", value: val }); showToast(`Brightness ${val}%`); } });
        }
        const vMatch = low.match(/(?:vib|vibrance|saturation|color)\s+(\d{1,3})/);
        if (vMatch && state?.vibrance?.supported) {
          const val = Math.max(0, Math.min(100, Number(vMatch[1])));
          dyn.push({ title: `Set Digital Vibrance to ${val}%`, sub: "NVIDIA NVAPI", ic: "crosshair", run: () => { ipc("set_vibrance", { level: val }); showToast(`Digital Vibrance ${val}%`); } });
        }
        const dMatch = low.match(/(?:dpi)\s+(\d{3,5})/);
        if (dMatch) {
          const val = Math.max(100, Math.min(32000, Number(dMatch[1])));
          dyn.push({ title: `Set Mouse DPI to ${val}`, sub: "Direct HID++ 2.0", ic: "mouse", run: () => ipc("set_dpi", { dpi_x: val, dpi_y: val }) });
        }
        const hMatch = low.match(/(?:hz|poll|polling)\s+(\d{3,4})/);
        if (hMatch) {
          const val = Number(hMatch[1]);
          if ([125, 250, 500, 1000, 2000, 4000, 8000].includes(val)) {
            dyn.push({ title: `Set Mouse Polling Rate to ${val} Hz`, sub: "Direct HID++ 2.0", ic: "mouse", run: () => ipc("set_polling_rate", { hz: val }) });
          }
        }
        const zMatch = low.match(/(?:zoom)\s+(\d{2,3})/);
        if (zMatch) {
          const val = Math.max(80, Math.min(140, Number(zMatch[1])));
          dyn.push({ title: `Set Interface Zoom to ${val}%`, sub: "View scale", ic: "palette", run: () => adjustZoom(0, val / 100) });
        }
        return dyn;
      }

      function renderSearchResults(q) {
        const low = q.toLowerCase().trim();
        const dyn = parseDynamicActions(q);
        const cat = buildCatalog().filter((it) => !low || it.title.toLowerCase().includes(low) || it.sub.toLowerCase().includes(low));
        searchItems = [...dyn, ...cat].slice(0, 8);
        if (low && state?.config?.gemini_api_key) {
          searchItems.push({
            title: `Ask Google Decisions AI: "${q}"`,
            sub: "Classify intent with gemini-decision-1 & execute automatically",
            ic: "spark",
            isAi: true,
            run: () => runDecisionsQuery(q),
          });
        }
        searchIdx = 0;
        drawSearchList();
      }

      function drawSearchList() {
        const host = document.getElementById("search-results");
        if (!searchItems.length) {
          host.innerHTML = `<div style="padding:16px;text-align:center;color:var(--fg-dim);font-size:12.5px;">No matching commands — try "brightness 50", "night light", or "dpi 800"</div>`;
          return;
        }
        host.innerHTML = searchItems
          .map(
            (it, i) => `
          <button class="search-item ${i === searchIdx ? "selected" : ""}" data-sidx="${i}">
            <span class="search-item-main">
              <span class="ic sm" data-ic="${it.ic || "search"}"></span>
              <span>
                <div style="font-weight:500;">${escapeHtml(it.title)}</div>
                <div class="search-item-sub">${escapeHtml(it.sub)}</div>
              </span>
            </span>
          </button>`
          )
          .join("");
        hydrateIcons(host);
      }

      async function runDecisionsQuery(query) {
        const key = state?.config?.gemini_api_key;
        const aiBox = document.getElementById("search-ai-box");
        if (!key) return;
        aiBox.classList.remove("hidden");
        aiBox.textContent = "Routing with Google Decisions API (gemini-decision-1)...";
        try {
          const resp = await fetch("https://generativelanguage.googleapis.com/v1beta/decisions", {
            method: "POST",
            headers: { "x-goog-api-key": key, "content-type": "application/json" },
            body: JSON.stringify({
              model: "gemini-decision-1",
              input: `User DeskDeck hardware command: "${query}"`,
              questions: {
                intent: {
                  type: "choice",
                  choices: [
                    "profile_desktop",
                    "profile_gaming",
                    "profile_competitive",
                    "profile_cinema",
                    "profile_night",
                    "hdr_toggle",
                    "reset_defaults",
                    "game_mode_on",
                    "game_mode_off",
                    "bright_up",
                    "bright_down",
                    "night_light_toggle",
                    "mic_mute_toggle",
                    "theme_dark",
                    "theme_light",
                    "open_audio",
                    "open_display",
                    "open_mouse",
                    "none"
                  ],
                  instructions: "Pick the single DeskDeck hardware action that best fulfills the user's request, or 'none' if unrelated."
                }
              }
            })
          });
          const data = await resp.json();
          const ans = data?.answers?.intent?.choice || data?.answers?.intent?.value || "none";
          const actions = {
            profile_desktop: () => { ipc("apply_profile", { id: "desktop" }); return "Applied Desktop profile"; },
            profile_gaming: () => { ipc("apply_profile", { id: "gaming" }); return "Applied Gaming (HDR) profile"; },
            profile_competitive: () => { ipc("apply_profile", { id: "competitive" }); return "Applied Competitive FPS profile"; },
            profile_cinema: () => { ipc("apply_profile", { id: "cinema" }); return "Applied Cinema profile"; },
            profile_night: () => { ipc("apply_profile", { id: "night" }); return "Applied Night profile"; },
            hdr_toggle: () => { ipc("set_hdr", { enabled: !state?.hdr?.enabled }); return "Toggled Windows HDR"; },
            reset_defaults: () => { ipc("reset_defaults"); return "Restored default hardware settings"; },
            game_mode_on: () => { if (!state.game_mode_status.active) ipc("toggle_game_mode"); return "Activated Game Mode"; },
            game_mode_off: () => { if (state.game_mode_status.active) ipc("toggle_game_mode"); return "Exited Game Mode"; },
            bright_up: () => { const v = Math.min(100, (state.monitors[0]?.brightness ?? 50) + 15); ipc("set_brightness", { monitor_id: "all", value: v }); return `Increased brightness to ${v}%`; },
            bright_down: () => { const v = Math.max(0, (state.monitors[0]?.brightness ?? 50) - 15); ipc("set_brightness", { monitor_id: "all", value: v }); return `Lowered brightness to ${v}%`; },
            night_light_toggle: () => { ipc("set_night_light", { enabled: !state.night_light.enabled }); return "Toggled Windows Night Light"; },
            mic_mute_toggle: () => { ipc("toggle_mic_mute"); return "Toggled Microphone Mute"; },
            theme_dark: () => { ipc("update_config", { patch: { theme: "dark" } }); return "Switched to OLED Dark theme"; },
            theme_light: () => { ipc("update_config", { patch: { theme: "light" } }); return "Switched to Light theme"; },
            open_audio: () => { selectTab("audio"); return "Opened Audio settings"; },
            open_display: () => { selectTab("display"); return "Opened Display settings"; },
            open_mouse: () => { selectTab("mouse"); return "Opened Mouse settings"; },
          };
          if (actions[ans]) {
            const msg = actions[ans]();
            closeSearch();
            showToast(msg);
          } else {
            aiBox.textContent = "Couldn't map that to a specific hardware action. Try e.g. 'cozy night', 'time to game', 'too bright', or 'mute mic'.";
          }
        } catch (err) {
          aiBox.textContent = `Decisions API error: ${err.message || err}`;
        }
      }

      const searchInp = document.getElementById("search-input");
      searchInp.oninput = (e) => renderSearchResults(e.target.value);
      searchInp.onkeydown = (e) => {
        if (e.key === "ArrowDown") {
          e.preventDefault();
          if (searchItems.length) { searchIdx = (searchIdx + 1) % searchItems.length; drawSearchList(); }
        } else if (e.key === "ArrowUp") {
          e.preventDefault();
          if (searchItems.length) { searchIdx = (searchIdx - 1 + searchItems.length) % searchItems.length; drawSearchList(); }
        } else if (e.key === "Enter") {
          e.preventDefault();
          const picked = searchItems[searchIdx];
          if (picked) {
            if (!picked.isAi) closeSearch();
            picked.run();
          }
        } else if (e.key === "Escape") {
          e.preventDefault();
          closeSearch();
        }
      };
      document.getElementById("search-results").onclick = (e) => {
        const btn = e.target.closest("[data-sidx]");
        if (!btn) return;
        const picked = searchItems[Number(btn.dataset.sidx)];
        if (picked) {
          if (!picked.isAi) closeSearch();
          picked.run();
        }
      };
      document.getElementById("search-backdrop").onclick = (e) => {
        if (e.target.id === "search-backdrop") closeSearch();
      };
      document.getElementById("btn-win-flyout").onclick = () => ipc("switch_to_flyout");
      document.getElementById("btn-win-min").onclick = () => ipc("hide_settings");
      document.getElementById("btn-win-max").onclick = () => ipc("toggle_max_settings");
      document.getElementById("btn-win-close").onclick = () => ipc("hide_settings");

      function selectTab(tab) {
        document.querySelectorAll(".nav-item").forEach((n) => n.classList.toggle("active", n.dataset.tab === tab));
        document.querySelectorAll(".tab-page").forEach((p) => p.classList.toggle("hidden", p.id !== "tab-" + tab));
      }

      function adjustZoom(delta, absolute = null) {
        const cur = state?.config?.ui_zoom || 1.0;
        const next = Math.max(0.8, Math.min(1.4, Math.round((absolute !== null ? absolute : cur + delta) * 20) / 20));
        if (state) state.config.ui_zoom = next;
        document.getElementById("btn-sidebar-zoom").textContent = `${Math.round(next * 100)}%`;
        document.getElementById("set-zoom-val").textContent = `${Math.round(next * 100)}%`;
        ipc("set_zoom", { zoom: next });
      }

      function toggleSidebar() {
        document.getElementById("settings-body").classList.toggle("sidebar-collapsed");
      }

      function closeMenus() {
        document.querySelectorAll(".menu-wrap.open").forEach((m) => m.classList.remove("open"));
      }

      // Antigravity top menu bar dropdowns (click to open, hover-switch while open)
      document.querySelectorAll(".menu-wrap").forEach((wrap) => {
        const trigger = wrap.querySelector(".menu-trigger");
        trigger.onclick = (e) => {
          e.stopPropagation();
          const wasOpen = wrap.classList.contains("open");
          closeMenus();
          if (!wasOpen) wrap.classList.add("open");
        };
        trigger.onmouseenter = () => {
          if (document.querySelector(".menu-wrap.open") && !wrap.classList.contains("open")) {
            closeMenus();
            wrap.classList.add("open");
          }
        };
      });
      document.addEventListener("click", (e) => {
        if (!e.target.closest(".menu-wrap")) closeMenus();
      });

      document.getElementById("menubar").onclick = (e) => {
        const navBtn = e.target.closest("[data-nav-tab]");
        if (navBtn) {
          selectTab(navBtn.dataset.navTab);
          closeMenus();
          return;
        }
        const cmdBtn = e.target.closest("[data-menu-cmd]");
        if (!cmdBtn) return;
        closeMenus();
        const c = cmdBtn.dataset.menuCmd;
        if (c === "open_search") openSearch();
        else if (c === "zoom_in") adjustZoom(0.1);
        else if (c === "zoom_out") adjustZoom(-0.1);
        else if (c === "zoom_reset") adjustZoom(0, 1.0);
        else if (c === "toggle_sidebar") toggleSidebar();
        else if (c === "toggle_hdr") ipc("set_hdr", { enabled: !state?.hdr?.enabled });
        else if (c === "toggle_night_light") ipc("set_night_light", { enabled: !state?.night_light?.enabled });
        else if (c === "toggle_theme") {
          const next = resolveTheme(state?.config?.theme || "dark") === "dark" ? "light" : "dark";
          if (state) { state.config.theme = next; applyTheme(state.config); renderSettings(); }
          ipc("update_config", { patch: { theme: next } });
        } else if (c === "toggle_contrast") {
          const next = state?.config?.contrast === "strong" ? "default" : "strong";
          if (state) { state.config.contrast = next; applyTheme(state.config); renderSettings(); }
          ipc("update_config", { patch: { contrast: next } });
        } else if (c === "toggle_startup") {
          ipc("set_startup", { enabled: !state?.startup_enabled });
        } else if (c === "toggle_oled_dim") {
          ipc("set_oled_dim", { enabled: !state?.config?.oled_dim_enabled, level: state?.config?.oled_dim_level || 30 });
        } else {
          ipc(c);
        }
      };

      document.getElementById("btn-toggle-sidebar").onclick = toggleSidebar;
      document.getElementById("btn-sidebar-gm").onclick = () => ipc("toggle_game_mode");
      document.getElementById("btn-sidebar-zoom").onclick = () => adjustZoom(0, 1.0);
      document.getElementById("set-zoom-seg").onclick = (e) => {
        const b = e.target.closest("[data-zoom-act]");
        if (!b) return;
        if (b.dataset.zoomAct === "in") adjustZoom(0.05);
        else if (b.dataset.zoomAct === "out") adjustZoom(-0.05);
        else adjustZoom(0, 1.0);
      };

      // In-app keyboard shortcuts (Zoom, Sidebar, Tabs, Fullscreen, Quick Theme)
      window.addEventListener("keydown", (e) => {
        if (recordingAction) return;
        if (e.key === "F11") { e.preventDefault(); ipc("toggle_max_settings"); return; }
        if (e.key === "Escape") {
          if (!document.getElementById("search-backdrop").classList.contains("hidden")) { closeSearch(); return; }
          if (document.querySelector(".menu-wrap.open")) { closeMenus(); return; }
          ipc("hide_settings");
          return;
        }
        if (e.ctrlKey && !e.altKey) {
          if (e.key.toLowerCase() === "k") { e.preventDefault(); openSearch(); }
          else if (e.key === "=" || e.key === "+") { e.preventDefault(); adjustZoom(0.05); }
          else if (e.key === "-") { e.preventDefault(); adjustZoom(-0.05); }
          else if (e.key === "0") { e.preventDefault(); adjustZoom(0, 1.0); }
          else if (e.key.toLowerCase() === "b") { e.preventDefault(); toggleSidebar(); }
          else if (e.key.toLowerCase() === "r") { e.preventDefault(); showToast("Scanning devices..."); ipc("refresh"); }
          else if (e.key.toLowerCase() === "q") { e.preventDefault(); ipc("quit"); }
          else if (e.shiftKey && e.key.toLowerCase() === "t") {
            e.preventDefault();
            const next = resolveTheme(state?.config?.theme || "dark") === "dark" ? "light" : "dark";
            if (state) { state.config.theme = next; applyTheme(state.config); renderSettings(); }
            ipc("update_config", { patch: { theme: next } });
          } else if (e.key === "1") { e.preventDefault(); selectTab("profiles"); }
          else if (e.key === "2") { e.preventDefault(); selectTab("audio"); }
          else if (e.key === "3") { e.preventDefault(); selectTab("display"); }
          else if (e.key === "4") { e.preventDefault(); selectTab("mouse"); }
          else if (e.key === "5") { e.preventDefault(); selectTab("gamemode"); }
        }
      });

      window.addEventListener("wheel", (e) => {
        if (e.ctrlKey) {
          e.preventDefault();
          adjustZoom(e.deltaY < 0 ? 0.05 : -0.05);
        }
      }, { passive: false });

      document.querySelectorAll(".nav-item").forEach((btn) => {
        btn.onclick = () => selectTab(btn.dataset.tab);
      });

      document.getElementById("btn-settings-refresh").onclick = () => {
        showToast("Scanning devices...");
        ipc("refresh");
      };

      // Audio
      document.getElementById("btn-toggle-hf").onclick = () => {
        const enable = state?.audio?.xm6?.hands_free_state === "disabled";
        ipc("toggle_hands_free", { enable });
      };
      document.getElementById("btn-open-bt").onclick = () => ipc("open_uri", { uri: "ms-settings:bluetooth" });
      document.getElementById("btn-open-sound").onclick = () => ipc("open_uri", { uri: "ms-settings:sound" });
      document.getElementById("set-output-select").onchange = (e) => ipc("set_default_audio", { device_id: e.target.value });
      document.getElementById("set-input-select").onchange = (e) => ipc("set_default_audio", { device_id: e.target.value });
      document.getElementById("set-vol-slider").oninput = (e) => {
        const v = Number(e.target.value);
        document.getElementById("set-vol-val").textContent = `${v}%`;
        ipc("set_volume", { is_input: false, value: v });
      };
      document.getElementById("set-mic-mute").onclick = () => {
        state.audio.mic_muted = !state.audio.mic_muted;
        renderSettings();
        ipc("toggle_mic_mute");
      };

      // Profiles & Reset Defaults
      function patchActiveProfile(patch) {
        if (!state?.config?.active_profile) return;
        const pid = state.config.active_profile;
        const prof = (state.config.profiles || []).find((p) => p.id === pid);
        if (prof) Object.assign(prof, patch);
        ipc("update_profile", { id: pid, patch });
      }
      document.getElementById("profiles-grid").onclick = (e) => {
        const card = e.target.closest("[data-prof-id]");
        if (!card) return;
        const pid = card.dataset.profId;
        state.config.active_profile = pid;
        renderSettings();
        ipc("apply_profile", { id: pid });
      };
      document.getElementById("pe-bright").oninput = (e) => {
        const v = Number(e.target.value);
        syncSliderFill(e.target);
        document.getElementById("pe-bright-val").textContent = `${v}%`;
        const prof = (state.config.profiles || []).find((p) => p.id === state.config.active_profile);
        if (prof) prof.brightness = v;
        ipc("set_brightness", { monitor_id: "all", value: v });
      };
      document.getElementById("pe-bright").onchange = (e) => {
        const v = Number(e.target.value);
        patchActiveProfile({ brightness: v });
      };
      document.getElementById("pe-vib").oninput = (e) => {
        const v = Number(e.target.value);
        syncSliderFill(e.target);
        document.getElementById("pe-vib-val").textContent = `${v}%`;
        const prof = (state.config.profiles || []).find((p) => p.id === state.config.active_profile);
        if (prof) prof.vibrance = v;
        ipc("set_vibrance", { level: v });
      };
      document.getElementById("pe-vib").onchange = (e) => {
        const v = Number(e.target.value);
        patchActiveProfile({ vibrance: v });
      };
      document.getElementById("pe-sharp").onchange = (e) => {
        const val = e.target.value === "" ? null : Number(e.target.value);
        patchActiveProfile({ sharpness: val });
        if (val !== null) ipc("set_sharpness", { monitor_id: "all", value: val });
      };
      document.getElementById("pe-color").onchange = (e) => {
        const val = e.target.value === "" ? null : Number(e.target.value);
        patchActiveProfile({ color_preset: val });
        if (val !== null) ipc("set_color_preset", { monitor_id: "all", preset: val });
      };
      document.getElementById("pe-hdr").onchange = (e) => {
        const val = e.target.value === "" ? null : e.target.value === "true";
        patchActiveProfile({ hdr: val });
        if (val !== null) ipc("set_hdr", { enabled: val });
        renderSettings();
      };
      document.getElementById("pe-nl-toggle").onclick = () => {
        const prof = (state.config.profiles || []).find((p) => p.id === state.config.active_profile);
        if (!prof) return;
        const next = !prof.night_light;
        patchActiveProfile({ night_light: next });
        ipc("set_night_light", { enabled: next });
        renderSettings();
      };
      document.getElementById("pe-dim-toggle").onclick = () => {
        const prof = (state.config.profiles || []).find((p) => p.id === state.config.active_profile);
        if (!prof) return;
        const next = !prof.oled_dim;
        patchActiveProfile({ oled_dim: next });
        ipc("set_oled_dim", { enabled: next, level: state.config.oled_dim_level || 30 });
        renderSettings();
      };
      document.getElementById("pe-dpi").onchange = (e) => {
        const val = e.target.value === "" ? null : Number(e.target.value);
        patchActiveProfile({ mouse_dpi: val });
        if (val !== null) ipc("set_dpi", { dpi_x: val, dpi_y: val });
      };
      document.getElementById("pe-hz").onchange = (e) => {
        const val = e.target.value === "" ? null : Number(e.target.value);
        patchActiveProfile({ mouse_polling_hz: val });
        if (val !== null) ipc("set_polling_rate", { hz: val });
      };
      document.getElementById("pe-audio").onchange = (e) => {
        patchActiveProfile({ audio_mode: e.target.value });
        if (e.target.value === "stereo_safe") ipc("set_mute", { is_input: true, muted: true });
        else if (e.target.value === "comms_live") ipc("set_mute", { is_input: true, muted: false });
      };
      document.getElementById("pe-power").onchange = (e) => {
        const guid = e.target.value || null;
        patchActiveProfile({ power_plan_guid: guid });
        if (guid) ipc("set_power_plan", { guid });
      };
      ["btn-reset-defaults", "btn-display-reset", "btn-general-reset"].forEach((id) => {
        const b = document.getElementById(id);
        if (b) b.onclick = () => ipc("reset_defaults");
      });

      // Display
      document.getElementById("set-monitors-list").addEventListener("input", (e) => {
        const t = e.target;
        if (t.classList.contains("mon-bright")) {
          const v = Number(t.value);
          syncSliderFill(t);
          t.nextElementSibling.textContent = `${v}%`;
          ipc("set_brightness", { monitor_id: t.dataset.id, value: v });
        } else if (t.classList.contains("mon-contrast")) {
          const v = Number(t.value);
          syncSliderFill(t);
          t.nextElementSibling.textContent = `${v}%`;
          ipc("set_contrast", { monitor_id: t.dataset.id, value: v });
        } else if (t.classList.contains("mon-sharp")) {
          const v = Number(t.value);
          syncSliderFill(t);
          t.nextElementSibling.textContent = `${v}`;
          ipc("set_sharpness", { monitor_id: t.dataset.id, value: v });
        }
      });
      document.getElementById("set-monitors-list").addEventListener("click", (e) => {
        const btn = e.target.closest(".mon-color-seg button[data-cp]");
        if (!btn) return;
        const seg = btn.closest(".mon-color-seg");
        const cp = Number(btn.dataset.cp);
        seg.querySelectorAll("button").forEach((b) => b.classList.toggle("active", b === btn));
        ipc("set_color_preset", { monitor_id: seg.dataset.id, preset: cp });
      });
      document.getElementById("set-hdr-toggle").onclick = () => {
        const next = !state.hdr.enabled;
        state.hdr.enabled = next;
        renderSettings();
        ipc("set_hdr", { enabled: next });
      };
      const vibSl = document.getElementById("set-vib-slider");
      vibSl.oninput = (e) => {
        const v = Number(e.target.value);
        syncSliderFill(vibSl);
        document.getElementById("set-vib-val").textContent = `${v}%`;
        ipc("set_vibrance", { level: v });
      };
      document.getElementById("set-vib-presets").onclick = (e) => {
        const btn = e.target.closest("[data-vib]");
        if (!btn) return;
        const v = Number(btn.dataset.vib);
        vibSl.value = v;
        syncSliderFill(vibSl);
        document.getElementById("set-vib-val").textContent = `${v}%`;
        document.querySelectorAll("#set-vib-presets .chip").forEach((c) => c.classList.toggle("active", c === btn));
        ipc("set_vibrance", { level: v });
      };
      document.getElementById("set-power-plan").onchange = (e) => {
        ipc("set_power_plan", { guid: e.target.value });
      };
      document.getElementById("set-screen-timeout").onchange = (e) => {
        ipc("set_screen_timeout", { seconds: Number(e.target.value) });
      };
      document.getElementById("btn-sleep-monitor").onclick = () => ipc("sleep_monitors");
      document.getElementById("btn-open-power").onclick = () => ipc("open_uri", { uri: "ms-settings:powersleep" });
      document.getElementById("set-nl-toggle").onclick = () => {
        const next = !state.night_light.enabled;
        state.night_light.enabled = next;
        renderSettings();
        ipc("set_night_light", { enabled: next });
      };
      let nlTimer = null;
      document.getElementById("set-nl-slider").oninput = (e) => {
        const v = Number(e.target.value);
        syncSliderFill(e.target);
        document.getElementById("set-nl-val").textContent = `${v}%`;
        clearTimeout(nlTimer);
        nlTimer = setTimeout(() => ipc("set_night_light", { strength: v }), 65);
      };
      document.getElementById("set-nl-slider").onchange = (e) => {
        const v = Number(e.target.value);
        clearTimeout(nlTimer);
        ipc("set_night_light", { strength: v });
      };
      document.getElementById("set-oled-toggle").onclick = () => {
        const next = !state.config.oled_dim_enabled;
        state.config.oled_dim_enabled = next;
        renderSettings();
        ipc("set_oled_dim", { enabled: next, level: state.config.oled_dim_level });
      };
      document.getElementById("set-oled-slider").oninput = (e) => {
        const lvl = Number(e.target.value);
        document.getElementById("set-oled-val").textContent = `${lvl}%`;
        ipc("set_oled_dim", { enabled: state.config.oled_dim_enabled, level: lvl });
      };
      document.getElementById("set-bright-step").onclick = (e) => {
        const btn = e.target.closest("[data-step]");
        if (!btn) return;
        const step = Number(btn.dataset.step);
        state.config.brightness_step = step;
        renderSettings();
        ipc("update_config", { patch: { brightness_step: step } });
      };
      document.getElementById("set-overlapping-list").onclick = (e) => {
        const btn = e.target.closest("[data-stop-exe]");
        if (!btn) return;
        ipc("stop_overlapping_app", { exe: btn.dataset.stopExe, name: btn.dataset.stopName });
      };

      // Mouse
      document.getElementById("set-mouse-mode").onclick = (e) => {
        const btn = e.target.closest("[data-onboard]");
        if (!btn) return;
        const onboard = btn.dataset.onboard === "true";
        state.mouse.onboard_mode = onboard;
        renderSettings();
        ipc("set_mouse_mode", { onboard });
      };
      document.getElementById("set-mouse-profiles").onclick = (e) => {
        const btn = e.target.closest("[data-slot]");
        if (!btn) return;
        const slot = Number(btn.dataset.slot);
        state.mouse.active_profile = slot;
        renderSettings();
        ipc("set_mouse_profile", { slot });
      };
      document.getElementById("set-dpi-pills").onclick = (e) => {
        const btn = e.target.closest("[data-dpi]");
        if (!btn) return;
        const d = Number(btn.dataset.dpi);
        state.mouse.dpi_x = d;
        state.mouse.dpi_y = d;
        renderSettings();
        ipc("set_dpi", { dpi_x: d, dpi_y: d });
      };
      document.getElementById("btn-apply-dpi").onclick = () => {
        const x = Number(document.getElementById("inp-dpi-x").value) || 800;
        const y = Number(document.getElementById("inp-dpi-y").value) || x;
        ipc("set_dpi", { dpi_x: x, dpi_y: y });
      };
      document.getElementById("set-polling-group").onclick = (e) => {
        const btn = e.target.closest("[data-hz]");
        if (!btn) return;
        const hz = Number(btn.dataset.hz);
        state.mouse.polling_hz = hz;
        renderSettings();
        ipc("set_polling_rate", { hz });
      };
      document.getElementById("set-lod-group").onclick = (e) => {
        const btn = e.target.closest("[data-lod]");
        if (!btn) return;
        const lod = Number(btn.dataset.lod);
        state.mouse.lod = lod;
        renderSettings();
        const x = state?.mouse?.dpi_x || 800;
        const y = state?.mouse?.dpi_y || x;
        ipc("set_dpi", { dpi_x: x, dpi_y: y, lod });
      };
      document.getElementById("set-ptr-speed").oninput = (e) => {
        const v = Number(e.target.value);
        document.getElementById("set-ptr-val").textContent = v;
        ipc("set_pointer_speed", { speed: v });
      };
      document.getElementById("set-ptr-accel").onclick = () => {
        const next = !state.mouse.enhance_pointer_precision;
        state.mouse.enhance_pointer_precision = next;
        renderSettings();
        ipc("set_pointer_accel", { enabled: next });
      };
      document.getElementById("set-companion-btns").onclick = (e) => {
        const btn = e.target.closest("[data-launch-app]");
        if (btn) ipc("open_app", { path: btn.dataset.launchApp });
      };

      // Game Mode (Unified Profile-Driven)
      document.getElementById("btn-gm-edit-profiles").onclick = () => selectTab("profiles");
      document.getElementById("gm-auto-toggle").onclick = () => {
        const next = !state.config.game_mode.auto_detect;
        state.config.game_mode.auto_detect = next;
        renderSettings();
        ipc("update_game_mode", { patch: { auto_detect: next } });
      };
      document.getElementById("gm-restore-toggle").onclick = () => {
        const next = !state.config.game_mode.restore_on_exit;
        state.config.game_mode.restore_on_exit = next;
        renderSettings();
        ipc("update_game_mode", { patch: { restore_on_exit: next } });
      };
      document.getElementById("gm-auto-comp-toggle").onclick = () => {
        const next = !(state.config.game_mode.auto_competitive_fps !== false);
        state.config.game_mode.auto_competitive_fps = next;
        renderSettings();
        ipc("update_game_mode", { patch: { auto_competitive_fps: next } });
      };
      document.getElementById("btn-gm-toggle-now").onclick = () => ipc("toggle_game_mode");
      document.getElementById("gm-default-prof").onchange = (e) => {
        ipc("update_game_mode", { patch: { default_profile: e.target.value } });
      };
      document.getElementById("btn-gm-add-comp").onclick = () => {
        const inp = document.getElementById("gm-comp-input");
        const val = inp.value.trim();
        if (!val) return;
        const list = [...(state.config.game_mode.competitive_exes || [])];
        if (!list.includes(val)) list.push(val);
        inp.value = "";
        ipc("update_game_mode", { patch: { competitive_exes: list } });
      };
      document.getElementById("gm-comp-list").onclick = (e) => {
        const btn = e.target.closest("[data-rm-comp]");
        if (!btn) return;
        const list = (state.config.game_mode.competitive_exes || []).filter((x) => x !== btn.dataset.rmComp);
        ipc("update_game_mode", { patch: { competitive_exes: list } });
      };
      document.getElementById("btn-gm-add-exe").onclick = () => {
        const inp = document.getElementById("gm-custom-input");
        const val = inp.value.trim();
        if (!val) return;
        const list = [...(state.config.game_mode.custom_exes || [])];
        if (!list.includes(val)) list.push(val);
        inp.value = "";
        ipc("update_game_mode", { patch: { custom_exes: list } });
      };
      document.getElementById("gm-custom-list").onclick = (e) => {
        const btn = e.target.closest("[data-rm-exe]");
        if (!btn) return;
        const list = (state.config.game_mode.custom_exes || []).filter((x) => x !== btn.dataset.rmExe);
        ipc("update_game_mode", { patch: { custom_exes: list } });
      };

      // Keybindings
      document.getElementById("set-hotkeys-list").onclick = (e) => {
        const clearBtn = e.target.closest("[data-hk-clear]");
        if (clearBtn) {
          ipc("set_hotkey", { action: clearBtn.dataset.hkClear, combo: "" });
          return;
        }
        const pill = e.target.closest("[data-hk-action]");
        if (pill) {
          recordingAction = recordingAction === pill.dataset.hkAction ? null : pill.dataset.hkAction;
          renderSettings();
        }
      };

      window.addEventListener("keydown", (e) => {
        if (!recordingAction) return;
        e.preventDefault();
        e.stopPropagation();
        if (e.key === "Escape") {
          recordingAction = null;
          renderSettings();
          return;
        }
        if (["Control", "Shift", "Alt", "Meta"].includes(e.key)) return;
        const parts = [];
        if (e.ctrlKey) parts.push("Ctrl");
        if (e.shiftKey) parts.push("Shift");
        if (e.altKey) parts.push("Alt");
        if (e.metaKey) parts.push("Win");
        parts.push(normalizeKey(e));
        const combo = parts.join("+");
        const act = recordingAction;
        recordingAction = null;
        ipc("set_hotkey", { action: act, combo });
      });

      document.getElementById("btn-reset-hotkeys").onclick = () => ipc("reset_hotkeys");

      // Appearance (1-frame instant swap)
      document.getElementById("set-theme-seg").onclick = (e) => {
        const btn = e.target.closest("[data-theme-val]");
        if (!btn) return;
        state.config.theme = btn.dataset.themeVal;
        applyTheme(state.config);
        document.querySelectorAll("#set-theme-seg button").forEach((b) => b.classList.toggle("active", b === btn));
        ipc("update_config", { patch: { theme: btn.dataset.themeVal } });
      };
      document.getElementById("set-contrast-seg").onclick = (e) => {
        const btn = e.target.closest("[data-contrast-val]");
        if (!btn) return;
        state.config.contrast = btn.dataset.contrastVal;
        applyTheme(state.config);
        document.querySelectorAll("#set-contrast-seg button").forEach((b) => b.classList.toggle("active", b === btn));
        ipc("update_config", { patch: { contrast: btn.dataset.contrastVal } });
      };
      document.getElementById("set-accent-swatches").onclick = (e) => {
        const btn = e.target.closest("[data-color]");
        if (!btn) return;
        state.config.accent = btn.dataset.color;
        applyTheme(state.config);
        renderSettings();
        ipc("update_config", { patch: { accent: btn.dataset.color } });
      };
      document.getElementById("inp-accent-hex").onchange = (e) => {
        const v = e.target.value.trim();
        if (/^#[0-9A-Fa-f]{6}$/.test(v)) {
          state.config.accent = v.toUpperCase();
          applyTheme(state.config);
          ipc("update_config", { patch: { accent: v.toUpperCase() } });
        }
      };

      // General
      document.getElementById("set-startup-toggle").onclick = () => {
        const next = !state.startup_enabled;
        state.startup_enabled = next;
        renderSettings();
        ipc("set_startup", { enabled: next });
      };
      document.getElementById("set-osd-toggle").onclick = () => {
        const next = !state.config.show_osd;
        state.config.show_osd = next;
        renderSettings();
        ipc("update_config", { patch: { show_osd: next } });
      };
      document.getElementById("btn-save-key").onclick = () => {
        const key = document.getElementById("inp-gemini-key").value.trim();
        if (state) state.config.gemini_api_key = key;
        ipc("update_config", { patch: { gemini_api_key: key } });
        showToast(key ? "Saved API key locally" : "Cleared API key");
      };
      document.getElementById("btn-open-config").onclick = () => ipc("open_config_folder");
      document.getElementById("btn-quit-app").onclick = () => ipc("quit");
    }
  }

  function normalizeKey(e) {
    if (e.code === "Space") return "Space";
    if (e.code.startsWith("Key")) return e.code.slice(3);
    if (e.code.startsWith("Digit")) return e.code.slice(5);
    if (e.code.startsWith("Arrow")) return e.code.slice(5);
    if (/^F\d+$/.test(e.code)) return e.code;
    return e.key.length === 1 ? e.key.toUpperCase() : e.key;
  }

  window.__DESKDECK_STATE__ = function (s) {
    renderAll(s);
  };
  window.__DESKDECK_TOAST__ = function (msg) {
    showToast(msg);
  };

  bindEvents();
  ipc("init");
})();
