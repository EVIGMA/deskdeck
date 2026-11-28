(function () {
  const MODE = window.__DESKDECK_MODE__ || "flyout";
  const ICONS = window.__DESKDECK_ICONS__ || {};
  let state = null;
  let recordingAction = null;
  let toastTimer = null;
  let lastAppliedTheme = null;

  const HOTKEY_META = [
    { key: "toggle_flyout", title: "Toggle Quick Panel", desc: "Open or hide the taskbar flyout widget" },
    { key: "toggle_game_mode", title: "Toggle Game Mode", desc: "Switch between your Gaming and Desktop hardware profiles" },
    { key: "brightness_up", title: "Brightness Up", desc: "Increase display brightness by step" },
    { key: "brightness_down", title: "Brightness Down", desc: "Decrease display brightness by step" },
    { key: "toggle_oled_dim", title: "Toggle OLED Extra Dim", desc: "Turn late-night black dimming overlay on or off" },
    { key: "toggle_mic_mute", title: "Toggle Microphone Mute", desc: "Mute or unmute active Windows microphone" },
    { key: "cycle_dpi", title: "Cycle Mouse DPI", desc: "Step through your DPI presets" },
    { key: "open_ghub", title: "Open Mouse Companion App", desc: "Launch installed mouse companion software" }
  ];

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

    document.getElementById("fly-mon-name").textContent = mon ? mon.name : "Display";
    const bright = mon ? mon.brightness : 50;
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

    // Audio
    const xm6 = aud.xm6;
    document.getElementById("fly-audio-title").textContent = xm6.detected ? xm6.device_name : "Audio";
    const badge = document.getElementById("fly-xm6-badge");
    badge.className = "badge " + (xm6.device_supports_le_audio ? "ok" : xm6.is_mic_safe_stereo ? "accent" : "warn");
    badge.innerHTML = `<span class="dot"></span>${xm6.device_supports_le_audio ? "LE Audio" : xm6.hands_free_state === "disabled" ? "Stereo" : xm6.detected ? "Classic BT" : "Ready"}`;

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

    const compBtn = document.getElementById("fly-open-companion");
    const primaryApp = mouse.companion_apps && mouse.companion_apps[0];
    if (primaryApp) {
      compBtn.textContent = primaryApp.name.replace("Logitech ", "");
      compBtn.dataset.path = primaryApp.path;
      compBtn.classList.remove("hidden");
    } else {
      compBtn.classList.add("hidden");
    }

    const hidppRow = document.getElementById("fly-mouse-hidpp-row");
    hidppRow.classList.toggle("hidden", !mouse.hidpp_supported);
    if (mouse.hidpp_supported) {
      document.getElementById("fly-mouse-hz").textContent = mouse.polling_hz ? `${mouse.polling_hz} Hz` : "-- Hz";
      document.getElementById("fly-dpi-pills").innerHTML = cfg.dpi_presets
        .map((dpi) => `<button class="chip ${mouse.dpi_x === dpi ? "active" : ""}" data-dpi="${dpi}">${dpi}</button>`)
        .join("");
    }

    document.getElementById("fly-shortcut-hint").textContent = cfg.hotkeys.toggle_flyout || "Unbound";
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
    document.getElementById("nav-meta-audio").textContent = aud.master_muted ? "Muted" : `${aud.master_volume}%`;
    document.getElementById("nav-meta-display").textContent = state.monitors[0] ? `${state.monitors[0].brightness}%` : "--";
    document.getElementById("nav-meta-mouse").textContent =
      mouse.connected && mouse.battery_pct !== null ? `${mouse.battery_pct}%` : mouse.connected ? mouse.brand : "--";

    // Zoom readouts & menu checkmarks
    const zPct = `${Math.round((cfg.ui_zoom || 1.0) * 100)}%`;
    document.getElementById("btn-sidebar-zoom").textContent = zPct;
    document.getElementById("set-zoom-val").textContent = zPct;
    document.getElementById("menu-chk-startup").innerHTML = state.startup_enabled ? renderIconSvg("check") : "";
    document.getElementById("menu-chk-contrast").innerHTML = cfg.contrast === "strong" ? renderIconSvg("check") : "";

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
        .map(
          (m) => `
        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-title">${escapeHtml(m.name)} — Brightness</div>
            <div class="setting-desc">${m.width}×${m.height} · Hardware DDC/CI ${m.ddc_supported ? "Active" : "Unavailable"}</div>
          </div>
          <div class="setting-control" style="width:240px;">
            <input type="range" min="0" max="100" value="${m.brightness}" class="slider mon-bright" data-id="${escapeHtml(m.id)}" />
            <span class="val-num">${m.brightness}%</span>
          </div>
        </div>
        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-title">${escapeHtml(m.name)} — Contrast</div>
            <div class="setting-desc">Hardware VCP 0x12 contrast level</div>
          </div>
          <div class="setting-control" style="width:240px;">
            <input type="range" min="0" max="100" value="${m.contrast}" class="slider mon-contrast" data-id="${escapeHtml(m.id)}" />
            <span class="val-num">${m.contrast}%</span>
          </div>
        </div>`
        )
        .join("");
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

    // --- Game Mode ---
    const gmBadge = document.getElementById("gm-status-badge");
    if (gms.active) {
      gmBadge.className = "badge ok";
      gmBadge.innerHTML = `<span class="dot"></span>Active · ${escapeHtml(gms.detected_game || "Manual")}`;
    } else {
      gmBadge.className = "badge";
      gmBadge.innerHTML = `<span class="dot"></span>${gm.auto_detect ? "Watching" : "Off"}`;
    }
    document.getElementById("gm-auto-toggle").classList.toggle("on", gm.auto_detect);
    document.getElementById("gm-restore-toggle").classList.toggle("on", gm.restore_on_exit);
    document.getElementById("gm-nodim-toggle").classList.toggle("on", gm.disable_oled_dim);
    document.getElementById("btn-gm-toggle-now").textContent = gms.active ? "Exit Game Mode" : "Activate Game Mode";

    document.getElementById("gm-bright-sel").value = gm.brightness !== null && gm.brightness !== undefined ? String(gm.brightness) : "";
    document.getElementById("gm-hz-sel").value = gm.mouse_polling_hz ? String(gm.mouse_polling_hz) : "";
    document.getElementById("gm-dpi-sel").value = gm.mouse_dpi ? String(gm.mouse_dpi) : "";
    document.getElementById("gm-audio-sel").value = gm.audio_mode || "keep";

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
  }

  function escapeHtml(s) {
    return String(s).replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));
  }

  // ===================== OPTIMISTIC INSTANT EVENT WIRING =====================
  function bindEvents() {
    hydrateIcons(document);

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

      const bSlider = document.getElementById("fly-bright-slider");
      bSlider.oninput = (e) => {
        const v = Number(e.target.value);
        document.getElementById("fly-bright-val").textContent = `${v}%`;
        ipc("set_brightness", { monitor_id: "all", value: v });
      };
      bSlider.addEventListener("wheel", (e) => {
        e.preventDefault();
        const delta = e.deltaY < 0 ? 5 : -5;
        const next = Math.max(0, Math.min(100, Number(bSlider.value) + delta));
        bSlider.value = next;
        document.getElementById("fly-bright-val").textContent = `${next}%`;
        ipc("set_brightness", { monitor_id: "all", value: next });
      }, { passive: false });

      document.getElementById("fly-bright-presets").onclick = (e) => {
        const btn = e.target.closest("[data-bright]");
        if (!btn) return;
        const v = Number(btn.dataset.bright);
        bSlider.value = v;
        document.getElementById("fly-bright-val").textContent = `${v}%`;
        document.querySelectorAll("#fly-bright-presets .chip").forEach((c) => c.classList.toggle("active", c === btn));
        ipc("set_brightness", { monitor_id: "all", value: v });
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
      document.getElementById("fly-open-companion").onclick = (e) => {
        const p = e.currentTarget.dataset.path;
        if (p) ipc("open_app", { path: p });
      };

      window.addEventListener("keydown", (e) => {
        if (e.key === "Escape") ipc("hide_flyout");
      });
    } else {
      document.getElementById("settings-root").classList.remove("hidden");

      const dragBar = document.getElementById("titlebar-drag");
      dragBar.addEventListener("mousedown", (e) => { if (e.button === 0) ipc("drag_settings"); });
      dragBar.addEventListener("dblclick", () => ipc("toggle_max_settings"));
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
        if (c === "zoom_in") adjustZoom(0.1);
        else if (c === "zoom_out") adjustZoom(-0.1);
        else if (c === "zoom_reset") adjustZoom(0, 1.0);
        else if (c === "toggle_sidebar") toggleSidebar();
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
          if (document.querySelector(".menu-wrap.open")) { closeMenus(); return; }
          ipc("hide_settings");
          return;
        }
        if (e.ctrlKey && !e.altKey) {
          if (e.key === "=" || e.key === "+") { e.preventDefault(); adjustZoom(0.05); }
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
          } else if (e.key === "1") { e.preventDefault(); selectTab("audio"); }
          else if (e.key === "2") { e.preventDefault(); selectTab("display"); }
          else if (e.key === "3") { e.preventDefault(); selectTab("mouse"); }
          else if (e.key === "4") { e.preventDefault(); selectTab("gamemode"); }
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

      // Display
      document.getElementById("set-monitors-list").addEventListener("input", (e) => {
        const t = e.target;
        if (t.classList.contains("mon-bright")) {
          const v = Number(t.value);
          t.nextElementSibling.textContent = `${v}%`;
          ipc("set_brightness", { monitor_id: t.dataset.id, value: v });
        } else if (t.classList.contains("mon-contrast")) {
          const v = Number(t.value);
          t.nextElementSibling.textContent = `${v}%`;
          ipc("set_contrast", { monitor_id: t.dataset.id, value: v });
        }
      });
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

      // Game Mode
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
      document.getElementById("gm-nodim-toggle").onclick = () => {
        const next = !state.config.game_mode.disable_oled_dim;
        state.config.game_mode.disable_oled_dim = next;
        renderSettings();
        ipc("update_game_mode", { patch: { disable_oled_dim: next } });
      };
      document.getElementById("btn-gm-toggle-now").onclick = () => ipc("toggle_game_mode");
      document.getElementById("gm-bright-sel").onchange = (e) => {
        const val = e.target.value === "" ? null : Number(e.target.value);
        ipc("update_game_mode", { patch: { brightness: val } });
      };
      document.getElementById("gm-hz-sel").onchange = (e) => {
        const val = e.target.value === "" ? null : Number(e.target.value);
        ipc("update_game_mode", { patch: { mouse_polling_hz: val } });
      };
      document.getElementById("gm-dpi-sel").onchange = (e) => {
        const val = e.target.value === "" ? null : Number(e.target.value);
        ipc("update_game_mode", { patch: { mouse_dpi: val } });
      };
      document.getElementById("gm-audio-sel").onchange = (e) => {
        ipc("update_game_mode", { patch: { audio_mode: e.target.value } });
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
