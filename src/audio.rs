use serde::Serialize;
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use windows::core::{GUID, HRESULT, IUnknown, IUnknown_Vtbl, PCWSTR, PWSTR};
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{
    eCapture, eCommunications, eConsole, eMultimedia, eRender, EDataFlow, IMMDevice,
    IMMDeviceEnumerator, MMDeviceEnumerator, DEVICE_STATE_ACTIVE,
};
use windows::Win32::System::Com::StructuredStorage::PropVariantToStringAlloc;
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_ALL, COINIT_APARTMENTTHREADED,
    STGM_READ,
};
use windows::Win32::System::Registry::{
    RegCloseKey, RegEnumKeyExW, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_LOCAL_MACHINE,
    KEY_READ, REG_VALUE_TYPE,
};

#[derive(Debug, Clone, Serialize)]
pub struct AudioEndpoint {
    pub id: String,
    pub name: String,
    pub is_default: bool,
    pub volume: u32,
    pub muted: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct Xm6Status {
    pub detected: bool,
    pub device_name: String,
    pub pc_le_audio_driver_ready: bool,
    pub windows_le_audio_enabled: bool,
    pub device_supports_le_audio: bool,
    pub device_supports_classic: bool,
    pub hands_free_state: String, // "disabled" | "enabled" | "not_found"
    pub hands_free_instance_id: Option<String>,
    pub mode_label: String,
    pub is_mic_safe_stereo: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct AudioState {
    pub outputs: Vec<AudioEndpoint>,
    pub inputs: Vec<AudioEndpoint>,
    pub default_output_id: Option<String>,
    pub default_output_name: String,
    pub master_volume: u32,
    pub master_muted: bool,
    pub default_input_id: Option<String>,
    pub default_input_name: String,
    pub mic_volume: u32,
    pub mic_muted: bool,
    pub xm6: Xm6Status,
}

// Undocumented Windows IPolicyConfig COM interface for setting default audio endpoint
const CLSID_POLICY_CONFIG: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);

#[windows_core::interface("f8679f50-850a-41cf-9c72-430f290290c8")]
unsafe trait IPolicyConfig: IUnknown {
    fn get_mix_format(&self) -> HRESULT;
    fn get_device_format(&self) -> HRESULT;
    fn reset_device_format(&self) -> HRESULT;
    fn set_device_format(&self) -> HRESULT;
    fn get_processing_period(&self) -> HRESULT;
    fn set_processing_period(&self) -> HRESULT;
    fn get_share_mode(&self) -> HRESULT;
    fn set_share_mode(&self) -> HRESULT;
    fn get_property_value(&self) -> HRESULT;
    fn set_property_value(&self) -> HRESULT;
    fn set_default_endpoint(&self, device_id: PCWSTR, role: u32) -> HRESULT;
    fn set_endpoint_visibility(&self, device_id: PCWSTR, visible: i32) -> HRESULT;
}

fn ensure_com() {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
}

fn pwstr_to_string(p: PWSTR) -> String {
    if p.is_null() {
        return String::new();
    }
    unsafe {
        let s = p.to_string().unwrap_or_default();
        CoTaskMemFree(Some(p.as_ptr() as *const _));
        s
    }
}

fn get_device_info(dev: &IMMDevice) -> Option<(String, String, u32, bool)> {
    unsafe {
        let id = pwstr_to_string(dev.GetId().ok()?);
        let name = dev
            .OpenPropertyStore(STGM_READ)
            .ok()
            .and_then(|store| store.GetValue(&PKEY_Device_FriendlyName).ok())
            .and_then(|pv| PropVariantToStringAlloc(&pv).ok())
            .map(pwstr_to_string)
            .unwrap_or_else(|| "Audio Device".to_string());

        let (vol, muted) = dev
            .Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None)
            .ok()
            .map(|ep| {
                let v = ep
                    .GetMasterVolumeLevelScalar()
                    .map(|f| (f * 100.0).round().clamp(0.0, 100.0) as u32)
                    .unwrap_or(50);
                let m = ep.GetMute().map(|b| b.as_bool()).unwrap_or(false);
                (v, m)
            })
            .unwrap_or((50, false));

        Some((id, name, vol, muted))
    }
}

fn enumerate_flow(enumerator: &IMMDeviceEnumerator, flow: EDataFlow) -> (Vec<AudioEndpoint>, Option<AudioEndpoint>) {
    unsafe {
        let default_ep = enumerator
            .GetDefaultAudioEndpoint(flow, eConsole)
            .ok()
            .and_then(|d| get_device_info(&d))
            .map(|(id, name, volume, muted)| AudioEndpoint {
                id,
                name,
                is_default: true,
                volume,
                muted,
            });
        let default_id = default_ep.as_ref().map(|e| e.id.clone());

        let mut list = Vec::new();
        if let Ok(coll) = enumerator.EnumAudioEndpoints(flow, DEVICE_STATE_ACTIVE) {
            let count = coll.GetCount().unwrap_or(0);
            for i in 0..count {
                if let Ok(dev) = coll.Item(i) {
                    if let Some((id, name, volume, muted)) = get_device_info(&dev) {
                        let is_default = default_id.as_deref() == Some(id.as_str());
                        list.push(AudioEndpoint {
                            id,
                            name,
                            is_default,
                            volume,
                            muted,
                        });
                    }
                }
            }
        }
        (list, default_ep)
    }
}

pub fn get_audio_state() -> AudioState {
    ensure_com();
    let (outputs, def_out, inputs, def_in) = unsafe {
        match CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL) {
            Ok(en) => {
                let (outs, dout) = enumerate_flow(&en, eRender);
                let (ins, din) = enumerate_flow(&en, eCapture);
                (outs, dout, ins, din)
            }
            Err(_) => (Vec::new(), None, Vec::new(), None),
        }
    };

    let xm6 = inspect_xm6_status(&outputs, &inputs);

    AudioState {
        outputs,
        inputs,
        default_output_id: def_out.as_ref().map(|d| d.id.clone()),
        default_output_name: def_out
            .as_ref()
            .map(|d| d.name.clone())
            .unwrap_or_else(|| "No output".into()),
        master_volume: def_out.as_ref().map(|d| d.volume).unwrap_or(0),
        master_muted: def_out.as_ref().map(|d| d.muted).unwrap_or(false),
        default_input_id: def_in.as_ref().map(|d| d.id.clone()),
        default_input_name: def_in
            .as_ref()
            .map(|d| d.name.clone())
            .unwrap_or_else(|| "No active microphone".into()),
        mic_volume: def_in.as_ref().map(|d| d.volume).unwrap_or(0),
        mic_muted: def_in.as_ref().map(|d| d.muted).unwrap_or(true),
        xm6,
    }
}

pub fn set_endpoint_volume(is_input: bool, percent: u32) -> Result<u32, String> {
    ensure_com();
    let clamped = percent.min(100);
    let flow = if is_input { eCapture } else { eRender };
    unsafe {
        let en: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).map_err(|e| e.to_string())?;
        let dev = en
            .GetDefaultAudioEndpoint(flow, eConsole)
            .map_err(|e| e.to_string())?;
        let ep: IAudioEndpointVolume = dev.Activate(CLSCTX_ALL, None).map_err(|e| e.to_string())?;
        ep.SetMasterVolumeLevelScalar(clamped as f32 / 100.0, std::ptr::null())
            .map_err(|e| e.to_string())?;
    }
    Ok(clamped)
}

pub fn set_endpoint_mute(is_input: bool, muted: bool) -> Result<bool, String> {
    ensure_com();
    let flow = if is_input { eCapture } else { eRender };
    unsafe {
        let en: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).map_err(|e| e.to_string())?;
        let dev = en
            .GetDefaultAudioEndpoint(flow, eConsole)
            .map_err(|e| e.to_string())?;
        let ep: IAudioEndpointVolume = dev.Activate(CLSCTX_ALL, None).map_err(|e| e.to_string())?;
        ep.SetMute(muted, std::ptr::null())
            .map_err(|e| e.to_string())?;
    }
    Ok(muted)
}

pub fn toggle_mic_mute() -> Result<bool, String> {
    let state = get_audio_state();
    set_endpoint_mute(true, !state.mic_muted)
}

pub fn set_default_device(device_id: &str) -> Result<(), String> {
    ensure_com();
    let wide: Vec<u16> = OsStr::new(device_id)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    unsafe {
        let policy: IPolicyConfig =
            CoCreateInstance(&CLSID_POLICY_CONFIG, None, CLSCTX_ALL).map_err(|e| e.to_string())?;
        for role in [eConsole.0 as u32, eMultimedia.0 as u32, eCommunications.0 as u32] {
            let hr = policy.set_default_endpoint(PCWSTR(wide.as_ptr()), role);
            if hr.is_err() {
                return Err(format!("SetDefaultEndpoint failed: {:?}", hr));
            }
        }
    }
    Ok(())
}

// --- Sony WH-1000XM6 Bluetooth & LE Audio Registry Inspector ---

fn to_wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

fn reg_read_dword(hkey: HKEY, name: &str) -> Option<u32> {
    unsafe {
        let wname = to_wide(name);
        let mut ty = REG_VALUE_TYPE(0);
        let mut val = 0u32;
        let mut size = 4u32;
        if RegQueryValueExW(
            hkey,
            PCWSTR(wname.as_ptr()),
            None,
            Some(&mut ty),
            Some(&mut val as *mut u32 as *mut u8),
            Some(&mut size),
        )
        .is_ok()
        {
            Some(val)
        } else {
            None
        }
    }
}

fn reg_enum_subkeys(hkey: HKEY) -> Vec<String> {
    let mut keys = Vec::new();
    unsafe {
        let mut idx = 0u32;
        let mut buf = [0u16; 256];
        loop {
            let mut len = buf.len() as u32;
            if RegEnumKeyExW(hkey, idx, PWSTR(buf.as_mut_ptr()), &mut len, None, PWSTR::null(), None, None).is_err() {
                break;
            }
            keys.push(String::from_utf16_lossy(&buf[..len as usize]));
            idx += 1;
        }
    }
    keys
}

fn inspect_xm6_status(outputs: &[AudioEndpoint], inputs: &[AudioEndpoint]) -> Xm6Status {
    let mut pc_le_ready = false;
    let mut win_le_enabled = true;
    let mut dev_le = false;
    let mut dev_classic = false;

    unsafe {
        let bats_path = to_wide(r"SYSTEM\CurrentControlSet\Services\BthAvctpSvc\Parameters\Bats");
        let mut h_bats = HKEY::default();
        if RegOpenKeyExW(HKEY_LOCAL_MACHINE, PCWSTR(bats_path.as_ptr()), 0, KEY_READ, &mut h_bats).is_ok() {
            pc_le_ready = reg_read_dword(h_bats, "LEAudioCapableAudioDriverDetected").unwrap_or(0) == 1;
            let prefers_classic = reg_read_dword(h_bats, "SystemCurrentlyPrefersClassicAudio").unwrap_or(0);
            let user_prefers_classic = reg_read_dword(h_bats, "UserPrefersClassicAudio").unwrap_or(0);
            win_le_enabled = prefers_classic == 0 && user_prefers_classic == 0;

            // Scan adapter subkeys -> container subkeys for LE audio flags
            for adapter_key in reg_enum_subkeys(h_bats) {
                let mut h_ad = HKEY::default();
                let ad_w = to_wide(&adapter_key);
                if RegOpenKeyExW(h_bats, PCWSTR(ad_w.as_ptr()), 0, KEY_READ, &mut h_ad).is_ok() {
                    for dev_key in reg_enum_subkeys(h_ad) {
                        let mut h_dev = HKEY::default();
                        let dw = to_wide(&dev_key);
                        if RegOpenKeyExW(h_ad, PCWSTR(dw.as_ptr()), 0, KEY_READ, &mut h_dev).is_ok() {
                            let c = reg_read_dword(h_dev, "SupportsClassicAudio").unwrap_or(0);
                            let le = reg_read_dword(h_dev, "SupportsLEAudio").unwrap_or(0);
                            if c > 0 {
                                dev_classic = true;
                            }
                            if le > 0 {
                                dev_le = true;
                            }
                            let _ = RegCloseKey(h_dev);
                        }
                    }
                    let _ = RegCloseKey(h_ad);
                }
            }
            let _ = RegCloseKey(h_bats);
        }
    }

    // Detect any Bluetooth headphone / Hands-Free PnP device dynamically
    let (hf_state, hf_id, bt_name) = find_bt_hands_free_device();

    let detected_name = if let Some(n) = bt_name {
        n
    } else if let Some(o) = outputs.iter().find(|o| o.name.contains("Headphones")) {
        o.name.clone()
    } else {
        "Bluetooth Audio".into()
    };

    let has_bt_endpoint = outputs
        .iter()
        .any(|o| o.name.contains("Headphones") || o.name.contains(&detected_name))
        || inputs.iter().any(|i| i.name.contains(&detected_name));

    let (mode_label, is_mic_safe_stereo) = if !has_bt_endpoint && !dev_classic && !dev_le {
        ("No Bluetooth Headset Active".into(), true)
    } else if dev_le {
        ("LE Audio · Super Wideband Stereo".into(), true)
    } else if hf_state == "disabled" {
        ("Classic Stereo · Mic Disabled".into(), true)
    } else {
        ("Classic BT · Hands-Free Active".into(), false)
    };

    Xm6Status {
        detected: has_bt_endpoint || hf_id.is_some(),
        device_name: detected_name,
        pc_le_audio_driver_ready: pc_le_ready,
        windows_le_audio_enabled: win_le_enabled,
        device_supports_le_audio: dev_le,
        device_supports_classic: dev_classic,
        hands_free_state: hf_state,
        hands_free_instance_id: hf_id,
        mode_label,
        is_mic_safe_stereo,
    }
}

fn clean_bt_friendly_name(raw: &str) -> String {
    // Strip Windows indirect driver resource strings like:
    // "@System32\drivers\bthhfenum.sys,#2;%1%0 ;(WH-1000XM6)" -> "WH-1000XM6"
    let mut s = raw.trim().to_string();
    if s.starts_with('@') {
        if let Some(idx) = s.rfind(';') {
            s = s[idx + 1..].trim().to_string();
        }
    }
    if s.starts_with('(') && s.ends_with(')') && s.len() > 2 {
        s = s[1..s.len() - 1].trim().to_string();
    }
    s = s
        .replace(" Hands-Free AG Audio", "")
        .replace(" Hands-Free", "")
        .trim()
        .to_string();
    if s.is_empty() {
        "Bluetooth Audio".into()
    } else {
        s
    }
}

fn find_bt_hands_free_device() -> (String, Option<String>, Option<String>) {
    // Check BTHHFENUM\BTHHFPAUDIO entries in registry for any connected Bluetooth headset
    unsafe {
        let base = to_wide(r"SYSTEM\CurrentControlSet\Enum\BTHHFENUM\BTHHFPAUDIO");
        let mut h_base = HKEY::default();
        if RegOpenKeyExW(HKEY_LOCAL_MACHINE, PCWSTR(base.as_ptr()), 0, KEY_READ, &mut h_base).is_ok() {
            let subkeys = reg_enum_subkeys(h_base);
            let mut fallback: Option<(String, Option<String>, Option<String>)> = None;
            for sk in subkeys {
                let mut h_inst = HKEY::default();
                let sk_w = to_wide(&sk);
                if RegOpenKeyExW(h_base, PCWSTR(sk_w.as_ptr()), 0, KEY_READ, &mut h_inst).is_ok() {
                    let friendly = reg_read_string(h_inst, "FriendlyName").unwrap_or_default();
                    let config_flags = reg_read_dword(h_inst, "ConfigFlags").unwrap_or(0);
                    let _ = RegCloseKey(h_inst);
                    if !friendly.is_empty() {
                        let clean_name = clean_bt_friendly_name(&friendly);
                        let inst_id = format!(r"BTHHFENUM\BTHHFPAUDIO\{}", sk);
                        let state = if (config_flags & 0x1) != 0 {
                            "disabled".to_string()
                        } else {
                            "enabled".to_string()
                        };
                        if clean_name.contains("WH-1000") {
                            let _ = RegCloseKey(h_base);
                            return (state, Some(inst_id), Some(clean_name));
                        }
                        if fallback.is_none() {
                            fallback = Some((state, Some(inst_id), Some(clean_name)));
                        }
                    }
                }
            }
            let _ = RegCloseKey(h_base);
            if let Some(fb) = fallback {
                return fb;
            }
        }
    }
    ("not_found".into(), None, None)
}

fn reg_read_string(hkey: HKEY, name: &str) -> Option<String> {
    unsafe {
        let wname = to_wide(name);
        let mut ty = REG_VALUE_TYPE(0);
        let mut size = 0u32;
        if RegQueryValueExW(hkey, PCWSTR(wname.as_ptr()), None, Some(&mut ty), None, Some(&mut size)).is_err() || size < 2 {
            return None;
        }
        let mut buf = vec![0u16; (size as usize) / 2];
        if RegQueryValueExW(
            hkey,
            PCWSTR(wname.as_ptr()),
            None,
            Some(&mut ty),
            Some(buf.as_mut_ptr() as *mut u8),
            Some(&mut size),
        )
        .is_ok()
        {
            let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
            Some(String::from_utf16_lossy(&buf[..end]))
        } else {
            None
        }
    }
}

pub fn toggle_xm6_hands_free(enable: bool) -> Result<(), String> {
    let (_, inst_id, _) = find_bt_hands_free_device();
    let id = inst_id.ok_or_else(|| "Bluetooth Hands-Free device not found".to_string())?;
    let flag = if enable { "/enable-device" } else { "/disable-device" };
    let params = format!("{} \"{}\"", flag, id);
    crate::startup::shell_exec("runas", "pnputil.exe", &params)
}
