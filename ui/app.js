(function () {
  const MODE = window.__DESKDECK_MODE__ || "flyout";
  let state = null;
  let recordingAction = null;
  let toastTimer = null;

  const HOTKEY_META = [
    { key: "toggle_flyout", title: "Toggle Quick Panel", desc: "Open or hide the taskbar flyout widget" },
    { key: "brightness_up", title: "Brightness Up", desc: "Increase OLED display brightness by step" },
    { key: "brightness_down", title: "Brightness Down", desc: "Decrease OLED display brightness by step" },
    { key: "toggle_oled_dim", title: "Toggle OLED Extra Dim", desc: "Turn late-night black dimming overlay on or off" },
    { key: "toggle_mic_mute", title: "Toggle Microphone Mute", desc: "Mute or unmute active Windows microphone" },
    { key: "cycle_dpi", title: "Cycle Mouse DPI", desc: "Step through your Logitech G Pro X2C DPI presets" },
    { key: "open_ghub", title: "Open Logitech G HUB", desc: "Launch or focus Logitech G HUB" }
  ];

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
    toastTimer = setTimeout(() => el.classList.remove("show"), 2000);
  }

  function resolveTheme(pref) {
    if (pref === "system") {
      return window.matchMedia("(prefers-color-scheme: light)").matches ? "light" : "dark";
    }
    return pref === "light" ? "light" : "dark";
  }

  function applyTheme(cfg) {
    const resolved = resolveTheme(cfg.theme);
    document.documentElement.setAttribute("data-theme", resolved);
    document.documentElement.setAttribute("data-contrast", cfg.contrast || "default");
    if (cfg.accent && /^#[0-9A-Fa-f]{6}$/.test(cfg.accent)) {
      document.documentElement.style.setProperty("--accent", cfg.accent);
    }
  }

  function renderAll(newState) {
    state = newState;
    applyTheme(state.config);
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

    document.getElementById("fly-mon-name").textContent = mon ? `${mon.name}` : "Display";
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

    // Audio & XM6
    const xm6 = aud.xm6;
    const badge = document.getElementById("fly-xm6-badge");
    badge.className = "badge " + (xm6.device_supports_le_audio ? "ok" : xm6.is_mic_safe_stereo ? "accent" : "warn");
    badge.innerHTML = `<span class="dot"></span>${xm6.device_supports_le_audio ? "LE Audio" : xm6.hands_free_state === "disabled" ? "Stereo Only" : xm6.detected ? "Classic BT" : "Offline"}`;

    const vSlider = document.getElementById("fly-vol-slider");
    if (document.activeElement !== vSlider) vSlider.value = aud.master_volume;
    document.getElementById("fly-vol-val").textContent = aud.master_muted ? "Muted" : `${aud.master_volume}%`;
    document.getElementById("fly-vol-mute").style.color = aud.master_muted ? "var(--danger)" : "";

    const outSel = document.getElementById("fly-output-select");
    outSel.innerHTML = aud.outputs
      .map((d) => `<option value="${escapeHtml(d.id)}" ${d.is_default ? "selected" : ""}>${escapeHtml(d.name)}</option>`)
      .join("");

    const micBtn = document.getElementById("fly-mic-mute");
    micBtn.classList.toggle("muted", aud.mic_muted);
    micBtn.classList.toggle("live", !aud.mic_muted && aud.inputs.length > 0);
    document.getElementById("fly-mic-label").textContent = aud.mic_muted ? "Muted" : "Live";

    // Mouse
    document.getElementById("fly-mouse-name").textContent = mouse.name || "G PRO X2C";
    const batEl = document.getElementById("fly-mouse-bat");
    if (mouse.connected && mouse.battery_pct !== null) {
      batEl.textContent = `${mouse.battery_pct}%${mouse.charging ? " ⚡" : ""}`;
      batEl.className = "badge " + (mouse.battery_pct > 25 ? "ok" : "warn");
    } else {
      batEl.textContent = mouse.connected ? "Wired" : "Sleep";
      batEl.className = "badge";
    }
    document.getElementById("fly-mouse-hz").textContent = mouse.polling_hz ? `${mouse.polling_hz} Hz` : "-- Hz";

    const dpiHost = document.getElementById("fly-dpi-pills");
    dpiHost.innerHTML = cfg.dpi_presets
      .map((dpi) => `<button class="chip ${mouse.dpi_x === dpi ? "active" : ""}" data-dpi="${dpi}">${dpi}</button>`)
      .join("");

    document.getElementById("fly-shortcut-hint").textContent = cfg.hotkeys.toggle_flyout || "Unbound";
  }

  // ===================== SETTINGS RENDERING =====================
  function renderSettings() {
    const cfg = state.config;
    const aud = state.audio;
    const xm6 = aud.xm6;
    const mouse = state.mouse;

    // --- Audio & XM6 ---
    const modeEl = document.getElementById("set-xm6-mode");
    modeEl.textContent = xm6.mode_label;
    modeEl.className = "badge " + (xm6.device_supports_le_audio ? "ok" : xm6.is_mic_safe_stereo ? "accent" : "warn");

    const pcEl = document.getElementById("set-xm6-pc-ready");
    pcEl.textContent = xm6.pc_le_audio_driver_ready && xm6.windows_le_audio_enabled ? "Ready" : "Check Drivers";
    pcEl.className = "badge " + (xm6.pc_le_audio_driver_ready && xm6.windows_le_audio_enabled ? "ok" : "warn");

    const devEl = document.getElementById("set-xm6-dev-le");
    devEl.textContent = xm6.device_supports_le_audio ? "LE Audio Active" : "Classic Only (Re-pair needed)";
    devEl.className = "badge " + (xm6.device_supports_le_audio ? "ok" : "warn");

    const hfEl = document.getElementById("set-xm6-hf-badge");
    const hfBtn = document.getElementById("btn-toggle-hf");
    if (xm6.hands_free_state === "disabled") {
      hfEl.textContent = "Disabled";
      hfEl.className = "badge accent";
      hfBtn.textContent = "Enable Mic";
      hfBtn.disabled = false;
    } else if (xm6.hands_free_state === "enabled") {
      hfEl.textContent = "Enabled";
      hfEl.className = "badge warn";
      hfBtn.textContent = "Disable Mic";
      hfBtn.disabled = false;
    } else {
      hfEl.textContent = "Not Present";
      hfEl.className = "badge";
      hfBtn.disabled = true;
    }

    document.getElementById("set-output-select").innerHTML = aud.outputs
      .map((d) => `<option value="${escapeHtml(d.id)}" ${d.is_default ? "selected" : ""}>${escapeHtml(d.name)}</option>`)
      .join("");
    document.getElementById("set-input-select").innerHTML = aud.inputs.length
      ? aud.inputs
          .map((d) => `<option value="${escapeHtml(d.id)}" ${d.is_default ? "selected" : ""}>${escapeHtml(d.name)}</option>`)
          .join("")
      : `<option value="">No active microphone</option>`;

    const sv = document.getElementById("set-vol-slider");
    if (document.activeElement !== sv) sv.value = aud.master_volume;
    document.getElementById("set-vol-val").textContent = aud.master_muted ? "Muted" : `${aud.master_volume}%`;
    document.getElementById("set-vol-desc").textContent = aud.default_output_name;

    const sm = document.getElementById("set-mic-mute");
    sm.classList.toggle("muted", aud.mic_muted);
    sm.classList.toggle("live", !aud.mic_muted && aud.inputs.length > 0);
    sm.textContent = aud.mic_muted ? "Muted" : "Live";

    // --- Display & OLED ---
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

    const ttDesc = document.getElementById("twinkle-desc");
    const ttBtn = document.getElementById("btn-stop-twinkle");
    if (state.twinkle_tray_running) {
      ttDesc.textContent = "Currently running (~335 MB RAM). Close it to let DeskDeck handle brightness.";
      ttBtn.classList.remove("hidden");
    } else {
      ttDesc.textContent = "Not running — DeskDeck is handling your OLED brightness.";
      ttBtn.classList.add("hidden");
    }

    // --- Mouse ---
    document.getElementById("set-mouse-name").textContent = mouse.name || "Logitech G PRO X2C";
    document.getElementById("set-mouse-meta").textContent = mouse.connected
      ? `Connected · ${mouse.onboard_mode ? "Onboard Memory Mode" : "G HUB Software Mode"}`
      : "Asleep or disconnected — move mouse and click Refresh";

    const mb = document.getElementById("set-mouse-bat");
    if (mouse.connected && mouse.battery_pct !== null) {
      mb.textContent = `${mouse.battery_pct}%${mouse.charging ? " Charging" : ""}`;
      mb.className = "badge " + (mouse.battery_pct > 25 ? "ok" : "warn");
    } else {
      mb.textContent = mouse.connected ? "Connected" : "Offline";
      mb.className = "badge";
    }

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

    const ps = document.getElementById("set-ptr-speed");
    if (document.activeElement !== ps) ps.value = mouse.pointer_speed;
    document.getElementById("set-ptr-val").textContent = mouse.pointer_speed;
    document.getElementById("set-ptr-accel").classList.toggle("on", mouse.enhance_pointer_precision);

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
            <div class="setting-desc">${err ? `<span style="color:var(--warn)">${escapeHtml(err)}</span>` : item.desc}</div>
          </div>
          <div class="setting-control">
            <button class="hotkey-pill ${isRec ? "recording" : ""} ${!val && !isRec ? "empty" : ""}" data-hk-action="${item.key}">
              ${isRec ? "Press shortcut..." : val || "Click to set"}
            </button>
            ${val ? `<button class="icon-btn" data-hk-clear="${item.key}" title="Clear">×</button>` : ""}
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

  // ===================== EVENT WIRING =====================
  function bindEvents() {
    if (MODE === "flyout") {
      document.getElementById("flyout-root").classList.remove("hidden");

      document.getElementById("btn-flyout-refresh").onclick = () => ipc("refresh");
      document.getElementById("btn-flyout-settings").onclick = () => ipc("open_settings");
      document.getElementById("btn-flyout-theme").onclick = () => {
        const cur = resolveTheme(state?.config?.theme || "dark");
        ipc("update_config", { patch: { theme: cur === "dark" ? "light" : "dark" } });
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
        ipc("set_brightness", { monitor_id: "all", value: v });
      };

      document.getElementById("fly-oled-dim-btn").onclick = () => {
        ipc("set_oled_dim", { enabled: !state.config.oled_dim_enabled, level: state.config.oled_dim_level });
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
        ipc("set_mute", { is_input: false, muted: !state.audio.master_muted });
      };
      document.getElementById("fly-mic-mute").onclick = () => {
        ipc("toggle_mic_mute");
      };
      document.getElementById("fly-output-select").onchange = (e) => {
        ipc("set_default_audio", { device_id: e.target.value });
      };

      document.getElementById("fly-dpi-pills").onclick = (e) => {
        const btn = e.target.closest("[data-dpi]");
        if (!btn) return;
        ipc("set_dpi", { dpi_x: Number(btn.dataset.dpi), dpi_y: Number(btn.dataset.dpi) });
      };
      document.getElementById("fly-open-ghub").onclick = () => ipc("open_ghub");

      // Esc hides flyout cleanly
      window.addEventListener("keydown", (e) => {
        if (e.key === "Escape") ipc("hide_flyout");
      });
    } else {
      document.getElementById("settings-root").classList.remove("hidden");

      // Custom Antigravity-style frameless titlebar drag & window controls
      const dragBar = document.getElementById("titlebar-drag");
      dragBar.addEventListener("mousedown", (e) => {
        if (e.button === 0) ipc("drag_settings");
      });
      dragBar.addEventListener("dblclick", () => ipc("toggle_max_settings"));
      document.getElementById("btn-win-flyout").onclick = () => ipc("switch_to_flyout");
      document.getElementById("btn-win-min").onclick = () => ipc("hide_settings");
      document.getElementById("btn-win-max").onclick = () => ipc("toggle_max_settings");
      document.getElementById("btn-win-close").onclick = () => ipc("hide_settings");

      // Sidebar navigation
      document.querySelectorAll(".nav-item").forEach((btn) => {
        btn.onclick = () => {
          document.querySelectorAll(".nav-item").forEach((n) => n.classList.remove("active"));
          btn.classList.add("active");
          document.querySelectorAll(".tab-page").forEach((p) => p.classList.add("hidden"));
          document.getElementById("tab-" + btn.dataset.tab).classList.remove("hidden");
        };
      });

      document.getElementById("btn-settings-refresh").onclick = () => {
        ipc("refresh");
        showToast("Hardware refreshed");
      };

      // Audio & XM6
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
      document.getElementById("set-mic-mute").onclick = () => ipc("toggle_mic_mute");

      // Display & OLED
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
        ipc("set_oled_dim", { enabled: !state.config.oled_dim_enabled, level: state.config.oled_dim_level });
      };
      document.getElementById("set-oled-slider").oninput = (e) => {
        const lvl = Number(e.target.value);
        document.getElementById("set-oled-val").textContent = `${lvl}%`;
        ipc("set_oled_dim", { enabled: state.config.oled_dim_enabled, level: lvl });
      };
      document.getElementById("set-bright-step").onclick = (e) => {
        const btn = e.target.closest("[data-step]");
        if (!btn) return;
        ipc("update_config", { patch: { brightness_step: Number(btn.dataset.step) } });
      };
      document.getElementById("btn-stop-twinkle").onclick = () => ipc("stop_twinkle_tray");

      // Mouse
      document.getElementById("btn-set-open-ghub").onclick = () => ipc("open_ghub");
      document.getElementById("set-mouse-profiles").onclick = (e) => {
        const btn = e.target.closest("[data-slot]");
        if (!btn) return;
        ipc("set_mouse_profile", { slot: Number(btn.dataset.slot) });
      };
      document.getElementById("set-dpi-pills").onclick = (e) => {
        const btn = e.target.closest("[data-dpi]");
        if (!btn) return;
        const d = Number(btn.dataset.dpi);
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
        ipc("set_polling_rate", { hz: Number(btn.dataset.hz) });
      };
      document.getElementById("set-lod-group").onclick = (e) => {
        const btn = e.target.closest("[data-lod]");
        if (!btn) return;
        const x = state?.mouse?.dpi_x || 800;
        const y = state?.mouse?.dpi_y || x;
        ipc("set_dpi", { dpi_x: x, dpi_y: y, lod: Number(btn.dataset.lod) });
      };
      document.getElementById("set-ptr-speed").oninput = (e) => {
        const v = Number(e.target.value);
        document.getElementById("set-ptr-val").textContent = v;
        ipc("set_pointer_speed", { speed: v });
      };
      document.getElementById("set-ptr-accel").onclick = () => {
        ipc("set_pointer_accel", { enabled: !state.mouse.enhance_pointer_precision });
      };

      // Keybindings Recorder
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

      // Appearance
      document.getElementById("set-theme-seg").onclick = (e) => {
        const btn = e.target.closest("[data-theme-val]");
        if (!btn) return;
        ipc("update_config", { patch: { theme: btn.dataset.themeVal } });
      };
      document.getElementById("set-contrast-seg").onclick = (e) => {
        const btn = e.target.closest("[data-contrast-val]");
        if (!btn) return;
        ipc("update_config", { patch: { contrast: btn.dataset.contrastVal } });
      };
      document.getElementById("set-accent-swatches").onclick = (e) => {
        const btn = e.target.closest("[data-color]");
        if (!btn) return;
        ipc("update_config", { patch: { accent: btn.dataset.color } });
      };
      document.getElementById("inp-accent-hex").onchange = (e) => {
        const v = e.target.value.trim();
        if (/^#[0-9A-Fa-f]{6}$/.test(v)) {
          ipc("update_config", { patch: { accent: v.toUpperCase() } });
        }
      };

      // General
      document.getElementById("set-startup-toggle").onclick = () => {
        ipc("set_startup", { enabled: !state.startup_enabled });
      };
      document.getElementById("set-osd-toggle").onclick = () => {
        ipc("update_config", { patch: { show_osd: !state.config.show_osd } });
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
