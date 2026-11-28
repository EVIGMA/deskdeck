use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;
use std::thread;
use std::time::Duration;
use tao::event_loop::EventLoopProxy;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, RegisterClassW,
    TranslateMessage, MSG, WM_DEVICECHANGE, WM_DISPLAYCHANGE, WNDCLASSW, WS_EX_TOOLWINDOW,
    WS_POPUP,
};

static HOTPLUG_DIRTY: AtomicBool = AtomicBool::new(false);
static HOTPLUG_PROXY: OnceLock<EventLoopProxy<crate::UserEvent>> = OnceLock::new();

fn to_wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

/// Spawns a zero-CPU Win32 listener for USB/Bluetooth/Monitor plug-and-play events.
/// Debounces rapid OS notifications (e.g. a USB hub or wireless receiver enumerating 5 interfaces)
/// into a single clean hardware refresh event.
pub fn init_hotplug(proxy: EventLoopProxy<crate::UserEvent>) {
    let _ = HOTPLUG_PROXY.set(proxy.clone());

    // Debouncer thread
    thread::spawn(move || loop {
        thread::sleep(Duration::from_millis(350));
        if HOTPLUG_DIRTY.swap(false, Ordering::SeqCst) {
            // Wait a tiny bit more for Windows driver stack to settle
            thread::sleep(Duration::from_millis(450));
            HOTPLUG_DIRTY.store(false, Ordering::SeqCst);
            let _ = proxy.send_event(crate::UserEvent::DeviceHotplug);
        }
    });

    // Hidden Win32 message window receiving WM_DEVICECHANGE + WM_DISPLAYCHANGE
    thread::spawn(move || unsafe {
        let hinst = GetModuleHandleW(None).unwrap_or_default();
        let cls = to_wide("DeskDeckHotplugWatcher");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(hotplug_wnd_proc),
            hInstance: hinst.into(),
            lpszClassName: PCWSTR(cls.as_ptr()),
            ..Default::default()
        };
        RegisterClassW(&wc);

        let _ = CreateWindowExW(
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
        );

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    });
}

unsafe extern "system" fn hotplug_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_DEVICECHANGE || msg == WM_DISPLAYCHANGE {
        HOTPLUG_DIRTY.store(true, Ordering::SeqCst);
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}
