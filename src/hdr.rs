use serde::Serialize;
use windows::Win32::Devices::Display::{
    DisplayConfigGetDeviceInfo, DisplayConfigSetDeviceInfo, GetDisplayConfigBufferSizes,
    QueryDisplayConfig, DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO,
    DISPLAYCONFIG_DEVICE_INFO_HEADER, DISPLAYCONFIG_DEVICE_INFO_SET_ADVANCED_COLOR_STATE,
    DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO, DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_PATH_INFO,
    DISPLAYCONFIG_SET_ADVANCED_COLOR_STATE, QDC_ONLY_ACTIVE_PATHS,
};

#[derive(Debug, Clone, Serialize, Default)]
pub struct HdrState {
    pub supported: bool,
    pub enabled: bool,
}

fn active_paths() -> Vec<DISPLAYCONFIG_PATH_INFO> {
    unsafe {
        let mut path_count = 0u32;
        let mut mode_count = 0u32;
        if GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut path_count, &mut mode_count)
            .is_err()
            || path_count == 0
        {
            return Vec::new();
        }
        let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); path_count as usize];
        let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); mode_count as usize];
        if QueryDisplayConfig(
            QDC_ONLY_ACTIVE_PATHS,
            &mut path_count,
            paths.as_mut_ptr(),
            &mut mode_count,
            modes.as_mut_ptr(),
            None,
        )
        .is_err()
        {
            return Vec::new();
        }
        paths.truncate(path_count as usize);
        paths
    }
}

pub fn get_hdr_state() -> HdrState {
    let paths = active_paths();
    let mut supported = false;
    let mut enabled = false;
    unsafe {
        for p in &paths {
            let mut info = DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO {
                header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                    r#type: DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO,
                    size: std::mem::size_of::<DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO>() as u32,
                    adapterId: p.targetInfo.adapterId,
                    id: p.targetInfo.id,
                },
                ..Default::default()
            };
            if DisplayConfigGetDeviceInfo(&mut info.header) == 0 {
                let bits = info.Anonymous.value;
                if (bits & 0x1) != 0 {
                    supported = true;
                    if (bits & 0x2) != 0 {
                        enabled = true;
                    }
                }
            }
        }
    }
    HdrState { supported, enabled }
}

pub fn set_hdr_enabled(enable: bool) -> Result<bool, String> {
    let paths = active_paths();
    let mut any_supported = false;
    let mut changed = false;

    unsafe {
        for p in &paths {
            let mut info = DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO {
                header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                    r#type: DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO,
                    size: std::mem::size_of::<DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO>() as u32,
                    adapterId: p.targetInfo.adapterId,
                    id: p.targetInfo.id,
                },
                ..Default::default()
            };
            if DisplayConfigGetDeviceInfo(&mut info.header) != 0 {
                continue;
            }
            let bits = info.Anonymous.value;
            let is_sup = (bits & 0x1) != 0;
            let is_en = (bits & 0x2) != 0;
            if !is_sup {
                continue;
            }
            any_supported = true;
            if is_en == enable {
                continue; // Skip no-op writes so screen never flickers unnecessarily
            }
            let mut set_state = DISPLAYCONFIG_SET_ADVANCED_COLOR_STATE {
                header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                    r#type: DISPLAYCONFIG_DEVICE_INFO_SET_ADVANCED_COLOR_STATE,
                    size: std::mem::size_of::<DISPLAYCONFIG_SET_ADVANCED_COLOR_STATE>() as u32,
                    adapterId: p.targetInfo.adapterId,
                    id: p.targetInfo.id,
                },
                ..Default::default()
            };
            set_state.Anonymous.value = if enable { 1 } else { 0 };
            if DisplayConfigSetDeviceInfo(&set_state.header) == 0 {
                changed = true;
            }
        }
    }

    if !any_supported {
        return Err("HDR is not supported on this display".into());
    }
    let _ = changed;
    Ok(enable)
}
