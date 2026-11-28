use crate::startup::CompanionApp;
use serde::Serialize;
use std::collections::HashSet;
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use windows::core::PCWSTR;
use windows::Win32::Devices::DeviceAndDriverInstallation::{
    SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInterfaces, SetupDiGetClassDevsW,
    SetupDiGetDeviceInterfaceDetailW, DIGCF_DEVICEINTERFACE, DIGCF_PRESENT,
    SP_DEVICE_INTERFACE_DATA, SP_DEVICE_INTERFACE_DETAIL_DATA_W,
};
use windows::Win32::Devices::HumanInterfaceDevice::{
    HidD_FreePreparsedData, HidD_GetAttributes, HidD_GetHidGuid, HidD_GetManufacturerString,
    HidD_GetPreparsedData, HidD_GetProductString, HidP_GetCaps, HIDD_ATTRIBUTES, HIDP_CAPS,
    PHIDP_PREPARSED_DATA,
};
use windows::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, ReadFile, WriteFile, FILE_ATTRIBUTE_NORMAL, FILE_FLAG_OVERLAPPED,
    FILE_GENERIC_READ, FILE_GENERIC_WRITE, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
use windows::Win32::UI::WindowsAndMessaging::{
    SystemParametersInfoW, SPIF_SENDCHANGE, SPIF_UPDATEINIFILE, SPI_GETMOUSE, SPI_GETMOUSESPEED,
    SPI_SETMOUSE, SPI_SETMOUSESPEED, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
};

const LOGITECH_VID: u16 = 0x046D;
const HIDPP_LONG_REPORT: u8 = 0x11;
const SW_ID: u8 = 0x0A;

const REPORT_RATES_HZ: [u16; 7] = [125, 250, 500, 1000, 2000, 4000, 8000];

#[derive(Debug, Clone, Serialize)]
pub struct DetectedMouse {
    pub id: String,
    pub name: String,
    pub brand: String,
    pub vid: String,
    pub pid: String,
    pub hidpp_supported: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct MouseState {
    pub connected: bool,
    pub name: String,
    pub brand: String,
    pub hidpp_supported: bool,
    pub detected_mice: Vec<DetectedMouse>,
    pub companion_apps: Vec<CompanionApp>,
    pub battery_pct: Option<u8>,
    pub charging: bool,
    pub dpi_x: Option<u16>,
    pub dpi_y: Option<u16>,
    pub lod: Option<u8>, // 1=Low, 2=Med, 3=High
    pub polling_hz: Option<u16>,
    pub supported_polling_hz: Vec<u16>,
    pub onboard_mode: Option<bool>,
    pub active_profile: Option<u8>,
    pub pointer_speed: u32, // 1..20
    pub enhance_pointer_precision: bool,
    pub ghub_installed: bool,
}

fn brand_from_vid(vid: u16, fallback_mfg: &str) -> String {
    match vid {
        0x046D => "Logitech".into(),
        0x1532 => "Razer".into(),
        0x1038 => "SteelSeries".into(),
        0x1B1C => "Corsair".into(),
        0x3710 => "Pulsar".into(),
        0x3554 => "WLMouse / Compx".into(),
        0x3367 => "Endgame Gear".into(),
        0x361D => "Finalmouse".into(),
        0x1EA7 | 0x3057 => "ZOWIE".into(),
        0x0951 | 0x03F0 => "HyperX".into(),
        0x0B05 => "ASUS ROG".into(),
        0x3434 => "Keychron".into(),
        0x258A | 0x320F => "Glorious / Lamzu".into(),
        0x045E => "Microsoft".into(),
        0x05AC => "Apple".into(),
        _ => {
            if !fallback_mfg.is_empty() {
                fallback_mfg.to_string()
            } else {
                format!("USB {:04X}", vid)
            }
        }
    }
}

fn read_hid_string(handle: HANDLE, is_product: bool) -> String {
    let mut buf = [0u16; 128];
    let ok = unsafe {
        if is_product {
            HidD_GetProductString(handle, buf.as_mut_ptr() as *mut _, (buf.len() * 2) as u32)
        } else {
            HidD_GetManufacturerString(handle, buf.as_mut_ptr() as *mut _, (buf.len() * 2) as u32)
        }
    };
    if ok.as_bool() {
        let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        String::from_utf16_lossy(&buf[..end]).trim().to_string()
    } else {
        String::new()
    }
}

fn is_non_mouse_device(vid: u16, prod: &str, mfg: &str) -> bool {
    if vid == 0x31E3 || vid == 0x03EB {
        return true; // Wooting keyboards
    }
    let combined = format!("{} {}", mfg, prod).to_ascii_lowercase();
    let deny = [
        "wooting",
        "60he",
        "80he",
        "two he",
        "keyboard",
        "keypad",
        "numpad",
        "keychron",
        "controller",
        "gamepad",
        "joystick",
        "stream deck",
        "touchpad",
        "virtual",
    ];
    deny.iter().any(|k| combined.contains(k))
}

struct HidScanResult {
    mice: Vec<DetectedMouse>,
    logitech_hidpp_paths: Vec<String>,
}

fn scan_all_hid_mice() -> HidScanResult {
    let mut mice = Vec::new();
    let mut logitech_hidpp_paths = Vec::new();
    let mut seen_vp: HashSet<(u16, u16)> = HashSet::new();

    unsafe {
        let hid_guid = HidD_GetHidGuid();
        let Ok(dev_info) = SetupDiGetClassDevsW(
            Some(&hid_guid),
            PCWSTR::null(),
            None,
            DIGCF_PRESENT | DIGCF_DEVICEINTERFACE,
        ) else {
            return HidScanResult {
                mice,
                logitech_hidpp_paths,
            };
        };

        let mut idx = 0u32;
        loop {
            let mut iface_data = SP_DEVICE_INTERFACE_DATA {
                cbSize: std::mem::size_of::<SP_DEVICE_INTERFACE_DATA>() as u32,
                ..Default::default()
            };
            if SetupDiEnumDeviceInterfaces(dev_info, None, &hid_guid, idx, &mut iface_data).is_err()
            {
                break;
            }
            idx += 1;

            let mut req_size = 0u32;
            let _ = SetupDiGetDeviceInterfaceDetailW(
                dev_info,
                &iface_data,
                None,
                0,
                Some(&mut req_size),
                None,
            );
            if req_size == 0 {
                continue;
            }

            let mut buf = vec![0u8; req_size as usize];
            let detail = buf.as_mut_ptr() as *mut SP_DEVICE_INTERFACE_DETAIL_DATA_W;
            (*detail).cbSize = std::mem::size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;

            if SetupDiGetDeviceInterfaceDetailW(
                dev_info,
                &iface_data,
                Some(detail),
                req_size,
                None,
                None,
            )
            .is_err()
            {
                continue;
            }

            let path_ptr = &(*detail).DevicePath as *const u16;
            let mut len = 0usize;
            while *path_ptr.add(len) != 0 {
                len += 1;
            }
            let path_slice = std::slice::from_raw_parts(path_ptr, len);
            let path = String::from_utf16_lossy(path_slice);
            let wide: Vec<u16> = path_slice.iter().copied().chain(std::iter::once(0)).collect();

            if let Ok(h) = CreateFileW(
                PCWSTR(wide.as_ptr()),
                0,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                None,
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL,
                None,
            ) {
                if h != INVALID_HANDLE_VALUE {
                    let mut attrs = HIDD_ATTRIBUTES {
                        Size: std::mem::size_of::<HIDD_ATTRIBUTES>() as u32,
                        ..Default::default()
                    };
                    if HidD_GetAttributes(h, &mut attrs).as_bool() {
                        let mut preparsed = PHIDP_PREPARSED_DATA::default();
                        if HidD_GetPreparsedData(h, &mut preparsed).as_bool() {
                            let mut caps = HIDP_CAPS::default();
                            if HidP_GetCaps(preparsed, &mut caps).is_ok() {
                                // Logitech HID++ 2.0 long report channel
                                if attrs.VendorID == LOGITECH_VID
                                    && caps.UsagePage == 0xFF00
                                    && caps.Usage == 0x0002
                                {
                                    logitech_hidpp_paths.push(path.clone());
                                }
                                // Standard HID Mouse (UsagePage 0x01 Generic Desktop, Usage 0x02 Mouse)
                                if caps.UsagePage == 0x01 && caps.Usage == 0x02 {
                                    if attrs.VendorID != 0
                                        && !path.to_lowercase().contains("lghubdevice")
                                    {
                                        let mfg = read_hid_string(h, false);
                                        let prod = read_hid_string(h, true);
                                        if !is_non_mouse_device(attrs.VendorID, &prod, &mfg)
                                            && seen_vp.insert((attrs.VendorID, attrs.ProductID))
                                        {
                                            let brand = brand_from_vid(attrs.VendorID, &mfg);
                                            let name = if !prod.is_empty() {
                                                prod
                                            } else {
                                                format!("{} Mouse", brand)
                                            };
                                            mice.push(DetectedMouse {
                                                id: format!(
                                                    "{:04X}:{:04X}",
                                                    attrs.VendorID, attrs.ProductID
                                                ),
                                                name,
                                                brand,
                                                vid: format!("{:04X}", attrs.VendorID),
                                                pid: format!("{:04X}", attrs.ProductID),
                                                hidpp_supported: attrs.VendorID == LOGITECH_VID,
                                            });
                                        }
                                    }
                                }
                            }
                            let _ = HidD_FreePreparsedData(preparsed);
                        }
                    }
                    let _ = CloseHandle(h);
                }
            }
        }
        let _ = SetupDiDestroyDeviceInfoList(dev_info);
    }

    // Always prefer HID++ supported mice first
    mice.sort_by_key(|m| !m.hidpp_supported);

    HidScanResult {
        mice,
        logitech_hidpp_paths,
    }
}

struct HidppConn {
    handle: HANDLE,
    dev_idx: u8,
}

impl Drop for HidppConn {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.handle);
        }
    }
}

impl HidppConn {
    fn open_from_paths(paths: &[String]) -> Option<Self> {
        for path in paths {
            let wide: Vec<u16> = OsStr::new(path)
                .encode_wide()
                .chain(std::iter::once(0))
                .collect();
            let handle = unsafe {
                CreateFileW(
                    PCWSTR(wide.as_ptr()),
                    (FILE_GENERIC_READ | FILE_GENERIC_WRITE).0,
                    FILE_SHARE_READ | FILE_SHARE_WRITE,
                    None,
                    OPEN_EXISTING,
                    FILE_ATTRIBUTE_NORMAL | FILE_FLAG_OVERLAPPED,
                    None,
                )
            };
            let Ok(h) = handle else { continue };
            if h == INVALID_HANDLE_VALUE {
                continue;
            }
            for dev_idx in [0x01u8, 0xFFu8] {
                let conn = Self { handle: h, dev_idx };
                if let Some(resp) = conn.request(0x00, 0x01, &[0, 0, 0x55]) {
                    if resp[2] == 0x00 && resp[6] == 0x55 {
                        return Some(conn);
                    }
                }
                std::mem::forget(conn);
            }
            unsafe {
                let _ = CloseHandle(h);
            }
        }
        None
    }

    fn open_logitech() -> Option<Self> {
        let scan = scan_all_hid_mice();
        Self::open_from_paths(&scan.logitech_hidpp_paths)
    }

    fn request(&self, feat_idx: u8, func_id: u8, params: &[u8]) -> Option<[u8; 20]> {
        let mut buf = [0u8; 20];
        buf[0] = HIDPP_LONG_REPORT;
        buf[1] = self.dev_idx;
        buf[2] = feat_idx;
        buf[3] = (func_id << 4) | SW_ID;
        for (i, &b) in params.iter().enumerate() {
            if 4 + i < 20 {
                buf[4 + i] = b;
            }
        }

        if !self.write_report(&buf, 160) {
            return None;
        }

        for _ in 0..10 {
            let Some(resp) = self.read_report(140) else {
                return None;
            };
            if resp[1] == self.dev_idx {
                if resp[2] == 0x8F && resp[3] == feat_idx {
                    return None;
                }
                if resp[2] == feat_idx && (resp[3] & 0x0F) == SW_ID {
                    return Some(resp);
                }
            }
        }
        None
    }

    fn write_report(&self, data: &[u8; 20], timeout_ms: u32) -> bool {
        unsafe {
            let Ok(evt) = CreateEventW(None, true, false, PCWSTR::null()) else {
                return false;
            };
            let mut ov = OVERLAPPED {
                hEvent: evt,
                ..Default::default()
            };
            let mut written = 0u32;
            let res = WriteFile(self.handle, Some(data), Some(&mut written), Some(&mut ov));
            let ok = if res.is_ok() {
                true
            } else {
                let wait = WaitForSingleObject(evt, timeout_ms);
                if wait.0 == 0 {
                    GetOverlappedResult(self.handle, &ov, &mut written, false).is_ok()
                } else {
                    let _ = CancelIoEx(self.handle, Some(&ov));
                    false
                }
            };
            let _ = CloseHandle(evt);
            ok
        }
    }

    fn read_report(&self, timeout_ms: u32) -> Option<[u8; 20]> {
        unsafe {
            let Ok(evt) = CreateEventW(None, true, false, PCWSTR::null()) else {
                return None;
            };
            let mut ov = OVERLAPPED {
                hEvent: evt,
                ..Default::default()
            };
            let mut buf = [0u8; 20];
            let mut read = 0u32;
            let res = ReadFile(self.handle, Some(&mut buf), Some(&mut read), Some(&mut ov));
            let ok = if res.is_ok() {
                true
            } else {
                let wait = WaitForSingleObject(evt, timeout_ms);
                if wait.0 == 0 {
                    GetOverlappedResult(self.handle, &ov, &mut read, false).is_ok()
                } else {
                    let _ = CancelIoEx(self.handle, Some(&ov));
                    false
                }
            };
            let _ = CloseHandle(evt);
            if ok && read >= 7 {
                Some(buf)
            } else {
                None
            }
        }
    }

    fn get_feature_idx(&self, feature_id: u16) -> Option<u8> {
        let resp =
            self.request(0x00, 0x00, &[(feature_id >> 8) as u8, (feature_id & 0xFF) as u8])?;
        if resp[4] == 0 {
            None
        } else {
            Some(resp[4])
        }
    }

    fn get_name(&self) -> Option<String> {
        let idx = self.get_feature_idx(0x0005)?;
        let len_r = self.request(idx, 0x00, &[])?;
        let total = len_r[4] as usize;
        if total == 0 || total > 64 {
            return None;
        }
        let mut bytes = Vec::with_capacity(total);
        while bytes.len() < total {
            let chunk = self.request(idx, 0x01, &[bytes.len() as u8])?;
            for &b in &chunk[4..] {
                if bytes.len() < total {
                    bytes.push(b);
                }
            }
        }
        Some(String::from_utf8_lossy(&bytes).trim().to_string())
    }
}

pub fn get_mouse_state() -> MouseState {
    let (pointer_speed, enhance_ptr) = get_windows_mouse_settings();
    let companion_apps = crate::startup::find_companion_apps();
    let ghub_installed = companion_apps.iter().any(|a| a.brand == "Logitech");

    let mut scan = scan_all_hid_mice();
    let hidpp = HidppConn::open_from_paths(&scan.logitech_hidpp_paths);

    if let Some(conn) = hidpp {
        let live_name = conn.get_name().unwrap_or_else(|| "Logitech G Mouse".into());
        // Replace generic "USB Receiver" name with live HID++ device name
        for m in &mut scan.mice {
            if m.hidpp_supported {
                m.name = live_name.clone();
            }
        }

        let (battery_pct, charging) = conn
            .get_feature_idx(0x1004)
            .and_then(|idx| conn.request(idx, 0x01, &[]))
            .map(|r| (Some(r[4]), r[6] == 1 || r[6] == 2 || r[6] == 4))
            .unwrap_or((None, false));

        let (dpi_x, dpi_y, lod) = if let Some(idx) = conn.get_feature_idx(0x2202) {
            if let Some(r) = conn.request(idx, 0x05, &[0]) {
                let x = ((r[5] as u16) << 8) | (r[6] as u16);
                let y = ((r[7] as u16) << 8) | (r[8] as u16);
                (Some(x), Some(y), Some(r[13]))
            } else {
                (None, None, None)
            }
        } else if let Some(idx) = conn.get_feature_idx(0x2201) {
            if let Some(r) = conn.request(idx, 0x02, &[0]) {
                let x = ((r[5] as u16) << 8) | (r[6] as u16);
                (Some(x), Some(x), None)
            } else {
                (None, None, None)
            }
        } else {
            (None, None, None)
        };

        let (polling_hz, supported_polling_hz) = if let Some(idx) = conn.get_feature_idx(0x8061) {
            let mut supported = Vec::new();
            if let Some(lr) = conn.request(idx, 0x01, &[]) {
                let mask = ((lr[4] as u16) << 8) | (lr[5] as u16);
                for (bit, &hz) in REPORT_RATES_HZ.iter().enumerate() {
                    if (mask & (1 << bit)) != 0 {
                        supported.push(hz);
                    }
                }
            }
            let cur = conn
                .request(idx, 0x02, &[])
                .and_then(|r| REPORT_RATES_HZ.get(r[4] as usize).copied());
            (cur, supported)
        } else {
            (None, vec![])
        };

        let (onboard_mode, active_profile) = if let Some(idx) = conn.get_feature_idx(0x8100) {
            let mode = conn.request(idx, 0x02, &[]).map(|r| r[4] == 1);
            let prof = conn.request(idx, 0x04, &[]).map(|r| r[5]);
            (mode, prof)
        } else {
            (None, None)
        };

        return MouseState {
            connected: true,
            name: live_name,
            brand: "Logitech".into(),
            hidpp_supported: true,
            detected_mice: scan.mice,
            companion_apps,
            battery_pct,
            charging,
            dpi_x,
            dpi_y,
            lod,
            polling_hz,
            supported_polling_hz,
            onboard_mode,
            active_profile,
            pointer_speed,
            enhance_pointer_precision: enhance_ptr,
            ghub_installed,
        };
    }

    // Plug-and-play fallback: any non-Logitech (or sleeping) detected USB/wireless mouse
    if let Some(first) = scan.mice.first().cloned() {
        return MouseState {
            connected: true,
            name: first.name,
            brand: first.brand,
            hidpp_supported: first.hidpp_supported,
            detected_mice: scan.mice,
            companion_apps,
            battery_pct: None,
            charging: false,
            dpi_x: None,
            dpi_y: None,
            lod: None,
            polling_hz: None,
            supported_polling_hz: vec![],
            onboard_mode: None,
            active_profile: None,
            pointer_speed,
            enhance_pointer_precision: enhance_ptr,
            ghub_installed,
        };
    }

    MouseState {
        connected: false,
        name: "No Mouse Detected".into(),
        brand: "".into(),
        hidpp_supported: false,
        detected_mice: vec![],
        companion_apps,
        battery_pct: None,
        charging: false,
        dpi_x: None,
        dpi_y: None,
        lod: None,
        polling_hz: None,
        supported_polling_hz: vec![],
        onboard_mode: None,
        active_profile: None,
        pointer_speed,
        enhance_pointer_precision: enhance_ptr,
        ghub_installed,
    }
}

fn ensure_host_mode(conn: &HidppConn) {
    // OnboardProfiles (0x8100): mode 1 = Onboard (locks 0x2202/0x8061 live writes), mode 2 = Host (unlocked!)
    if let Some(idx) = conn.get_feature_idx(0x8100) {
        if let Some(r) = conn.request(idx, 0x02, &[]) {
            if r[4] == 1 {
                let _ = conn.request(idx, 0x01, &[0x02]);
            }
        }
    }
}

pub fn set_onboard_mode(onboard: bool) -> Result<bool, String> {
    let conn =
        HidppConn::open_logitech().ok_or_else(|| "Logitech mouse is asleep — move it first".to_string())?;
    let idx = conn
        .get_feature_idx(0x8100)
        .ok_or_else(|| "Onboard profiles feature not supported".to_string())?;
    let mode_byte = if onboard { 0x01 } else { 0x02 };
    conn.request(idx, 0x01, &[mode_byte])
        .ok_or_else(|| "Failed to switch mouse control mode".to_string())?;
    Ok(onboard)
}

pub fn set_mouse_dpi(dpi_x: u16, dpi_y: u16, lod: Option<u8>) -> Result<(), String> {
    let conn =
        HidppConn::open_logitech().ok_or_else(|| "Logitech mouse is asleep — move it first".to_string())?;
    ensure_host_mode(&conn);
    let clamped_x = dpi_x.clamp(100, 32000);
    let clamped_y = dpi_y.clamp(100, 32000);

    if let Some(idx) = conn.get_feature_idx(0x2202) {
        // Read current LOD if caller didn't override it so firmware always receives a valid 1..3 byte
        let lod_byte = match lod {
            Some(l) if (1..=3).contains(&l) => l,
            _ => conn
                .request(idx, 0x05, &[0])
                .map(|r| if (1..=3).contains(&r[13]) { r[13] } else { 2 })
                .unwrap_or(2),
        };
        let params = [
            0x00,
            (clamped_x >> 8) as u8,
            (clamped_x & 0xFF) as u8,
            (clamped_y >> 8) as u8,
            (clamped_y & 0xFF) as u8,
            lod_byte,
        ];
        conn.request(idx, 0x06, &params)
            .ok_or_else(|| "Mouse rejected DPI update".to_string())?;
        return Ok(());
    }
    if let Some(idx) = conn.get_feature_idx(0x2201) {
        let params = [0x00, (clamped_x >> 8) as u8, (clamped_x & 0xFF) as u8];
        conn.request(idx, 0x03, &params)
            .ok_or_else(|| "Mouse rejected DPI update".to_string())?;
        return Ok(());
    }
    Err("Adjustable DPI feature not supported".into())
}

pub fn set_polling_rate(hz: u16) -> Result<(), String> {
    let rate_idx = REPORT_RATES_HZ
        .iter()
        .position(|&r| r == hz)
        .ok_or_else(|| format!("Unsupported polling rate: {} Hz", hz))? as u8;
    let conn =
        HidppConn::open_logitech().ok_or_else(|| "Logitech mouse is asleep — move it first".to_string())?;
    ensure_host_mode(&conn);
    let idx = conn
        .get_feature_idx(0x8061)
        .ok_or_else(|| "Extended Report Rate feature not supported".to_string())?;
    conn.request(idx, 0x03, &[rate_idx])
        .ok_or_else(|| "Mouse rejected polling rate update".to_string())?;
    Ok(())
}

pub fn set_onboard_profile(slot: u8) -> Result<(), String> {
    let conn =
        HidppConn::open_logitech().ok_or_else(|| "Logitech mouse is asleep — move it first".to_string())?;
    let idx = conn
        .get_feature_idx(0x8100)
        .ok_or_else(|| "Onboard profiles feature not supported".to_string())?;
    // Switching onboard profile requires Onboard mode (1)
    let _ = conn.request(idx, 0x01, &[0x01]);
    conn.request(idx, 0x03, &[0x00, slot.clamp(1, 5)])
        .ok_or_else(|| "Failed to switch onboard profile".to_string())?;
    Ok(())
}

pub fn get_windows_mouse_settings() -> (u32, bool) {
    unsafe {
        let mut speed = 10u32;
        let _ = SystemParametersInfoW(
            SPI_GETMOUSESPEED,
            0,
            Some(&mut speed as *mut u32 as *mut _),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        );
        let mut params = [0i32; 3];
        let _ = SystemParametersInfoW(
            SPI_GETMOUSE,
            0,
            Some(params.as_mut_ptr() as *mut _),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        );
        (speed, params[2] != 0)
    }
}

pub fn set_windows_pointer_speed(speed: u32) -> Result<u32, String> {
    let clamped = speed.clamp(1, 20);
    unsafe {
        SystemParametersInfoW(
            SPI_SETMOUSESPEED,
            0,
            Some(clamped as usize as *mut _),
            SPIF_UPDATEINIFILE | SPIF_SENDCHANGE,
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(clamped)
}

pub fn set_enhance_pointer_precision(enabled: bool) -> Result<bool, String> {
    unsafe {
        let mut params = [0i32; 3];
        let _ = SystemParametersInfoW(
            SPI_GETMOUSE,
            0,
            Some(params.as_mut_ptr() as *mut _),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        );
        params[2] = if enabled { 1 } else { 0 };
        SystemParametersInfoW(
            SPI_SETMOUSE,
            0,
            Some(params.as_mut_ptr() as *mut _),
            SPIF_UPDATEINIFILE | SPIF_SENDCHANGE,
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(enabled)
}
