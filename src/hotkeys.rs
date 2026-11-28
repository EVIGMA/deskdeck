use global_hotkey::hotkey::{Code, HotKey, Modifiers};
use global_hotkey::GlobalHotKeyManager;
use std::collections::HashMap;

pub struct HotkeyController {
    manager: GlobalHotKeyManager,
    registered: HashMap<u32, (String, HotKey)>,
}

impl HotkeyController {
    pub fn new() -> Result<Self, String> {
        let manager = GlobalHotKeyManager::new().map_err(|e| e.to_string())?;
        Ok(Self {
            manager,
            registered: HashMap::new(),
        })
    }

    pub fn sync_from_map(&mut self, map: &HashMap<String, String>) -> HashMap<String, String> {
        // Unregister existing
        let old: Vec<HotKey> = self.registered.values().map(|(_, hk)| *hk).collect();
        if !old.is_empty() {
            let _ = self.manager.unregister_all(&old);
        }
        self.registered.clear();

        let mut errors = HashMap::new();
        for (action, combo) in map {
            let trimmed = combo.trim();
            if trimmed.is_empty() {
                continue;
            }
            match parse_hotkey(trimmed) {
                Some(hk) => match self.manager.register(hk) {
                    Ok(_) => {
                        self.registered.insert(hk.id(), (action.clone(), hk));
                    }
                    Err(e) => {
                        errors.insert(action.clone(), format!("In use or invalid ({})", e));
                    }
                },
                None => {
                    errors.insert(action.clone(), format!("Unknown shortcut: {}", trimmed));
                }
            }
        }
        errors
    }

    pub fn action_for_id(&self, id: u32) -> Option<&str> {
        self.registered.get(&id).map(|(a, _)| a.as_str())
    }
}

pub fn parse_hotkey(combo: &str) -> Option<HotKey> {
    let mut mods = Modifiers::empty();
    let mut key_code: Option<Code> = None;

    for raw in combo.split('+') {
        let part = raw.trim().to_ascii_lowercase();
        match part.as_str() {
            "ctrl" | "control" => mods |= Modifiers::CONTROL,
            "shift" => mods |= Modifiers::SHIFT,
            "alt" => mods |= Modifiers::ALT,
            "win" | "super" | "meta" => mods |= Modifiers::SUPER,
            other => {
                key_code = str_to_code(other);
            }
        }
    }

    let code = key_code?;
    let m = if mods.is_empty() { None } else { Some(mods) };
    Some(HotKey::new(m, code))
}

fn str_to_code(s: &str) -> Option<Code> {
    match s {
        "space" => Some(Code::Space),
        "up" | "arrowup" => Some(Code::ArrowUp),
        "down" | "arrowdown" => Some(Code::ArrowDown),
        "left" | "arrowleft" => Some(Code::ArrowLeft),
        "right" | "arrowright" => Some(Code::ArrowRight),
        "enter" | "return" => Some(Code::Enter),
        "tab" => Some(Code::Tab),
        "escape" | "esc" => Some(Code::Escape),
        "backspace" => Some(Code::Backspace),
        "delete" | "del" => Some(Code::Delete),
        "home" => Some(Code::Home),
        "end" => Some(Code::End),
        "pageup" | "pgup" => Some(Code::PageUp),
        "pagedown" | "pgdn" => Some(Code::PageDown),
        "minus" | "-" => Some(Code::Minus),
        "equal" | "=" | "plus" => Some(Code::Equal),
        "bracketleft" | "[" => Some(Code::BracketLeft),
        "bracketright" | "]" => Some(Code::BracketRight),
        "backquote" | "`" => Some(Code::Backquote),
        "a" => Some(Code::KeyA),
        "b" => Some(Code::KeyB),
        "c" => Some(Code::KeyC),
        "d" => Some(Code::KeyD),
        "e" => Some(Code::KeyE),
        "f" => Some(Code::KeyF),
        "g" => Some(Code::KeyG),
        "h" => Some(Code::KeyH),
        "i" => Some(Code::KeyI),
        "j" => Some(Code::KeyJ),
        "k" => Some(Code::KeyK),
        "l" => Some(Code::KeyL),
        "m" => Some(Code::KeyM),
        "n" => Some(Code::KeyN),
        "o" => Some(Code::KeyO),
        "p" => Some(Code::KeyP),
        "q" => Some(Code::KeyQ),
        "r" => Some(Code::KeyR),
        "s" => Some(Code::KeyS),
        "t" => Some(Code::KeyT),
        "u" => Some(Code::KeyU),
        "v" => Some(Code::KeyV),
        "w" => Some(Code::KeyW),
        "x" => Some(Code::KeyX),
        "y" => Some(Code::KeyY),
        "z" => Some(Code::KeyZ),
        "0" => Some(Code::Digit0),
        "1" => Some(Code::Digit1),
        "2" => Some(Code::Digit2),
        "3" => Some(Code::Digit3),
        "4" => Some(Code::Digit4),
        "5" => Some(Code::Digit5),
        "6" => Some(Code::Digit6),
        "7" => Some(Code::Digit7),
        "8" => Some(Code::Digit8),
        "9" => Some(Code::Digit9),
        "f1" => Some(Code::F1),
        "f2" => Some(Code::F2),
        "f3" => Some(Code::F3),
        "f4" => Some(Code::F4),
        "f5" => Some(Code::F5),
        "f6" => Some(Code::F6),
        "f7" => Some(Code::F7),
        "f8" => Some(Code::F8),
        "f9" => Some(Code::F9),
        "f10" => Some(Code::F10),
        "f11" => Some(Code::F11),
        "f12" => Some(Code::F12),
        _ => None,
    }
}
