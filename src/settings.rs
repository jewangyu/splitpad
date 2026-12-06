//! The settings window: start with Windows, drag-to-zone, and hotkeys.
//! Built from plain Win32 controls; layout is in 96-DPI units, scaled per monitor.

use crate::app;
use crate::autostart;
use crate::config::{Config, DragModifier, ACTIONS, GAP_RANGE};
use std::cell::RefCell;
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow, SystemParametersInfoForDpi};
use windows::Win32::UI::WindowsAndMessaging::*;

// Control styles and messages (raw values keep the code free of type juggling).
const BS_DEFPUSHBUTTON: u32 = 0x1;
const BS_AUTOCHECKBOX: u32 = 0x3;
const BS_GROUPBOX: u32 = 0x7;
const ES_AUTOHSCROLL: u32 = 0x80;
const CBS_DROPDOWNLIST: u32 = 0x3;
const SS_CENTERIMAGE: u32 = 0x200;
const BM_GETCHECK: u32 = 0xF0;
const BM_SETCHECK: u32 = 0xF1;
const CB_ADDSTRING: u32 = 0x143;
const CB_GETCURSEL: u32 = 0x147;
const CB_SETCURSEL: u32 = 0x14E;

const ID_OK: usize = 1;
const ID_CANCEL: usize = 2;
const ID_AUTOSTART: i32 = 100;
const ID_DRAG: i32 = 101;
const ID_MODIFIER: i32 = 102;
const ID_EDIT_FILE: usize = 300;
const ID_DEFAULTS: usize = 301;
const ID_ZONES: usize = 302;
const ID_FORGET: usize = 303;
const ID_APPS: i32 = 104;
const LB_ADDSTRING: u32 = 0x180;
const LB_RESETCONTENT: u32 = 0x184;
const LB_GETCURSEL: u32 = 0x188;
const LBS_NOTIFY: u32 = 0x1;
const ID_HOTKEY0: i32 = 200;
const ID_GAP: i32 = 103;

// Layout, in 96-DPI pixels.
const MARGIN: i32 = 12;
const LABEL_W: i32 = 112;
const EDIT_W: i32 = 150;
const COL_GAP: i32 = 20;
const ROW_H: i32 = 30;
const CTRL_H: i32 = 23;
const CLIENT_W: i32 = MARGIN * 2 + 12 * 2 + (LABEL_W + EDIT_W) * 2 + COL_GAP;

struct Ui {
    hwnd: HWND,
    font: HFONT,
    /// Each child with its rect in 96-DPI units, for relayout on DPI change.
    items: Vec<(HWND, [i32; 4])>,
    autostart: HWND,
    drag: HWND,
    modifier: HWND,
    gap: HWND,
    edits: Vec<HWND>,
    apps: HWND,
    /// Exe names in the order shown in the apps list.
    app_names: Vec<String>,
    client_h: i32,
}

thread_local! {
    static UI: RefCell<Option<Ui>> = const { RefCell::new(None) };
}

/// The settings window, if open (the message loop needs it for Tab/Enter/Esc).
pub fn window() -> HWND {
    UI.with_borrow(|u| u.as_ref().map(|u| u.hwnd).unwrap_or_default())
}

fn scale(v: i32, dpi: u32) -> i32 {
    (v as i64 * dpi as i64 / 96) as i32
}

fn make_font(dpi: u32) -> HFONT {
    unsafe {
        let mut ncm = NONCLIENTMETRICSW { cbSize: std::mem::size_of::<NONCLIENTMETRICSW>() as u32, ..Default::default() };
        let _ = SystemParametersInfoForDpi(SPI_GETNONCLIENTMETRICS.0, ncm.cbSize, Some(&mut ncm as *mut _ as *mut _), 0, dpi);
        CreateFontIndirectW(&ncm.lfMessageFont)
    }
}

fn send(h: HWND, msg: u32, wp: usize, lp: isize) -> isize {
    unsafe { SendMessageW(h, msg, Some(WPARAM(wp)), Some(LPARAM(lp))).0 }
}

fn get_text(h: HWND) -> String {
    let mut buf = [0u16; 256];
    let n = unsafe { GetWindowTextW(h, &mut buf) };
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

fn set_text(h: HWND, s: &str) {
    unsafe {
        let _ = SetWindowTextW(h, &HSTRING::from(s));
    }
}

fn relayout(ui: &mut Ui, dpi: u32) {
    let font = make_font(dpi);
    for (h, [x, y, w, hh]) in &ui.items {
        unsafe {
            let _ = SetWindowPos(
                *h,
                None,
                scale(*x, dpi),
                scale(*y, dpi),
                scale(*w, dpi),
                scale(*hh, dpi),
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
        send(*h, WM_SETFONT, font.0 as usize, 1);
    }
    if !ui.font.is_invalid() {
        unsafe {
            let _ = DeleteObject(ui.font.into());
        }
    }
    ui.font = font;
}

/// Refreshes the remembered-apps list from the settings in use.
fn fill_apps(ui: &mut Ui) {
    let cfg = app::current_config();
    send(ui.apps, LB_RESETCONTENT, 0, 0);
    ui.app_names.clear();
    for (exe, p) in &cfg.apps {
        let r = p.rect;
        let what = if p.maximized {
            "maximized".to_string()
        } else {
            format!("{:.0}% × {:.0}% at {:.0}%, {:.0}%", r.w, r.h, r.x, r.y)
        };
        let text = HSTRING::from(format!("{exe}    —    {what}, monitor {}", p.monitor + 1));
        send(ui.apps, LB_ADDSTRING, 0, text.as_ptr() as isize);
        ui.app_names.push(exe.clone());
    }
    if cfg.apps.is_empty() {
        let text = HSTRING::from("(none yet: press Ctrl+Alt+Numpad + on a window)");
        send(ui.apps, LB_ADDSTRING, 0, text.as_ptr() as isize);
    }
}

fn forget_selected() {
    let Some(name) = UI.with_borrow(|u| {
        let ui = u.as_ref()?;
        let i = send(ui.apps, LB_GETCURSEL, 0, 0);
        (i >= 0).then(|| ui.app_names.get(i as usize).cloned()).flatten()
    }) else {
        return;
    };
    if let Err(e) = app::forget_app_by_name(&name) {
        app::message_box(&e, MB_ICONERROR);
    }
    UI.with_borrow_mut(|u| {
        if let Some(ui) = u {
            fill_apps(ui);
        }
    });
}

/// Puts the values of `cfg` (and the current autostart state) into the controls.
fn fill(ui: &Ui, cfg: &Config) {
    send(ui.autostart, BM_SETCHECK, autostart::is_enabled() as usize, 0);
    send(ui.drag, BM_SETCHECK, cfg.drag.enabled as usize, 0);
    let sel = DragModifier::ALL.iter().position(|m| *m == cfg.drag.modifier).unwrap_or(0);
    send(ui.modifier, CB_SETCURSEL, sel, 0);
    set_text(ui.gap, &cfg.gap.to_string());
    for ((name, _, _), edit) in ACTIONS.iter().zip(&ui.edits) {
        set_text(*edit, cfg.hotkey_specs.get(*name).map(String::as_str).unwrap_or(""));
    }
}

fn save(hwnd: HWND) {
    // Read the controls first, then act without holding the RefCell: message
    // boxes run a modal loop that can call back into this window.
    let Some((autostart_on, drag_on, modifier, gap_text, specs)) = UI.with_borrow(|u| {
        let ui = u.as_ref()?;
        let sel = send(ui.modifier, CB_GETCURSEL, 0, 0).max(0) as usize;
        let specs: Vec<(String, String)> = ACTIONS
            .iter()
            .zip(&ui.edits)
            .map(|((name, _, _), e)| (name.to_string(), get_text(*e).trim().to_lowercase()))
            .collect();
        Some((
            send(ui.autostart, BM_GETCHECK, 0, 0) == 1,
            send(ui.drag, BM_GETCHECK, 0, 0) == 1,
            DragModifier::ALL[sel.min(2)],
            get_text(ui.gap),
            specs,
        ))
    }) else {
        return;
    };

    let mut cfg = app::current_config();
    cfg.drag.enabled = drag_on;
    cfg.drag.modifier = modifier;
    match gap_text.trim().parse::<i32>() {
        Ok(g) if GAP_RANGE.contains(&g) => cfg.gap = g,
        _ => {
            app::message_box(
                &format!("Space between windows must be a whole number from {} to {}.", GAP_RANGE.start(), GAP_RANGE.end()),
                MB_ICONWARNING,
            );
            return;
        }
    }
    for (name, spec) in specs {
        cfg.hotkey_specs.insert(name, spec);
    }
    let text = cfg.to_toml();
    if let Err(errs) = Config::parse(&text) {
        app::message_box(&format!("Please fix these first:\n\n{}", errs.join("\n")), MB_ICONWARNING);
        return;
    }
    if let Err(e) = std::fs::write(app::config_path(), &text) {
        app::message_box(&format!("Couldn't save {}:\n{e}", app::config_path().display()), MB_ICONERROR);
        return;
    }
    if autostart_on != autostart::is_enabled() {
        if let Err(e) = autostart::set(autostart_on) {
            app::message_box(&e, MB_ICONERROR);
        }
    }
    unsafe {
        let _ = DestroyWindow(hwnd);
    }
    app::reload();
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_COMMAND if (wp.0 >> 16) & 0xFFFF == 0 => match wp.0 & 0xFFFF {
            ID_OK => save(hwnd),
            ID_CANCEL => unsafe {
                let _ = DestroyWindow(hwnd);
            },
            ID_EDIT_FILE => app::open_config(),
            ID_ZONES => app::edit_zones(),
            ID_FORGET => forget_selected(),
            ID_DEFAULTS => UI.with_borrow(|u| {
                if let Some(ui) = u {
                    fill(ui, &Config::default_config());
                }
            }),
            _ => {}
        },
        WM_DPICHANGED => {
            let dpi = (wp.0 & 0xFFFF) as u32;
            UI.with_borrow_mut(|u| {
                if let Some(ui) = u {
                    relayout(ui, dpi);
                }
            });
            let r = unsafe { &*(lp.0 as *const RECT) };
            unsafe {
                let _ = SetWindowPos(hwnd, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
            }
        }
        WM_CLOSE => unsafe {
            let _ = DestroyWindow(hwnd);
        },
        WM_DESTROY => {
            let font = UI.with_borrow_mut(|u| u.take().map(|ui| ui.font));
            if let Some(f) = font {
                unsafe {
                    let _ = DeleteObject(f.into());
                }
            }
        }
        _ => return unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
    LRESULT(0)
}

fn child(parent: HWND, class: PCWSTR, text: &str, style: u32, ex: WINDOW_EX_STYLE, id: i32) -> HWND {
    unsafe {
        CreateWindowExW(
            ex,
            class,
            &HSTRING::from(text),
            WINDOW_STYLE(style) | WS_CHILD | WS_VISIBLE,
            0,
            0,
            0,
            0,
            Some(parent),
            Some(HMENU(id as isize as *mut _)),
            None,
            None,
        )
        .unwrap_or_default()
    }
}

/// Opens the settings window, or brings it to the front if already open.
pub fn show() {
    let existing = window();
    if !existing.is_invalid() {
        unsafe {
            let _ = ShowWindow(existing, SW_RESTORE);
            let _ = SetForegroundWindow(existing);
        }
        return;
    }
    unsafe {
        let instance = GetModuleHandleW(None).unwrap_or_default().into();
        let class = WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: instance,
            lpszClassName: w!("SplitpadSettings"),
            hbrBackground: HBRUSH((COLOR_BTNFACE.0 + 1) as isize as *mut _),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            hIcon: app::icon(),
            ..Default::default()
        };
        RegisterClassW(&class); // fails harmlessly if already registered
        let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;
        let Ok(hwnd) = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            w!("SplitpadSettings"),
            w!("Splitpad Settings"),
            style,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            100,
            100,
            None,
            None,
            Some(instance),
            None,
        ) else {
            return;
        };

        let tab = WS_TABSTOP.0;
        let none = WINDOW_EX_STYLE::default();
        let mut items = Vec::new();
        let inner = CLIENT_W - 2 * MARGIN;

        // General.
        let mut y = 8;
        items.push((child(hwnd, w!("BUTTON"), "General", BS_GROUPBOX, none, -1), [MARGIN, y, inner, 120]));
        let autostart = child(hwnd, w!("BUTTON"), "Start Splitpad when Windows starts", BS_AUTOCHECKBOX | tab | WS_GROUP.0, none, ID_AUTOSTART);
        items.push((autostart, [MARGIN + 12, y + 24, inner - 24, CTRL_H]));
        let drag = child(hwnd, w!("BUTTON"), "Snap windows into zones while dragging with", BS_AUTOCHECKBOX | tab, none, ID_DRAG);
        items.push((drag, [MARGIN + 12, y + 54, 264, CTRL_H]));
        let modifier = child(hwnd, w!("COMBOBOX"), "", CBS_DROPDOWNLIST | tab | WS_VSCROLL.0, none, ID_MODIFIER);
        items.push((modifier, [MARGIN + 12 + 268, y + 53, 80, 120]));
        items.push((child(hwnd, w!("STATIC"), "held", SS_CENTERIMAGE, none, -1), [MARGIN + 12 + 354, y + 54, 40, CTRL_H]));
        items.push((child(hwnd, w!("BUTTON"), "Edit zones…", tab, none, ID_ZONES as i32), [CLIENT_W - MARGIN - 12 - 110, y + 52, 110, 27]));
        items.push((child(hwnd, w!("STATIC"), "Space between windows:", SS_CENTERIMAGE, none, -1), [MARGIN + 12, y + 86, 150, CTRL_H]));
        let gap = child(hwnd, w!("EDIT"), "", ES_AUTOHSCROLL | tab, WS_EX_CLIENTEDGE, ID_GAP);
        items.push((gap, [MARGIN + 12 + 152, y + 86, 48, CTRL_H]));
        items.push((
            child(hwnd, w!("STATIC"), "px    (-1 = no double border line, 0 = touching, 8 = 8 px gaps)", SS_CENTERIMAGE, none, -1),
            [MARGIN + 12 + 206, y + 86, inner - 230, CTRL_H],
        ));
        for m in ["Shift", "Ctrl", "Alt"] {
            send(modifier, CB_ADDSTRING, 0, HSTRING::from(m).as_ptr() as isize);
        }

        // Hotkeys, in two columns.
        y += 132;
        // Left column: the nine numpad slots. Right column: everything else.
        let rows = 9;
        let group_h = 30 + rows * ROW_H + 30;
        items.push((child(hwnd, w!("BUTTON"), "Hotkeys", BS_GROUPBOX, none, -1), [MARGIN, y, inner, group_h]));
        let mut edits = Vec::new();
        for (i, (_, label, _)) in ACTIONS.iter().enumerate() {
            let (col, row) = if i < rows as usize { (0, i as i32) } else { (1, i as i32 - rows) };
            let x = MARGIN + 12 + col * (LABEL_W + EDIT_W + COL_GAP);
            let yy = y + 24 + row * ROW_H;
            items.push((child(hwnd, w!("STATIC"), label, SS_CENTERIMAGE, none, -1), [x, yy, LABEL_W - 6, CTRL_H]));
            let e = child(hwnd, w!("EDIT"), "", ES_AUTOHSCROLL | tab, WS_EX_CLIENTEDGE, ID_HOTKEY0 + i as i32);
            items.push((e, [x + LABEL_W, yy, EDIT_W, CTRL_H]));
            edits.push(e);
        }
        items.push((
            child(hwnd, w!("STATIC"), "Examples: ctrl+alt+num5, win+shift+left, ctrl+alt+u. Leave empty to turn a hotkey off.", 0, none, -1),
            [MARGIN + 12, y + 28 + rows * ROW_H, inner - 24, 20],
        ));

        // Remembered apps.
        y += group_h + 12;
        let apps_h = 120;
        items.push((child(hwnd, w!("BUTTON"), "Remembered app positions", BS_GROUPBOX, none, -1), [MARGIN, y, inner, apps_h]));
        let apps = child(hwnd, w!("LISTBOX"), "", LBS_NOTIFY | tab | WS_VSCROLL.0, WS_EX_CLIENTEDGE, ID_APPS);
        items.push((apps, [MARGIN + 12, y + 24, inner - 24 - 128, 84]));
        items.push((child(hwnd, w!("BUTTON"), "Forget selected", tab, none, ID_FORGET as i32), [CLIENT_W - MARGIN - 12 - 120, y + 24, 120, 28]));

        // Buttons.
        y += apps_h + 12;
        items.push((child(hwnd, w!("BUTTON"), "Edit config file…", tab, none, ID_EDIT_FILE as i32), [MARGIN, y, 130, 28]));
        items.push((child(hwnd, w!("BUTTON"), "Restore defaults", tab, none, ID_DEFAULTS as i32), [MARGIN + 138, y, 130, 28]));
        items.push((child(hwnd, w!("BUTTON"), "Save", BS_DEFPUSHBUTTON | tab, none, ID_OK as i32), [CLIENT_W - MARGIN - 2 * 90 - 8, y, 90, 28]));
        items.push((child(hwnd, w!("BUTTON"), "Cancel", tab, none, ID_CANCEL as i32), [CLIENT_W - MARGIN - 90, y, 90, 28]));
        let client_h = y + 28 + MARGIN;

        let mut ui = Ui { hwnd, font: HFONT::default(), items, autostart, drag, modifier, gap, edits, apps, app_names: Vec::new(), client_h };
        let dpi = GetDpiForWindow(hwnd);
        relayout(&mut ui, dpi);
        fill(&ui, &app::current_config());
        fill_apps(&mut ui);

        // Size for the client area and centre on the monitor under the cursor.
        let mut r = RECT { left: 0, top: 0, right: scale(CLIENT_W, dpi), bottom: scale(ui.client_h, dpi) };
        let _ = AdjustWindowRectExForDpi(&mut r, style, false, WINDOW_EX_STYLE::default(), dpi);
        let (w, h) = (r.right - r.left, r.bottom - r.top);
        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST), &mut mi);
        let wa = mi.rcWork;
        let x = wa.left + (wa.right - wa.left - w) / 2;
        let y = wa.top + (wa.bottom - wa.top - h) / 2;
        UI.with_borrow_mut(|u| *u = Some(ui));
        let _ = SetWindowPos(hwnd, None, x, y, w, h, SWP_NOZORDER);
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
    }
}
