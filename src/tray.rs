use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::sync::OnceLock;
use std::thread;
use tao::event_loop::EventLoopProxy;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CreateBitmap, CreateDIBSection, DeleteObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
    DIB_RGB_COLORS, HBITMAP,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIconIndirect, CreatePopupMenu, CreateWindowExW, DefWindowProcW,
    DestroyIcon, DestroyMenu, DispatchMessageW, GetCursorPos, GetMessageW, PostMessageW,
    RegisterClassW, RegisterWindowMessageW, SetForegroundWindow, TrackPopupMenu, TranslateMessage,
    HICON, ICONINFO, MF_SEPARATOR, MF_STRING, MSG, TPM_BOTTOMALIGN, TPM_LEFTALIGN, TPM_RETURNCMD,
    WM_APP, WM_LBUTTONDBLCLK, WM_LBUTTONUP, WM_RBUTTONUP, WNDCLASSW, WS_EX_TOOLWINDOW, WS_POPUP,
};

const WM_TRAY_CALLBACK: u32 = WM_APP + 42;
const WM_TRAY_REMOVE: u32 = WM_APP + 43;
const TRAY_UID: u32 = 1001;

const IDM_FLYOUT: usize = 101;
const IDM_MAIN: usize = 102;
const IDM_DIM: usize = 103;
const IDM_MIC: usize = 104;
const IDM_GHUB: usize = 105;
const IDM_QUIT: usize = 106;

static TRAY_PROXY: OnceLock<EventLoopProxy<crate::UserEvent>> = OnceLock::new();
static TRAY_HWND: OnceLock<isize> = OnceLock::new();
static TASKBAR_CREATED_MSG: OnceLock<u32> = OnceLock::new();
static TRAY_HICON: OnceLock<isize> = OnceLock::new();

fn to_wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

fn sample_icon_pixel(fx: f32, fy: f32) -> (f32, f32, f32, f32) {
    // Minimalist Antigravity-inspired DeskDeck emblem (32x32 virtual grid):
    // Crisp off-white squircle (#F7F8FA -> #E9ECF2) with bold obsidian geometric sliders (#111216)
    let cx = fx - 16.0;
    let cy = fy - 16.0;

    // Smooth superellipse / squircle SDF (radius ~13.8, corner ~7.2)
    let half = 7.4;
    let rad = 6.4;
    let qx = cx.abs() - half;
    let qy = cy.abs() - half;
    let dist = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - rad;

    if dist > 0.45 {
        return (0.0, 0.0, 0.0, 0.0);
    }

    let alpha = ((0.45 - dist) / 0.9).clamp(0.0, 1.0);

    // Subtle soft architectural white gradient
    let t = (fy / 32.0).clamp(0.0, 1.0);
    let mut r = 249.0 - t * 13.0;
    let mut g = 250.0 - t * 12.0;
    let mut b = 252.0 - t * 9.0;

    // Hairline inner rim so icon stays crisp on both dark AND light taskbars
    if dist > -0.95 {
        let rim = ((dist + 0.95) / 0.95).clamp(0.0, 1.0) * 0.45;
        r = r * (1.0 - rim) + 196.0 * rim;
        g = g * (1.0 - rim) + 200.0 * rim;
        b = b * (1.0 - rim) + 210.0 * rim;
    }

    // Minimalist bold obsidian hardware-deck mark:
    // Two balanced precision slider rails with crisp geometric pill knobs
    let capsule_sdf = |x: f32, y: f32, x0: f32, x1: f32, yc: f32, half_h: f32| -> f32 {
        let px = x.clamp(x0, x1);
        (x - px).hypot(y - yc) - half_h
    };

    let rail1 = capsule_sdf(fx, fy, 8.2, 23.8, 12.0, 1.35);
    let rail2 = capsule_sdf(fx, fy, 8.2, 23.8, 20.0, 1.35);
    let knob1 = (fx - 19.6).hypot(fy - 12.0) - 3.05;
    let knob2 = (fx - 12.4).hypot(fy - 20.0) - 3.05;

    // Subtle cutout ring around knobs for sharp, iconic negative space
    let halo1 = (fx - 19.6).hypot(fy - 12.0) - 4.15;
    let halo2 = (fx - 12.4).hypot(fy - 20.0) - 4.15;

    let rail_d = rail1.min(rail2);
    let halo_d = halo1.min(halo2);
    let knob_d = knob1.min(knob2);

    // Draw rails first (masked slightly around knobs via halo)
    if rail_d < 0.35 && halo_d > -0.1 {
        let cov = ((0.35 - rail_d) / 0.7).clamp(0.0, 1.0) * ((halo_d + 0.1) / 0.6).clamp(0.0, 1.0);
        r = r * (1.0 - cov) + 34.0 * cov;
        g = g * (1.0 - cov) + 36.0 * cov;
        b = b * (1.0 - cov) + 44.0 * cov;
    }

    // Draw bold obsidian knobs
    if knob_d < 0.35 {
        let cov = ((0.35 - knob_d) / 0.7).clamp(0.0, 1.0);
        r = r * (1.0 - cov) + 17.0 * cov;
        g = g * (1.0 - cov) + 18.0 * cov;
        b = b * (1.0 - cov) + 23.0 * cov;
    }

    (r, g, b, alpha)
}

/// 4x4 supersampled RGBA icon generator for razor-sharp edges at every size (16px .. 256px)
pub fn generate_icon_rgba(size: usize) -> Vec<u8> {
    let mut rgba = vec![0u8; size * size * 4];
    let scale = size as f32 / 32.0;
    let ss = 4usize;
    let inv = 1.0 / (ss * ss) as f32;

    for y in 0..size {
        for x in 0..size {
            let mut ar = 0.0f32;
            let mut ag = 0.0f32;
            let mut ab = 0.0f32;
            let mut aa = 0.0f32;
            for sy in 0..ss {
                for sx in 0..ss {
                    let fx = (x as f32 + (sx as f32 + 0.5) / ss as f32) / scale;
                    let fy = (y as f32 + (sy as f32 + 0.5) / ss as f32) / scale;
                    let (r, g, b, a) = sample_icon_pixel(fx, fy);
                    ar += r * a;
                    ag += g * a;
                    ab += b * a;
                    aa += a;
                }
            }
            let idx = (y * size + x) * 4;
            let final_a = (aa * inv).clamp(0.0, 1.0);
            if aa > 1e-4 {
                rgba[idx] = (ar / aa).clamp(0.0, 255.0) as u8;
                rgba[idx + 1] = (ag / aa).clamp(0.0, 255.0) as u8;
                rgba[idx + 2] = (ab / aa).clamp(0.0, 255.0) as u8;
                rgba[idx + 3] = (final_a * 255.0) as u8;
            }
        }
    }
    rgba
}

/// Write a crisp multi-resolution 32-bit ICO (16, 24, 32, 48, 64, 128, 256 px)
/// for Explorer, Taskbar, Alt+Tab, Start Menu, and Desktop shortcuts.
pub fn write_ico_file(path: &std::path::Path) -> Result<(), String> {
    let sizes: &[usize] = &[16, 24, 32, 48, 64, 128, 256];
    let mut entries: Vec<(usize, Vec<u8>)> = Vec::with_capacity(sizes.len());

    for &size in sizes {
        let rgba = generate_icon_rgba(size);
        let mask_row_bytes = ((size + 31) / 32) * 4;
        let mask_size = mask_row_bytes * size;
        let mut dib = Vec::with_capacity(40 + size * size * 4 + mask_size);

        // BITMAPINFOHEADER (40 bytes)
        dib.extend_from_slice(&40u32.to_le_bytes());
        dib.extend_from_slice(&(size as i32).to_le_bytes());
        dib.extend_from_slice(&((size * 2) as i32).to_le_bytes());
        dib.extend_from_slice(&1u16.to_le_bytes());
        dib.extend_from_slice(&32u16.to_le_bytes());
        dib.extend_from_slice(&0u32.to_le_bytes());
        dib.extend_from_slice(&((size * size * 4) as u32).to_le_bytes());
        dib.extend_from_slice(&[0u8; 16]);

        // Bottom-up BGRA pixels
        for y in (0..size).rev() {
            for x in 0..size {
                let i = (y * size + x) * 4;
                dib.push(rgba[i + 2]);
                dib.push(rgba[i + 1]);
                dib.push(rgba[i]);
                dib.push(rgba[i + 3]);
            }
        }
        // AND mask
        dib.resize(dib.len() + mask_size, 0);
        entries.push((size, dib));
    }

    let mut out = Vec::new();
    // ICONDIR header (6 bytes)
    out.extend_from_slice(&[0, 0, 1, 0]);
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());

    let mut offset = 6u32 + (entries.len() as u32) * 16;
    for (size, dib) in &entries {
        let dim_byte = if *size >= 256 { 0u8 } else { *size as u8 };
        out.push(dim_byte);
        out.push(dim_byte);
        out.push(0);
        out.push(0);
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&32u16.to_le_bytes());
        out.extend_from_slice(&(dib.len() as u32).to_le_bytes());
        out.extend_from_slice(&offset.to_le_bytes());
        offset += dib.len() as u32;
    }
    for (_, dib) in entries {
        out.extend_from_slice(&dib);
    }

    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    std::fs::write(path, out).map_err(|e| e.to_string())
}

unsafe fn create_hicon_from_rgba(size: i32) -> HICON {
    let rgba = generate_icon_rgba(size as usize);
    let mut bmi = BITMAPINFO::default();
    bmi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
    bmi.bmiHeader.biWidth = size;
    bmi.bmiHeader.biHeight = -size; // top-down DIB
    bmi.bmiHeader.biPlanes = 1;
    bmi.bmiHeader.biBitCount = 32;
    bmi.bmiHeader.biCompression = BI_RGB.0;

    let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
    let hbm_color: HBITMAP = CreateDIBSection(None, &bmi, DIB_RGB_COLORS, &mut bits, None, 0)
        .unwrap_or_default();
    if !bits.is_null() {
        let dst = std::slice::from_raw_parts_mut(bits as *mut u8, (size * size * 4) as usize);
        for i in (0..rgba.len()).step_by(4) {
            // Premultiplied BGRA
            dst[i] = rgba[i + 2];
            dst[i + 1] = rgba[i + 1];
            dst[i + 2] = rgba[i];
            dst[i + 3] = rgba[i + 3];
        }
    }
    let hbm_mask = CreateBitmap(size, size, 1, 1, None);
    let info = ICONINFO {
        fIcon: true.into(),
        xHotspot: 0,
        yHotspot: 0,
        hbmMask: hbm_mask,
        hbmColor: hbm_color,
    };
    let hicon = CreateIconIndirect(&info).unwrap_or_default();
    let _ = DeleteObject(hbm_color);
    let _ = DeleteObject(hbm_mask);
    hicon
}

unsafe fn add_notify_icon(hwnd: HWND, hicon: HICON) {
    let mut nid = NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: TRAY_UID,
        uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
        uCallbackMessage: WM_TRAY_CALLBACK,
        hIcon: hicon,
        ..Default::default()
    };
    let tip = to_wide("DeskDeck — OLED · WH-1000XM6 · G Pro X2C");
    let copy_len = tip.len().min(nid.szTip.len());
    nid.szTip[..copy_len].copy_from_slice(&tip[..copy_len]);
    let _ = Shell_NotifyIconW(NIM_ADD, &nid);
}

pub fn init_tray(proxy: EventLoopProxy<crate::UserEvent>) {
    let _ = TRAY_PROXY.set(proxy);

    thread::spawn(move || unsafe {
        let hinst = GetModuleHandleW(None).unwrap_or_default();
        let tb_msg = RegisterWindowMessageW(PCWSTR(to_wide("TaskbarCreated").as_ptr()));
        let _ = TASKBAR_CREATED_MSG.set(tb_msg);

        let cls = to_wide("DeskDeckTrayHost");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(tray_wnd_proc),
            hInstance: hinst.into(),
            lpszClassName: PCWSTR(cls.as_ptr()),
            ..Default::default()
        };
        RegisterClassW(&wc);

        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            PCWSTR(cls.as_ptr()),
            PCWSTR::null(),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            hinst,
            None,
        )
        .unwrap_or_default();

        let hicon = create_hicon_from_rgba(32);
        let _ = TRAY_HWND.set(hwnd.0 as isize);
        let _ = TRAY_HICON.set(hicon.0 as isize);
        add_notify_icon(hwnd, hicon);

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    });
}

pub fn remove_tray() {
    if let Some(&h) = TRAY_HWND.get() {
        unsafe {
            let _ = PostMessageW(HWND(h as *mut _), WM_TRAY_REMOVE, WPARAM(0), LPARAM(0));
        }
    }
}

unsafe fn show_context_menu(hwnd: HWND) {
    let Ok(hmenu) = CreatePopupMenu() else { return };
    let items: &[(usize, &str)] = &[
        (IDM_FLYOUT, "Quick Panel"),
        (IDM_MAIN, "Open DeskDeck"),
        (0, ""),
        (IDM_DIM, "Toggle OLED Extra Dim"),
        (IDM_MIC, "Toggle Mic Mute"),
        (IDM_GHUB, "Open Logitech G HUB"),
        (0, ""),
        (IDM_QUIT, "Quit DeskDeck"),
    ];
    for &(id, label) in items {
        if id == 0 {
            let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, PCWSTR::null());
        } else {
            let w = to_wide(label);
            let _ = AppendMenuW(hmenu, MF_STRING, id, PCWSTR(w.as_ptr()));
        }
    }
    let mut pt = POINT::default();
    let _ = GetCursorPos(&mut pt);
    let _ = SetForegroundWindow(hwnd);
    let cmd = TrackPopupMenu(
        hmenu,
        TPM_LEFTALIGN | TPM_BOTTOMALIGN | TPM_RETURNCMD,
        pt.x,
        pt.y,
        0,
        hwnd,
        None,
    )
    .0 as usize;
    let _ = DestroyMenu(hmenu);

    if let Some(proxy) = TRAY_PROXY.get() {
        let action = match cmd {
            IDM_FLYOUT => Some("open_flyout"),
            IDM_MAIN => Some("open_settings"),
            IDM_DIM => Some("toggle_dim"),
            IDM_MIC => Some("toggle_mic"),
            IDM_GHUB => Some("open_ghub"),
            IDM_QUIT => Some("quit"),
            _ => None,
        };
        if let Some(a) = action {
            let _ = proxy.send_event(crate::UserEvent::MenuAction(a.to_string()));
        }
    }
}

unsafe extern "system" fn tray_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if let Some(&tb_msg) = TASKBAR_CREATED_MSG.get() {
        if msg == tb_msg && tb_msg != 0 {
            if let Some(&hi) = TRAY_HICON.get() {
                add_notify_icon(hwnd, HICON(hi as *mut _));
            }
            return LRESULT(0);
        }
    }

    match msg {
        WM_TRAY_CALLBACK => {
            let ev = (lparam.0 as u32) & 0xFFFF;
            match ev {
                WM_LBUTTONUP => {
                    if let Some(p) = TRAY_PROXY.get() {
                        let _ = p.send_event(crate::UserEvent::TrayClick);
                    }
                }
                WM_LBUTTONDBLCLK => {
                    if let Some(p) = TRAY_PROXY.get() {
                        let _ = p.send_event(crate::UserEvent::MenuAction("open_settings".into()));
                    }
                }
                WM_RBUTTONUP => {
                    show_context_menu(hwnd);
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_TRAY_REMOVE => {
            let nid = NOTIFYICONDATAW {
                cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: hwnd,
                uID: TRAY_UID,
                ..Default::default()
            };
            let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
            if let Some(&hi) = TRAY_HICON.get() {
                let _ = DestroyIcon(HICON(hi as *mut _));
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
