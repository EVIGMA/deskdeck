use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProfileConfig {
    pub id: String,
    pub name: String,
    pub desc: String,
    pub icon: String,
    pub brightness: Option<u32>,          // 0..100
    pub contrast: Option<u32>,            // 0..100
    pub sharpness: Option<u32>,           // 0..10 (monitor VCP 0x87)
    pub color_preset: Option<u32>,        // VCP 0x14 (4=Warm/5000K, 5=Normal/6500K, 7=Cool)
    pub vibrance: Option<i32>,            // 0..100 NVIDIA Digital Vibrance (50 = default)
    #[serde(default)]
    pub hdr: Option<bool>,                // Native Windows HDR (None = keep, Some(true/false))
    pub night_light: Option<bool>,        // Windows Night Light
    pub night_light_strength: Option<u8>, // 0..100
    pub oled_dim: Option<bool>,           // Pure-black overlay
    pub mouse_dpi: Option<u16>,           // None = keep current
    pub mouse_polling_hz: Option<u16>,    // None = keep current
    pub mouse_accel: Option<bool>,        // Enhance Pointer Precision
    pub audio_mode: String,               // "keep" | "stereo_safe" | "comms_live"
    pub power_plan_guid: Option<String>,  // Optional native Windows power scheme GUID
}

pub fn default_profiles() -> Vec<ProfileConfig> {
    vec![
        ProfileConfig {
            id: "desktop".into(),
            name: "Desktop".into(),
            desc: "Balanced OLED brightness, SDR accurate color, and 1K Hz battery-friendly polling".into(),
            icon: "display".into(),
            brightness: Some(65),
            contrast: Some(50),
            sharpness: Some(5),
            color_preset: Some(5), // 6500K Normal
            vibrance: Some(50),    // Default neutral
            hdr: Some(false),
            night_light: Some(false),
            night_light_strength: None,
            oled_dim: Some(false),
            mouse_dpi: Some(800),
            mouse_polling_hz: Some(1000),
            mouse_accel: Some(false),
            audio_mode: "keep".into(),
            power_plan_guid: None,
        },
        ProfileConfig {
            id: "gaming".into(),
            name: "Gaming".into(),
            desc: "Story & chill games — rich OLED HDR, accurate color, 85% brightness, 2K Hz polling".into(),
            icon: "gamepad".into(),
            brightness: Some(85),
            contrast: Some(50),
            sharpness: Some(5),
            color_preset: Some(5), // 6500K Normal
            vibrance: Some(50),    // Natural accurate color
            hdr: Some(true),       // Native Windows HDR for OLED AAA / story games
            night_light: Some(false),
            night_light_strength: None,
            oled_dim: Some(false),
            mouse_dpi: None,
            mouse_polling_hz: Some(2000),
            mouse_accel: Some(false),
            audio_mode: "keep".into(),
            power_plan_guid: None,
        },
        ProfileConfig {
            id: "competitive".into(),
            name: "Competitive".into(),
            desc: "FPS clarity — SDR 100% brightness, +20% Digital Vibrance, crisp sharpness, 2K Hz raw aim".into(),
            icon: "crosshair".into(),
            brightness: Some(100),
            contrast: Some(54),
            sharpness: Some(6),
            color_preset: Some(5), // 6500K Normal
            vibrance: Some(70),    // Crisp enemy visibility
            hdr: Some(false),      // SDR keeps NVIDIA Digital Vibrance razor-sharp
            night_light: Some(false),
            night_light_strength: None,
            oled_dim: Some(false),
            mouse_dpi: Some(800),
            mouse_polling_hz: Some(2000),
            mouse_accel: Some(false),
            audio_mode: "keep".into(),
            power_plan_guid: None,
        },
        ProfileConfig {
            id: "cinema".into(),
            name: "Cinema".into(),
            desc: "Warm 5000K film color, HDR On, softer sharpness, and mic-muted pure headphone stereo".into(),
            icon: "film".into(),
            brightness: Some(55),
            contrast: Some(52),
            sharpness: Some(4),
            color_preset: Some(4), // 5000K Warm
            vibrance: Some(50),    // Reference accurate color
            hdr: Some(true),
            night_light: Some(false),
            night_light_strength: None,
            oled_dim: Some(false),
            mouse_dpi: None,
            mouse_polling_hz: Some(1000),
            mouse_accel: Some(false),
            audio_mode: "stereo_safe".into(), // Protects WH-1000XM6 stereo during movies
            power_plan_guid: None,
        },
        ProfileConfig {
            id: "night".into(),
            name: "Night".into(),
            desc: "Low 15% OLED brightness, Windows Night Light warmth, and comfortable late-night viewing".into(),
            icon: "moon".into(),
            brightness: Some(15),
            contrast: Some(50),
            sharpness: Some(5),
            color_preset: Some(4), // 5000K Warm
            vibrance: Some(48),
            hdr: Some(false),
            night_light: Some(true),
            night_light_strength: Some(45),
            oled_dim: Some(false),
            mouse_dpi: None,
            mouse_polling_hz: Some(1000),
            mouse_accel: Some(false),
            audio_mode: "keep".into(),
            power_plan_guid: None,
        },
    ]
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GameModeConfig {
    pub auto_detect: bool,
    pub restore_on_exit: bool,
    #[serde(default = "default_gm_profile")]
    pub default_profile: String, // Profile activated for general/story games ("gaming")
    #[serde(default = "default_true")]
    pub auto_competitive_fps: bool, // Auto-use "competitive" profile for recognized FPS shooters
    #[serde(default)]
    pub competitive_exes: Vec<String>, // Extra user FPS exes that should trigger Competitive
    #[serde(default)]
    pub custom_exes: Vec<String>, // Extra user general game exes
}

fn default_gm_profile() -> String {
    "gaming".into()
}

fn default_true() -> bool {
    true
}

impl Default for GameModeConfig {
    fn default() -> Self {
        Self {
            auto_detect: true,
            restore_on_exit: true,
            default_profile: "gaming".into(),
            auto_competitive_fps: true,
            competitive_exes: Vec::new(),
            custom_exes: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    pub theme: String,        // "dark" | "light" | "system"
    pub contrast: String,     // "default" | "strong"
    pub accent: String,       // hex color, default "#2F71E3"
    pub oled_dim_enabled: bool,
    pub oled_dim_level: u8,   // 0..75 (%)
    pub brightness_step: u8,  // default 10
    pub dpi_presets: Vec<u16>,
    pub show_osd: bool,
    #[serde(default = "default_zoom")]
    pub ui_zoom: f64, // 0.80..1.40
    #[serde(default = "default_sidebar_w")]
    pub sidebar_width: u16, // 200..380
    #[serde(default)]
    pub gemini_api_key: String, // Stored strictly in local %APPDATA%\DeskDeck\config.json
    #[serde(default = "default_active_profile")]
    pub active_profile: String,
    #[serde(default = "default_profiles")]
    pub profiles: Vec<ProfileConfig>,
    #[serde(default)]
    pub game_mode: GameModeConfig,
    pub hotkeys: HashMap<String, String>,
}

fn default_zoom() -> f64 {
    1.0
}

fn default_sidebar_w() -> u16 {
    264
}

fn default_active_profile() -> String {
    "desktop".into()
}

impl Default for AppConfig {
    fn default() -> Self {
        let mut hotkeys = HashMap::new();
        hotkeys.insert("toggle_flyout".into(), "Ctrl+Shift+Space".into());
        hotkeys.insert("brightness_up".into(), "Ctrl+Shift+Up".into());
        hotkeys.insert("brightness_down".into(), "Ctrl+Shift+Down".into());
        hotkeys.insert("toggle_hdr".into(), "Ctrl+Alt+B".into());
        hotkeys.insert("toggle_oled_dim".into(), "Ctrl+Alt+H".into());
        hotkeys.insert("toggle_night_light".into(), "Ctrl+Alt+N".into());
        hotkeys.insert("toggle_mic_mute".into(), "Ctrl+Alt+M".into());
        hotkeys.insert("cycle_dpi".into(), "Ctrl+Alt+D".into());
        hotkeys.insert("cycle_profile".into(), "Ctrl+Alt+P".into());
        hotkeys.insert("toggle_game_mode".into(), "Ctrl+Alt+G".into());
        hotkeys.insert("open_ghub".into(), "Ctrl+Alt+L".into());

        Self {
            theme: "dark".into(),
            contrast: "default".into(),
            accent: "#2F71E3".into(),
            oled_dim_enabled: false,
            oled_dim_level: 30,
            brightness_step: 10,
            dpi_presets: vec![400, 800, 1200, 1600, 3200],
            show_osd: true,
            ui_zoom: 1.0,
            sidebar_width: 264,
            gemini_api_key: String::new(),
            active_profile: "desktop".into(),
            profiles: default_profiles(),
            game_mode: GameModeConfig::default(),
            hotkeys,
        }
    }
}

impl AppConfig {
    pub fn config_path() -> PathBuf {
        let base = std::env::var("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|_| PathBuf::from("."));
        base.join("DeskDeck").join("config.json")
    }

    pub fn load() -> Self {
        let path = Self::config_path();
        if let Ok(raw) = fs::read_to_string(&path) {
            if let Ok(mut cfg) = serde_json::from_str::<AppConfig>(&raw) {
                let defaults = Self::default();
                for (k, v) in defaults.hotkeys {
                    cfg.hotkeys.entry(k).or_insert(v);
                }
                if cfg.dpi_presets.is_empty() {
                    cfg.dpi_presets = defaults.dpi_presets;
                }
                if cfg.profiles.is_empty() {
                    cfg.profiles = default_profiles();
                } else {
                    // Seamlessly inject the new "gaming" profile if migrating from an older config
                    if !cfg.profiles.iter().any(|p| p.id == "gaming") {
                        if let Some(gm_prof) = default_profiles().into_iter().find(|p| p.id == "gaming") {
                            let insert_at = cfg
                                .profiles
                                .iter()
                                .position(|p| p.id == "desktop")
                                .map(|i| i + 1)
                                .unwrap_or(0);
                            cfg.profiles.insert(insert_at, gm_prof);
                        }
                    }
                    // Ensure existing profiles get sensible HDR defaults if unset
                    for p in &mut cfg.profiles {
                        if p.hdr.is_none() {
                            p.hdr = match p.id.as_str() {
                                "gaming" | "cinema" => Some(true),
                                "desktop" | "competitive" | "night" => Some(false),
                                _ => None,
                            };
                        }
                    }
                }
                return cfg;
            }
        }
        let cfg = Self::default();
        let _ = cfg.save();
        cfg
    }

    pub fn save(&self) -> Result<(), String> {
        let path = Self::config_path();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let json = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        fs::write(&path, json).map_err(|e| e.to_string())
    }
}
