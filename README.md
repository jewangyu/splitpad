# Splitpad

Tile, resize and position windows with numpad hotkeys on Windows 10/11. A modern
Rust successor to [WinSplit Revolution](https://github.com/dozius/winsplit-revolution).
The original v9.02 source survives in 2020 forks; this project is a rewrite.
It is licensed GPL-3.0 because its default layouts and cycling behaviour come
from that code.

## Download

Get `splitpad.exe` from the [latest release](https://github.com/jewangyu/splitpad/releases/latest).
It's a single ~400 KB file with nothing to install: put it in a folder of your
choice and run it. Its settings are saved in `splitpad.toml` next to it.

The exe isn't code-signed yet, so Windows may show "Windows protected your PC"
the first time. Click **More info** → **Run anyway**. See [SIGNING.md](SIGNING.md).

## Features

- Tray icon: double-click for **Settings**; right-click for Settings, Edit
  zones, Start with Windows, Open config file, Reload config, Quit.
- **Ctrl+Alt+Numpad 1–9** move the active window to that part of the screen.
  Pressing the same key again cycles through sizes: ½ → ⅓ → ⅔ width (Numpad 5
  cycles full → middle third → centred two thirds).
- **Ctrl+Alt+Numpad 0** toggles maximize.
- **Ctrl+Alt+← / →** move the window to the previous/next monitor, keeping its
  relative size and position.
- **Ctrl+Alt+M — Mosaic:** tiles every window on the monitor in a grid, each
  window going to the nearest tile so things move as little as possible.
- **Remembered app positions:** press **Ctrl+Alt+Numpad +** on a window and new
  windows of that program open in the same spot (or maximized on the same
  monitor). **Ctrl+Alt+Numpad −** forgets it; Settings lists them all.
- **Drag to zone:** hold **Shift** while dragging a window by its title bar. A
  blue highlight shows the zone under the cursor; release to snap into it.
- **Zone editor** (tray → Edit zones…, or Settings): draw zones on the screen,
  snapped to a 24×12 grid (hold Alt to draw freely). Presets: default, thirds,
  ultrawide ¼ ½ ¼, quarters. Zones can be shared by all monitors or set for one
  monitor size only (e.g. a different set for an ultrawide).
- **Space between windows:** by default neighbouring windows overlap by 1 px so
  Windows 11's window borders show as one line instead of two. Set 0 for
  touching windows or e.g. 8 for real gaps.
- **Settings window** for all of the above; **Start with Windows** (a per-user
  Run entry, no admin rights needed).
- Per-Monitor-V2 DPI aware. Compensates for the invisible resize borders on
  Windows 10/11, which broke the original's positioning.
- Everything lives in `splitpad.toml` next to the exe. Single instance.

**Known limits:** Windows doesn't let a normal process move windows that run as
administrator; run Splitpad elevated if you need that. Remembered positions
apply to *every* new top-level window of that program, which can include its
secondary windows (e.g. an email compose window).

## Building

Requires Rust (MSVC toolchain) and the Visual Studio Build Tools C++ workload.

```powershell
cargo test
cargo build --release   # target\release\splitpad.exe, no runtime needed
```

Pushing a tag like `v0.3.0` makes GitHub Actions build, test and attach
`splitpad.exe` to a new release (`.github/workflows/build.yml`).

Debug builds have a command line for testing without hotkeys:

```powershell
target\debug\splitpad.exe --apply 4 --hwnd <window handle>   # step through slot 4's sizes
target\debug\splitpad.exe --monitor next --hwnd <window handle>
target\debug\splitpad.exe --frame --hwnd <window handle>      # frame, work area, exe, placement
target\debug\splitpad.exe --mosaic-preview                   # what Mosaic would do, moves nothing
target\debug\splitpad.exe --settings-only                    # just the settings window
target\debug\splitpad.exe --zones-only                       # just the zone editor (saves nothing)
```

## Layout of the code

- `src/layout.rs`: placement maths, size cycles, zones, mosaic (pure, tested)
- `src/keys.rs`: hotkey string parsing (pure, tested)
- `src/config.rs`: TOML config and validation (tested)
- `src/win.rs`: Win32 placement, invisible-border compensation, monitors, window lists
- `src/app.rs`: tray icon, hotkeys, message loop, single instance
- `src/drag.rs`: drag-to-zone (WinEvent hook, overlay)
- `src/autoplace.rs`: remembered app positions (WinEvent hook on new windows)
- `src/settings.rs`: settings window
- `src/zone_editor.rs`: visual zone editor
- `src/autostart.rs`: Start with Windows (HKCU Run key)
