//! The tray application: hidden window, tray icon, global hotkeys, config file.

use crate::autoplace;
use crate::autostart;
use crate::config::{self, Action, Config};
use crate::drag;
use crate::settings;
use crate::zone_editor;
use crate::layout::Slot;
use crate::win;
use std::path::PathBuf;
use std::sync::OnceLock;
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS, MOD_NOREPEAT};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const WM_TRAY: u32 = WM_APP + 1;
const TRAY_ID: u32 = 1;
const CMD_OPEN_CONFIG: usize = 10;
const CMD_RELOAD: usize = 11;
const CMD_QUIT: usize = 12;
const CMD_SETTINGS: usize = 13;
const CMD_AUTOSTART: usize = 14;
const CMD_ZONES: usize = 15;
const APP_NAME: PCWSTR = w!("Splitpad");

static TASKBAR_CREATED: OnceLock<u32> = OnceLock::new();

struct State {
    app: HWND,
    config: Config,
    icon: HICON,
}

// The app is single-threaded: all state is touched only on the UI thread.
thread_local! {
    static STATE: std::cell::RefCell<Option<State>> = const { std::cell::RefCell::new(None) };
}

pub fn message_box(text: &str, flags: MESSAGEBOX_STYLE) {
    unsafe {
        MessageBoxW(None, &HSTRING::from(text), APP_NAME, flags | MB_SETFOREGROUND);
    }
}

/// Config lives next to the exe, so the app is portable.
pub fn config_path() -> PathBuf {
    let exe = std::env::current_exe().unwrap_or_default();
    exe.with_file_name("splitpad.toml")
}

/// Reads the config, creating it with defaults on first run.
fn load_config() -> Result<Config, String> {
    let path = config_path();
    if !path.exists() {
        std::fs::write(&path, config::initial_file()).map_err(|e| format!("Can't create {}: {e}", path.display()))?;
    }
    let text = std::fs::read_to_string(&path).map_err(|e| format!("Can't read {}: {e}", path.display()))?;
    Config::parse(&text).map_err(|errs| format!("Problems in {}:\n\n{}", path.display(), errs.join("\n")))
}

/// Registers every binding; returns the specs that failed (usually taken by another app).
fn register_hotkeys(hwnd: HWND, config: &Config) -> Vec<String> {
    let mut failed = Vec::new();
    for (i, (_, hk, spec)) in config.bindings.iter().enumerate() {
        let mods = HOT_KEY_MODIFIERS(hk.modifiers) | MOD_NOREPEAT;
        if unsafe { RegisterHotKey(Some(hwnd), i as i32, mods, hk.vk) }.is_err() {
            failed.push(spec.clone());
        }
    }
    failed
}

fn unregister_hotkeys(hwnd: HWND, config: &Config) {
    for i in 0..config.bindings.len() {
        unsafe {
            let _ = UnregisterHotKey(Some(hwnd), i as i32);
        }
    }
}

fn warn_failed(failed: &[String]) {
    if !failed.is_empty() {
        message_box(
            &format!(
                "These hotkeys are already used by another program and won't work:\n\n{}\n\n\
                 Change them in Settings (right-click the tray icon).",
                failed.join("\n")
            ),
            MB_ICONWARNING,
        );
    }
}

/// A copy of the settings currently in use.
pub fn current_config() -> Config {
    STATE.with_borrow(|s| s.as_ref().map(|s| s.config.clone())).unwrap_or_else(Config::default_config)
}

/// Validates, writes and applies a changed config.
pub fn save_config(cfg: &Config) -> Result<(), String> {
    let text = cfg.to_toml();
    Config::parse(&text).map_err(|e| e.join("\n"))?;
    std::fs::write(config_path(), text).map_err(|e| format!("Couldn't save {}: {e}", config_path().display()))?;
    reload();
    Ok(())
}

/// Saves drag zones. With `monitor_key`, they apply to that monitor size only;
/// without, they become the shared zones (and that monitor's own set is dropped).
pub fn save_zones(zones: Vec<crate::layout::Ratio>, monitor_key: &str, this_monitor_only: bool) -> Result<(), String> {
    let mut cfg = current_config();
    if this_monitor_only {
        cfg.drag.per_monitor.insert(monitor_key.to_string(), zones);
    } else {
        cfg.drag.zones = zones;
        cfg.drag.custom_zones = true;
        cfg.drag.per_monitor.remove(monitor_key);
    }
    save_config(&cfg)
}

/// Opens the zone editor on the monitor under the cursor.
pub fn edit_zones() {
    zone_editor::show(&current_config().drag, false);
}

/// "Remember app spot": new windows of this program will open where this one is.
fn remember_app(hwnd: HWND) -> Result<(), String> {
    let exe = win::exe_name(hwnd).ok_or("Couldn't tell which program this window belongs to.")?;
    let placement = win::current_placement(hwnd).map_err(|e| e.to_string())?;
    let mut cfg = current_config();
    cfg.apps.insert(exe.clone(), placement);
    save_config(&cfg)?;
    notify("Position remembered", &format!("New {exe} windows will open here. Press Ctrl+Alt+Numpad - to forget."));
    Ok(())
}

fn forget_app(hwnd: HWND) -> Result<(), String> {
    let exe = win::exe_name(hwnd).ok_or("Couldn't tell which program this window belongs to.")?;
    let mut cfg = current_config();
    if cfg.apps.remove(&exe).is_none() {
        notify("Nothing to forget", &format!("No position is remembered for {exe}."));
        return Ok(());
    }
    save_config(&cfg)?;
    notify("Position forgotten", &format!("{exe} windows will open wherever they like again."));
    Ok(())
}

/// Removes a remembered app (from the settings window).
pub fn forget_app_by_name(exe: &str) -> Result<(), String> {
    let mut cfg = current_config();
    if cfg.apps.remove(exe).is_some() {
        save_config(&cfg)?;
    }
    Ok(())
}

/// The app icon (for the settings window).
pub fn icon() -> HICON {
    STATE.with_borrow(|s| s.as_ref().map(|s| s.icon).unwrap_or_default())
}

/// Re-reads the config file and applies it.
pub fn reload() {
    match load_config() {
        Ok(new) => {
            let Some((hwnd, failed)) = STATE.with_borrow_mut(|s| {
                let s = s.as_mut()?;
                unregister_hotkeys(s.app, &s.config);
                s.config = new;
                Some((s.app, register_hotkeys(s.app, &s.config)))
            }) else {
                return; // settings-only preview: no tray app running
            };
            drag::configure(hwnd, current_config().drag);
            autoplace::configure(hwnd, current_config().apps);
            log(&format!("config reloaded, failed hotkeys: {failed:?}"));
            warn_failed(&failed);
        }
        Err(e) => message_box(&format!("{e}\n\nKeeping the previous settings."), MB_ICONERROR),
    }
}

/// Appends a line to splitpad.log next to the exe (kept small: reset at startup).
pub fn log(line: &str) {
    use std::io::Write;
    let path = config_path().with_file_name("splitpad.log");
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(f, "{line}");
    }
}

fn on_hotkey(id: usize) {
    let Some(action) = STATE.with_borrow(|s| s.as_ref()?.config.bindings.get(id).map(|b| b.0)) else {
        log(&format!("hotkey id {id}: no binding"));
        return;
    };
    if action == Action::Mosaic {
        // Tile the monitor of the active window, or the one under the cursor
        // when no app window is active (e.g. the desktop has focus).
        let anchor = win::foreground().ok().unwrap_or_else(|| unsafe {
            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            WindowFromPoint(pt)
        });
        let r = win::mosaic(anchor, current_config().gap);
        log(&format!("hotkey Mosaic: {}", r.map(|n| format!("{n} windows")).unwrap_or_else(|e| e.to_string())));
        return;
    }
    let hwnd = match win::foreground() {
        Ok(h) => h,
        Err(e) => {
            log(&format!("hotkey {action:?}: {e}"));
            return;
        }
    };
    // Failures (e.g. an elevated window) only go to the log.
    let result = match action {
        Action::Slot(d) => {
            let cycle = STATE.with_borrow(|s| s.as_ref().unwrap().config.cycles[Slot::from_digit(d).unwrap().index()].clone());
            win::apply_cycle(hwnd, &cycle, current_config().gap).map(|_| ())
        }
        Action::ToggleMaximize => {
            win::toggle_maximize(hwnd);
            Ok(())
        }
        Action::NextMonitor => win::move_to_monitor(hwnd, 1),
        Action::PrevMonitor => win::move_to_monitor(hwnd, -1),
        Action::Mosaic => Ok(()), // handled above
        Action::RememberApp | Action::ForgetApp => {
            let r = if action == Action::RememberApp { remember_app(hwnd) } else { forget_app(hwnd) };
            if let Err(e) = r {
                message_box(&e, MB_ICONWARNING);
            }
            Ok(())
        }
    };
    match result {
        Ok(()) => log(&format!("hotkey {action:?}: ok, window {:?}", hwnd.0)),
        Err(e) => log(&format!("hotkey {action:?}: failed: {e}")),
    }
}

/// Shows a notification from the tray icon.
pub fn notify(title: &str, body: &str) {
    let Some((hwnd, icon)) = STATE.with_borrow(|s| s.as_ref().map(|s| (s.app, s.icon))) else { return };
    let mut nid = tray_data(hwnd, icon);
    nid.uFlags = NIF_INFO;
    let title: Vec<u16> = title.encode_utf16().take(nid.szInfoTitle.len() - 1).collect();
    let body: Vec<u16> = body.encode_utf16().take(nid.szInfo.len() - 1).collect();
    nid.szInfoTitle[..title.len()].copy_from_slice(&title);
    nid.szInfo[..body.len()].copy_from_slice(&body);
    nid.dwInfoFlags = NIIF_INFO;
    unsafe {
        let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
    }
}

fn notify_started(failed: usize) {
    if failed == 0 {
        notify("Splitpad is running", "Ctrl+Alt+Numpad 1-9 tiles the active window. Right-click the tray icon for options.");
    } else {
        notify("Splitpad is running", &format!("{failed} hotkey(s) couldn't be registered. See the warning."));
    }
}

fn tray_data(hwnd: HWND, icon: HICON) -> NOTIFYICONDATAW {
    let mut nid = NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: TRAY_ID,
        uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
        uCallbackMessage: WM_TRAY,
        hIcon: icon,
        ..Default::default()
    };
    let tip: Vec<u16> = "Splitpad (Ctrl+Alt+Numpad)".encode_utf16().collect();
    nid.szTip[..tip.len()].copy_from_slice(&tip);
    nid
}

fn add_tray(hwnd: HWND) {
    let icon = STATE.with_borrow(|s| s.as_ref().unwrap().icon);
    unsafe {
        let _ = Shell_NotifyIconW(NIM_ADD, &tray_data(hwnd, icon));
    }
}

fn show_menu(hwnd: HWND) {
    unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        let _ = AppendMenuW(menu, MF_STRING, CMD_SETTINGS, w!("Settings…"));
        let _ = SetMenuDefaultItem(menu, CMD_SETTINGS as u32, 0);
        let _ = AppendMenuW(menu, MF_STRING, CMD_ZONES, w!("Edit zones…"));
        let checked = if autostart::is_enabled() { MF_CHECKED } else { MF_UNCHECKED };
        let _ = AppendMenuW(menu, MF_STRING | checked, CMD_AUTOSTART, w!("Start with Windows"));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
        let _ = AppendMenuW(menu, MF_STRING, CMD_OPEN_CONFIG, w!("Open config file"));
        let _ = AppendMenuW(menu, MF_STRING, CMD_RELOAD, w!("Reload config"));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
        let _ = AppendMenuW(menu, MF_STRING, CMD_QUIT, w!("Quit"));
        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        // Needed so the menu closes when the user clicks elsewhere.
        let _ = SetForegroundWindow(hwnd);
        let _ = TrackPopupMenu(menu, TPM_RIGHTBUTTON | TPM_BOTTOMALIGN, pt.x, pt.y, None, hwnd, None);
        let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(menu);
    }
}

pub fn open_config() {
    let path = HSTRING::from(config_path().as_os_str());
    unsafe {
        ShellExecuteW(None, w!("open"), w!("notepad.exe"), &path, None, SW_SHOWNORMAL);
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_HOTKEY => on_hotkey(wp.0),
        WM_TRAY => match (lp.0 as u32) & 0xFFFF {
            WM_RBUTTONUP | WM_CONTEXTMENU => show_menu(hwnd),
            WM_LBUTTONDBLCLK => settings::show(),
            _ => {}
        },
        WM_COMMAND => match wp.0 & 0xFFFF {
            CMD_OPEN_CONFIG => open_config(),
            CMD_RELOAD => reload(),
            CMD_SETTINGS => settings::show(),
            CMD_ZONES => edit_zones(),
            CMD_AUTOSTART => {
                if let Err(e) = autostart::set(!autostart::is_enabled()) {
                    message_box(&e, MB_ICONERROR);
                }
            }
            CMD_QUIT => unsafe {
                let _ = DestroyWindow(hwnd);
            },
            _ => {}
        },
        WM_TIMER if wp.0 == drag::TIMER_ID => drag::tick(),
        WM_TIMER if wp.0 == autoplace::TIMER_ID => autoplace::tick(),
        drag::WM_DRAG_DROP => {
            if let Some(r) = drag::drop_pending(current_config().gap) {
                log(&format!("drag drop: {}", r.map(|_| "ok".to_string()).unwrap_or_else(|e| e.to_string())));
            }
        }
        WM_DESTROY => unsafe {
            drag::shutdown();
            autoplace::shutdown();
            let _ = Shell_NotifyIconW(NIM_DELETE, &tray_data(hwnd, HICON::default()));
            PostQuitMessage(0);
        },
        // Explorer restarted: the tray icon is gone, add it again.
        m if Some(&m) == TASKBAR_CREATED.get() => add_tray(hwnd),
        _ => return unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
    LRESULT(0)
}

/// Draws the tray icon: a 2×2 grid of tiles, like a split screen.
fn make_icon() -> HICON {
    unsafe {
        let size = GetSystemMetrics(SM_CXSMICON).max(16);
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: size,
                biHeight: -size, // top-down
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
        let Ok(color) = CreateDIBSection(None, &bmi, DIB_RGB_COLORS, &mut bits, None, 0) else {
            return LoadIconW(None, IDI_APPLICATION).unwrap_or_default();
        };
        let px = std::slice::from_raw_parts_mut(bits as *mut u32, (size * size) as usize);
        let gap = (size / 8).max(1);
        let half = size / 2;
        for y in 0..size {
            for x in 0..size {
                let in_gap = (x >= half - gap / 2 - gap % 2 && x < half + gap / 2) || (y >= half - gap / 2 - gap % 2 && y < half + gap / 2);
                let edge = x == 0 || y == 0 || x == size - 1 || y == size - 1;
                // Top-left tile highlighted, others lighter (premultiplied ARGB).
                let argb = if in_gap || edge {
                    0x0000_0000
                } else if x < half && y < half {
                    0xFF3B_82F6 // blue
                } else {
                    0xFFE5_E7EB // light grey
                };
                px[(y * size + x) as usize] = argb;
            }
        }
        let mask = CreateBitmap(size, size, 1, 1, None);
        let info = ICONINFO { fIcon: true.into(), xHotspot: 0, yHotspot: 0, hbmMask: mask, hbmColor: color };
        let icon = CreateIconIndirect(&info).unwrap_or_default();
        let _ = DeleteObject(color.into());
        let _ = DeleteObject(mask.into());
        icon
    }
}

pub fn run() {
    let _ = std::fs::remove_file(config_path().with_file_name("splitpad.log"));
    log(&format!("started: {}", std::env::current_exe().unwrap_or_default().display()));

    // Single instance. The handle is intentionally kept open until exit.
    let _mutex = unsafe { CreateMutexW(None, true, w!("Local\\Splitpad-single-instance")) };
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        log("another instance is already running; exiting");
        message_box("Splitpad is already running. Look for its icon in the tray.", MB_ICONINFORMATION);
        return;
    }

    let config = match load_config() {
        Ok(c) => c,
        Err(e) => {
            message_box(&format!("{e}\n\nUsing the built-in defaults."), MB_ICONERROR);
            Config::default_config()
        }
    };

    unsafe {
        TASKBAR_CREATED.get_or_init(|| RegisterWindowMessageW(w!("TaskbarCreated")));
        let instance = GetModuleHandleW(None).unwrap_or_default().into();
        let class = WNDCLASSW { lpfnWndProc: Some(wndproc), hInstance: instance, lpszClassName: w!("SplitpadHidden"), ..Default::default() };
        RegisterClassW(&class);
        // A real (never shown) top-level window, so it receives TaskbarCreated.
        let Ok(hwnd) = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            w!("SplitpadHidden"),
            APP_NAME,
            WS_OVERLAPPED,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance),
            None,
        ) else {
            message_box("Couldn't create the app window.", MB_ICONERROR);
            return;
        };

        let failed = register_hotkeys(hwnd, &config);
        drag::configure(hwnd, config.drag.clone());
        autoplace::mark_existing_seen(win::monitors().iter().flat_map(|m| win::windows_on_monitor(m.handle)));
        autoplace::configure(hwnd, config.apps.clone());
        log(&format!("drag hook installed: {}", drag::hooked()));
        STATE.with_borrow_mut(|s| *s = Some(State { app: hwnd, config, icon: make_icon() }));
        add_tray(hwnd);
        log(&format!("hotkeys registered, failed: {failed:?}"));
        notify_started(failed.len());
        warn_failed(&failed);

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            // Tab / Enter / Esc handling for the settings window.
            let dlg = settings::window();
            if !dlg.is_invalid() && IsDialogMessageW(dlg, &msg).as_bool() {
                continue;
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

/// Debug: opens only the zone editor, with nothing saved.
pub fn run_zone_editor_only() {
    zone_editor::show(&Config::default_config().drag, true);
    unsafe {
        let mut msg = MSG::default();
        while !zone_editor::window().is_invalid() && GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

/// Debug: opens only the settings window (no tray, no hotkeys), for checking its layout.
pub fn run_settings_only() {
    settings::show();
    unsafe {
        let mut msg = MSG::default();
        while !settings::window().is_invalid() && GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let dlg = settings::window();
            if !dlg.is_invalid() && IsDialogMessageW(dlg, &msg).as_bool() {
                continue;
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}
