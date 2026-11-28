use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;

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
    pub hotkeys: HashMap<String, String>,
}

impl Default for AppConfig {
    fn default() -> Self {
        let mut hotkeys = HashMap::new();
        hotkeys.insert("toggle_flyout".into(), "Ctrl+Shift+Space".into());
        hotkeys.insert("brightness_up".into(), "Ctrl+Shift+Up".into());
        hotkeys.insert("brightness_down".into(), "Ctrl+Shift+Down".into());
        hotkeys.insert("toggle_oled_dim".into(), "Ctrl+Alt+H".into());
        hotkeys.insert("toggle_mic_mute".into(), "Ctrl+Alt+M".into());
        hotkeys.insert("cycle_dpi".into(), "Ctrl+Alt+D".into());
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
                // Ensure any new default hotkey keys exist
                let defaults = Self::default();
                for (k, v) in defaults.hotkeys {
                    cfg.hotkeys.entry(k).or_insert(v);
                }
                if cfg.dpi_presets.is_empty() {
                    cfg.dpi_presets = defaults.dpi_presets;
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
