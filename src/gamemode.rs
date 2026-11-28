use serde::Serialize;
use windows::core::PWSTR;
use windows::Win32::Foundation::{CloseHandle, RECT};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetWindowRect, GetWindowThreadProcessId,
};

#[derive(Debug, Clone, Serialize)]
pub struct GameModeStatus {
    pub active: bool,
    pub manual: bool,
    pub detected_game: Option<String>,
}

#[derive(Debug, Clone)]
pub struct DesktopSnapshot {
    pub brightness: Option<u32>,
    pub oled_dim_enabled: bool,
    pub mouse_dpi: Option<u16>,
    pub mouse_polling_hz: Option<u16>,
    pub mic_muted: Option<bool>,
}

const GAME_DIR_MARKERS: &[&str] = &[
    r"\steam\steamapps\common\",
    r"\steamlibrary\steamapps\common\",
    r"\epic games\",
    r"\riot games\",
    r"\ubisoft game launcher\games\",
    r"\ea games\",
    r"\xboxgames\",
    r"\gog galaxy\games\",
    r"\battlenet\",
    r"\diablo iv\",
    r"\hearthstone\",
    r"\overwatch\",
    r"\call of duty\",
];

const KNOWN_GAME_EXES: &[&str] = &[
    "cs2.exe",
    "valorant-win64-shipping.exe",
    "valorant.exe",
    "league of legends.exe",
    "overwatch.exe",
    "diablo iv.exe",
    "hearthstone.exe",
    "thedivision2.exe",
    "eldenring.exe",
    "r5apex.exe",
    "fortniteclient-win64-shipping.exe",
    "cyberpunk2077.exe",
    "helldivers2.exe",
    "marvel-win64-shipping.exe",
    "project8.exe",
    "dota2.exe",
    "destiny2.exe",
    "bf2042.exe",
    "cod.exe",
    "escapefromtarkov.exe",
    "runelite.exe",
    "javaw.exe",
    "minecraft.windows.exe",
    "rocketleague.exe",
    "rainbowsix.exe",
    "rainbowsix_vulkan.exe",
    "pubg.exe",
    "tslgame.exe",
    "baldursgate3.exe",
    "bg3.exe",
    "bg3_dx11.exe",
    "pathofexile.exe",
    "pathofexile_x64.exe",
    "pathofexile2.exe",
    "wow.exe",
    "wowclassic.exe",
    "ffxiv_dx11.exe",
    "gta5.exe",
    "rdr2.exe",
];

const IGNORED_FULLSCREEN_EXES: &[&str] = &[
    "explorer.exe",
    "chrome.exe",
    "msedge.exe",
    "firefox.exe",
    "brave.exe",
    "opera.exe",
    "vivaldi.exe",
    "code.exe",
    "antigravity.exe",
    "discord.exe",
    "spotify.exe",
    "vlc.exe",
    "mpv.exe",
    "obs64.exe",
    "windowsterminal.exe",
    "powershell.exe",
    "pwsh.exe",
    "cmd.exe",
    "deskdeck.exe",
    "lghub.exe",
    "steam.exe",
    "steamwebhelper.exe",
    "battle.net.exe",
    "epicgameslauncher.exe",
    "shellexperiencehost.exe",
    "searchhost.exe",
    "lockapp.exe",
    "applicationframehost.exe",
];

fn prettify_exe_name(exe: &str) -> String {
    let stem = exe
        .trim_end_matches(".exe")
        .trim_end_matches(".EXE")
        .replace("-Win64-Shipping", "")
        .replace("-win64-shipping", "")
        .replace("_x64", "")
        .replace('_', " ");
    let mut chars = stem.chars();
    match chars.next() {
        None => "Game".into(),
        Some(f) => f.to_uppercase().collect::<String>() + chars.as_str(),
    }
}

/// Inspects the current foreground window and returns a clean game name if a game is active.
pub fn detect_foreground_game(custom_exes: &[String]) -> Option<String> {
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.0.is_null() {
            return None;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == 0 {
            return None;
        }

        let Ok(hproc) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return None;
        };
        let mut buf = [0u16; 520];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(
            hproc,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut len,
        )
        .is_ok();
        let _ = CloseHandle(hproc);
        if !ok || len == 0 {
            return None;
        }

        let full_path = String::from_utf16_lossy(&buf[..len as usize]);
        let lower_path = full_path.to_ascii_lowercase();
        let exe_orig = full_path
            .rsplit('\\')
            .next()
            .unwrap_or(&full_path)
            .to_string();
        let exe_lower = exe_orig.to_ascii_lowercase();

        // Never trigger on desktop, browsers, editors, launchers, or DeskDeck itself
        if IGNORED_FULLSCREEN_EXES.contains(&exe_lower.as_str()) {
            return None;
        }

        // 1. User custom list
        if custom_exes
            .iter()
            .any(|c| c.trim().to_ascii_lowercase() == exe_lower)
        {
            return Some(prettify_exe_name(&exe_orig));
        }

        // 2. Known game executable
        if KNOWN_GAME_EXES.contains(&exe_lower.as_str()) {
            // Skip javaw.exe unless fullscreen
            if exe_lower != "javaw.exe" || is_window_fullscreen(hwnd) {
                return Some(prettify_exe_name(&exe_orig));
            }
        }

        // 3. Game library install path (Steam, Epic, Riot, Battle.net, XboxGames, GOG, EA, Ubisoft)
        if GAME_DIR_MARKERS.iter().any(|m| lower_path.contains(m))
            && !exe_lower.contains("launcher")
            && !exe_lower.contains("crash")
            && !exe_lower.contains("updater")
            && !exe_lower.contains("helper")
        {
            return Some(prettify_exe_name(&exe_orig));
        }

        // 4. Generic fullscreen DirectX/Vulkan app detection (e.g. brand-new indie/AAA game)
        if is_window_fullscreen(hwnd)
            && !lower_path.starts_with(r"c:\windows\")
            && !lower_path.contains(r"\microsoft\")
            && !lower_path.contains(r"\adobe\")
        {
            return Some(prettify_exe_name(&exe_orig));
        }

        None
    }
}

unsafe fn is_window_fullscreen(hwnd: windows::Win32::Foundation::HWND) -> bool {
    let mut wr = RECT::default();
    if GetWindowRect(hwnd, &mut wr).is_err() {
        return false;
    }
    let hmon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
    let mut mi = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if !GetMonitorInfoW(hmon, &mut mi).as_bool() {
        return false;
    }
    let mr = mi.rcMonitor;
    wr.left <= mr.left && wr.top <= mr.top && wr.right >= mr.right && wr.bottom >= mr.bottom
}
