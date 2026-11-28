# DeskDeck

A lightweight, native **Rust** Windows 11 taskbar tray utility that brings OLED display brightness, Sony WH-1000XM6 Bluetooth LE Audio / mic controls, Logitech G PRO X Superlight 2c direct USB HID++ 2.0 sensor settings, and global keybindings into one fast, clutter-free OLED-black interface.

## Features

- **Windows Taskbar Tray Widget** — Single-click the tray icon (or press `Ctrl+Shift+Space`) to open a compact floating quick panel right above the taskbar. Auto-hides on blur.
- **OLED Display Control (DDC/CI + Extra Dim)**
  - Direct Win32 `dxva2.dll` DDC/CI hardware **Brightness** (`VCP 0x10`) and **Contrast** (`VCP 0x12`) with coalesced zero-lag slider writes.
  - **OLED Extra Dim** — Pure black click-through layered overlay for comfortably dimming below 0% hardware brightness at night.
  - Scroll-wheel adjustment on the brightness slider + one-click presets (`10%`, `35%`, `70%`, `100%`).
- **Sony WH-1000XM6 & Windows Audio**
  - Live **Bluetooth LE Audio / Super Wideband Stereo** readiness & status inspector directly from Windows' Bluetooth audio stack (`BthAvctpSvc`).
  - One-click **Hands-Free Mic Profile** toggle (elevated `pnputil`), default playback/capture endpoint switcher (`IPolicyConfig`), master volume & instant mic mute.
  - Direct shortcuts to Windows Bluetooth & Sound settings plus an inline LE Audio setup checklist.
- **Logitech G PRO X Superlight 2c (Direct HID++ 2.0)**
  - Talks directly over USB HID (`SetupAPI` + `hid.dll`, no G HUB UI required):
    - Live **Battery % & charging state** (`0x1004` UnifiedBattery)
    - Instant **DPI switching**, custom X/Y DPI, and **Lift-Off Distance** (`0x2202` ExtendedAdjustableDPI)
    - **Polling Rate** up to **8000 Hz** (`0x8061` ExtendedReportRate)
    - **Onboard Memory Profile** slot switching (`0x8100`)
  - Native Windows pointer speed & Enhance Pointer Precision toggle + one-click **Logitech G HUB** launcher.
- **Global Keybindings & Subtle OSD**
  - Fully customizable system-wide hotkeys (`RegisterHotKey`) with click-to-record shortcut picker and non-intrusive click-through OSD feedback:
    - `Ctrl+Shift+Space` — Toggle Quick Panel
    - `Ctrl+Shift+Up` / `Ctrl+Shift+Down` — Brightness Up / Down
    - `Ctrl+Alt+H` — Toggle OLED Extra Dim
    - `Ctrl+Alt+M` — Toggle Microphone Mute
    - `Ctrl+Alt+D` — Cycle Mouse DPI Preset
    - `Ctrl+Alt+L` — Open Logitech G HUB
- **OLED-First Appearance**
  - True OLED dark (`#070708`), Strong `#000000` contrast mode, Crisp Light (`#FFFFFF`), System theme sync, and customizable accent color.

## Building from Source

Requires Rust (`x86_64-pc-windows-gnu` or `x86_64-pc-windows-msvc`) and Windows 11 (Edge WebView2 Runtime is built into Windows 11):

```powershell
cargo build --release
```

If building with the `x86_64-pc-windows-gnu` target, place `WebView2Loader.dll` (automatically copied into `dist/` by `build.ps1`) alongside `deskdeck.exe`.

## Configuration

Settings are saved automatically at `%APPDATA%\DeskDeck\config.json`.
