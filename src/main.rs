#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod audio;
mod config;
mod hotkeys;
mod monitor;
mod mouse;
mod overlay;
mod startup;
mod tray;

use config::AppConfig;
use global_hotkey::GlobalHotKeyEvent;
use hotkeys::HotkeyController;
use monitor::MonitorController;
use serde::Serialize;
use serde_json::Value;
use std::collections::HashMap;
use std::time::{Duration, Instant};
use tao::dpi::{LogicalPosition, LogicalSize};
use tao::event::{Event, StartCause, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy};
use tao::platform::windows::WindowExtWindows;
use tao::window::{Window, WindowBuilder};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HWND, RECT};
use windows::Win32::Graphics::Dwm::{
    DwmExtendFrameIntoClientArea, DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE,
    DWMWA_WINDOW_CORNER_PREFERENCE,
};
use windows::Win32::System::Threading::{
    CreateEventW, CreateMutexW, OpenEventW, SetEvent, WaitForSingleObject, EVENT_MODIFY_STATE,
    INFINITE,
};
use windows::Win32::UI::Controls::MARGINS;
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetWindowLongW, IsChild, SetForegroundWindow, SetWindowLongW,
    SetWindowPos, ShowWindow, SystemParametersInfoW, GWL_EXSTYLE, HWND_TOPMOST, SPI_GETWORKAREA,
    SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW, SW_SHOW, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
    WS_EX_TOOLWINDOW,
};
use wry::{WebContext, WebView, WebViewBuilder};

const HTML_TEMPLATE: &str = include_str!("../ui/index.html");
const CSS_BUNDLE: &str = include_str!("../ui/style.css");
const JS_BUNDLE: &str = include_str!("../ui/app.js");

#[derive(Debug)]
pub enum UserEvent {
    Ipc(String),
    TrayClick,
    ShowMain,
    MenuAction(String),
    Hotkey(u32),
}

#[derive(Serialize)]
struct FullState {
    config: AppConfig,
    monitors: Vec<monitor::MonitorInfo>,
    audio: audio::AudioState,
    mouse: mouse::MouseState,
    hotkey_errors: HashMap<String, String>,
    startup_enabled: bool,
    twinkle_tray_running: bool,
    config_path: String,
}

fn build_html(mode: &str) -> String {
    let injected_js = format!("window.__DESKDECK_MODE__ = {:?};\n{}", mode, JS_BUNDLE);
    HTML_TEMPLATE
        .replace("/*__INLINE_CSS__*/", CSS_BUNDLE)
        .replace("/*__INLINE_JS__*/", &injected_js)
}

fn style_win11_window(window: &Window, dark: bool, skip_taskbar: bool) {
    let hwnd = HWND(window.hwnd() as *mut _);
    unsafe {
        let dark_val: i32 = if dark { 1 } else { 0 };
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            &dark_val as *const i32 as *const _,
            4,
        );
        let round: u32 = 2; // DWMWCP_ROUND
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &round as *const u32 as *const _,
            4,
        );
        // Subtle native Win11 DWM drop shadow on frameless windows
        let margins = MARGINS {
            cxLeftWidth: 1,
            cxRightWidth: 1,
            cyTopHeight: 1,
            cyBottomHeight: 1,
        };
        let _ = DwmExtendFrameIntoClientArea(hwnd, &margins);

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
    let margin = 12.0;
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

fn push_state(
    flyout_wv: &WebView,
    settings_wv: &WebView,
    cfg: &AppConfig,
    mon_ctrl: &MonitorController,
    hk_errors: &HashMap<String, String>,
    refresh_hw: bool,
) {
    let monitors = if refresh_hw {
        mon_ctrl.refresh()
    } else {
        mon_ctrl.get_cached()
    };
    let state = FullState {
        config: cfg.clone(),
        monitors,
        audio: audio::get_audio_state(),
        mouse: mouse::get_mouse_state(),
        hotkey_errors: hk_errors.clone(),
        startup_enabled: startup::is_startup_enabled(),
        twinkle_tray_running: startup::is_twinkle_tray_running(),
        config_path: AppConfig::config_path().display().to_string(),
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

fn main() {
    // Allow exporting icon file via `--write-ico <path>` for crisp Desktop/Start Menu shortcuts
    let args: Vec<String> = std::env::args().collect();
    if args.len() >= 3 && args[1] == "--write-ico" {
        let _ = tray::write_ico_file(std::path::Path::new(&args[2]));
        return;
    }

    if !ensure_single_instance() {
        return;
    }

    let start_minimized = args.iter().any(|a| a == "--minimized");

    // Ensure icon exists next to executable for shortcuts
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let ico_path = dir.join("deskdeck.ico");
            if !ico_path.exists() {
                let _ = tray::write_ico_file(&ico_path);
            }
        }
    }

    overlay::init_overlays();
    let mut cfg = AppConfig::load();
    overlay::set_oled_dim(cfg.oled_dim_enabled, cfg.oled_dim_level);

    let mon_ctrl = MonitorController::new();
    let mut hk_ctrl = HotkeyController::new().ok();
    let mut hk_errors = hk_ctrl
        .as_mut()
        .map(|h| h.sync_from_map(&cfg.hotkeys))
        .unwrap_or_default();

    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let proxy: EventLoopProxy<UserEvent> = event_loop.create_proxy();
    spawn_wake_listener(proxy.clone());
    tray::init_tray(proxy.clone());

    let p_hk = proxy.clone();
    GlobalHotKeyEvent::set_event_handler(Some(move |ev: GlobalHotKeyEvent| {
        if ev.state == global_hotkey::HotKeyState::Pressed {
            let _ = p_hk.send_event(UserEvent::Hotkey(ev.id));
        }
    }));

    // Store WebView2 user data cleanly in %APPDATA%\DeskDeck\webview
    let web_data_dir = AppConfig::config_path()
        .parent()
        .map(|p| p.join("webview"))
        .unwrap_or_else(|| std::path::PathBuf::from("webview"));
    let _ = std::fs::create_dir_all(&web_data_dir);
    let mut web_ctx = WebContext::new(Some(web_data_dir));

    // 1. Compact Tray Flyout Widget
    let flyout_w = 368.0;
    let flyout_h = 432.0;
    let flyout_win = WindowBuilder::new()
        .with_title("DeskDeck Quick Panel")
        .with_inner_size(LogicalSize::new(flyout_w, flyout_h))
        .with_resizable(false)
        .with_decorations(false)
        .with_always_on_top(true)
        .with_visible(false)
        .build(&event_loop)
        .expect("Failed to build flyout window");
    style_win11_window(&flyout_win, cfg.theme != "light", true);
    position_flyout_bottom_right(&flyout_win, flyout_w, flyout_h);

    let p_ipc1 = proxy.clone();
    let flyout_wv = WebViewBuilder::with_web_context(&mut web_ctx)
        .with_html(build_html("flyout"))
        .with_ipc_handler(move |req| {
            let _ = p_ipc1.send_event(UserEvent::Ipc(req.body().to_string()));
        })
        .build(&flyout_win)
        .expect("Failed to build flyout WebView");

    // 2. Unminimized Main Window (Antigravity-style frameless OLED window)
    let main_w = 900.0;
    let main_h = 620.0;
    let settings_win = WindowBuilder::new()
        .with_title("DeskDeck")
        .with_inner_size(LogicalSize::new(main_w, main_h))
        .with_min_inner_size(LogicalSize::new(720.0, 500.0))
        .with_decorations(false)
        .with_visible(false)
        .build(&event_loop)
        .expect("Failed to build main window");
    style_win11_window(&settings_win, cfg.theme != "light", false);
    center_window_on_work_area(&settings_win, main_w, main_h);

    let p_ipc2 = proxy.clone();
    let settings_wv = WebViewBuilder::with_web_context(&mut web_ctx)
        .with_html(build_html("settings"))
        .with_ipc_handler(move |req| {
            let _ = p_ipc2.send_event(UserEvent::Ipc(req.body().to_string()));
        })
        .build(&settings_win)
        .expect("Failed to build main WebView");

    let flyout_id = flyout_win.id();
    let settings_id = settings_win.id();
    let mut flyout_visible = false;
    let mut last_flyout_show = Instant::now() - Duration::from_secs(5);
    let mut last_flyout_blur = Instant::now() - Duration::from_secs(5);

    let show_flyout = move |flyout_win: &Window,
                            flyout_wv: &WebView,
                            settings_wv: &WebView,
                            flyout_visible: &mut bool,
                            last_show: &mut Instant,
                            cfg: &AppConfig,
                            mon_ctrl: &MonitorController,
                            hk_errors: &HashMap<String, String>| {
        position_flyout_bottom_right(flyout_win, flyout_w, flyout_h);
        push_state(flyout_wv, settings_wv, cfg, mon_ctrl, hk_errors, false);
        flyout_win.set_visible(true);
        bring_window_to_front(flyout_win, true);
        flyout_win.set_focus();
        let _ = flyout_wv.focus();
        *flyout_visible = true;
        *last_show = Instant::now();
    };

    let show_main = move |flyout_win: &Window,
                          settings_win: &Window,
                          flyout_wv: &WebView,
                          settings_wv: &WebView,
                          flyout_visible: &mut bool,
                          cfg: &AppConfig,
                          mon_ctrl: &MonitorController,
                          hk_errors: &HashMap<String, String>| {
        flyout_win.set_visible(false);
        *flyout_visible = false;
        push_state(flyout_wv, settings_wv, cfg, mon_ctrl, hk_errors, true);
        settings_win.set_visible(true);
        bring_window_to_front(settings_win, false);
        settings_win.set_focus();
        let _ = settings_wv.focus();
    };

    let toggle_flyout = move |flyout_win: &Window,
                              flyout_wv: &WebView,
                              settings_wv: &WebView,
                              flyout_visible: &mut bool,
                              last_show: &mut Instant,
                              last_blur: &Instant,
                              cfg: &AppConfig,
                              mon_ctrl: &MonitorController,
                              hk_errors: &HashMap<String, String>| {
        if *flyout_visible || last_blur.elapsed() < Duration::from_millis(250) {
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
                mon_ctrl,
                hk_errors,
            );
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
                        &mon_ctrl,
                        &hk_errors,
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
            Event::UserEvent(UserEvent::ShowMain) => {
                show_main(
                    &flyout_win,
                    &settings_win,
                    &flyout_wv,
                    &settings_wv,
                    &mut flyout_visible,
                    &cfg,
                    &mon_ctrl,
                    &hk_errors,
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
                    &mon_ctrl,
                    &hk_errors,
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
                        &mon_ctrl,
                        &hk_errors,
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
                        &mon_ctrl,
                        &hk_errors,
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
                    push_state(&flyout_wv, &settings_wv, &cfg, &mon_ctrl, &hk_errors, false);
                }
                "toggle_mic" => {
                    if let Ok(muted) = audio::toggle_mic_mute() {
                        if cfg.show_osd {
                            overlay::show_osd(if muted { "Mic  Muted" } else { "Mic  Live" });
                        }
                        push_state(&flyout_wv, &settings_wv, &cfg, &mon_ctrl, &hk_errors, false);
                    }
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
                                &mon_ctrl,
                                &hk_errors,
                            );
                        }
                        "brightness_up" => {
                            let val = mon_ctrl.step_brightness_all(cfg.brightness_step as i32);
                            if cfg.show_osd {
                                overlay::show_osd(&format!("Brightness  {}%", val));
                            }
                            push_state(&flyout_wv, &settings_wv, &cfg, &mon_ctrl, &hk_errors, false);
                        }
                        "brightness_down" => {
                            let val = mon_ctrl.step_brightness_all(-(cfg.brightness_step as i32));
                            if cfg.show_osd {
                                overlay::show_osd(&format!("Brightness  {}%", val));
                            }
                            push_state(&flyout_wv, &settings_wv, &cfg, &mon_ctrl, &hk_errors, false);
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
                            push_state(&flyout_wv, &settings_wv, &cfg, &mon_ctrl, &hk_errors, false);
                        }
                        "toggle_mic_mute" => {
                            if let Ok(muted) = audio::toggle_mic_mute() {
                                if cfg.show_osd {
                                    overlay::show_osd(if muted { "Mic  Muted" } else { "Mic  Live" });
                                }
                                push_state(&flyout_wv, &settings_wv, &cfg, &mon_ctrl, &hk_errors, false);
                            }
                        }
                        "cycle_dpi" => {
                            let ms = mouse::get_mouse_state();
                            let cur = ms.dpi_x.unwrap_or(800);
                            let idx = cfg
                                .dpi_presets
                                .iter()
                                .position(|&d| d == cur)
                                .map(|i| (i + 1) % cfg.dpi_presets.len())
                                .unwrap_or(0);
                            let next_dpi = cfg.dpi_presets[idx];
                            if mouse::set_mouse_dpi(next_dpi, next_dpi, None).is_ok() {
                                if cfg.show_osd {
                                    overlay::show_osd(&format!("Mouse  {} DPI", next_dpi));
                                }
                                push_state(&flyout_wv, &settings_wv, &cfg, &mon_ctrl, &hk_errors, false);
                            }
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
                            push_state(&flyout_wv, &settings_wv, &cfg, &mon_ctrl, &hk_errors, false);
                        }
                        "refresh" => {
                            push_state(&flyout_wv, &settings_wv, &cfg, &mon_ctrl, &hk_errors, true);
                        }
                        "hide_flyout" => {
                            flyout_win.set_visible(false);
                            flyout_visible = false;
                        }
                        "hide_settings" => {
                            settings_win.set_visible(false);
                        }
                        "drag_settings" => {
                            let _ = settings_win.drag_window();
                        }
                        "toggle_max_settings" => {
                            settings_win.set_maximized(!settings_win.is_maximized());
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
                                &mon_ctrl,
                                &hk_errors,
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
                                &mon_ctrl,
                                &hk_errors,
                            );
                        }
                        "set_brightness" => {
                            let id = v.get("monitor_id").and_then(|s| s.as_str()).unwrap_or("all");
                            let val = v.get("value").and_then(|n| n.as_u64()).unwrap_or(50) as u32;
                            mon_ctrl.set_brightness(id, val);
                        }
                        "set_contrast" => {
                            let id = v.get("monitor_id").and_then(|s| s.as_str()).unwrap_or("all");
                            let val = v.get("value").and_then(|n| n.as_u64()).unwrap_or(50) as u32;
                            mon_ctrl.set_contrast(id, val);
                        }
                        "set_oled_dim" => {
                            cfg.oled_dim_enabled = v.get("enabled").and_then(|b| b.as_bool()).unwrap_or(false);
                            if let Some(lvl) = v.get("level").and_then(|n| n.as_u64()) {
                                cfg.oled_dim_level = (lvl as u8).clamp(5, 75);
                            }
                            let _ = cfg.save();
                            overlay::set_oled_dim(cfg.oled_dim_enabled, cfg.oled_dim_level);
                            push_state(&flyout_wv, &settings_wv, &cfg, &mon_ctrl, &hk_errors, false);
                        }
                        "set_volume" => {
                            let is_in = v.get("is_input").and_then(|b| b.as_bool()).unwrap_or(false);
                            let val = v.get("value").and_then(|n| n.as_u64()).unwrap_or(50) as u32;
                            let _ = audio::set_endpoint_volume(is_in, val);
                        }
                        "set_mute" => {
                            let is_in = v.get("is_input").and_then(|b| b.as_bool()).unwrap_or(false);
                            let muted = v.get("muted").and_then(|b| b.as_bool()).unwrap_or(false);
                            let _ = audio::set_endpoint_mute(is_in, muted);
                            push_state(&flyout_wv, &settings_wv, &cfg, &mon_ctrl, &hk_errors, false);
                        }
                        "toggle_mic_mute" => {
                            let _ = audio::toggle_mic_mute();
                            push_state(&flyout_wv, &settings_wv, &cfg, &mon_ctrl, &hk_errors, false);
                        }
                        "set_default_audio" => {
                            if let Some(id) = v.get("device_id").and_then(|s| s.as_str()) {
                                if !id.is_empty() {
                                    let _ = audio::set_default_device(id);
                                    push_state(&flyout_wv, &settings_wv, &cfg, &mon_ctrl, &hk_errors, false);
                                }
                            }
                        }
                        "toggle_hands_free" => {
                            let enable = v.get("enable").and_then(|b| b.as_bool()).unwrap_or(false);
                            match audio::toggle_xm6_hands_free(enable) {
                                Ok(_) => push_toast(&settings_wv, "Requested Windows device toggle — click Refresh after UAC"),
                                Err(e) => push_toast(&settings_wv, &e),
                            }
                        }
                        "set_dpi" => {
                            let x = v.get("dpi_x").and_then(|n| n.as_u64()).unwrap_or(800) as u16;
                            let y = v.get("dpi_y").and_then(|n| n.as_u64()).unwrap_or(x as u64) as u16;
                            let lod = v.get("lod").and_then(|n| n.as_u64()).map(|n| n as u8);
                            match mouse::set_mouse_dpi(x, y, lod) {
                                Ok(_) => {
                                    push_toast(&settings_wv, &format!("Applied {}×{} DPI", x, y));
                                    push_state(&flyout_wv, &settings_wv, &cfg, &mon_ctrl, &hk_errors, false);
                                }
                                Err(e) => push_toast(&settings_wv, &e),
                            }
                        }
                        "set_polling_rate" => {
                            let hz = v.get("hz").and_then(|n| n.as_u64()).unwrap_or(1000) as u16;
                            match mouse::set_polling_rate(hz) {
                                Ok(_) => {
                                    push_toast(&settings_wv, &format!("Polling rate set to {} Hz", hz));
                                    push_state(&flyout_wv, &settings_wv, &cfg, &mon_ctrl, &hk_errors, false);
                                }
                                Err(e) => push_toast(&settings_wv, &e),
                            }
                        }
                        "set_mouse_profile" => {
                            let slot = v.get("slot").and_then(|n| n.as_u64()).unwrap_or(1) as u8;
                            match mouse::set_onboard_profile(slot) {
                                Ok(_) => {
                                    push_toast(&settings_wv, &format!("Switched to Onboard Profile {}", slot));
                                    push_state(&flyout_wv, &settings_wv, &cfg, &mon_ctrl, &hk_errors, false);
                                }
                                Err(e) => push_toast(&settings_wv, &e),
                            }
                        }
                        "set_pointer_speed" => {
                            let spd = v.get("speed").and_then(|n| n.as_u64()).unwrap_or(10) as u32;
                            let _ = mouse::set_windows_pointer_speed(spd);
                        }
                        "set_pointer_accel" => {
                            let en = v.get("enabled").and_then(|b| b.as_bool()).unwrap_or(false);
                            let _ = mouse::set_enhance_pointer_precision(en);
                            push_state(&flyout_wv, &settings_wv, &cfg, &mon_ctrl, &hk_errors, false);
                        }
                        "open_ghub" => {
                            if let Some(exe) = startup::find_ghub_exe() {
                                let _ = startup::shell_open(&exe);
                            } else {
                                push_toast(&settings_wv, "Logitech G HUB not found");
                            }
                        }
                        "open_uri" => {
                            if let Some(uri) = v.get("uri").and_then(|s| s.as_str()) {
                                let _ = startup::shell_open(uri);
                            }
                        }
                        "stop_twinkle_tray" => {
                            let _ = startup::stop_twinkle_tray();
                            push_toast(&settings_wv, "Closed Twinkle Tray");
                            push_state(&flyout_wv, &settings_wv, &cfg, &mon_ctrl, &hk_errors, false);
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
                                push_state(&flyout_wv, &settings_wv, &cfg, &mon_ctrl, &hk_errors, false);
                            }
                        }
                        "reset_hotkeys" => {
                            cfg.hotkeys = AppConfig::default().hotkeys;
                            let _ = cfg.save();
                            if let Some(h) = hk_ctrl.as_mut() {
                                hk_errors = h.sync_from_map(&cfg.hotkeys);
                            }
                            push_toast(&settings_wv, "Keybindings reset to defaults");
                            push_state(&flyout_wv, &settings_wv, &cfg, &mon_ctrl, &hk_errors, false);
                        }
                        "update_config" => {
                            if let Some(patch) = v.get("patch").and_then(|p| p.as_object()) {
                                if let Some(t) = patch.get("theme").and_then(|s| s.as_str()) {
                                    cfg.theme = t.to_string();
                                    let dark = t != "light";
                                    style_win11_window(&flyout_win, dark, true);
                                    style_win11_window(&settings_win, dark, false);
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
                                let _ = cfg.save();
                                push_state(&flyout_wv, &settings_wv, &cfg, &mon_ctrl, &hk_errors, false);
                            }
                        }
                        "set_startup" => {
                            let en = v.get("enabled").and_then(|b| b.as_bool()).unwrap_or(false);
                            match startup::set_startup_enabled(en) {
                                Ok(_) => push_toast(&settings_wv, if en { "Enabled startup with Windows" } else { "Disabled startup" }),
                                Err(e) => push_toast(&settings_wv, &e),
                            }
                            push_state(&flyout_wv, &settings_wv, &cfg, &mon_ctrl, &hk_errors, false);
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
