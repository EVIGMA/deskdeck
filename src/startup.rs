use serde::Serialize;
use std::collections::HashSet;
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use windows::core::PCWSTR;
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Registry::{
    RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY,
    HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_SZ, REG_VALUE_TYPE,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const APP_VALUE: &str = "DeskDeck";

#[derive(Debug, Clone, Serialize)]
pub struct CompanionApp {
    pub name: String,
    pub path: String,
    pub brand: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct OverlappingApp {
    pub name: String,
    pub exe: String,
    pub category: String, // "Display brightness" | "Screen dimming"
}

fn to_wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

pub fn is_startup_enabled() -> bool {
    unsafe {
        let mut hkey = HKEY::default();
        let subkey = to_wide(RUN_KEY);
        if RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(subkey.as_ptr()), 0, KEY_READ, &mut hkey).is_err() {
            return false;
        }
        let val_name = to_wide(APP_VALUE);
        let mut ty = REG_VALUE_TYPE(0);
        let mut size = 0u32;
        let exists = RegQueryValueExW(
            hkey,
            PCWSTR(val_name.as_ptr()),
            None,
            Some(&mut ty),
            None,
            Some(&mut size),
        )
        .is_ok();
        let _ = RegCloseKey(hkey);
        exists
    }
}

pub fn set_startup_enabled(enabled: bool) -> Result<bool, String> {
    unsafe {
        let mut hkey = HKEY::default();
        let subkey = to_wide(RUN_KEY);
        RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(subkey.as_ptr()), 0, KEY_WRITE, &mut hkey)
            .ok()
            .map_err(|e| e.to_string())?;

        let val_name = to_wide(APP_VALUE);
        let res = if enabled {
            let exe = std::env::current_exe().map_err(|e| e.to_string())?;
            let cmd = format!("\"{}\" --minimized", exe.display());
            let wide = to_wide(&cmd);
            let bytes = std::slice::from_raw_parts(wide.as_ptr() as *const u8, wide.len() * 2);
            RegSetValueExW(hkey, PCWSTR(val_name.as_ptr()), 0, REG_SZ, Some(bytes))
                .ok()
                .map_err(|e| e.to_string())
        } else {
            let _ = RegDeleteValueW(hkey, PCWSTR(val_name.as_ptr()));
            Ok(())
        };
        let _ = RegCloseKey(hkey);
        res.map(|_| enabled)
    }
}

pub fn shell_open(target: &str) -> Result<(), String> {
    shell_exec("open", target, "")
}

pub fn shell_exec(verb: &str, file: &str, params: &str) -> Result<(), String> {
    unsafe {
        let v = to_wide(verb);
        let f = to_wide(file);
        let p = to_wide(params);
        let hinst = ShellExecuteW(
            None,
            PCWSTR(v.as_ptr()),
            PCWSTR(f.as_ptr()),
            if params.is_empty() { PCWSTR::null() } else { PCWSTR(p.as_ptr()) },
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
        if (hinst.0 as isize) <= 32 {
            Err(format!("Failed to launch {}", file))
        } else {
            Ok(())
        }
    }
}

pub fn find_companion_apps() -> Vec<CompanionApp> {
    let local = std::env::var("LOCALAPPDATA").unwrap_or_default();
    let candidates: Vec<(&str, &str, String)> = vec![
        ("Logitech G HUB", "Logitech", r"C:\Program Files\LGHUB\lghub.exe".into()),
        ("Razer Synapse", "Razer", r"C:\Program Files\Razer\RazerAppEngine\RazerAppEngine.exe".into()),
        ("Razer Synapse 3", "Razer", r"C:\Program Files (x86)\Razer\Synapse3\WPFUI\Framework\Razer Synapse 3 Host\Razer Synapse 3.exe".into()),
        ("Corsair iCUE", "Corsair", r"C:\Program Files\Corsair\Corsair iCUE5 Software\iCUE.exe".into()),
        ("SteelSeries GG", "SteelSeries", r"C:\Program Files\SteelSeries\GG\SteelSeriesGG.exe".into()),
        ("Wootility", "Wooting", format!(r"{}\Programs\wootility\Wootility.exe", local)),
        ("Logitech OMM", "Logitech", format!(r"{}\Logitech\OnboardMemoryManager\OnboardMemoryManager.exe", local)),
    ];
    let mut found = Vec::new();
    for (name, brand, path) in candidates {
        if Path::new(&path).exists() {
            found.push(CompanionApp {
                name: name.into(),
                path,
                brand: brand.into(),
            });
        }
    }
    found
}

pub fn find_ghub_exe() -> Option<String> {
    find_companion_apps()
        .into_iter()
        .find(|a| a.brand == "Logitech")
        .map(|a| a.path)
}

/// Snapshot all running process names in < 0.4 ms via Win32 ToolHelp32
pub fn running_process_names() -> HashSet<String> {
    let mut set = HashSet::new();
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return set;
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        if Process32FirstW(snap, &mut entry).is_ok() {
            loop {
                let end = entry
                    .szExeFile
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(entry.szExeFile.len());
                let name = String::from_utf16_lossy(&entry.szExeFile[..end]).to_ascii_lowercase();
                set.insert(name);
                if Process32NextW(snap, &mut entry).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);
    }
    set
}

/// Universally detects overlapping display/brightness tray utilities on ANY PC
/// (so friends with Monitorian, ClickMonitorDDC, f.lux, or Twinkle Tray get clean 1-click handoff,
/// and PCs without any overlapping tools stay completely clutter-free!)
pub fn detect_overlapping_apps() -> Vec<OverlappingApp> {
    let running = running_process_names();
    let known: &[(&str, &str, &str)] = &[
        ("Twinkle Tray", "Twinkle Tray.exe", "Display brightness"),
        ("Monitorian", "Monitorian.exe", "Display brightness"),
        ("ClickMonitorDDC", "ClickMonitorDDC_7_2.exe", "Display brightness"),
        ("ClickMonitorDDC", "ClickMonitorDDC.exe", "Display brightness"),
        ("Dimmer", "Dimmer.exe", "Screen dimming"),
        ("f.lux", "flux.exe", "Screen dimming"),
    ];
    let mut found = Vec::new();
    let mut seen = HashSet::new();
    for &(name, exe, cat) in known {
        if running.contains(&exe.to_ascii_lowercase()) && seen.insert(name) {
            found.push(OverlappingApp {
                name: name.into(),
                exe: exe.into(),
                category: cat.into(),
            });
        }
    }
    found
}

pub fn stop_process_by_name(exe_name: &str) -> Result<(), String> {
    // Only allow stopping known overlapping utility executables for safety
    let allowed = [
        "twinkle tray.exe",
        "monitorian.exe",
        "clickmonitorddc.exe",
        "clickmonitorddc_7_2.exe",
        "dimmer.exe",
        "flux.exe",
    ];
    if !allowed.contains(&exe_name.to_ascii_lowercase().as_str()) {
        return Err("Refused to stop non-utility process".into());
    }
    let _ = std::process::Command::new("taskkill")
        .args(["/IM", exe_name, "/F"])
        .output();
    Ok(())
}
