use serde::Serialize;
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};
use windows::core::PCWSTR;
use windows::Win32::System::Registry::{
    RegCloseKey, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER,
    KEY_READ, KEY_WRITE, REG_BINARY, REG_VALUE_TYPE,
};

const STATE_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\CloudStore\Store\DefaultAccount\Current\default$windows.data.bluelightreduction.bluelightreductionstate\windows.data.bluelightreduction.bluelightreductionstate";
const STATE_PER_DEV_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\CloudStore\Store\DefaultAccount\Current\default$windows.data.bluelightreduction.bluelightreductionstateperdevice\windows.data.bluelightreduction.bluelightreductionstateperdevice";
const SETTINGS_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\CloudStore\Store\DefaultAccount\Current\default$windows.data.bluelightreduction.settings\windows.data.bluelightreduction.settings";
const SETTINGS_PER_DEV_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\CloudStore\Store\DefaultAccount\Current\default$windows.data.bluelightreduction.settingsperdevice\windows.data.bluelightreduction.settingsperdevice";

const MIN_KELVIN: u16 = 1200; // 100% warm
const MAX_KELVIN: u16 = 6500; // 0% neutral

static LAST_TS: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, Serialize)]
pub struct NightLightState {
    pub supported: bool,
    pub enabled: bool,
    pub strength: u8, // 0..100 (%)
}

fn to_wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

fn read_reg_binary(subkey: &str) -> Option<Vec<u8>> {
    unsafe {
        let mut hkey = HKEY::default();
        let sk = to_wide(subkey);
        if RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(sk.as_ptr()), 0, KEY_READ, &mut hkey).is_err() {
            return None;
        }
        let val = to_wide("Data");
        let mut ty = REG_VALUE_TYPE(0);
        let mut size = 0u32;
        if RegQueryValueExW(hkey, PCWSTR(val.as_ptr()), None, Some(&mut ty), None, Some(&mut size)).is_err()
            || size == 0
        {
            let _ = RegCloseKey(hkey);
            return None;
        }
        let mut buf = vec![0u8; size as usize];
        let ok = RegQueryValueExW(
            hkey,
            PCWSTR(val.as_ptr()),
            None,
            Some(&mut ty),
            Some(buf.as_mut_ptr()),
            Some(&mut size),
        )
        .is_ok();
        let _ = RegCloseKey(hkey);
        if ok {
            buf.truncate(size as usize);
            Some(buf)
        } else {
            None
        }
    }
}

fn write_reg_binary(subkey: &str, data: &[u8]) -> Result<(), String> {
    unsafe {
        let mut hkey = HKEY::default();
        let sk = to_wide(subkey);
        RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(sk.as_ptr()), 0, KEY_WRITE, &mut hkey)
            .ok()
            .map_err(|e| e.to_string())?;
        let val = to_wide("Data");
        let res = RegSetValueExW(hkey, PCWSTR(val.as_ptr()), 0, REG_BINARY, Some(data))
            .ok()
            .map_err(|e| e.to_string());
        let _ = RegCloseKey(hkey);
        res
    }
}

fn next_monotonic_unix_ts() -> u64 {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(1_700_000_000);
    let mut prev = LAST_TS.load(Ordering::Relaxed);
    loop {
        let next = if now > prev { now } else { prev + 1 };
        match LAST_TS.compare_exchange_weak(prev, next, Ordering::SeqCst, Ordering::Relaxed) {
            Ok(_) => return next,
            Err(actual) => prev = actual,
        }
    }
}

/// Write a valid 5-byte LEB128 Unix epoch timestamp at bytes 10..15 of a CloudStore blob.
/// Never overflows or breaks LEB128 continuation bits (0x80) like byte-by-byte increment did.
fn stamp_leb128_timestamp(data: &mut [u8]) {
    if data.len() < 15 {
        return;
    }
    let ts = next_monotonic_unix_ts();
    data[10] = ((ts & 0x7F) as u8) | 0x80;
    data[11] = (((ts >> 7) & 0x7F) as u8) | 0x80;
    data[12] = (((ts >> 14) & 0x7F) as u8) | 0x80;
    data[13] = (((ts >> 21) & 0x7F) as u8) | 0x80;
    data[14] = ((ts >> 28) & 0x7F) as u8;
}

fn is_enabled_from_bytes(data: &[u8]) -> bool {
    data.len() >= 25 && data[23] == 0x10 && data[24] == 0x00
}

fn kelvin_to_strength(kelvin: u16) -> u8 {
    let k = kelvin.clamp(MIN_KELVIN, MAX_KELVIN);
    let pct = ((MAX_KELVIN - k) as f32 / (MAX_KELVIN - MIN_KELVIN) as f32) * 100.0;
    pct.round().clamp(0.0, 100.0) as u8
}

fn strength_to_kelvin(strength: u8) -> u16 {
    let s = strength.min(100) as f32 / 100.0;
    let k = MAX_KELVIN as f32 - s * (MAX_KELVIN - MIN_KELVIN) as f32;
    (k.round() as u16).clamp(MIN_KELVIN, MAX_KELVIN)
}

fn read_strength_from_settings(data: &[u8]) -> u8 {
    for i in 0..data.len().saturating_sub(3) {
        if data[i] == 0xCF && data[i + 1] == 0x28 {
            let lo = data[i + 2] as u16;
            let hi = data[i + 3] as u16;
            let kelvin = (hi << 6) | ((lo.saturating_sub(0x80)) >> 1);
            return kelvin_to_strength(kelvin);
        }
    }
    50
}

pub fn get_night_light_state() -> NightLightState {
    let state_bytes = read_reg_binary(STATE_KEY);
    let settings_bytes = read_reg_binary(SETTINGS_KEY)
        .or_else(|| read_reg_binary(SETTINGS_PER_DEV_KEY));
    let supported = state_bytes.is_some();
    let enabled = state_bytes
        .as_deref()
        .map(is_enabled_from_bytes)
        .unwrap_or(false);
    let strength = settings_bytes
        .as_deref()
        .map(read_strength_from_settings)
        .unwrap_or(50);

    NightLightState {
        supported,
        enabled,
        strength,
    }
}

fn patch_state_blob(data: &mut Vec<u8>, enable: bool) -> Result<(), String> {
    let currently = is_enabled_from_bytes(data);
    if currently != enable {
        if enable {
            if data.len() < 25 {
                return Err("Unexpected Night Light state layout".into());
            }
            data[18] = data[18].saturating_add(2);
            data.insert(23, 0x10);
            data.insert(24, 0x00);
        } else {
            if data.len() < 26 {
                return Err("Unexpected Night Light state layout".into());
            }
            data[18] = data[18].saturating_sub(2);
            data.remove(24);
            data.remove(23);
        }
    }
    stamp_leb128_timestamp(data);
    Ok(())
}

pub fn set_night_light_enabled(enable: bool) -> Result<bool, String> {
    let mut data =
        read_reg_binary(STATE_KEY).ok_or_else(|| "Windows Night Light key not found".to_string())?;
    patch_state_blob(&mut data, enable)?;
    write_reg_binary(STATE_KEY, &data)?;

    // Also mirror to per-device state key on Windows 11 24H2+/26H2 if present
    if let Some(mut pd) = read_reg_binary(STATE_PER_DEV_KEY) {
        if patch_state_blob(&mut pd, enable).is_ok() {
            let _ = write_reg_binary(STATE_PER_DEV_KEY, &pd);
        }
    }
    Ok(enable)
}

fn patch_settings_kelvin(data: &mut Vec<u8>, kelvin: u16) -> Result<(), String> {
    let lo = (((kelvin & 0x3F) << 1) | 0x80) as u8;
    let hi = (kelvin >> 6) as u8;

    for i in 0..data.len().saturating_sub(3) {
        if data[i] == 0xCF && data[i + 1] == 0x28 {
            data[i + 2] = lo;
            data[i + 3] = hi;
            stamp_leb128_timestamp(data);
            return Ok(());
        }
    }

    // If CF 28 wasn't present yet (fresh Windows default), insert [CF, 28, lo, hi] before CA 32
    for i in 20..data.len().saturating_sub(1) {
        if data[i] == 0xCA && data[i + 1] == 0x32 {
            data.splice(i..i, [0xCF, 0x28, lo, hi]);
            if data.len() > 18 {
                data[18] = data[18].saturating_add(4);
            }
            stamp_leb128_timestamp(data);
            return Ok(());
        }
    }

    Err("Night Light color temperature marker not found".into())
}

pub fn set_night_light_strength(strength: u8) -> Result<u8, String> {
    let clamped = strength.min(100);
    let kelvin = strength_to_kelvin(clamped);

    let mut data = read_reg_binary(SETTINGS_KEY)
        .ok_or_else(|| "Windows Night Light settings not found".to_string())?;
    patch_settings_kelvin(&mut data, kelvin)?;
    write_reg_binary(SETTINGS_KEY, &data)?;

    // Mirror to Windows 11 per-device settings key if present
    if let Some(mut pd) = read_reg_binary(SETTINGS_PER_DEV_KEY) {
        if patch_settings_kelvin(&mut pd, kelvin).is_ok() {
            let _ = write_reg_binary(SETTINGS_PER_DEV_KEY, &pd);
        }
    }

    // If Night Light is currently ON, touch the state timestamp so Windows immediately
    // re-evaluates the updated color temperature live!
    if let Some(mut st) = read_reg_binary(STATE_KEY) {
        if is_enabled_from_bytes(&st) {
            stamp_leb128_timestamp(&mut st);
            let _ = write_reg_binary(STATE_KEY, &st);
            if let Some(mut st_pd) = read_reg_binary(STATE_PER_DEV_KEY) {
                if is_enabled_from_bytes(&st_pd) {
                    stamp_leb128_timestamp(&mut st_pd);
                    let _ = write_reg_binary(STATE_PER_DEV_KEY, &st_pd);
                }
            }
        }
    }

    Ok(clamped)
}
