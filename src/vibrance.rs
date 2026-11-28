use serde::Serialize;
use std::ffi::c_void;
use std::mem::size_of;
use windows::core::{PCSTR, PCWSTR};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

#[derive(Debug, Clone, Serialize)]
pub struct VibranceState {
    pub supported: bool,
    pub vendor: String,
    pub level: i32,
    pub min: i32,
    pub max: i32,
    pub default_level: i32,
}

impl Default for VibranceState {
    fn default() -> Self {
        Self {
            supported: false,
            vendor: String::new(),
            level: 50,
            min: 0,
            max: 100,
            default_level: 50,
        }
    }
}

#[repr(C)]
struct NvDvcInfoEx {
    version: u32,
    current_level: i32,
    min_level: i32,
    max_level: i32,
    default_level: i32,
}

type QueryInterfaceFn = unsafe extern "C" fn(u32) -> *const c_void;
type NvInitFn = unsafe extern "C" fn() -> i32;
type NvEnumDispFn = unsafe extern "C" fn(u32, *mut *mut c_void) -> i32;
type NvGetDvcExFn = unsafe extern "C" fn(*mut c_void, u32, *mut NvDvcInfoEx) -> i32;
type NvSetDvcExFn = unsafe extern "C" fn(*mut c_void, u32, *mut NvDvcInfoEx) -> i32;
type NvSetDvcFn = unsafe extern "C" fn(*mut c_void, u32, i32) -> i32;

const ID_INITIALIZE: u32 = 0x0150E828;
const ID_ENUM_DISP: u32 = 0x9ABDD40D;
const ID_GET_DVC_EX: u32 = 0x0E45002D;
const ID_SET_DVC_EX: u32 = 0x4A82C2B1;
const ID_SET_DVC: u32 = 0x172409B4;

struct NvApi {
    enum_disp: NvEnumDispFn,
    get_dvc_ex: NvGetDvcExFn,
    set_dvc_ex: Option<NvSetDvcExFn>,
    set_dvc: Option<NvSetDvcFn>,
}

fn load_nvapi() -> Option<NvApi> {
    unsafe {
        let dll_w: Vec<u16> = "nvapi64.dll\0".encode_utf16().collect();
        let hmod = LoadLibraryW(PCWSTR(dll_w.as_ptr())).ok()?;
        let qi_sym = GetProcAddress(hmod, PCSTR(b"nvapi_QueryInterface\0".as_ptr()))?;
        let qi: QueryInterfaceFn = std::mem::transmute(qi_sym);

        let init_ptr = qi(ID_INITIALIZE);
        if init_ptr.is_null() {
            return None;
        }
        let init_fn: NvInitFn = std::mem::transmute(init_ptr);
        if init_fn() != 0 {
            return None;
        }

        let enum_ptr = qi(ID_ENUM_DISP);
        let get_ptr = qi(ID_GET_DVC_EX);
        if enum_ptr.is_null() || get_ptr.is_null() {
            return None;
        }

        let set_ex_ptr = qi(ID_SET_DVC_EX);
        let set_ptr = qi(ID_SET_DVC);

        Some(NvApi {
            enum_disp: std::mem::transmute(enum_ptr),
            get_dvc_ex: std::mem::transmute(get_ptr),
            set_dvc_ex: if set_ex_ptr.is_null() {
                None
            } else {
                Some(std::mem::transmute(set_ex_ptr))
            },
            set_dvc: if set_ptr.is_null() {
                None
            } else {
                Some(std::mem::transmute(set_ptr))
            },
        })
    }
}

pub fn get_vibrance_state() -> VibranceState {
    let Some(api) = load_nvapi() else {
        return VibranceState::default();
    };
    unsafe {
        let mut hdisp: *mut c_void = std::ptr::null_mut();
        if (api.enum_disp)(0, &mut hdisp) != 0 || hdisp.is_null() {
            return VibranceState::default();
        }
        let mut info = NvDvcInfoEx {
            version: (size_of::<NvDvcInfoEx>() as u32) | (1 << 16),
            current_level: 50,
            min_level: 0,
            max_level: 100,
            default_level: 50,
        };
        if (api.get_dvc_ex)(hdisp, 0, &mut info) == 0 {
            return VibranceState {
                supported: true,
                vendor: "NVIDIA".into(),
                level: info.current_level,
                min: info.min_level,
                max: info.max_level,
                default_level: info.default_level,
            };
        }
    }
    VibranceState::default()
}

pub fn set_vibrance_level(level: i32) -> Result<i32, String> {
    let api = load_nvapi().ok_or_else(|| "NVIDIA Digital Vibrance unavailable".to_string())?;
    let clamped = level.clamp(0, 100);
    unsafe {
        let mut applied = false;
        for idx in 0..8u32 {
            let mut hdisp: *mut c_void = std::ptr::null_mut();
            if (api.enum_disp)(idx, &mut hdisp) != 0 || hdisp.is_null() {
                break;
            }
            let mut info = NvDvcInfoEx {
                version: (size_of::<NvDvcInfoEx>() as u32) | (1 << 16),
                current_level: clamped,
                min_level: 0,
                max_level: 100,
                default_level: 50,
            };
            if (api.get_dvc_ex)(hdisp, 0, &mut info) == 0 {
                let bounded = clamped.clamp(info.min_level, info.max_level);
                info.current_level = bounded;
                if let Some(set_ex) = api.set_dvc_ex {
                    if set_ex(hdisp, 0, &mut info) == 0 {
                        applied = true;
                        continue;
                    }
                }
                if let Some(set_legacy) = api.set_dvc {
                    let legacy_val = ((bounded - info.min_level) * 63)
                        / (info.max_level - info.min_level).max(1);
                    if set_legacy(hdisp, 0, legacy_val) == 0 {
                        applied = true;
                    }
                }
            }
        }
        if applied {
            Ok(clamped)
        } else {
            Err("Failed to update Digital Vibrance".into())
        }
    }
}
