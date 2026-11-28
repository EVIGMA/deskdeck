use serde::Serialize;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;
use windows::Win32::Devices::Display::{
    DestroyPhysicalMonitors, DisplayConfigGetDeviceInfo, GetDisplayConfigBufferSizes,
    GetNumberOfPhysicalMonitorsFromHMONITOR, GetPhysicalMonitorsFromHMONITOR,
    GetVCPFeatureAndVCPFeatureReply, QueryDisplayConfig, SetVCPFeature,
    DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME, DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
    DISPLAYCONFIG_DEVICE_INFO_HEADER, DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_PATH_INFO,
    DISPLAYCONFIG_SOURCE_DEVICE_NAME, DISPLAYCONFIG_TARGET_DEVICE_NAME, PHYSICAL_MONITOR,
    QDC_ONLY_ACTIVE_PATHS,
};
use windows::Win32::Foundation::{BOOL, LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFOEXW,
};

#[derive(Debug, Clone, Serialize)]
pub struct MonitorInfo {
    pub id: String,
    pub name: String,
    pub width: i32,
    pub height: i32,
    pub brightness: u32,
    pub max_brightness: u32,
    pub contrast: u32,
    pub max_contrast: u32,
    pub sharpness: Option<u32>,
    pub max_sharpness: u32,
    pub color_preset: Option<u32>,
    pub ddc_supported: bool,
}

#[derive(Clone)]
pub struct MonitorController {
    pending_writes: Arc<Mutex<HashMap<(String, u8), u32>>>,
    cached_monitors: Arc<Mutex<Vec<MonitorInfo>>>,
}

impl MonitorController {
    pub fn new() -> Self {
        let pending_writes: Arc<Mutex<HashMap<(String, u8), u32>>> =
            Arc::new(Mutex::new(HashMap::new()));
        let cached_monitors = Arc::new(Mutex::new(Vec::<MonitorInfo>::new()));

        let pending_bg = pending_writes.clone();
        let cache_bg = cached_monitors.clone();

        // Coalesced DDC/CI writer thread so slider drags stay instant & lag-free
        thread::spawn(move || loop {
            thread::sleep(Duration::from_millis(35));
            let batch: Vec<((String, u8), u32)> = {
                let mut guard = pending_bg.lock().unwrap();
                if guard.is_empty() {
                    continue;
                }
                guard.drain().collect()
            };
            for ((mon_id, vcp_code), value) in batch {
                let _ = apply_vcp_sync(&mon_id, vcp_code, value);
                if let Ok(mut list) = cache_bg.lock() {
                    for m in list.iter_mut() {
                        if m.id == mon_id || mon_id == "all" {
                            if vcp_code == 0x10 {
                                m.brightness = value.min(m.max_brightness);
                            } else if vcp_code == 0x12 {
                                m.contrast = value.min(m.max_contrast);
                            } else if vcp_code == 0x87 {
                                m.sharpness = Some(value.min(m.max_sharpness));
                            } else if vcp_code == 0x14 {
                                m.color_preset = Some(value);
                            }
                        }
                    }
                }
            }
        });

        let ctrl = Self {
            pending_writes,
            cached_monitors,
        };
        ctrl.refresh();
        ctrl
    }

    pub fn refresh(&self) -> Vec<MonitorInfo> {
        let list = enumerate_monitors_sync();
        if let Ok(mut guard) = self.cached_monitors.lock() {
            *guard = list.clone();
        }
        list
    }

    pub fn get_cached(&self) -> Vec<MonitorInfo> {
        let list = self.cached_monitors.lock().unwrap().clone();
        if list.is_empty() {
            self.refresh()
        } else {
            list
        }
    }

    pub fn set_brightness(&self, monitor_id: &str, value: u32) -> u32 {
        let clamped = value.min(100);
        if let Ok(mut list) = self.cached_monitors.lock() {
            for m in list.iter_mut() {
                if m.id == monitor_id || monitor_id == "all" {
                    m.brightness = clamped;
                }
            }
        }
        if let Ok(mut p) = self.pending_writes.lock() {
            p.insert((monitor_id.to_string(), 0x10), clamped);
        }
        clamped
    }

    pub fn set_contrast(&self, monitor_id: &str, value: u32) -> u32 {
        let clamped = value.min(100);
        if let Ok(mut list) = self.cached_monitors.lock() {
            for m in list.iter_mut() {
                if m.id == monitor_id || monitor_id == "all" {
                    m.contrast = clamped;
                }
            }
        }
        if let Ok(mut p) = self.pending_writes.lock() {
            p.insert((monitor_id.to_string(), 0x12), clamped);
        }
        clamped
    }

    pub fn set_sharpness(&self, monitor_id: &str, value: u32) -> u32 {
        let mut clamped = value;
        if let Ok(mut list) = self.cached_monitors.lock() {
            for m in list.iter_mut() {
                if m.id == monitor_id || monitor_id == "all" {
                    let cap = m.max_sharpness.max(10);
                    clamped = value.min(cap);
                    m.sharpness = Some(clamped);
                }
            }
        }
        if let Ok(mut p) = self.pending_writes.lock() {
            p.insert((monitor_id.to_string(), 0x87), clamped);
        }
        clamped
    }

    pub fn set_color_preset(&self, monitor_id: &str, preset: u32) {
        if let Ok(mut list) = self.cached_monitors.lock() {
            for m in list.iter_mut() {
                if m.id == monitor_id || monitor_id == "all" {
                    m.color_preset = Some(preset);
                }
            }
        }
        if let Ok(mut p) = self.pending_writes.lock() {
            p.insert((monitor_id.to_string(), 0x14), preset);
        }
    }

    pub fn sleep_monitors(&self) {
        if let Ok(mut p) = self.pending_writes.lock() {
            p.insert(("all".to_string(), 0xD6), 4); // VCP 0xD6 = 4 (DPM Standby)
        }
    }

    pub fn step_brightness_all(&self, delta: i32) -> u32 {
        let current = self
            .get_cached()
            .first()
            .map(|m| m.brightness as i32)
            .unwrap_or(50);
        let next = (current + delta).clamp(0, 100) as u32;
        self.set_brightness("all", next)
    }
}

fn query_friendly_names() -> HashMap<String, String> {
    let mut map = HashMap::new();
    unsafe {
        let mut path_count = 0u32;
        let mut mode_count = 0u32;
        if GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut path_count, &mut mode_count)
            .is_err()
        {
            return map;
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
            return map;
        }

        for p in &paths[..path_count as usize] {
            let mut src_name = DISPLAYCONFIG_SOURCE_DEVICE_NAME {
                header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                    r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
                    size: std::mem::size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32,
                    adapterId: p.sourceInfo.adapterId,
                    id: p.sourceInfo.id,
                },
                ..Default::default()
            };
            if DisplayConfigGetDeviceInfo(&mut src_name.header) != 0 {
                continue;
            }
            let gdi_name = utf16_to_string(&src_name.viewGdiDeviceName);

            let mut tgt_name = DISPLAYCONFIG_TARGET_DEVICE_NAME {
                header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                    r#type: DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
                    size: std::mem::size_of::<DISPLAYCONFIG_TARGET_DEVICE_NAME>() as u32,
                    adapterId: p.targetInfo.adapterId,
                    id: p.targetInfo.id,
                },
                ..Default::default()
            };
            if DisplayConfigGetDeviceInfo(&mut tgt_name.header) == 0 {
                let friendly = utf16_to_string(&tgt_name.monitorFriendlyDeviceName);
                if !friendly.is_empty() && !gdi_name.is_empty() {
                    map.insert(gdi_name, friendly);
                }
            }
        }
    }
    map
}

fn utf16_to_string(slice: &[u16]) -> String {
    let end = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
    String::from_utf16_lossy(&slice[..end]).trim().to_string()
}

struct EnumCtx {
    friendly_map: HashMap<String, String>,
    results: Vec<MonitorInfo>,
}

unsafe extern "system" fn enum_proc(
    hmon: HMONITOR,
    _hdc: HDC,
    rect: *mut RECT,
    lparam: LPARAM,
) -> BOOL {
    let ctx = &mut *(lparam.0 as *mut EnumCtx);
    let r = *rect;

    let mut mi = MONITORINFOEXW::default();
    mi.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
    let gdi_name = if GetMonitorInfoW(hmon, &mut mi.monitorInfo as *mut _ as *mut _).as_bool() {
        utf16_to_string(&mi.szDevice)
    } else {
        format!("DISPLAY_{}", ctx.results.len() + 1)
    };

    let friendly = ctx
        .friendly_map
        .get(&gdi_name)
        .cloned()
        .unwrap_or_else(|| gdi_name.clone());

    let mut count = 0u32;
    if GetNumberOfPhysicalMonitorsFromHMONITOR(hmon, &mut count).is_ok() && count > 0 {
        let mut phys = vec![PHYSICAL_MONITOR::default(); count as usize];
        if GetPhysicalMonitorsFromHMONITOR(hmon, &mut phys).is_ok() {
            for (idx, pm) in phys.iter().enumerate() {
                let mut cur_b = 50u32;
                let mut max_b = 100u32;
                let b_ok = GetVCPFeatureAndVCPFeatureReply(
                    pm.hPhysicalMonitor,
                    0x10,
                    None,
                    &mut cur_b,
                    Some(&mut max_b),
                ) != 0;

                let mut cur_c = 50u32;
                let mut max_c = 100u32;
                let _ = GetVCPFeatureAndVCPFeatureReply(
                    pm.hPhysicalMonitor,
                    0x12,
                    None,
                    &mut cur_c,
                    Some(&mut max_c),
                );

                let mut cur_s = 0u32;
                let mut max_s = 10u32;
                let s_ok = GetVCPFeatureAndVCPFeatureReply(
                    pm.hPhysicalMonitor,
                    0x87,
                    None,
                    &mut cur_s,
                    Some(&mut max_s),
                ) != 0
                    && max_s > 0;

                let mut cur_cp = 0u32;
                let mut max_cp = 0u32;
                let cp_ok = GetVCPFeatureAndVCPFeatureReply(
                    pm.hPhysicalMonitor,
                    0x14,
                    None,
                    &mut cur_cp,
                    Some(&mut max_cp),
                ) != 0;

                let id = format!("{}_{}", gdi_name, idx);
                ctx.results.push(MonitorInfo {
                    id,
                    name: friendly.clone(),
                    width: r.right - r.left,
                    height: r.bottom - r.top,
                    brightness: if max_b > 0 { (cur_b * 100) / max_b } else { cur_b },
                    max_brightness: 100,
                    contrast: if max_c > 0 { (cur_c * 100) / max_c } else { cur_c },
                    max_contrast: 100,
                    sharpness: if s_ok { Some(cur_s) } else { None },
                    max_sharpness: if s_ok { max_s } else { 10 },
                    color_preset: if cp_ok { Some(cur_cp) } else { None },
                    ddc_supported: b_ok,
                });
            }
            let _ = DestroyPhysicalMonitors(&phys);
        }
    }
    BOOL(1)
}

fn enumerate_monitors_sync() -> Vec<MonitorInfo> {
    let mut ctx = EnumCtx {
        friendly_map: query_friendly_names(),
        results: Vec::new(),
    };
    unsafe {
        let _ = EnumDisplayMonitors(
            HDC::default(),
            None,
            Some(enum_proc),
            LPARAM(&mut ctx as *mut EnumCtx as isize),
        );
    }
    ctx.results
}

struct WriteCtx {
    target_id: String,
    vcp_code: u8,
    value: u32,
}

unsafe extern "system" fn write_proc(
    hmon: HMONITOR,
    _hdc: HDC,
    _rect: *mut RECT,
    lparam: LPARAM,
) -> BOOL {
    let ctx = &mut *(lparam.0 as *mut WriteCtx);
    let mut mi = MONITORINFOEXW::default();
    mi.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
    let gdi_name = if GetMonitorInfoW(hmon, &mut mi.monitorInfo as *mut _ as *mut _).as_bool() {
        utf16_to_string(&mi.szDevice)
    } else {
        String::new()
    };

    let mut count = 0u32;
    if GetNumberOfPhysicalMonitorsFromHMONITOR(hmon, &mut count).is_ok() && count > 0 {
        let mut phys = vec![PHYSICAL_MONITOR::default(); count as usize];
        if GetPhysicalMonitorsFromHMONITOR(hmon, &mut phys).is_ok() {
            for (idx, pm) in phys.iter().enumerate() {
                let id = format!("{}_{}", gdi_name, idx);
                if ctx.target_id == "all" || ctx.target_id == id {
                    let ok = SetVCPFeature(pm.hPhysicalMonitor, ctx.vcp_code, ctx.value);
                    if ok == 0 {
                        // Monitor I2C/DDC bus may be momentarily busy after an HDR/SDR switch
                        std::thread::sleep(Duration::from_millis(120));
                        let _ = SetVCPFeature(pm.hPhysicalMonitor, ctx.vcp_code, ctx.value);
                    }
                }
            }
            let _ = DestroyPhysicalMonitors(&phys);
        }
    }
    BOOL(1)
}

fn apply_vcp_sync(target_id: &str, vcp_code: u8, value: u32) -> Result<(), String> {
    let mut ctx = WriteCtx {
        target_id: target_id.to_string(),
        vcp_code,
        value,
    };
    unsafe {
        let _ = EnumDisplayMonitors(
            HDC::default(),
            None,
            Some(write_proc),
            LPARAM(&mut ctx as *mut WriteCtx as isize),
        );
    }
    Ok(())
}
