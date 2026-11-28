use serde::Serialize;
use windows::Win32::Devices::Display::{
    DisplayConfigGetDeviceInfo, DisplayConfigSetDeviceInfo, GetDisplayConfigBufferSizes,
    QueryDisplayConfig, DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO,
    DISPLAYCONFIG_DEVICE_INFO_GET_SDR_WHITE_LEVEL, DISPLAYCONFIG_DEVICE_INFO_HEADER,
    DISPLAYCONFIG_DEVICE_INFO_SET_ADVANCED_COLOR_STATE, DISPLAYCONFIG_DEVICE_INFO_TYPE,
    DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO, DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_PATH_INFO,
    DISPLAYCONFIG_SDR_WHITE_LEVEL, DISPLAYCONFIG_SET_ADVANCED_COLOR_STATE, QDC_ONLY_ACTIVE_PATHS,
};

// Windows 10/11 CCD private packet for setting HDR "SDR content brightness" (matches Windows Settings slider)
const DISPLAYCONFIG_DEVICE_INFO_SET_SDR_WHITE_LEVEL: DISPLAYCONFIG_DEVICE_INFO_TYPE =
    DISPLAYCONFIG_DEVICE_INFO_TYPE(-18);

#[repr(C)]
struct DisplayConfigSetSdrWhiteLevel {
    header: DISPLAYCONFIG_DEVICE_INFO_HEADER,
    sdr_white_level: u32, // 1000 (80 nits = 0%) .. 6000 (480 nits = 100%)
    final_value: u8,
}

#[derive(Debug, Clone, Serialize)]
pub struct HdrState {
    pub supported: bool,
    pub enabled: bool,
    pub sdr_white_pct: u8, // 0..100% (Windows HDR "SDR content brightness")
}

impl Default for HdrState {
    fn default() -> Self {
        Self {
            supported: false,
            enabled: false,
            sdr_white_pct: 40,
        }
    }
}

fn raw_to_pct(raw: u32) -> u8 {
    let clamped = raw.clamp(1000, 6000);
    (((clamped - 1000) as f32 / 5000.0) * 100.0)
        .round()
        .clamp(0.0, 100.0) as u8
}

fn pct_to_raw(pct: u8) -> u32 {
    1000 + (pct.min(100) as u32) * 50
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
    let mut sdr_white_pct = 40u8;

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
                    let mut white = DISPLAYCONFIG_SDR_WHITE_LEVEL {
                        header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                            r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SDR_WHITE_LEVEL,
                            size: std::mem::size_of::<DISPLAYCONFIG_SDR_WHITE_LEVEL>() as u32,
                            adapterId: p.targetInfo.adapterId,
                            id: p.targetInfo.id,
                        },
                        ..Default::default()
                    };
                    if DisplayConfigGetDeviceInfo(&mut white.header) == 0 {
                        sdr_white_pct = raw_to_pct(white.SDRWhiteLevel);
                    }
                }
            }
        }
    }
    HdrState {
        supported,
        enabled,
        sdr_white_pct,
    }
}

/// Returns Ok((enabled, actually_changed)) so callers know whether DisplayPort mode renegotiated.
pub fn set_hdr_enabled(enable: bool) -> Result<(bool, bool), String> {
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
                continue;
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
    Ok((enable, changed))
}

/// Sets Windows HDR "SDR content brightness" (0..100%) on all HDR-active displays.
pub fn set_sdr_white_pct(pct: u8) -> Result<u8, String> {
    let clamped = pct.min(100);
    let raw = pct_to_raw(clamped);
    let paths = active_paths();
    let mut applied = false;

    unsafe {
        for p in &paths {
            let mut req = DisplayConfigSetSdrWhiteLevel {
                header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                    r#type: DISPLAYCONFIG_DEVICE_INFO_SET_SDR_WHITE_LEVEL,
                    size: std::mem::size_of::<DisplayConfigSetSdrWhiteLevel>() as u32,
                    adapterId: p.targetInfo.adapterId,
                    id: p.targetInfo.id,
                },
                sdr_white_level: raw,
                final_value: 1,
            };
            if DisplayConfigSetDeviceInfo(&req.header) == 0 {
                applied = true;
            }
        }
    }

    if applied {
        Ok(clamped)
    } else {
        Err("Failed to set HDR SDR content brightness".into())
    }
}
