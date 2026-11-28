use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::sync::{mpsc, Mutex, OnceLock};
use std::thread;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_WINDOW_CORNER_PREFERENCE};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateFontW, CreatePen, CreateSolidBrush, DeleteObject, DrawTextW, EndPaint,
    FillRect, InvalidateRect, RoundRect, SelectObject, SetBkMode, SetTextColor, DT_CENTER,
    DT_SINGLELINE, DT_VCENTER, PAINTSTRUCT, PS_SOLID, TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, GetSystemMetrics, KillTimer,
    PostMessageW, RegisterClassW, SetLayeredWindowAttributes, SetTimer, SetWindowPos, ShowWindow,
    TranslateMessage, HWND_TOPMOST, LWA_ALPHA, MSG, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN,
    SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SWP_NOACTIVATE, SWP_SHOWWINDOW, SW_HIDE,
    SW_SHOWNOACTIVATE, WM_APP, WM_PAINT, WM_TIMER, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};

const WM_UPDATE_DIM: u32 = WM_APP + 1;
const WM_SHOW_OSD: u32 = WM_APP + 2;
const OSD_TIMER_ID: usize = 9001;

static OSD_TEXT: OnceLock<Mutex<String>> = OnceLock::new();
static OVERLAY_TX: OnceLock<OverlayHandle> = OnceLock::new();

#[derive(Clone, Copy)]
struct OverlayHandle {
    dim_hwnd: isize,
    osd_hwnd: isize,
}

fn to_wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

pub fn init_overlays() {
    let _ = OSD_TEXT.set(Mutex::new(String::new()));
    let (tx, rx) = mpsc::channel::<OverlayHandle>();

    thread::spawn(move || unsafe {
        let hinst = GetModuleHandleW(None).unwrap_or_default();

        // 1. Register OLED Dim Overlay class
        let dim_cls = to_wide("DeskDeckOledDim");
        let wc_dim = WNDCLASSW {
            lpfnWndProc: Some(dim_wnd_proc),
            hInstance: hinst.into(),
            lpszClassName: PCWSTR(dim_cls.as_ptr()),
            hbrBackground: CreateSolidBrush(COLORREF(0x000000)),
            ..Default::default()
        };
        RegisterClassW(&wc_dim);

        let vx = GetSystemMetrics(SM_XVIRTUALSCREEN);
        let vy = GetSystemMetrics(SM_YVIRTUALSCREEN);
        let vw = GetSystemMetrics(SM_CXVIRTUALSCREEN);
        let vh = GetSystemMetrics(SM_CYVIRTUALSCREEN);

        let dim_hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            PCWSTR(dim_cls.as_ptr()),
            PCWSTR::null(),
            WS_POPUP,
            vx,
            vy,
            vw,
            vh,
            None,
            None,
            hinst,
            None,
        )
        .unwrap_or_default();

        // 2. Register OSD Toast class
        let osd_cls = to_wide("DeskDeckOsdToast");
        let wc_osd = WNDCLASSW {
            lpfnWndProc: Some(osd_wnd_proc),
            hInstance: hinst.into(),
            lpszClassName: PCWSTR(osd_cls.as_ptr()),
            ..Default::default()
        };
        RegisterClassW(&wc_osd);

        let osd_w = 240;
        let osd_h = 44;
        let screen_w = GetSystemMetrics(windows::Win32::UI::WindowsAndMessaging::SM_CXSCREEN);
        let screen_h = GetSystemMetrics(windows::Win32::UI::WindowsAndMessaging::SM_CYSCREEN);
        let osd_x = (screen_w - osd_w) / 2;
        let osd_y = screen_h - 118;

        let osd_hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            PCWSTR(osd_cls.as_ptr()),
            PCWSTR::null(),
            WS_POPUP,
            osd_x,
            osd_y,
            osd_w,
            osd_h,
            None,
            None,
            hinst,
            None,
        )
        .unwrap_or_default();

        let _ = SetLayeredWindowAttributes(osd_hwnd, COLORREF(0), 238, LWA_ALPHA);
        let pref: u32 = 2; // DWMWCP_ROUND
        let _ = DwmSetWindowAttribute(
            osd_hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &pref as *const u32 as *const _,
            4,
        );

        let _ = tx.send(OverlayHandle {
            dim_hwnd: dim_hwnd.0 as isize,
            osd_hwnd: osd_hwnd.0 as isize,
        });

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    });

    if let Ok(h) = rx.recv() {
        let _ = OVERLAY_TX.set(h);
    }
}

pub fn set_oled_dim(enabled: bool, percent: u8) {
    if let Some(h) = OVERLAY_TX.get() {
        let alpha = if enabled {
            ((percent.min(78) as f32 / 100.0) * 255.0).round() as usize
        } else {
            0usize
        };
        unsafe {
            let _ = PostMessageW(HWND(h.dim_hwnd as *mut _), WM_UPDATE_DIM, WPARAM(alpha), LPARAM(0));
        }
    }
}

pub fn show_osd(text: &str) {
    if let Some(m) = OSD_TEXT.get() {
        if let Ok(mut g) = m.lock() {
            *g = text.to_string();
        }
    }
    if let Some(h) = OVERLAY_TX.get() {
        unsafe {
            let _ = PostMessageW(HWND(h.osd_hwnd as *mut _), WM_SHOW_OSD, WPARAM(0), LPARAM(0));
        }
    }
}

unsafe extern "system" fn dim_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_UPDATE_DIM {
        let alpha = (wparam.0 & 0xFF) as u8;
        if alpha == 0 {
            let _ = ShowWindow(hwnd, SW_HIDE);
        } else {
            let vx = GetSystemMetrics(SM_XVIRTUALSCREEN);
            let vy = GetSystemMetrics(SM_YVIRTUALSCREEN);
            let vw = GetSystemMetrics(SM_CXVIRTUALSCREEN);
            let vh = GetSystemMetrics(SM_CYVIRTUALSCREEN);
            let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), alpha, LWA_ALPHA);
            let _ = SetWindowPos(
                hwnd,
                HWND_TOPMOST,
                vx,
                vy,
                vw,
                vh,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        }
        return LRESULT(0);
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

unsafe extern "system" fn osd_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_SHOW_OSD => {
            let _ = KillTimer(hwnd, OSD_TIMER_ID);
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            let _ = InvalidateRect(hwnd, None, true);
            SetTimer(hwnd, OSD_TIMER_ID, 1300, None);
            LRESULT(0)
        }
        WM_TIMER => {
            if wparam.0 == OSD_TIMER_ID {
                let _ = KillTimer(hwnd, OSD_TIMER_ID);
                let _ = ShowWindow(hwnd, SW_HIDE);
            }
            LRESULT(0)
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(hwnd, &mut ps);
            let mut rect = RECT::default();
            let _ = windows::Win32::UI::WindowsAndMessaging::GetClientRect(hwnd, &mut rect);

            // Antigravity-consistent obsidian pill (#17171B) with crisp 1px border (#2E2E36)
            let bg = CreateSolidBrush(COLORREF(0x1B1717));
            let pen = CreatePen(PS_SOLID, 1, COLORREF(0x362E2E));
            let old_bg = SelectObject(hdc, bg);
            let old_pen = SelectObject(hdc, pen);
            let _ = FillRect(hdc, &rect, bg);
            let _ = RoundRect(hdc, rect.left, rect.top, rect.right, rect.bottom, 10, 10);

            let font_name = to_wide("Segoe UI Variable Text");
            let font = CreateFontW(
                16,
                0,
                0,
                0,
                500,
                0,
                0,
                0,
                0,
                0,
                0,
                5,
                0,
                PCWSTR(font_name.as_ptr()),
            );
            let old_font = SelectObject(hdc, font);
            SetBkMode(hdc, TRANSPARENT);
            SetTextColor(hdc, COLORREF(0xFFFFFF));

            let label = OSD_TEXT
                .get()
                .and_then(|m| m.lock().ok().map(|s| s.clone()))
                .unwrap_or_default();
            let mut wide_label: Vec<u16> = OsStr::new(&label).encode_wide().collect();
            if !wide_label.is_empty() {
                let _ = DrawTextW(
                    hdc,
                    &mut wide_label,
                    &mut rect,
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                );
            }

            SelectObject(hdc, old_font);
            SelectObject(hdc, old_bg);
            SelectObject(hdc, old_pen);
            let _ = DeleteObject(font);
            let _ = DeleteObject(bg);
            let _ = DeleteObject(pen);
            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
