# Splitpad

Tile, resize and position windows with numpad hotkeys on Windows 10/11. A modern
Rust successor to [WinSplit Revolution](https://github.com/dozius/winsplit-revolution).
The original v9.02 source survives in 2020 forks; this project is a rewrite.
It is licensed GPL-3.0 because its default layouts and cycling behaviour come
from that code.

## Features

- Tray icon: double-click for **Settings**; right-click for Settings, Start with
  Windows, Open config file, Reload config, Quit.
- **Ctrl+Alt+Numpad 1–9** move the active window to that part of the screen.
  Pressing the same key again cycles through sizes: ½ → ⅓ → ⅔ width (Numpad 5
  cycles full → middle third → centred two thirds).
- **Ctrl+Alt+Numpad 0** toggles maximize.
- **Ctrl+Alt+← / →** move the window to the previous/next monitor, keeping its
  relative size and position.
- **Drag to zone:** hold **Shift** while dragging a window by its title bar. A
  blue highlight shows the zone under the cursor (halves, thirds, quarters);
  release to snap the window into it. The key and the zones are configurable.
- **Zone editor** (tray → Edit zones…, or Settings): draw zones on the screen,
  snapped to a 24×12 grid (hold Alt to draw freely). Presets: default, thirds,
  ultrawide ¼ ½ ¼, quarters. Click again on a spot to select overlapping zones.
- **Settings window** for hotkeys, drag-to-zone and Start with Windows.
- **Start with Windows** (a per-user Run entry; no admin rights needed).
- Per-Monitor-V2 DPI aware. Compensates for the invisible resize borders on
  Windows 10/11, which broke the original's positioning.
- Everything lives in `splitpad.toml` next to the exe, including custom size
  cycles and drop zones. Single instance.

**Known limit:** Windows doesn't let a normal process move windows that run
as administrator. Run Splitpad elevated if you need that.

## Using it

Run `splitpad.exe`. A grid icon appears in the tray. On first run it writes `splitpad.toml` next to the exe. If a hotkey is
already taken by another program, a warning lists it so you can rebind it.

## Building

Requires Rust (MSVC toolchain) and the Visual Studio Build Tools C++ workload.

```powershell
cargo test
cargo build --release   # target\release\splitpad.exe, ~320 KB, no runtime needed
```

Debug builds have a command line for testing placement without hotkeys:

```powershell
target\debug\splitpad.exe --apply 4 --hwnd <window handle>   # step through slot 4's sizes
target\debug\splitpad.exe --monitor next --hwnd <window handle>
target\debug\splitpad.exe --frame --hwnd <window handle>      # print frame and work area
target\debug\splitpad.exe --settings-only                    # just the settings window
target\debug\splitpad.exe --zones-only                       # just the zone editor (saves nothing)
```

## Layout of the code

- `src/layout.rs`: placement maths and default size cycles (pure, tested)
- `src/keys.rs`: hotkey string parsing (pure, tested)
- `src/config.rs`: TOML config and validation (tested)
- `src/win.rs`: Win32 placement, invisible-border compensation, monitors
- `src/app.rs`: tray icon, hotkeys, message loop, single instance
- `src/drag.rs`: drag-to-zone (WinEvent hook, overlay)
- `src/settings.rs`: settings window
- `src/zone_editor.rs`: visual zone editor
- `src/autostart.rs`: Start with Windows (HKCU Run key)
