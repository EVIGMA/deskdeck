use serde::Serialize;
use windows::core::{PCSTR, PCWSTR};
use windows::Win32::Devices::DeviceAndDriverInstallation::{
    SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInterfaces, SetupDiGetClassDevsW,
    SetupDiGetDeviceInterfaceDetailW, DIGCF_DEVICEINTERFACE, DIGCF_PRESENT,
    SP_DEVICE_INTERFACE_DATA, SP_DEVICE_INTERFACE_DETAIL_DATA_W,
};
use windows::Win32::Devices::HumanInterfaceDevice::{
    HidD_GetAttributes, HidD_GetHidGuid, HidD_GetProductString, HIDD_ATTRIBUTES,
};
use windows::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

#[derive(Debug, Clone, Serialize)]
pub struct ControllerInfo {
    pub name: String,
    pub kind: String, // "xbox" | "dualsense" | "dualshock"
    pub battery_pct: Option<u8>,
    pub wired: bool,
}

#[repr(C)]
#[derive(Default)]
struct XInputGamepad {
    w_buttons: u16,
    b_left_trigger: u8,
    b_right_trigger: u8,
    s_thumb_lx: i16,
    s_thumb_ly: i16,
    s_thumb_rx: i16,
    s_thumb_ry: i16,
}

#[repr(C)]
#[derive(Default)]
struct XInputState {
    dw_packet_number: u32,
    gamepad: XInputGamepad,
}

#[repr(C)]
#[derive(Default)]
struct XInputBatteryInfo {
    battery_type: u8,
    battery_level: u8,
}

type XInputGetStateFn = unsafe extern "system" fn(u32, *mut XInputState) -> u32;
type XInputGetBatFn = unsafe extern "system" fn(u32, u8, *mut XInputBatteryInfo) -> u32;

const BATTERY_TYPE_WIRED: u8 = 0x01;
const BATTERY_TYPE_ALKALINE: u8 = 0x02;
const BATTERY_TYPE_NIMH: u8 = 0x03;

fn scan_xinput_controllers() -> Vec<ControllerInfo> {
    let mut found = Vec::new();
    unsafe {
        let hmod = ["xinput1_4.dll\0", "xinput1_3.dll\0"]
            .iter()
            .find_map(|name| {
                let w: Vec<u16> = name.encode_utf16().collect();
                LoadLibraryW(PCWSTR(w.as_ptr())).ok()
            });
        let Some(hmod) = hmod else {
            return found;
        };
        let Some(get_state_sym) = GetProcAddress(hmod, PCSTR(b"XInputGetState\0".as_ptr())) else {
            return found;
        };
        let get_state: XInputGetStateFn = std::mem::transmute(get_state_sym);
        let get_bat: Option<XInputGetBatFn> =
            GetProcAddress(hmod, PCSTR(b"XInputGetBatteryInformation\0".as_ptr()))
                .map(|s| std::mem::transmute(s));

        for slot in 0..4u32 {
            let mut st = XInputState::default();
            if get_state(slot, &mut st) != 0 {
                continue;
            }
            let mut wired = true;
            let mut pct = None;
            if let Some(gb) = get_bat {
                let mut bi = XInputBatteryInfo::default();
                if gb(slot, 0, &mut bi) == 0 {
                    match bi.battery_type {
                        BATTERY_TYPE_WIRED => {
                            wired = true;
                            pct = None;
                        }
                        BATTERY_TYPE_ALKALINE | BATTERY_TYPE_NIMH => {
                            wired = false;
                            pct = Some(match bi.battery_level {
                                0 => 10,
                                1 => 30,
                                2 => 65,
                                _ => 100,
                            });
                        }
                        _ => {}
                    }
                }
            }
            found.push(ControllerInfo {
                name: if slot == 0 {
                    "Xbox Controller".into()
                } else {
                    format!("Xbox Controller {}", slot + 1)
                },
                kind: "xbox".into(),
                battery_pct: pct,
                wired,
            });
        }
    }
    found
}

fn scan_sony_hid_controllers() -> Vec<ControllerInfo> {
    let mut found = Vec::new();
    let mut seen_pids = Vec::new();
    unsafe {
        let hid_guid = HidD_GetHidGuid();
        let Ok(dev_info) = SetupDiGetClassDevsW(
            Some(&hid_guid),
            None,
            None,
            DIGCF_PRESENT | DIGCF_DEVICEINTERFACE,
        ) else {
            return found;
        };

        let mut idx = 0u32;
        loop {
            let mut iface = SP_DEVICE_INTERFACE_DATA {
                cbSize: std::mem::size_of::<SP_DEVICE_INTERFACE_DATA>() as u32,
                ..Default::default()
            };
            if SetupDiEnumDeviceInterfaces(dev_info, None, &hid_guid, idx, &mut iface).is_err() {
                break;
            }
            idx += 1;

            let mut req_size = 0u32;
            let _ = SetupDiGetDeviceInterfaceDetailW(
                dev_info,
                &iface,
                None,
                0,
                Some(&mut req_size),
                None,
            );
            if req_size == 0 || req_size > 4096 {
                continue;
            }
            let mut buf = vec![0u8; req_size as usize];
            let detail = buf.as_mut_ptr() as *mut SP_DEVICE_INTERFACE_DETAIL_DATA_W;
            (*detail).cbSize = std::mem::size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
            if SetupDiGetDeviceInterfaceDetailW(
                dev_info,
                &iface,
                Some(detail),
                req_size,
                None,
                None,
            )
            .is_err()
            {
                continue;
            }

            let path_ptr = std::ptr::addr_of!((*detail).DevicePath) as *const u16;
            let mut len = 0usize;
            while *path_ptr.add(len) != 0 {
                len += 1;
            }
            let path_u16 = std::slice::from_raw_parts(path_ptr, len);
            let path_low = String::from_utf16_lossy(path_u16).to_lowercase();
            // Only inspect Sony Interactive Entertainment gamepads (VID_054C)
            if !path_low.contains("vid_054c") && !path_low.contains("054c") {
                continue;
            }

            let mut wide_z = path_u16.to_vec();
            wide_z.push(0);
            let Ok(handle) = CreateFileW(
                PCWSTR(wide_z.as_ptr()),
                0,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                None,
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL,
                None,
            ) else {
                continue;
            };
            if handle == INVALID_HANDLE_VALUE {
                continue;
            }

            let mut attrs = HIDD_ATTRIBUTES {
                Size: std::mem::size_of::<HIDD_ATTRIBUTES>() as u32,
                ..Default::default()
            };
            if HidD_GetAttributes(handle, &mut attrs).as_bool() && attrs.VendorID == 0x054C {
                let (default_name, kind) = match attrs.ProductID {
                    0x0CE6 => ("DualSense", "dualsense"),
                    0x0DF2 => ("DualSense Edge", "dualsense"),
                    0x05C4 | 0x09CC => ("DualShock 4", "dualshock"),
                    _ => {
                        let _ = CloseHandle(handle);
                        continue;
                    }
                };
                if !seen_pids.contains(&attrs.ProductID) {
                    seen_pids.push(attrs.ProductID);
                    let mut prod = [0u16; 128];
                    let name = if HidD_GetProductString(
                        handle,
                        prod.as_mut_ptr() as *mut _,
                        (prod.len() * 2) as u32,
                    )
                    .as_bool()
                    {
                        let end = prod.iter().position(|&c| c == 0).unwrap_or(prod.len());
                        let s = String::from_utf16_lossy(&prod[..end]).trim().to_string();
                        if s.is_empty() {
                            default_name.to_string()
                        } else {
                            s
                        }
                    } else {
                        default_name.to_string()
                    };
                    let is_bt = path_low.contains("bth") || path_low.contains("{00001124");
                    found.push(ControllerInfo {
                        name,
                        kind: kind.into(),
                        battery_pct: None,
                        wired: !is_bt,
                    });
                }
            }
            let _ = CloseHandle(handle);
        }
        let _ = SetupDiDestroyDeviceInfoList(dev_info);
    }
    found
}

pub fn get_controllers() -> Vec<ControllerInfo> {
    let mut list = scan_xinput_controllers();
    list.extend(scan_sony_hid_controllers());
    list
}
