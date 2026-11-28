#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod audio;
mod config;
mod controller;
mod gamemode;
mod hdr;
mod hotkeys;
mod hotplug;
mod monitor;
mod mouse;
mod nightlight;
mod overlay;
mod power;
mod startup;
mod tray;
mod vibrance;

use config::{default_profiles, AppConfig, ProfileConfig};
use gamemode::{DesktopSnapshot, DetectedGame, GameModeStatus};
use global_hotkey::GlobalHotKeyEvent;
use hotkeys::HotkeyController;
use monitor::MonitorController;
use serde::Serialize;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};
use tao::dpi::{LogicalPosition, LogicalSize};
use tao::event::{Event, StartCause, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy};
use tao::platform::windows::{WindowBuilderExtWindows, WindowExtWindows};
use tao::window::{Icon, Window, WindowBuilder};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HWND, RECT};
use windows::Win32::Graphics::Dwm::{
    DwmSetWindowAttribute, DWMWA_BORDER_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE,
    DWMWA_WINDOW_CORNER_PREFERENCE,
};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::System::Threading::{
    CreateEventW, CreateMutexW, OpenEventW, SetEvent, WaitForSingleObject, EVENT_MODIFY_STATE,
    INFINITE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetWindowLongW, GetWindowRect, IsChild, SetForegroundWindow,
    SetWindowLongW, SetWindowPos, ShowWindow, SystemParametersInfoW, GWL_EXSTYLE, GWL_STYLE,
    HWND_TOPMOST, SPI_GETWORKAREA, SWP_FRAMECHANGED, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER,
    SWP_SHOWWINDOW, SW_SHOW, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, WS_EX_TOOLWINDOW,
    WS_THICKFRAME,
};
use wry::http::Response;
use wry::{WebContext, WebView, WebViewBuilder};

const HTML_TEMPLATE: &str = include_str!("../ui/index.html");
const CSS_BUNDLE: &str = include_str!("../ui/style.css");
const ICONS_BUNDLE: &str = include_str!("../ui/icons.js");
const JS_BUNDLE: &str = include_str!("../ui/app.js");
const GOOGLE_SANS_WOFF2: &[u8] = include_bytes!("../ui/assets/GoogleSansFlex.woff2");

#[derive(Debug)]
pub enum UserEvent {
    Ipc(String),
    TrayClick,
    ShowMain,
    MenuAction(String),
    Hotkey(u32),
    DeviceHotplug,
    HwStateUpdated(Option<String>),
    GameModeTick(Option<DetectedGame>),
}

enum HwCommand {
    RefreshAll { refresh_monitors: bool, toast: Option<String> },
    RefreshAudio,
    RefreshMouse,
    SetVolume { is_input: bool, val: u32 },
    SetMute { is_input: bool, muted: bool },
    ToggleMicMute { show_osd: bool },
    SetDefaultAudio { device_id: String },
    SetDpi { dpi_x: u16, dpi_y: u16, lod: Option<u8>, show_osd: bool },
    CycleDpi { presets: Vec<u16>, show_osd: bool },
    SetPollingRate { hz: u16 },
    SetMouseProfile { slot: u8 },
    SetMouseMode { onboard: bool },
    SetPointerSpeed { speed: u32 },
    SetPointerAccel { enabled: bool },
    SetNightLight { enabled: Option<bool>, strength: Option<u8>, show_osd: bool },
    SetHdr { enabled: bool, show_osd: bool },
    SetHdrBrightness { pct: u8 },
    SetVibrance { level: i32 },
    SetPowerPlan { guid: String },
    SetScreenTimeout { seconds: u32 },
    ApplyProfile { profile: ProfileConfig, osd_label: Option<String>, show_osd: bool },
    ResetDisplayDefaults { show_osd: bool },
    StopOverlappingApp { exe: String, name: String },
    RestoreDesktopProfile { snap: DesktopSnapshot, show_osd: bool },
}

#[derive(Clone)]
struct CachedHw {
    monitors: Vec<monitor::MonitorInfo>,
    night_light: nightlight::NightLightState,
    hdr: hdr::HdrState,
    vibrance: vibrance::VibranceState,
    power: power::PowerState,
    controllers: Vec<controller::ControllerInfo>,
    audio: audio::AudioState,
    mouse: mouse::MouseState,
    startup_enabled: bool,
    overlapping_apps: Vec<startup::OverlappingApp>,
}

#[derive(Serialize)]
struct FullState {
    config: AppConfig,
    monitors: Vec<monitor::MonitorInfo>,
    night_light: nightlight::NightLightState,
    hdr: hdr::HdrState,
    vibrance: vibrance::VibranceState,
    power: power::PowerState,
    controllers: Vec<controller::ControllerInfo>,
    audio: audio::AudioState,
    mouse: mouse::MouseState,
    game_mode_status: GameModeStatus,
    hotkey_errors: HashMap<String, String>,
    startup_enabled: bool,
    overlapping_apps: Vec<startup::OverlappingApp>,
    config_path: String,
    maximized: bool,
}

fn build_html(mode: &str) -> String {
    let injected_js = format!(
        "window.__DESKDECK_MODE__ = {:?};\n{}\n{}",
        mode, ICONS_BUNDLE, JS_BUNDLE
    );
    HTML_TEMPLATE
        .replace("/*__INLINE_CSS__*/", CSS_BUNDLE)
        .replace("/*__INLINE_JS__*/", &injected_js)
}

const DWMWA_COLOR_NONE: u32 = 0xFFFFFFFE;

fn set_window_dark_attr(window: &Window, dark: bool) {
    let hwnd = HWND(window.hwnd() as *mut _);
    unsafe {
        let dark_val: i32 = if dark { 1 } else { 0 };
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            &dark_val as *const i32 as *const _,
            4,
        );
        // Use DWMWA_COLOR_NONE so Windows never draws a bright/gray DWM ring around our OLED UI
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_BORDER_COLOR,
            &DWMWA_COLOR_NONE as *const u32 as *const _,
            4,
        );
    }
}

fn set_window_corners(window: &Window, rounded: bool) {
    let hwnd = HWND(window.hwnd() as *mut _);
    unsafe {
        let pref: u32 = if rounded { 2 } else { 1 }; // DWMWCP_ROUND vs DWMWCP_DONOTROUND
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &pref as *const u32 as *const _,
            4,
        );
    }
}

fn style_win11_window(window: &Window, dark: bool, skip_taskbar: bool) {
    set_window_dark_attr(window, dark);
    set_window_corners(window, true);
    let hwnd = HWND(window.hwnd() as *mut _);
    unsafe {
        if skip_taskbar {
            let ex = GetWindowLongW(hwnd, GWL_EXSTYLE);
            SetWindowLongW(hwnd, GWL_EXSTYLE, ex | (WS_EX_TOOLWINDOW.0 as i32));
        }
    }
}

fn get_work_area(window: &Window) -> (f64, f64, f64, f64) {
    let scale = window.scale_factor();
    let mut work = RECT::default();
    unsafe {
        let _ = SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            Some(&mut work as *mut RECT as *mut _),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        );
    }
    (
        work.left as f64 / scale,
        work.top as f64 / scale,
        work.right as f64 / scale,
        work.bottom as f64 / scale,
    )
}

fn position_flyout_bottom_right(window: &Window, logical_w: f64, logical_h: f64) {
    let (_, _, work_right, work_bottom) = get_work_area(window);
    let margin = 14.0;
    let x = (work_right - logical_w - margin).max(8.0);
    let y = (work_bottom - logical_h - margin).max(8.0);
    window.set_outer_position(LogicalPosition::new(x, y));
}

fn center_window_on_work_area(window: &Window, logical_w: f64, logical_h: f64) {
    let (wl, wt, wr, wb) = get_work_area(window);
    let x = wl + ((wr - wl - logical_w) / 2.0).max(0.0);
    let y = wt + ((wb - wt - logical_h) / 2.0).max(0.0);
    window.set_outer_position(LogicalPosition::new(x, y));
}

fn ensure_single_instance() -> bool {
    let mutex_name: Vec<u16> = "Local\\DeskDeckSingleInstanceMutex\0".encode_utf16().collect();
    let wake_name: Vec<u16> = "Local\\DeskDeckWakeEvent\0".encode_utf16().collect();
    unsafe {
        let _ = CreateMutexW(None, false, PCWSTR(mutex_name.as_ptr()));
        if GetLastError() == ERROR_ALREADY_EXISTS {
            if let Ok(ev) = OpenEventW(EVENT_MODIFY_STATE, false, PCWSTR(wake_name.as_ptr())) {
                let _ = SetEvent(ev);
                let _ = CloseHandle(ev);
            }
            return false;
        }
        true
    }
}

fn spawn_wake_listener(proxy: EventLoopProxy<UserEvent>) {
    std::thread::spawn(move || unsafe {
        let wake_name: Vec<u16> = "Local\\DeskDeckWakeEvent\0".encode_utf16().collect();
        if let Ok(ev) = CreateEventW(None, false, false, PCWSTR(wake_name.as_ptr())) {
            loop {
                if WaitForSingleObject(ev, INFINITE).0 == 0 {
                    let _ = proxy.send_event(UserEvent::ShowMain);
                }
            }
        }
    });
}

fn set_window_maximized_exact(window: &Window, maximize: bool, saved: &mut Option<RECT>) {
    let hwnd = HWND(window.hwnd() as *mut _);
    unsafe {
        if maximize {
            let mut cur = RECT::default();
            if GetWindowRect(hwnd, &mut cur).is_ok() {
                *saved = Some(cur);
            }
            let hmon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
            let mut mi = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if GetMonitorInfoW(hmon, &mut mi).as_bool() {
                let r = mi.rcWork;
                let style = GetWindowLongW(hwnd, GWL_STYLE);
                SetWindowLongW(hwnd, GWL_STYLE, style & !(WS_THICKFRAME.0 as i32));
                set_window_corners(window, false);
                let _ = SetWindowPos(
                    hwnd,
                    None,
                    r.left,
                    r.top,
                    r.right - r.left,
                    r.bottom - r.top,
                    SWP_NOZORDER | SWP_FRAMECHANGED | SWP_SHOWWINDOW,
                );
                let _ = DwmSetWindowAttribute(
                    hwnd,
                    DWMWA_BORDER_COLOR,
                    &DWMWA_COLOR_NONE as *const u32 as *const _,
                    4,
                );
            }
        } else {
            let style = GetWindowLongW(hwnd, GWL_STYLE);
            SetWindowLongW(hwnd, GWL_STYLE, style | (WS_THICKFRAME.0 as i32));
            set_window_corners(window, true);
            if let Some(r) = saved.take() {
                let _ = SetWindowPos(
                    hwnd,
                    None,
                    r.left,
                    r.top,
                    r.right - r.left,
                    r.bottom - r.top,
                    SWP_NOZORDER | SWP_FRAMECHANGED | SWP_SHOWWINDOW,
                );
            }
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_BORDER_COLOR,
                &DWMWA_COLOR_NONE as *const u32 as *const _,
                4,
            );
        }
    }
}

fn bring_window_to_front(window: &Window, topmost: bool) {
    let hwnd = HWND(window.hwnd() as *mut _);
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
        if topmost {
            let _ = SetWindowPos(
                hwnd,
                HWND_TOPMOST,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
            );
        }
        let _ = SetForegroundWindow(hwnd);
    }
}

fn is_window_or_child_foreground(window: &Window) -> bool {
    let hwnd = HWND(window.hwnd() as *mut _);
    unsafe {
        let fg = GetForegroundWindow();
        fg == hwnd || IsChild(hwnd, fg).as_bool()
    }
}

fn push_cached_state(
    flyout_wv: &WebView,
    settings_wv: &WebView,
    cfg: &AppConfig,
    cache: &Arc<Mutex<CachedHw>>,
    gm_status: &GameModeStatus,
    hk_errors: &HashMap<String, String>,
    maximized: bool,
) {
    let hw = cache.lock().unwrap().clone();
    let state = FullState {
        config: cfg.clone(),
        monitors: hw.monitors,
        night_light: hw.night_light,
        hdr: hw.hdr,
        vibrance: hw.vibrance,
        power: hw.power,
        controllers: hw.controllers,
        audio: hw.audio,
        mouse: hw.mouse,
        game_mode_status: gm_status.clone(),
        hotkey_errors: hk_errors.clone(),
        startup_enabled: hw.startup_enabled,
        overlapping_apps: hw.overlapping_apps,
        config_path: AppConfig::config_path().display().to_string(),
        maximized,
    };
    if let Ok(json) = serde_json::to_string(&state) {
        let js = format!("window.__DESKDECK_STATE__ && window.__DESKDECK_STATE__({});", json);
        let _ = flyout_wv.evaluate_script(&js);
        let _ = settings_wv.evaluate_script(&js);
    }
}

fn push_toast(settings_wv: &WebView, msg: &str) {
    if let Ok(q) = serde_json::to_string(msg) {
        let _ = settings_wv.evaluate_script(&format!(
            "window.__DESKDECK_TOAST__ && window.__DESKDECK_TOAST__({});",
            q
        ));
    }
}

fn spawn_game_watcher(
    custom_exes: Arc<Mutex<Vec<String>>>,
    comp_exes: Arc<Mutex<Vec<String>>>,
    proxy: EventLoopProxy<UserEvent>,
) {
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_millis(2500));
        let exes = custom_exes.lock().unwrap().clone();
        let comp = comp_exes.lock().unwrap().clone();
        let detected = gamemode::detect_foreground_game(&exes, &comp);
        let _ = proxy.send_event(UserEvent::GameModeTick(detected));
    });
}

fn spawn_hw_worker(
    mon_ctrl: MonitorController,
    cache: Arc<Mutex<CachedHw>>,
    proxy: EventLoopProxy<UserEvent>,
) -> mpsc::Sender<HwCommand> {
    let (tx, rx) = mpsc::channel::<HwCommand>();

    let tx_poll = tx.clone();
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_secs(30));
        let _ = tx_poll.send(HwCommand::RefreshMouse);
    });

    std::thread::spawn(move || {
        while let Ok(cmd) = rx.recv() {
            match cmd {
                HwCommand::RefreshAll { refresh_monitors, toast } => {
                    let monitors = if refresh_monitors {
                        mon_ctrl.refresh()
                    } else {
                        mon_ctrl.get_cached()
                    };
                    let nl = nightlight::get_night_light_state();
                    let hdr_st = hdr::get_hdr_state();
                    let vib = vibrance::get_vibrance_state();
                    let pwr = power::get_power_state();
                    let ctrls = controller::get_controllers();
                    let aud = audio::get_audio_state();
                    let ms = mouse::get_mouse_state();
                    let su = startup::is_startup_enabled();
                    let ov = startup::detect_overlapping_apps();
                    if let Ok(mut g) = cache.lock() {
                        g.monitors = monitors;
                        g.night_light = nl;
                        g.hdr = hdr_st;
                        g.vibrance = vib;
                        g.power = pwr;
                        g.controllers = ctrls;
                        g.audio = aud;
                        g.mouse = ms;
                        g.startup_enabled = su;
                        g.overlapping_apps = ov;
                    }
                    let _ = proxy.send_event(UserEvent::HwStateUpdated(toast));
                }
                HwCommand::RefreshAudio => {
                    let aud = audio::get_audio_state();
                    if let Ok(mut g) = cache.lock() {
                        g.audio = aud;
                    }
                    let _ = proxy.send_event(UserEvent::HwStateUpdated(None));
                }
                HwCommand::RefreshMouse => {
                    let ms = mouse::get_mouse_state();
                    let ctrls = controller::get_controllers();
                    if let Ok(mut g) = cache.lock() {
                        g.mouse = ms;
                        g.controllers = ctrls;
                    }
                    let _ = proxy.send_event(UserEvent::HwStateUpdated(None));
                }
                HwCommand::SetVolume { is_input, val } => {
                    let _ = audio::set_endpoint_volume(is_input, val);
                    if let Ok(mut g) = cache.lock() {
                        if is_input {
                            g.audio.mic_volume = val;
                        } else {
                            g.audio.master_volume = val;
                        }
                    }
                }
                HwCommand::SetMute { is_input, muted } => {
                    let _ = audio::set_endpoint_mute(is_input, muted);
                    let aud = audio::get_audio_state();
                    if let Ok(mut g) = cache.lock() {
                        g.audio = aud;
                    }
                    let _ = proxy.send_event(UserEvent::HwStateUpdated(None));
                }
                HwCommand::ToggleMicMute { show_osd } => {
                    if let Ok(muted) = audio::toggle_mic_mute() {
                        if show_osd {
                            overlay::show_osd(if muted { "Mic  Muted" } else { "Mic  Live" });
                        }
                        let aud = audio::get_audio_state();
                        if let Ok(mut g) = cache.lock() {
                            g.audio = aud;
                        }
                        let _ = proxy.send_event(UserEvent::HwStateUpdated(None));
                    }
                }
                HwCommand::SetDefaultAudio { device_id } => {
                    let _ = audio::set_default_device(&device_id);
                    let aud = audio::get_audio_state();
                    if let Ok(mut g) = cache.lock() {
                        g.audio = aud;
                    }
                    let _ = proxy.send_event(UserEvent::HwStateUpdated(None));
                }
                HwCommand::SetDpi { dpi_x, dpi_y, lod, show_osd } => {
                    let toast = match mouse::set_mouse_dpi(dpi_x, dpi_y, lod) {
                        Ok(_) => {
                            if show_osd {
                                overlay::show_osd(&format!("Mouse  {} DPI", dpi_x));
                            }
                            if let Ok(mut g) = cache.lock() {
                                g.mouse.dpi_x = Some(dpi_x);
                                g.mouse.dpi_y = Some(dpi_y);
                                g.mouse.onboard_mode = Some(false);
                                if let Some(l) = lod {
                                    g.mouse.lod = Some(l);
                                }
                            }
                            Some(format!("Applied {}×{} DPI", dpi_x, dpi_y))
                        }
                        Err(e) => Some(e),
                    };
                    let _ = proxy.send_event(UserEvent::HwStateUpdated(toast));
                }
                HwCommand::CycleDpi { presets, show_osd } => {
                    let cur = cache.lock().unwrap().mouse.dpi_x.unwrap_or(800);
                    let idx = presets
                        .iter()
                        .position(|&d| d == cur)
                        .map(|i| (i + 1) % presets.len())
                        .unwrap_or(0);
                    let next_dpi = presets[idx];
                    if mouse::set_mouse_dpi(next_dpi, next_dpi, None).is_ok() {
                        if show_osd {
                            overlay::show_osd(&format!("Mouse  {} DPI", next_dpi));
                        }
                        if let Ok(mut g) = cache.lock() {
                            g.mouse.dpi_x = Some(next_dpi);
                            g.mouse.dpi_y = Some(next_dpi);
                            g.mouse.onboard_mode = Some(false);
                        }
                        let _ = proxy.send_event(UserEvent::HwStateUpdated(None));
                    }
                }
                HwCommand::SetPollingRate { hz } => {
                    let toast = match mouse::set_polling_rate(hz) {
                        Ok(_) => {
                            if let Ok(mut g) = cache.lock() {
                                g.mouse.polling_hz = Some(hz);
                                g.mouse.onboard_mode = Some(false);
                            }
                            Some(format!("Polling rate set to {} Hz", hz))
                        }
                        Err(e) => Some(e),
                    };
                    let _ = proxy.send_event(UserEvent::HwStateUpdated(toast));
                }
                HwCommand::SetMouseProfile { slot } => {
                    let toast = match mouse::set_onboard_profile(slot) {
                        Ok(_) => {
                            let ms = mouse::get_mouse_state();
                            if let Ok(mut g) = cache.lock() {
                                g.mouse = ms;
                            }
                            Some(format!("Switched to Onboard Profile {}", slot))
                        }
                        Err(e) => Some(e),
                    };
                    let _ = proxy.send_event(UserEvent::HwStateUpdated(toast));
                }
                HwCommand::SetMouseMode { onboard } => {
                    let toast = match mouse::set_onboard_mode(onboard) {
                        Ok(_) => {
                            let ms = mouse::get_mouse_state();
                            if let Ok(mut g) = cache.lock() {
                                g.mouse = ms;
                            }
                            Some(if onboard {
                                "Switched to Onboard Memory Mode".into()
                            } else {
                                "Switched to Host Mode (live control unlocked)".into()
                            })
                        }
                        Err(e) => Some(e),
                    };
                    let _ = proxy.send_event(UserEvent::HwStateUpdated(toast));
                }
                HwCommand::SetNightLight { enabled, strength, show_osd } => {
                    if let Some(en) = enabled {
                        let _ = nightlight::set_night_light_enabled(en);
                        if show_osd {
                            overlay::show_osd(if en { "Night Light  On" } else { "Night Light  Off" });
                        }
                    }
                    if let Some(str_val) = strength {
                        let _ = nightlight::set_night_light_strength(str_val);
                    }
                    let nl = nightlight::get_night_light_state();
                    if let Ok(mut g) = cache.lock() {
                        g.night_light = nl;
                    }
                    let _ = proxy.send_event(UserEvent::HwStateUpdated(None));
                }
                HwCommand::SetHdr { enabled, show_osd } => {
                    let toast = match hdr::set_hdr_enabled(enabled) {
                        Ok((en, changed)) => {
                            if changed {
                                // Let OLED DisplayPort/DDC bus settle after HDR↔SDR handshake
                                std::thread::sleep(Duration::from_millis(850));
                                let monitors = mon_ctrl.refresh();
                                if let Ok(mut g) = cache.lock() {
                                    g.monitors = monitors;
                                }
                            }
                            let st = hdr::get_hdr_state();
                            if let Ok(mut g) = cache.lock() {
                                g.hdr = st;
                            }
                            if show_osd {
                                overlay::show_osd(if en { "HDR  On" } else { "HDR  Off" });
                            }
                            Some(if en { "Windows HDR enabled".into() } else { "Windows HDR disabled (SDR)".into() })
                        }
                        Err(e) => Some(e),
                    };
                    let _ = proxy.send_event(UserEvent::HwStateUpdated(toast));
                }
                HwCommand::SetHdrBrightness { pct } => {
                    if let Ok(applied) = hdr::set_sdr_white_pct(pct) {
                        if let Ok(mut g) = cache.lock() {
                            g.hdr.sdr_white_pct = applied;
                        }
                    } else {
                        // Graceful fallback to DDC/CI if display rejects Windows SDR white level
                        let clamped = mon_ctrl.set_brightness("all", pct as u32);
                        if let Ok(mut g) = cache.lock() {
                            for m in &mut g.monitors {
                                m.brightness = clamped;
                            }
                        }
                    }
                }
                HwCommand::SetVibrance { level } => {
                    let toast = match vibrance::set_vibrance_level(level) {
                        Ok(applied) => {
                            if let Ok(mut g) = cache.lock() {
                                g.vibrance.level = applied;
                            }
                            None
                        }
                        Err(e) => Some(e),
                    };
                    let _ = proxy.send_event(UserEvent::HwStateUpdated(toast));
                }
                HwCommand::SetPowerPlan { guid } => {
                    let toast = match power::set_power_plan(&guid) {
                        Ok(_) => {
                            let pwr = power::get_power_state();
                            let name = pwr.active_name.clone();
                            if let Ok(mut g) = cache.lock() {
                                g.power = pwr;
                            }
                            Some(format!("Windows Power Plan: {}", name))
                        }
                        Err(e) => Some(e),
                    };
                    let _ = proxy.send_event(UserEvent::HwStateUpdated(toast));
                }
                HwCommand::SetScreenTimeout { seconds } => {
                    let toast = match power::set_screen_timeout_sec(seconds) {
                        Ok(_) => {
                            let pwr = power::get_power_state();
                            if let Ok(mut g) = cache.lock() {
                                g.power = pwr;
                            }
                            Some(if seconds == 0 {
                                "Screen sleep set to Never".into()
                            } else {
                                format!("Screen sleep set to {} min", (seconds / 60).max(1))
                            })
                        }
                        Err(e) => Some(e),
                    };
                    let _ = proxy.send_event(UserEvent::HwStateUpdated(toast));
                }
                HwCommand::ApplyProfile { profile, osd_label, show_osd } => {
                    let mut hdr_changed = false;
                    if let Some(hdr_en) = profile.hdr {
                        if let Ok((_, changed)) = hdr::set_hdr_enabled(hdr_en) {
                            hdr_changed = changed;
                        }
                    }
                    if hdr_changed {
                        // Wait for OLED DisplayPort/DDC renegotiation before sending DDC/CI writes
                        std::thread::sleep(Duration::from_millis(850));
                        let monitors = mon_ctrl.refresh();
                        if let Ok(mut g) = cache.lock() {
                            g.monitors = monitors;
                        }
                    }
                    let hdr_now = hdr::get_hdr_state();
                    if let Some(b) = profile.brightness {
                        if hdr_now.enabled {
                            let _ = hdr::set_sdr_white_pct(b.min(100) as u8);
                        } else {
                            let clamped = mon_ctrl.set_brightness("all", b);
                            if let Ok(mut g) = cache.lock() {
                                for m in &mut g.monitors {
                                    m.brightness = clamped;
                                }
                            }
                        }
                    }
                    if !hdr_now.enabled {
                        if let Some(c) = profile.contrast {
                            let clamped = mon_ctrl.set_contrast("all", c);
                            if let Ok(mut g) = cache.lock() {
                                for m in &mut g.monitors {
                                    m.contrast = clamped;
                                }
                            }
                        }
                        if let Some(s) = profile.sharpness {
                            let clamped = mon_ctrl.set_sharpness("all", s);
                            if let Ok(mut g) = cache.lock() {
                                for m in &mut g.monitors {
                                    if m.sharpness.is_some() {
                                        m.sharpness = Some(clamped);
                                    }
                                }
                            }
                        }
                        if let Some(cp) = profile.color_preset {
                            mon_ctrl.set_color_preset("all", cp);
                            if let Ok(mut g) = cache.lock() {
                                for m in &mut g.monitors {
                                    if m.color_preset.is_some() {
                                        m.color_preset = Some(cp);
                                    }
                                }
                            }
                        }
                    }
                    if let Some(vib) = profile.vibrance {
                        if let Ok(applied) = vibrance::set_vibrance_level(vib) {
                            if let Ok(mut g) = cache.lock() {
                                g.vibrance.level = applied;
                            }
                        }
                    }
                    if let Some(nl_en) = profile.night_light {
                        let _ = nightlight::set_night_light_enabled(nl_en);
                    }
                    if let Some(nl_str) = profile.night_light_strength {
                        let _ = nightlight::set_night_light_strength(nl_str);
                    }
                    if let Some(dpi) = profile.mouse_dpi {
                        if mouse::set_mouse_dpi(dpi, dpi, None).is_ok() {
                            if let Ok(mut g) = cache.lock() {
                                g.mouse.dpi_x = Some(dpi);
                                g.mouse.dpi_y = Some(dpi);
                                g.mouse.onboard_mode = Some(false);
                            }
                        }
                    }
                    if let Some(hz) = profile.mouse_polling_hz {
                        if mouse::set_polling_rate(hz).is_ok() {
                            if let Ok(mut g) = cache.lock() {
                                g.mouse.polling_hz = Some(hz);
                                g.mouse.onboard_mode = Some(false);
                            }
                        }
                    }
                    if let Some(accel) = profile.mouse_accel {
                        let _ = mouse::set_enhance_pointer_precision(accel);
                        if let Ok(mut g) = cache.lock() {
                            g.mouse.enhance_pointer_precision = accel;
                        }
                    }
                    match profile.audio_mode.as_str() {
                        "stereo_safe" => {
                            let _ = audio::set_endpoint_mute(true, true);
                        }
                        "comms_live" => {
                            let _ = audio::set_endpoint_mute(true, false);
                        }
                        _ => {}
                    }
                    if let Some(ref guid) = profile.power_plan_guid {
                        if !guid.is_empty() {
                            let _ = power::set_power_plan(guid);
                        }
                    }
                    let nl = nightlight::get_night_light_state();
                    let hdr_st = hdr::get_hdr_state();
                    let aud = audio::get_audio_state();
                    let pwr = power::get_power_state();
                    if let Ok(mut g) = cache.lock() {
                        g.night_light = nl;
                        g.hdr = hdr_st;
                        g.audio = aud;
                        g.power = pwr;
                    }
                    let banner = osd_label.unwrap_or_else(|| format!("Profile · {}", profile.name));
                    if show_osd {
                        overlay::show_osd(&banner);
                    }
                    let _ = proxy.send_event(UserEvent::HwStateUpdated(Some(banner)));
                }
                HwCommand::ResetDisplayDefaults { show_osd } => {
                    if let Ok((_, true)) = hdr::set_hdr_enabled(false) {
                        std::thread::sleep(Duration::from_millis(850));
                        let _ = mon_ctrl.refresh();
                    }
                    let b = mon_ctrl.set_brightness("all", 65);
                    let c = mon_ctrl.set_contrast("all", 50);
                    let s = mon_ctrl.set_sharpness("all", 5);
                    mon_ctrl.set_color_preset("all", 5); // 6500K Normal
                    let _ = vibrance::set_vibrance_level(50);
                    let _ = nightlight::set_night_light_enabled(false);
                    let _ = nightlight::set_night_light_strength(45);
                    let _ = mouse::set_enhance_pointer_precision(false);
                    let nl = nightlight::get_night_light_state();
                    let hdr_st = hdr::get_hdr_state();
                    let vib = vibrance::get_vibrance_state();
                    if let Ok(mut g) = cache.lock() {
                        for m in &mut g.monitors {
                            m.brightness = b;
                            m.contrast = c;
                            if m.sharpness.is_some() {
                                m.sharpness = Some(s);
                            }
                            if m.color_preset.is_some() {
                                m.color_preset = Some(5);
                            }
                        }
                        g.night_light = nl;
                        g.hdr = hdr_st;
                        g.vibrance = vib;
                        g.mouse.enhance_pointer_precision = false;
                    }
                    if show_osd {
                        overlay::show_osd("Reset to Defaults");
                    }
                    let _ = proxy.send_event(UserEvent::HwStateUpdated(Some(
                        "Restored safe display, HDR, color, and profile defaults".into(),
                    )));
                }
                HwCommand::SetPointerSpeed { speed } => {
                    let _ = mouse::set_windows_pointer_speed(speed);
                    if let Ok(mut g) = cache.lock() {
                        g.mouse.pointer_speed = speed;
                    }
                }
                HwCommand::SetPointerAccel { enabled } => {
                    let _ = mouse::set_enhance_pointer_precision(enabled);
                    if let Ok(mut g) = cache.lock() {
                        g.mouse.enhance_pointer_precision = enabled;
                    }
                    let _ = proxy.send_event(UserEvent::HwStateUpdated(None));
                }
                HwCommand::StopOverlappingApp { exe, name } => {
                    let _ = startup::stop_process_by_name(&exe);
                    std::thread::sleep(Duration::from_millis(250));
                    let ov = startup::detect_overlapping_apps();
                    if let Ok(mut g) = cache.lock() {
                        g.overlapping_apps = ov;
                    }
                    let _ = proxy.send_event(UserEvent::HwStateUpdated(Some(format!(
                        "Closed {}",
                        name
                    ))));
                }
                HwCommand::RestoreDesktopProfile { snap, show_osd } => {
                    if let Some(hdr_en) = snap.hdr_enabled {
                        if let Ok((_, true)) = hdr::set_hdr_enabled(hdr_en) {
                            std::thread::sleep(Duration::from_millis(850));
                            let _ = mon_ctrl.refresh();
                        }
                    }
                    if let Some(b) = snap.brightness {
                        let clamped = mon_ctrl.set_brightness("all", b);
                        if let Ok(mut g) = cache.lock() {
                            for m in &mut g.monitors {
                                m.brightness = clamped;
                            }
                        }
                    }
                    if let Some(c) = snap.contrast {
                        let clamped = mon_ctrl.set_contrast("all", c);
                        if let Ok(mut g) = cache.lock() {
                            for m in &mut g.monitors {
                                m.contrast = clamped;
                            }
                        }
                    }
                    if let Some(s) = snap.sharpness {
                        let clamped = mon_ctrl.set_sharpness("all", s);
                        if let Ok(mut g) = cache.lock() {
                            for m in &mut g.monitors {
                                if m.sharpness.is_some() {
                                    m.sharpness = Some(clamped);
                                }
                            }
                        }
                    }
                    if let Some(cp) = snap.color_preset {
                        mon_ctrl.set_color_preset("all", cp);
                    }
                    if let Some(vib) = snap.vibrance {
                        if let Ok(applied) = vibrance::set_vibrance_level(vib) {
                            if let Ok(mut g) = cache.lock() {
                                g.vibrance.level = applied;
                            }
                        }
                    }
                    if let Some(nl_en) = snap.night_light_enabled {
                        let _ = nightlight::set_night_light_enabled(nl_en);
                    }
                    if let Some(dpi) = snap.mouse_dpi {
                        if mouse::set_mouse_dpi(dpi, dpi, None).is_ok() {
                            if let Ok(mut g) = cache.lock() {
                                g.mouse.dpi_x = Some(dpi);
                                g.mouse.dpi_y = Some(dpi);
                            }
                        }
                    }
                    if let Some(hz) = snap.mouse_polling_hz {
                        if mouse::set_polling_rate(hz).is_ok() {
                            if let Ok(mut g) = cache.lock() {
                                g.mouse.polling_hz = Some(hz);
                            }
                        }
                    }
                    if let Some(accel) = snap.mouse_accel {
                        let _ = mouse::set_enhance_pointer_precision(accel);
                        if let Ok(mut g) = cache.lock() {
                            g.mouse.enhance_pointer_precision = accel;
                        }
                    }
                    if let Some(muted) = snap.mic_muted {
                        let _ = audio::set_endpoint_mute(true, muted);
                    }
                    let nl = nightlight::get_night_light_state();
                    let hdr_st = hdr::get_hdr_state();
                    let aud = audio::get_audio_state();
                    if let Ok(mut g) = cache.lock() {
                        g.night_light = nl;
                        g.hdr = hdr_st;
                        g.audio = aud;
                    }
                    if show_osd {
                        overlay::show_osd("Desktop Profile Restored");
                    }
                    let _ = proxy.send_event(UserEvent::HwStateUpdated(Some(
                        "Restored previous profile".into(),
                    )));
                }
            }
        }
    });

    tx
}

fn attach_app_protocol(builder: WebViewBuilder<'_>) -> WebViewBuilder<'_> {
    builder.with_custom_protocol("deskdeck".into(), |_id, req| {
        let path = req.uri().path();
        if path.ends_with("GoogleSansFlex.woff2") {
            return Response::builder()
                .header("Content-Type", "font/woff2")
                .header("Cache-Control", "public, max-age=31536000")
                .body(std::borrow::Cow::Borrowed(GOOGLE_SANS_WOFF2))
                .unwrap();
        }
        let mode = if path.contains("flyout") { "flyout" } else { "settings" };
        let html = build_html(mode).into_bytes();
        Response::builder()
            .header("Content-Type", "text/html; charset=utf-8")
            .body(std::borrow::Cow::Owned(html))
            .unwrap()
    })
}

fn capture_snapshot(cache: &Arc<Mutex<CachedHw>>, cfg: &AppConfig) -> DesktopSnapshot {
    let hw = cache.lock().unwrap();
    let mon = hw.monitors.first();
    DesktopSnapshot {
        previous_profile: cfg.active_profile.clone(),
        brightness: mon.map(|m| m.brightness),
        contrast: mon.map(|m| m.contrast),
        sharpness: mon.and_then(|m| m.sharpness),
        color_preset: mon.and_then(|m| m.color_preset),
        vibrance: if hw.vibrance.supported { Some(hw.vibrance.level) } else { None },
        hdr_enabled: if hw.hdr.supported { Some(hw.hdr.enabled) } else { None },
        night_light_enabled: if hw.night_light.supported { Some(hw.night_light.enabled) } else { None },
        oled_dim_enabled: cfg.oled_dim_enabled,
        mouse_dpi: hw.mouse.dpi_x,
        mouse_polling_hz: hw.mouse.polling_hz,
        mouse_accel: Some(hw.mouse.enhance_pointer_precision),
        mic_muted: if hw.audio.inputs.is_empty() {
            None
        } else {
            Some(hw.audio.mic_muted)
        },
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() >= 3 && args[1] == "--write-ico" {
        let _ = tray::write_ico_file(std::path::Path::new(&args[2]));
        return;
    }

    if !ensure_single_instance() {
        return;
    }

    let start_minimized = args.iter().any(|a| a == "--minimized");

    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let ico_path = dir.join("deskdeck.ico");
            let _ = tray::write_ico_file(&ico_path);
        }
    }

    overlay::init_overlays();
    let mut cfg = AppConfig::load();
    overlay::set_oled_dim(cfg.oled_dim_enabled, cfg.oled_dim_level);

    let mon_ctrl = MonitorController::new();
    let initial_hw = CachedHw {
        monitors: mon_ctrl.get_cached(),
        night_light: nightlight::get_night_light_state(),
        hdr: hdr::get_hdr_state(),
        vibrance: vibrance::get_vibrance_state(),
        power: power::get_power_state(),
        controllers: controller::get_controllers(),
        audio: audio::get_audio_state(),
        mouse: mouse::get_mouse_state(),
        startup_enabled: startup::is_startup_enabled(),
        overlapping_apps: startup::detect_overlapping_apps(),
    };
    let hw_cache = Arc::new(Mutex::new(initial_hw));
    let custom_game_exes = Arc::new(Mutex::new(cfg.game_mode.custom_exes.clone()));
    let comp_game_exes = Arc::new(Mutex::new(cfg.game_mode.competitive_exes.clone()));

    let mut hk_ctrl = HotkeyController::new().ok();
    let mut hk_errors = hk_ctrl
        .as_mut()
        .map(|h| h.sync_from_map(&cfg.hotkeys))
        .unwrap_or_default();

    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let proxy: EventLoopProxy<UserEvent> = event_loop.create_proxy();

    spawn_wake_listener(proxy.clone());
    tray::init_tray(proxy.clone());
    hotplug::init_hotplug(proxy.clone());
    spawn_game_watcher(custom_game_exes.clone(), comp_game_exes.clone(), proxy.clone());
    let hw_tx = spawn_hw_worker(mon_ctrl.clone(), hw_cache.clone(), proxy.clone());

    let p_hk = proxy.clone();
    GlobalHotKeyEvent::set_event_handler(Some(move |ev: GlobalHotKeyEvent| {
        if ev.state == global_hotkey::HotKeyState::Pressed {
            let _ = p_hk.send_event(UserEvent::Hotkey(ev.id));
        }
    }));

    let web_data_dir = AppConfig::config_path()
        .parent()
        .map(|p| p.join("webview"))
        .unwrap_or_else(|| std::path::PathBuf::from("webview"));
    let _ = std::fs::create_dir_all(&web_data_dir);
    let mut web_ctx = WebContext::new(Some(web_data_dir));

    // 1. Compact Tray Flyout Widget
    let app_icon = Icon::from_rgba(tray::generate_icon_rgba(64), 64, 64).ok();
    let flyout_w = 392.0;
    let flyout_h = 422.0;
    let bg_rgba = if cfg.theme == "light" {
        (255, 255, 255, 255)
    } else {
        (7, 7, 8, 255)
    };
    let flyout_win = WindowBuilder::new()
        .with_title("DeskDeck Quick Panel")
        .with_window_icon(app_icon.clone())
        .with_inner_size(LogicalSize::new(flyout_w, flyout_h))
        .with_resizable(false)
        .with_decorations(false)
        .with_undecorated_shadow(false)
        .with_always_on_top(true)
        .with_visible(false)
        .build(&event_loop)
        .expect("Failed to build flyout window");
    style_win11_window(&flyout_win, cfg.theme != "light", true);
    position_flyout_bottom_right(&flyout_win, flyout_w, flyout_h);

    let p_ipc1 = proxy.clone();
    let flyout_wv = attach_app_protocol(WebViewBuilder::with_web_context(&mut web_ctx))
        .with_background_color(bg_rgba)
        .with_url("http://deskdeck.localhost/flyout")
        .with_ipc_handler(move |req| {
            let _ = p_ipc1.send_event(UserEvent::Ipc(req.body().to_string()));
        })
        .build(&flyout_win)
        .expect("Failed to build flyout WebView");

    // 2. Main Window (Frameless Antigravity OLED window with true work-area fullscreen maximize!)
    let main_w = 1120.0;
    let main_h = 700.0;
    let settings_win = WindowBuilder::new()
        .with_title("DeskDeck")
        .with_window_icon(app_icon)
        .with_inner_size(LogicalSize::new(main_w, main_h))
        .with_min_inner_size(LogicalSize::new(820.0, 540.0))
        .with_decorations(false)
        .with_undecorated_shadow(false)
        .with_visible(false)
        .build(&event_loop)
        .expect("Failed to build main window");
    style_win11_window(&settings_win, cfg.theme != "light", false);
    center_window_on_work_area(&settings_win, main_w, main_h);

    let p_ipc2 = proxy.clone();
    let settings_wv = attach_app_protocol(WebViewBuilder::with_web_context(&mut web_ctx))
        .with_background_color(bg_rgba)
        .with_url("http://deskdeck.localhost/settings")
        .with_ipc_handler(move |req| {
            let _ = p_ipc2.send_event(UserEvent::Ipc(req.body().to_string()));
        })
        .build(&settings_win)
        .expect("Failed to build main WebView");
    let _ = settings_wv.zoom(cfg.ui_zoom.clamp(0.8, 1.4));

    let flyout_id = flyout_win.id();
    let settings_id = settings_win.id();
    let mut flyout_visible = false;
    let mut is_maximized = false;
    let mut saved_normal_rect: Option<RECT> = None;
    let mut last_flyout_show = Instant::now() - Duration::from_secs(5);
    let mut last_flyout_blur = Instant::now() - Duration::from_secs(5);

    let mut gm_status = GameModeStatus {
        active: false,
        manual: false,
        detected_game: None,
        active_profile_id: None,
    };
    let mut desktop_snapshot: Option<DesktopSnapshot> = None;
    let mut game_absent_ticks: u8 = 0;

    let show_flyout = move |flyout_win: &Window,
                            flyout_wv: &WebView,
                            settings_wv: &WebView,
                            flyout_visible: &mut bool,
                            last_show: &mut Instant,
                            cfg: &AppConfig,
                            hw_cache: &Arc<Mutex<CachedHw>>,
                            gm_status: &GameModeStatus,
                            hk_errors: &HashMap<String, String>,
                            maximized: bool,
                            hw_tx: &mpsc::Sender<HwCommand>| {
        position_flyout_bottom_right(flyout_win, flyout_w, flyout_h);
        push_cached_state(flyout_wv, settings_wv, cfg, hw_cache, gm_status, hk_errors, maximized);
        flyout_win.set_visible(true);
        bring_window_to_front(flyout_win, true);
        flyout_win.set_focus();
        let _ = flyout_wv.focus();
        *flyout_visible = true;
        *last_show = Instant::now();
        let _ = hw_tx.send(HwCommand::RefreshAudio);
    };

    let show_main = move |flyout_win: &Window,
                          settings_win: &Window,
                          flyout_wv: &WebView,
                          settings_wv: &WebView,
                          flyout_visible: &mut bool,
                          cfg: &AppConfig,
                          hw_cache: &Arc<Mutex<CachedHw>>,
                          gm_status: &GameModeStatus,
                          hk_errors: &HashMap<String, String>,
                          maximized: bool,
                          hw_tx: &mpsc::Sender<HwCommand>| {
        flyout_win.set_visible(false);
        *flyout_visible = false;
        push_cached_state(flyout_wv, settings_wv, cfg, hw_cache, gm_status, hk_errors, maximized);
        settings_win.set_visible(true);
        bring_window_to_front(settings_win, false);
        settings_win.set_focus();
        let _ = settings_wv.focus();
        let _ = hw_tx.send(HwCommand::RefreshAll {
            refresh_monitors: false,
            toast: None,
        });
    };

    let toggle_flyout = move |flyout_win: &Window,
                              flyout_wv: &WebView,
                              settings_wv: &WebView,
                              flyout_visible: &mut bool,
                              last_show: &mut Instant,
                              last_blur: &Instant,
                              cfg: &AppConfig,
                              hw_cache: &Arc<Mutex<CachedHw>>,
                              gm_status: &GameModeStatus,
                              hk_errors: &HashMap<String, String>,
                              maximized: bool,
                              hw_tx: &mpsc::Sender<HwCommand>| {
        if *flyout_visible || last_blur.elapsed() < Duration::from_millis(220) {
            flyout_win.set_visible(false);
            *flyout_visible = false;
        } else {
            show_flyout(
                flyout_win,
                flyout_wv,
                settings_wv,
                flyout_visible,
                last_show,
                cfg,
                hw_cache,
                gm_status,
                hk_errors,
                maximized,
                hw_tx,
            );
        }
    };

    let toggle_game_mode = |enable: bool,
                            manual: bool,
                            label: String,
                            is_competitive: bool,
                            cfg: &mut AppConfig,
                            hw_cache: &Arc<Mutex<CachedHw>>,
                            gm_status: &mut GameModeStatus,
                            snap_slot: &mut Option<DesktopSnapshot>,
                            hw_tx: &mpsc::Sender<HwCommand>| {
        if enable && !gm_status.active {
            *snap_slot = Some(capture_snapshot(hw_cache, cfg));
            let target_id = if is_competitive && cfg.game_mode.auto_competitive_fps {
                "competitive"
            } else {
                cfg.game_mode.default_profile.as_str()
            };
            let prof = cfg
                .profiles
                .iter()
                .find(|p| p.id == target_id)
                .or_else(|| cfg.profiles.iter().find(|p| p.id == "gaming"))
                .or_else(|| cfg.profiles.first())
                .cloned();
            gm_status.active = true;
            gm_status.manual = manual;
            gm_status.detected_game = Some(label.clone());
            if let Some(p) = prof {
                gm_status.active_profile_id = Some(p.id.clone());
                cfg.active_profile = p.id.clone();
                if let Some(dim) = p.oled_dim {
                    cfg.oled_dim_enabled = dim;
                    overlay::set_oled_dim(cfg.oled_dim_enabled, cfg.oled_dim_level);
                }
                let osd = format!("Game Mode · {} ({})", label, p.name);
                let _ = hw_tx.send(HwCommand::ApplyProfile {
                    profile: p,
                    osd_label: Some(osd),
                    show_osd: cfg.show_osd,
                });
            }
        } else if !enable && gm_status.active {
            gm_status.active = false;
            gm_status.manual = false;
            gm_status.detected_game = None;
            gm_status.active_profile_id = None;
            if cfg.game_mode.restore_on_exit {
                if let Some(snap) = snap_slot.take() {
                    cfg.active_profile = snap.previous_profile.clone();
                    cfg.oled_dim_enabled = snap.oled_dim_enabled;
                    overlay::set_oled_dim(snap.oled_dim_enabled, cfg.oled_dim_level);
                    let _ = hw_tx.send(HwCommand::RestoreDesktopProfile {
                        snap,
                        show_osd: cfg.show_osd,
                    });
                }
            }
        }
    };

    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;

        match event {
            Event::NewEvents(StartCause::Init) => {
                if !start_minimized {
                    show_main(
                        &flyout_win,
                        &settings_win,
                        &flyout_wv,
                        &settings_wv,
                        &mut flyout_visible,
                        &cfg,
                        &hw_cache,
                        &gm_status,
                        &hk_errors,
                        is_maximized,
                        &hw_tx,
                    );
                }
            }
            Event::WindowEvent { window_id, event, .. } => match event {
                WindowEvent::CloseRequested => {
                    if window_id == settings_id {
                        settings_win.set_visible(false);
                    } else if window_id == flyout_id {
                        flyout_win.set_visible(false);
                        flyout_visible = false;
                    }
                }
                WindowEvent::Focused(false) if window_id == flyout_id => {
                    if flyout_visible
                        && last_flyout_show.elapsed() > Duration::from_millis(450)
                        && !is_window_or_child_foreground(&flyout_win)
                    {
                        flyout_win.set_visible(false);
                        flyout_visible = false;
                        last_flyout_blur = Instant::now();
                    }
                }
                _ => {}
            },
            Event::UserEvent(UserEvent::GameModeTick(detected)) => {
                if !cfg.game_mode.auto_detect {
                    return;
                }
                match detected {
                    Some(game) => {
                        game_absent_ticks = 0;
                        if !gm_status.active {
                            toggle_game_mode(
                                true,
                                false,
                                game.name,
                                game.is_competitive,
                                &mut cfg,
                                &hw_cache,
                                &mut gm_status,
                                &mut desktop_snapshot,
                                &hw_tx,
                            );
                            push_cached_state(
                                &flyout_wv,
                                &settings_wv,
                                &cfg,
                                &hw_cache,
                                &gm_status,
                                &hk_errors,
                                is_maximized,
                            );
                        }
                    }
                    None => {
                        if gm_status.active && !gm_status.manual {
                            game_absent_ticks = game_absent_ticks.saturating_add(1);
                            if game_absent_ticks >= 2 {
                                game_absent_ticks = 0;
                                toggle_game_mode(
                                    false,
                                    false,
                                    String::new(),
                                    false,
                                    &mut cfg,
                                    &hw_cache,
                                    &mut gm_status,
                                    &mut desktop_snapshot,
                                    &hw_tx,
                                );
                                push_cached_state(
                                    &flyout_wv,
                                    &settings_wv,
                                    &cfg,
                                    &hw_cache,
                                    &gm_status,
                                    &hk_errors,
                                    is_maximized,
                                );
                            }
                        }
                    }
                }
            }
            Event::UserEvent(UserEvent::DeviceHotplug) => {
                let _ = hw_tx.send(HwCommand::RefreshAll {
                    refresh_monitors: true,
                    toast: Some("Device change detected".into()),
                });
            }
            Event::UserEvent(UserEvent::HwStateUpdated(toast)) => {
                push_cached_state(
                    &flyout_wv,
                    &settings_wv,
                    &cfg,
                    &hw_cache,
                    &gm_status,
                    &hk_errors,
                    is_maximized,
                );
                if let Some(msg) = toast {
                    push_toast(&settings_wv, &msg);
                }
            }
            Event::UserEvent(UserEvent::ShowMain) => {
                show_main(
                    &flyout_win,
                    &settings_win,
                    &flyout_wv,
                    &settings_wv,
                    &mut flyout_visible,
                    &cfg,
                    &hw_cache,
                    &gm_status,
                    &hk_errors,
                    is_maximized,
                    &hw_tx,
                );
            }
            Event::UserEvent(UserEvent::TrayClick) => {
                toggle_flyout(
                    &flyout_win,
                    &flyout_wv,
                    &settings_wv,
                    &mut flyout_visible,
                    &mut last_flyout_show,
                    &last_flyout_blur,
                    &cfg,
                    &hw_cache,
                    &gm_status,
                    &hk_errors,
                    is_maximized,
                    &hw_tx,
                );
            }
            Event::UserEvent(UserEvent::MenuAction(id)) => match id.as_str() {
                "open_flyout" => {
                    show_flyout(
                        &flyout_win,
                        &flyout_wv,
                        &settings_wv,
                        &mut flyout_visible,
                        &mut last_flyout_show,
                        &cfg,
                        &hw_cache,
                        &gm_status,
                        &hk_errors,
                        is_maximized,
                        &hw_tx,
                    );
                }
                "open_settings" => {
                    show_main(
                        &flyout_win,
                        &settings_win,
                        &flyout_wv,
                        &settings_wv,
                        &mut flyout_visible,
                        &cfg,
                        &hw_cache,
                        &gm_status,
                        &hk_errors,
                        is_maximized,
                        &hw_tx,
                    );
                }
                "toggle_dim" => {
                    cfg.oled_dim_enabled = !cfg.oled_dim_enabled;
                    let _ = cfg.save();
                    overlay::set_oled_dim(cfg.oled_dim_enabled, cfg.oled_dim_level);
                    if cfg.show_osd {
                        overlay::show_osd(if cfg.oled_dim_enabled {
                            "OLED Dim  On"
                        } else {
                            "OLED Dim  Off"
                        });
                    }
                    push_cached_state(&flyout_wv, &settings_wv, &cfg, &hw_cache, &gm_status, &hk_errors, is_maximized);
                }
                "toggle_mic" => {
                    let _ = hw_tx.send(HwCommand::ToggleMicMute {
                        show_osd: cfg.show_osd,
                    });
                }
                "open_ghub" => {
                    if let Some(exe) = startup::find_ghub_exe() {
                        let _ = startup::shell_open(&exe);
                    }
                }
                "quit" => {
                    overlay::set_oled_dim(false, 0);
                    tray::remove_tray();
                    *control_flow = ControlFlow::Exit;
                }
                _ => {}
            },
            Event::UserEvent(UserEvent::Hotkey(hk_id)) => {
                let action = hk_ctrl
                    .as_ref()
                    .and_then(|h| h.action_for_id(hk_id))
                    .map(|s| s.to_string());
                if let Some(act) = action {
                    match act.as_str() {
                        "toggle_flyout" => {
                            toggle_flyout(
                                &flyout_win,
                                &flyout_wv,
                                &settings_wv,
                                &mut flyout_visible,
                                &mut last_flyout_show,
                                &last_flyout_blur,
                                &cfg,
                                &hw_cache,
                                &gm_status,
                                &hk_errors,
                                is_maximized,
                                &hw_tx,
                            );
                        }
                        "brightness_up" => {
                            let is_hdr = hw_cache.lock().unwrap().hdr.enabled;
                            if is_hdr {
                                let cur = hw_cache.lock().unwrap().hdr.sdr_white_pct as i32;
                                let next = (cur + cfg.brightness_step as i32).clamp(0, 100) as u8;
                                if let Ok(mut g) = hw_cache.lock() {
                                    g.hdr.sdr_white_pct = next;
                                }
                                let _ = hw_tx.send(HwCommand::SetHdrBrightness { pct: next });
                                if cfg.show_osd {
                                    overlay::show_osd(&format!("HDR Brightness  {}%", next));
                                }
                            } else {
                                let val = mon_ctrl.step_brightness_all(cfg.brightness_step as i32);
                                if let Ok(mut g) = hw_cache.lock() {
                                    for m in &mut g.monitors {
                                        m.brightness = val;
                                    }
                                }
                                if cfg.show_osd {
                                    overlay::show_osd(&format!("Brightness  {}%", val));
                                }
                            }
                            push_cached_state(&flyout_wv, &settings_wv, &cfg, &hw_cache, &gm_status, &hk_errors, is_maximized);
                        }
                        "brightness_down" => {
                            let is_hdr = hw_cache.lock().unwrap().hdr.enabled;
                            if is_hdr {
                                let cur = hw_cache.lock().unwrap().hdr.sdr_white_pct as i32;
                                let next = (cur - cfg.brightness_step as i32).clamp(0, 100) as u8;
                                if let Ok(mut g) = hw_cache.lock() {
                                    g.hdr.sdr_white_pct = next;
                                }
                                let _ = hw_tx.send(HwCommand::SetHdrBrightness { pct: next });
                                if cfg.show_osd {
                                    overlay::show_osd(&format!("HDR Brightness  {}%", next));
                                }
                            } else {
                                let val = mon_ctrl.step_brightness_all(-(cfg.brightness_step as i32));
                                if let Ok(mut g) = hw_cache.lock() {
                                    for m in &mut g.monitors {
                                        m.brightness = val;
                                    }
                                }
                                if cfg.show_osd {
                                    overlay::show_osd(&format!("Brightness  {}%", val));
                                }
                            }
                            push_cached_state(&flyout_wv, &settings_wv, &cfg, &hw_cache, &gm_status, &hk_errors, is_maximized);
                        }
                        "toggle_oled_dim" => {
                            cfg.oled_dim_enabled = !cfg.oled_dim_enabled;
                            let _ = cfg.save();
                            overlay::set_oled_dim(cfg.oled_dim_enabled, cfg.oled_dim_level);
                            if cfg.show_osd {
                                overlay::show_osd(if cfg.oled_dim_enabled {
                                    "OLED Dim  On"
                                } else {
                                    "OLED Dim  Off"
                                });
                            }
                            push_cached_state(&flyout_wv, &settings_wv, &cfg, &hw_cache, &gm_status, &hk_errors, is_maximized);
                        }
                        "toggle_hdr" => {
                            let cur = hw_cache.lock().unwrap().hdr.enabled;
                            let _ = hw_tx.send(HwCommand::SetHdr {
                                enabled: !cur,
                                show_osd: cfg.show_osd,
                            });
                        }
                        "toggle_night_light" => {
                            let cur = hw_cache.lock().unwrap().night_light.enabled;
                            let _ = hw_tx.send(HwCommand::SetNightLight {
                                enabled: Some(!cur),
                                strength: None,
                                show_osd: cfg.show_osd,
                            });
                        }
                        "toggle_mic_mute" => {
                            let _ = hw_tx.send(HwCommand::ToggleMicMute {
                                show_osd: cfg.show_osd,
                            });
                        }
                        "cycle_dpi" => {
                            let _ = hw_tx.send(HwCommand::CycleDpi {
                                presets: cfg.dpi_presets.clone(),
                                show_osd: cfg.show_osd,
                            });
                        }
                        "cycle_profile" => {
                            if !cfg.profiles.is_empty() {
                                let idx = cfg
                                    .profiles
                                    .iter()
                                    .position(|p| p.id == cfg.active_profile)
                                    .map(|i| (i + 1) % cfg.profiles.len())
                                    .unwrap_or(0);
                                let prof = cfg.profiles[idx].clone();
                                cfg.active_profile = prof.id.clone();
                                if let Some(dim) = prof.oled_dim {
                                    cfg.oled_dim_enabled = dim;
                                    overlay::set_oled_dim(cfg.oled_dim_enabled, cfg.oled_dim_level);
                                }
                                let _ = cfg.save();
                                let _ = hw_tx.send(HwCommand::ApplyProfile {
                                    profile: prof,
                                    osd_label: None,
                                    show_osd: cfg.show_osd,
                                });
                                push_cached_state(&flyout_wv, &settings_wv, &cfg, &hw_cache, &gm_status, &hk_errors, is_maximized);
                            }
                        }
                        "toggle_game_mode" => {
                            let next = !gm_status.active;
                            toggle_game_mode(
                                next,
                                next,
                                "Manual".into(),
                                false,
                                &mut cfg,
                                &hw_cache,
                                &mut gm_status,
                                &mut desktop_snapshot,
                                &hw_tx,
                            );
                            push_cached_state(&flyout_wv, &settings_wv, &cfg, &hw_cache, &gm_status, &hk_errors, is_maximized);
                        }
                        "open_ghub" => {
                            if let Some(exe) = startup::find_ghub_exe() {
                                let _ = startup::shell_open(&exe);
                            }
                        }
                        _ => {}
                    }
                }
            }
            Event::UserEvent(UserEvent::Ipc(raw)) => {
                if let Ok(v) = serde_json::from_str::<Value>(&raw) {
                    let cmd = v.get("cmd").and_then(|c| c.as_str()).unwrap_or("");
                    match cmd {
                        "init" => {
                            push_cached_state(&flyout_wv, &settings_wv, &cfg, &hw_cache, &gm_status, &hk_errors, is_maximized);
                        }
                        "refresh" => {
                            let _ = hw_tx.send(HwCommand::RefreshAll {
                                refresh_monitors: true,
                                toast: Some("Devices refreshed".into()),
                            });
                        }
                        "hide_flyout" => {
                            flyout_win.set_visible(false);
                            flyout_visible = false;
                        }
                        "hide_settings" => {
                            settings_win.set_visible(false);
                        }
                        "drag_settings" => {
                            if is_maximized {
                                is_maximized = false;
                                set_window_maximized_exact(&settings_win, false, &mut saved_normal_rect);
                                push_cached_state(&flyout_wv, &settings_wv, &cfg, &hw_cache, &gm_status, &hk_errors, is_maximized);
                            }
                            let _ = settings_win.drag_window();
                        }
                        "center_settings" => {
                            if is_maximized {
                                is_maximized = false;
                                set_window_maximized_exact(&settings_win, false, &mut saved_normal_rect);
                            }
                            settings_win.set_inner_size(LogicalSize::new(main_w, main_h));
                            center_window_on_work_area(&settings_win, main_w, main_h);
                            push_cached_state(&flyout_wv, &settings_wv, &cfg, &hw_cache, &gm_status, &hk_errors, is_maximized);
                        }
                        "set_zoom" => {
                            if let Some(z) = v.get("zoom").and_then(|n| n.as_f64()) {
                                let clamped = ((z * 20.0).round() / 20.0).clamp(0.80, 1.40);
                                cfg.ui_zoom = clamped;
                                let _ = cfg.save();
                                let _ = settings_wv.zoom(clamped);
                                push_cached_state(&flyout_wv, &settings_wv, &cfg, &hw_cache, &gm_status, &hk_errors, is_maximized);
                            }
                        }
                        "toggle_max_settings" => {
                            is_maximized = !is_maximized;
                            set_window_maximized_exact(&settings_win, is_maximized, &mut saved_normal_rect);
                            push_cached_state(&flyout_wv, &settings_wv, &cfg, &hw_cache, &gm_status, &hk_errors, is_maximized);
                        }
                        "switch_to_flyout" => {
                            settings_win.set_visible(false);
                            show_flyout(
                                &flyout_win,
                                &flyout_wv,
                                &settings_wv,
                                &mut flyout_visible,
                                &mut last_flyout_show,
                                &cfg,
                                &hw_cache,
                                &gm_status,
                                &hk_errors,
                                is_maximized,
                                &hw_tx,
                            );
                        }
                        "open_settings" => {
                            show_main(
                                &flyout_win,
                                &settings_win,
                                &flyout_wv,
                                &settings_wv,
                                &mut flyout_visible,
                                &cfg,
                                &hw_cache,
                                &gm_status,
                                &hk_errors,
                                is_maximized,
                                &hw_tx,
                            );
                        }
                        "toggle_game_mode" => {
                            let next = !gm_status.active;
                            toggle_game_mode(
                                next,
                                next,
                                "Manual".into(),
                                false,
                                &mut cfg,
                                &hw_cache,
                                &mut gm_status,
                                &mut desktop_snapshot,
                                &hw_tx,
                            );
                            push_cached_state(&flyout_wv, &settings_wv, &cfg, &hw_cache, &gm_status, &hk_errors, is_maximized);
                        }
                        "update_game_mode" => {
                            if let Some(p) = v.get("patch").and_then(|o| o.as_object()) {
                                if let Some(b) = p.get("auto_detect").and_then(|x| x.as_bool()) {
                                    cfg.game_mode.auto_detect = b;
                                }
                                if let Some(b) = p.get("restore_on_exit").and_then(|x| x.as_bool()) {
                                    cfg.game_mode.restore_on_exit = b;
                                }
                                if let Some(s) = p.get("default_profile").and_then(|x| x.as_str()) {
                                    cfg.game_mode.default_profile = s.to_string();
                                }
                                if let Some(b) = p.get("auto_competitive_fps").and_then(|x| x.as_bool()) {
                                    cfg.game_mode.auto_competitive_fps = b;
                                }
                                if let Some(arr) = p.get("competitive_exes").and_then(|x| x.as_array()) {
                                    let list: Vec<String> = arr
                                        .iter()
                                        .filter_map(|i| i.as_str().map(|s| s.trim().to_string()))
                                        .filter(|s| !s.is_empty())
                                        .collect();
                                    cfg.game_mode.competitive_exes = list.clone();
                                    if let Ok(mut g) = comp_game_exes.lock() {
                                        *g = list;
                                    }
                                }
                                if let Some(arr) = p.get("custom_exes").and_then(|x| x.as_array()) {
                                    let list: Vec<String> = arr
                                        .iter()
                                        .filter_map(|i| i.as_str().map(|s| s.trim().to_string()))
                                        .filter(|s| !s.is_empty())
                                        .collect();
                                    cfg.game_mode.custom_exes = list.clone();
                                    if let Ok(mut g) = custom_game_exes.lock() {
                                        *g = list;
                                    }
                                }
                                let _ = cfg.save();
                                push_cached_state(&flyout_wv, &settings_wv, &cfg, &hw_cache, &gm_status, &hk_errors, is_maximized);
                            }
                        }
                        "set_hdr" => {
                            let en = v.get("enabled").and_then(|b| b.as_bool()).unwrap_or(false);
                            let _ = hw_tx.send(HwCommand::SetHdr {
                                enabled: en,
                                show_osd: false,
                            });
                        }
                        "set_brightness" => {
                            let id = v.get("monitor_id").and_then(|s| s.as_str()).unwrap_or("all");
                            let val = v.get("value").and_then(|n| n.as_u64()).unwrap_or(50) as u32;
                            let is_hdr = hw_cache.lock().unwrap().hdr.enabled;
                            if is_hdr {
                                let pct = val.min(100) as u8;
                                if let Ok(mut g) = hw_cache.lock() {
                                    g.hdr.sdr_white_pct = pct;
                                }
                                let _ = hw_tx.send(HwCommand::SetHdrBrightness { pct });
                            } else {
                                let clamped = mon_ctrl.set_brightness(id, val);
                                if let Ok(mut g) = hw_cache.lock() {
                                    for m in &mut g.monitors {
                                        if id == "all" || m.id == id {
                                            m.brightness = clamped;
                                        }
                                    }
                                }
                            }
                        }
                        "set_contrast" => {
                            let id = v.get("monitor_id").and_then(|s| s.as_str()).unwrap_or("all");
                            let val = v.get("value").and_then(|n| n.as_u64()).unwrap_or(50) as u32;
                            let clamped = mon_ctrl.set_contrast(id, val);
                            if let Ok(mut g) = hw_cache.lock() {
                                for m in &mut g.monitors {
                                    if id == "all" || m.id == id {
                                        m.contrast = clamped;
                                    }
                                }
                            }
                        }
                        "set_sharpness" => {
                            let id = v.get("monitor_id").and_then(|s| s.as_str()).unwrap_or("all");
                            let val = v.get("value").and_then(|n| n.as_u64()).unwrap_or(5) as u32;
                            let clamped = mon_ctrl.set_sharpness(id, val);
                            if let Ok(mut g) = hw_cache.lock() {
                                for m in &mut g.monitors {
                                    if id == "all" || m.id == id {
                                        m.sharpness = Some(clamped);
                                    }
                                }
                            }
                        }
                        "set_color_preset" => {
                            let id = v.get("monitor_id").and_then(|s| s.as_str()).unwrap_or("all");
                            let preset = v.get("preset").and_then(|n| n.as_u64()).unwrap_or(5) as u32;
                            mon_ctrl.set_color_preset(id, preset);
                            if let Ok(mut g) = hw_cache.lock() {
                                for m in &mut g.monitors {
                                    if id == "all" || m.id == id {
                                        m.color_preset = Some(preset);
                                    }
                                }
                            }
                            push_cached_state(&flyout_wv, &settings_wv, &cfg, &hw_cache, &gm_status, &hk_errors, is_maximized);
                        }
                        "sleep_monitors" => {
                            mon_ctrl.sleep_monitors();
                            push_toast(&settings_wv, "Putting display into standby...");
                        }
                        "set_vibrance" => {
                            let lvl = v.get("level").and_then(|n| n.as_i64()).unwrap_or(50) as i32;
                            let _ = hw_tx.send(HwCommand::SetVibrance { level: lvl });
                        }
                        "set_power_plan" => {
                            if let Some(guid) = v.get("guid").and_then(|s| s.as_str()) {
                                let _ = hw_tx.send(HwCommand::SetPowerPlan {
                                    guid: guid.to_string(),
                                });
                            }
                        }
                        "set_screen_timeout" => {
                            let secs = v.get("seconds").and_then(|n| n.as_u64()).unwrap_or(180) as u32;
                            let _ = hw_tx.send(HwCommand::SetScreenTimeout { seconds: secs });
                        }
                        "apply_profile" => {
                            if let Some(pid) = v.get("id").and_then(|s| s.as_str()) {
                                if let Some(prof) = cfg.profiles.iter().find(|p| p.id == pid).cloned() {
                                    cfg.active_profile = prof.id.clone();
                                    if let Some(dim) = prof.oled_dim {
                                        cfg.oled_dim_enabled = dim;
                                        overlay::set_oled_dim(cfg.oled_dim_enabled, cfg.oled_dim_level);
                                    }
                                    let _ = cfg.save();
                                    let _ = hw_tx.send(HwCommand::ApplyProfile {
                                        profile: prof,
                                        osd_label: None,
                                        show_osd: cfg.show_osd,
                                    });
                                    push_cached_state(&flyout_wv, &settings_wv, &cfg, &hw_cache, &gm_status, &hk_errors, is_maximized);
                                }
                            }
                        }
                        "update_profile" => {
                            if let (Some(pid), Some(p)) = (
                                v.get("id").and_then(|s| s.as_str()),
                                v.get("patch").and_then(|o| o.as_object()),
                            ) {
                                if let Some(prof) = cfg.profiles.iter_mut().find(|x| x.id == pid) {
                                    if let Some(val) = p.get("brightness") {
                                        prof.brightness = val.as_u64().map(|n| (n as u32).min(100));
                                    }
                                    if let Some(val) = p.get("contrast") {
                                        prof.contrast = val.as_u64().map(|n| (n as u32).min(100));
                                    }
                                    if let Some(val) = p.get("sharpness") {
                                        prof.sharpness = val.as_u64().map(|n| (n as u32).min(10));
                                    }
                                    if let Some(val) = p.get("color_preset") {
                                        prof.color_preset = val.as_u64().map(|n| n as u32);
                                    }
                                    if let Some(val) = p.get("vibrance") {
                                        prof.vibrance = val.as_i64().map(|n| (n as i32).clamp(0, 100));
                                    }
                                    if let Some(val) = p.get("hdr") {
                                        prof.hdr = val.as_bool();
                                    }
                                    if let Some(val) = p.get("night_light") {
                                        prof.night_light = val.as_bool();
                                    }
                                    if let Some(val) = p.get("night_light_strength") {
                                        prof.night_light_strength = val.as_u64().map(|n| (n as u8).min(100));
                                    }
                                    if let Some(val) = p.get("oled_dim") {
                                        prof.oled_dim = val.as_bool();
                                    }
                                    if let Some(val) = p.get("mouse_dpi") {
                                        prof.mouse_dpi = val.as_u64().map(|n| n as u16);
                                    }
                                    if let Some(val) = p.get("mouse_polling_hz") {
                                        prof.mouse_polling_hz = val.as_u64().map(|n| n as u16);
                                    }
                                    if let Some(val) = p.get("mouse_accel") {
                                        prof.mouse_accel = val.as_bool();
                                    }
                                    if let Some(s) = p.get("audio_mode").and_then(|x| x.as_str()) {
                                        prof.audio_mode = s.to_string();
                                    }
                                    if let Some(val) = p.get("power_plan_guid") {
                                        prof.power_plan_guid = val
                                            .as_str()
                                            .filter(|s| !s.is_empty())
                                            .map(|s| s.to_string());
                                    }
                                    let _ = cfg.save();
                                    push_cached_state(&flyout_wv, &settings_wv, &cfg, &hw_cache, &gm_status, &hk_errors, is_maximized);
                                }
                            }
                        }
                        "reset_defaults" => {
                            cfg.profiles = default_profiles();
                            cfg.active_profile = "desktop".into();
                            cfg.oled_dim_enabled = false;
                            cfg.oled_dim_level = 30;
                            let _ = cfg.save();
                            overlay::set_oled_dim(false, cfg.oled_dim_level);
                            let _ = hw_tx.send(HwCommand::ResetDisplayDefaults {
                                show_osd: cfg.show_osd,
                            });
                            push_cached_state(&flyout_wv, &settings_wv, &cfg, &hw_cache, &gm_status, &hk_errors, is_maximized);
                        }
                        "set_oled_dim" => {
                            cfg.oled_dim_enabled = v.get("enabled").and_then(|b| b.as_bool()).unwrap_or(false);
                            if let Some(lvl) = v.get("level").and_then(|n| n.as_u64()) {
                                cfg.oled_dim_level = (lvl as u8).clamp(5, 75);
                            }
                            let _ = cfg.save();
                            overlay::set_oled_dim(cfg.oled_dim_enabled, cfg.oled_dim_level);
                            push_cached_state(&flyout_wv, &settings_wv, &cfg, &hw_cache, &gm_status, &hk_errors, is_maximized);
                        }
                        "set_volume" => {
                            let is_in = v.get("is_input").and_then(|b| b.as_bool()).unwrap_or(false);
                            let val = v.get("value").and_then(|n| n.as_u64()).unwrap_or(50) as u32;
                            let _ = hw_tx.send(HwCommand::SetVolume { is_input: is_in, val });
                        }
                        "set_mute" => {
                            let is_in = v.get("is_input").and_then(|b| b.as_bool()).unwrap_or(false);
                            let muted = v.get("muted").and_then(|b| b.as_bool()).unwrap_or(false);
                            let _ = hw_tx.send(HwCommand::SetMute { is_input: is_in, muted });
                        }
                        "toggle_mic_mute" => {
                            let _ = hw_tx.send(HwCommand::ToggleMicMute { show_osd: false });
                        }
                        "set_default_audio" => {
                            if let Some(id) = v.get("device_id").and_then(|s| s.as_str()) {
                                if !id.is_empty() {
                                    let _ = hw_tx.send(HwCommand::SetDefaultAudio {
                                        device_id: id.to_string(),
                                    });
                                }
                            }
                        }
                        "toggle_hands_free" => {
                            let enable = v.get("enable").and_then(|b| b.as_bool()).unwrap_or(false);
                            match audio::toggle_xm6_hands_free(enable) {
                                Ok(_) => push_toast(&settings_wv, "Requested toggle — click Rescan after UAC"),
                                Err(e) => push_toast(&settings_wv, &e),
                            }
                        }
                        "set_dpi" => {
                            let x = v.get("dpi_x").and_then(|n| n.as_u64()).unwrap_or(800) as u16;
                            let y = v.get("dpi_y").and_then(|n| n.as_u64()).unwrap_or(x as u64) as u16;
                            let lod = v.get("lod").and_then(|n| n.as_u64()).map(|n| n as u8);
                            let _ = hw_tx.send(HwCommand::SetDpi {
                                dpi_x: x,
                                dpi_y: y,
                                lod,
                                show_osd: false,
                            });
                        }
                        "set_polling_rate" => {
                            let hz = v.get("hz").and_then(|n| n.as_u64()).unwrap_or(1000) as u16;
                            let _ = hw_tx.send(HwCommand::SetPollingRate { hz });
                        }
                        "set_mouse_profile" => {
                            let slot = v.get("slot").and_then(|n| n.as_u64()).unwrap_or(1) as u8;
                            let _ = hw_tx.send(HwCommand::SetMouseProfile { slot });
                        }
                        "set_mouse_mode" => {
                            let onboard = v.get("onboard").and_then(|b| b.as_bool()).unwrap_or(false);
                            let _ = hw_tx.send(HwCommand::SetMouseMode { onboard });
                        }
                        "set_night_light" => {
                            let enabled = v.get("enabled").and_then(|b| b.as_bool());
                            let strength = v.get("strength").and_then(|n| n.as_u64()).map(|n| (n as u8).min(100));
                            let _ = hw_tx.send(HwCommand::SetNightLight {
                                enabled,
                                strength,
                                show_osd: false,
                            });
                        }
                        "set_sidebar_width" => {
                            if let Some(w) = v.get("width").and_then(|n| n.as_u64()) {
                                cfg.sidebar_width = (w as u16).clamp(196, 380);
                                let _ = cfg.save();
                            }
                        }
                        "set_pointer_speed" => {
                            let spd = v.get("speed").and_then(|n| n.as_u64()).unwrap_or(10) as u32;
                            let _ = hw_tx.send(HwCommand::SetPointerSpeed { speed: spd });
                        }
                        "set_pointer_accel" => {
                            let en = v.get("enabled").and_then(|b| b.as_bool()).unwrap_or(false);
                            let _ = hw_tx.send(HwCommand::SetPointerAccel { enabled: en });
                        }
                        "open_app" => {
                            if let Some(path) = v.get("path").and_then(|s| s.as_str()) {
                                let _ = startup::shell_open(path);
                            }
                        }
                        "open_uri" => {
                            if let Some(uri) = v.get("uri").and_then(|s| s.as_str()) {
                                let _ = startup::shell_open(uri);
                            }
                        }
                        "stop_overlapping_app" => {
                            if let (Some(exe), Some(name)) = (
                                v.get("exe").and_then(|s| s.as_str()),
                                v.get("name").and_then(|s| s.as_str()),
                            ) {
                                let _ = hw_tx.send(HwCommand::StopOverlappingApp {
                                    exe: exe.to_string(),
                                    name: name.to_string(),
                                });
                            }
                        }
                        "set_hotkey" => {
                            if let (Some(act), Some(combo)) = (
                                v.get("action").and_then(|s| s.as_str()),
                                v.get("combo").and_then(|s| s.as_str()),
                            ) {
                                cfg.hotkeys.insert(act.to_string(), combo.to_string());
                                let _ = cfg.save();
                                if let Some(h) = hk_ctrl.as_mut() {
                                    hk_errors = h.sync_from_map(&cfg.hotkeys);
                                }
                                push_cached_state(&flyout_wv, &settings_wv, &cfg, &hw_cache, &gm_status, &hk_errors, is_maximized);
                            }
                        }
                        "reset_hotkeys" => {
                            cfg.hotkeys = AppConfig::default().hotkeys;
                            let _ = cfg.save();
                            if let Some(h) = hk_ctrl.as_mut() {
                                hk_errors = h.sync_from_map(&cfg.hotkeys);
                            }
                            push_toast(&settings_wv, "Keybindings reset to defaults");
                            push_cached_state(&flyout_wv, &settings_wv, &cfg, &hw_cache, &gm_status, &hk_errors, is_maximized);
                        }
                        "update_config" => {
                            if let Some(patch) = v.get("patch").and_then(|p| p.as_object()) {
                                if let Some(t) = patch.get("theme").and_then(|s| s.as_str()) {
                                    cfg.theme = t.to_string();
                                    let dark = t != "light";
                                    set_window_dark_attr(&flyout_win, dark);
                                    set_window_dark_attr(&settings_win, dark);
                                }
                                if let Some(c) = patch.get("contrast").and_then(|s| s.as_str()) {
                                    cfg.contrast = c.to_string();
                                }
                                if let Some(a) = patch.get("accent").and_then(|s| s.as_str()) {
                                    cfg.accent = a.to_string();
                                }
                                if let Some(s) = patch.get("brightness_step").and_then(|n| n.as_u64()) {
                                    cfg.brightness_step = (s as u8).clamp(1, 25);
                                }
                                if let Some(o) = patch.get("show_osd").and_then(|b| b.as_bool()) {
                                    cfg.show_osd = o;
                                }
                                if let Some(k) = patch.get("gemini_api_key").and_then(|s| s.as_str()) {
                                    cfg.gemini_api_key = k.trim().to_string();
                                }
                                let _ = cfg.save();
                                push_cached_state(&flyout_wv, &settings_wv, &cfg, &hw_cache, &gm_status, &hk_errors, is_maximized);
                            }
                        }
                        "set_startup" => {
                            let en = v.get("enabled").and_then(|b| b.as_bool()).unwrap_or(false);
                            match startup::set_startup_enabled(en) {
                                Ok(_) => {
                                    if let Ok(mut g) = hw_cache.lock() {
                                        g.startup_enabled = en;
                                    }
                                    push_toast(
                                        &settings_wv,
                                        if en { "Enabled startup with Windows" } else { "Disabled startup" },
                                    );
                                }
                                Err(e) => push_toast(&settings_wv, &e),
                            }
                            push_cached_state(&flyout_wv, &settings_wv, &cfg, &hw_cache, &gm_status, &hk_errors, is_maximized);
                        }
                        "open_config_folder" => {
                            if let Some(dir) = AppConfig::config_path().parent() {
                                let _ = std::fs::create_dir_all(dir);
                                let _ = startup::shell_open(&dir.display().to_string());
                            }
                        }
                        "quit" => {
                            overlay::set_oled_dim(false, 0);
                            tray::remove_tray();
                            *control_flow = ControlFlow::Exit;
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    });
}
