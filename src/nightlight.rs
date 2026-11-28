use serde::Serialize;
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use windows::core::PCWSTR;
use windows::Win32::System::Registry::{
    RegCloseKey, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER,
    KEY_READ, KEY_WRITE, REG_BINARY, REG_VALUE_TYPE,
};

const STATE_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\CloudStore\Store\DefaultAccount\Current\default$windows.data.bluelightreduction.bluelightreductionstate\windows.data.bluelightreduction.bluelightreductionstate";
const SETTINGS_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\CloudStore\Store\DefaultAccount\Current\default$windows.data.bluelightreduction.settings\windows.data.bluelightreduction.settings";

const MIN_KELVIN: u16 = 1200; // 100% warm
const MAX_KELVIN: u16 = 6500; // 0% neutral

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

fn bump_timestamp(data: &mut [u8]) {
    // CloudStore stores an incremented varint timestamp starting at byte 10
    for i in 10..15 {
        if i < data.len() && data[i] != 0xFF {
            data[i] = data[i].wrapping_add(1);
            break;
        }
    }
}

fn is_enabled_from_bytes(data: &[u8]) -> bool {
    data.len() >= 25 && data[18] == 0x15 && data[23] == 0x10 && data[24] == 0x00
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
    // Locate tag sequence 0xCF 0x28 followed by [lo, hi] encoding Kelvin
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
    let settings_bytes = read_reg_binary(SETTINGS_KEY);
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

pub fn set_night_light_enabled(enable: bool) -> Result<bool, String> {
    let mut data =
        read_reg_binary(STATE_KEY).ok_or_else(|| "Windows Night Light key not found".to_string())?;
    let currently = is_enabled_from_bytes(&data);
    if currently == enable {
        return Ok(enable);
    }

    if enable {
        // Turn ON: insert [0x10, 0x00] at byte 23 and set length byte [18] to 0x15
        if data.len() < 25 {
            return Err("Unexpected Night Light state layout".into());
        }
        data[18] = 0x15;
        data.insert(23, 0x10);
        data.insert(24, 0x00);
        bump_timestamp(&mut data);
    } else {
        // Turn OFF: remove [0x10, 0x00] at bytes 23..25 and set length byte [18] to 0x13
        if data.len() < 26 {
            return Err("Unexpected Night Light state layout".into());
        }
        data[18] = 0x13;
        data.remove(24);
        data.remove(23);
        bump_timestamp(&mut data);
    }

    write_reg_binary(STATE_KEY, &data)?;
    Ok(enable)
}

pub fn set_night_light_strength(strength: u8) -> Result<u8, String> {
    let mut data = read_reg_binary(SETTINGS_KEY)
        .ok_or_else(|| "Windows Night Light settings not found".to_string())?;
    let clamped = strength.min(100);
    let kelvin = strength_to_kelvin(clamped);
    let lo = (((kelvin & 0x3F) << 1) | 0x80) as u8;
    let hi = (kelvin >> 6) as u8;

    let mut updated = false;
    for i in 0..data.len().saturating_sub(3) {
        if data[i] == 0xCF && data[i + 1] == 0x28 {
            data[i + 2] = lo;
            data[i + 3] = hi;
            updated = true;
            break;
        }
    }
    if !updated {
        return Err("Night Light color temperature marker not found".into());
    }
    bump_timestamp(&mut data);
    write_reg_binary(SETTINGS_KEY, &data)?;
    Ok(clamped)
}
