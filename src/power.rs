use serde::Serialize;
use std::ffi::c_void;
use windows::core::{GUID, PCSTR, PCWSTR};
use windows::Win32::Foundation::{HLOCAL, LocalFree};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

#[derive(Debug, Clone, Serialize)]
pub struct PowerPlanInfo {
    pub guid: String,
    pub name: String,
    pub active: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct PowerState {
    pub supported: bool,
    pub active_guid: String,
    pub active_name: String,
    pub screen_timeout_sec: u32, // 0 = Never
    pub plans: Vec<PowerPlanInfo>,
}

impl Default for PowerState {
    fn default() -> Self {
        Self {
            supported: false,
            active_guid: String::new(),
            active_name: String::new(),
            screen_timeout_sec: 0,
            plans: Vec::new(),
        }
    }
}

// Standard Windows GUIDs for Display Sleep Timeout (VIDEOIDLE under SUB_VIDEO)
const GUID_VIDEO_SUBGROUP: GUID = GUID::from_u128(0x7516b95f_f776_4464_8c53_06167f40cc99);
const GUID_VIDEO_POWERDOWN_TIMEOUT: GUID = GUID::from_u128(0x3c0bc021_c8a8_4e07_a973_6b14cbcb2b7e);
const ACCESS_SCHEME: u32 = 16;

type PowerGetActiveSchemeFn = unsafe extern "system" fn(*const c_void, *mut *mut GUID) -> u32;
type PowerSetActiveSchemeFn = unsafe extern "system" fn(*const c_void, *const GUID) -> u32;
type PowerEnumerateFn = unsafe extern "system" fn(
    *const c_void,
    *const GUID,
    *const GUID,
    u32,
    u32,
    *mut u8,
    *mut u32,
) -> u32;
type PowerReadFriendlyNameFn = unsafe extern "system" fn(
    *const c_void,
    *const GUID,
    *const GUID,
    *const GUID,
    *mut u8,
    *mut u32,
) -> u32;
type PowerReadACValueIndexFn = unsafe extern "system" fn(
    *const c_void,
    *const GUID,
    *const GUID,
    *const GUID,
    *mut u32,
) -> u32;
type PowerWriteACValueIndexFn = unsafe extern "system" fn(
    *const c_void,
    *const GUID,
    *const GUID,
    *const GUID,
    u32,
) -> u32;

struct PowrProf {
    get_active: PowerGetActiveSchemeFn,
    set_active: PowerSetActiveSchemeFn,
    enumerate: PowerEnumerateFn,
    read_name: PowerReadFriendlyNameFn,
    read_ac: PowerReadACValueIndexFn,
    write_ac: PowerWriteACValueIndexFn,
}

fn load_powrprof() -> Option<PowrProf> {
    unsafe {
        let dll_w: Vec<u16> = "powrprof.dll\0".encode_utf16().collect();
        let hmod = LoadLibraryW(PCWSTR(dll_w.as_ptr())).ok()?;
        let get_active = GetProcAddress(hmod, PCSTR(b"PowerGetActiveScheme\0".as_ptr()))?;
        let set_active = GetProcAddress(hmod, PCSTR(b"PowerSetActiveScheme\0".as_ptr()))?;
        let enumerate = GetProcAddress(hmod, PCSTR(b"PowerEnumerate\0".as_ptr()))?;
        let read_name = GetProcAddress(hmod, PCSTR(b"PowerReadFriendlyName\0".as_ptr()))?;
        let read_ac = GetProcAddress(hmod, PCSTR(b"PowerReadACValueIndex\0".as_ptr()))?;
        let write_ac = GetProcAddress(hmod, PCSTR(b"PowerWriteACValueIndex\0".as_ptr()))?;
        Some(PowrProf {
            get_active: std::mem::transmute(get_active),
            set_active: std::mem::transmute(set_active),
            enumerate: std::mem::transmute(enumerate),
            read_name: std::mem::transmute(read_name),
            read_ac: std::mem::transmute(read_ac),
            write_ac: std::mem::transmute(write_ac),
        })
    }
}

fn guid_to_string(g: &GUID) -> String {
    format!(
        "{:08x}-{:04x}-{:04x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        g.data1,
        g.data2,
        g.data3,
        g.data4[0],
        g.data4[1],
        g.data4[2],
        g.data4[3],
        g.data4[4],
        g.data4[5],
        g.data4[6],
        g.data4[7],
    )
}

fn parse_guid(s: &str) -> Option<GUID> {
    let clean: String = s.chars().filter(|c| c.is_ascii_hexdigit()).collect();
    if clean.len() != 32 {
        return None;
    }
    let u = u128::from_str_radix(&clean, 16).ok()?;
    Some(GUID::from_u128(u))
}

unsafe fn read_scheme_name(api: &PowrProf, guid: &GUID) -> String {
    let mut size = 0u32;
    let _ = (api.read_name)(
        std::ptr::null(),
        guid,
        std::ptr::null(),
        std::ptr::null(),
        std::ptr::null_mut(),
        &mut size,
    );
    if size == 0 || size > 1024 {
        return guid_to_string(guid);
    }
    let mut buf = vec![0u8; size as usize];
    if (api.read_name)(
        std::ptr::null(),
        guid,
        std::ptr::null(),
        std::ptr::null(),
        buf.as_mut_ptr(),
        &mut size,
    ) == 0
    {
        let u16s: Vec<u16> = buf
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        let end = u16s.iter().position(|&c| c == 0).unwrap_or(u16s.len());
        let s = String::from_utf16_lossy(&u16s[..end]).trim().to_string();
        if !s.is_empty() {
            return s;
        }
    }
    guid_to_string(guid)
}

pub fn get_power_state() -> PowerState {
    let Some(api) = load_powrprof() else {
        return PowerState::default();
    };
    unsafe {
        let mut active_ptr: *mut GUID = std::ptr::null_mut();
        if (api.get_active)(std::ptr::null(), &mut active_ptr) != 0 || active_ptr.is_null() {
            return PowerState::default();
        }
        let active_guid = *active_ptr;
        let _ = LocalFree(HLOCAL(active_ptr as *mut _));

        let mut timeout_sec = 0u32;
        let _ = (api.read_ac)(
            std::ptr::null(),
            &active_guid,
            &GUID_VIDEO_SUBGROUP,
            &GUID_VIDEO_POWERDOWN_TIMEOUT,
            &mut timeout_sec,
        );

        let mut plans = Vec::new();
        let mut active_name = read_scheme_name(&api, &active_guid);

        for idx in 0..16u32 {
            let mut guid = GUID::zeroed();
            let mut sz = std::mem::size_of::<GUID>() as u32;
            let rc = (api.enumerate)(
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                ACCESS_SCHEME,
                idx,
                &mut guid as *mut GUID as *mut u8,
                &mut sz,
            );
            if rc != 0 {
                break;
            }
            let name = read_scheme_name(&api, &guid);
            let is_active = guid == active_guid;
            if is_active {
                active_name = name.clone();
            }
            plans.push(PowerPlanInfo {
                guid: guid_to_string(&guid),
                name,
                active: is_active,
            });
        }

        PowerState {
            supported: true,
            active_guid: guid_to_string(&active_guid),
            active_name,
            screen_timeout_sec: timeout_sec,
            plans,
        }
    }
}

pub fn set_power_plan(guid_str: &str) -> Result<(), String> {
    let api = load_powrprof().ok_or_else(|| "Windows Power API unavailable".to_string())?;
    let guid = parse_guid(guid_str).ok_or_else(|| "Invalid power plan GUID".to_string())?;
    unsafe {
        let rc = (api.set_active)(std::ptr::null(), &guid);
        if rc == 0 {
            Ok(())
        } else {
            Err(format!("Windows rejected power plan switch (code {})", rc))
        }
    }
}

pub fn set_screen_timeout_sec(seconds: u32) -> Result<(), String> {
    let api = load_powrprof().ok_or_else(|| "Windows Power API unavailable".to_string())?;
    unsafe {
        let mut active_ptr: *mut GUID = std::ptr::null_mut();
        if (api.get_active)(std::ptr::null(), &mut active_ptr) != 0 || active_ptr.is_null() {
            return Err("Could not query active Windows power scheme".into());
        }
        let active_guid = *active_ptr;
        let _ = LocalFree(HLOCAL(active_ptr as *mut _));

        let rc = (api.write_ac)(
            std::ptr::null(),
            &active_guid,
            &GUID_VIDEO_SUBGROUP,
            &GUID_VIDEO_POWERDOWN_TIMEOUT,
            seconds,
        );
        if rc != 0 {
            return Err(format!("Failed to set screen timeout (code {})", rc));
        }
        // Re-apply active scheme so Windows immediately activates the new timeout
        let _ = (api.set_active)(std::ptr::null(), &active_guid);
        Ok(())
    }
}
