//! Visual zone editor: a translucent canvas over the work area of one monitor.
//! Drag to draw a zone (snapped to a 24×12 grid; hold Alt for free drawing),
//! click to select, Delete or right-click to remove. A small toolbar offers
//! presets, Save and Cancel.

use crate::app;
use crate::layout::{self, Ratio, Rect, SNAP_COLS, SNAP_ROWS};
use std::cell::RefCell;
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{GetDpiForWindow, SystemParametersInfoForDpi};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, ReleaseCapture, SetCapture, SetFocus};
use windows::Win32::UI::WindowsAndMessaging::*;

const VK_BACK: usize = 0x08;
const VK_RETURN: usize = 0x0D;
const VK_ESCAPE: usize = 0x1B;
const VK_DELETE: usize = 0x2E;
const VK_MENU: i32 = 0x12;

/// Toolbar buttons: (id, label, preset name or "" for an action).
const BUTTONS: [(usize, &str, &str); 7] = [
    (1, "Default", "default"),
    (2, "Thirds", "thirds"),
    (3, "Ultrawide ¼ ½ ¼", "ultrawide"),
    (4, "Quarters", "quarters"),
    (5, "Clear", ""),
    (6, "Save", ""),
    (7, "Cancel", ""),
];
const ID_CLEAR: usize = 5;
/// "Zones for: all monitors / this monitor only" drop-down.
const ID_SCOPE: usize = 8;
const CB_ADDSTRING: u32 = 0x143;
const CB_GETCURSEL: u32 = 0x147;
const CB_SETCURSEL: u32 = 0x14E;
const CBN_CLOSEUP: usize = 8;
const ID_SAVE: usize = 6;
const ID_CANCEL: usize = 7;

struct Editor {
    hwnd: HWND,
    toolbar: HWND,
    toolbar_font: HFONT,
    /// Work area in screen pixels; the canvas covers exactly this.
    work: Rect,
    /// Monitor size key for per-monitor zones, e.g. "3440x1440".
    monitor_key: String,
    scope: HWND,
    zones: Vec<Ratio>,
    selected: Option<usize>,
    /// Zone under the mouse, highlighted so overlapping zones are easy to tell apart.
    hover: Option<usize>,
    /// Corner points (screen pixels) of a zone being drawn.
    drawing: Option<((i32, i32), (i32, i32))>,
    /// True when launched for a preview only (no tray app to save into).
    preview: bool,
}

thread_local! {
    static ED: RefCell<Option<Editor>> = const { RefCell::new(None) };
}

pub fn window() -> HWND {
    ED.with_borrow(|e| e.as_ref().map(|e| e.hwnd).unwrap_or_default())
}

fn rgb(r: u8, g: u8, b: u8) -> COLORREF {
    COLORREF(r as u32 | (g as u32) << 8 | (b as u32) << 16)
}

fn font(height_px: i32, weight: i32) -> HFONT {
    unsafe {
        CreateFontW(
            -height_px, 0, 0, 0, weight, 0, 0, 0,
            DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY,
            (DEFAULT_PITCH.0 | FF_SWISS.0) as u32,
            w!("Segoe UI"),
        )
    }
}

fn to_client(work: Rect, r: Rect) -> RECT {
    RECT { left: r.left - work.left, top: r.top - work.top, right: r.right - work.left, bottom: r.bottom - work.top }
}

fn paint(hwnd: HWND) {
    let Some((work, zones, selected, hover, drawing_rect)) = ED.with_borrow(|e| {
        let e = e.as_ref()?;
        let snap = unsafe { GetKeyState(VK_MENU) } >= 0;
        let d = e.drawing.and_then(|(a, b)| layout::rect_from_points(e.work, a, b, snap));
        Some((e.work, e.zones.clone(), e.selected, e.hover, d))
    }) else {
        return;
    };
    unsafe {
        let mut ps = PAINTSTRUCT::default();
        let hdc = BeginPaint(hwnd, &mut ps);
        let (w, h) = (work.width(), work.height());
        // Double buffer to avoid flicker while drawing.
        let mem = CreateCompatibleDC(Some(hdc));
        let bmp = CreateCompatibleBitmap(hdc, w, h);
        let old_bmp = SelectObject(mem, bmp.into());
        let dpi = GetDpiForWindow(hwnd).max(96) as i32;

        let bg = CreateSolidBrush(rgb(24, 26, 32));
        FillRect(mem, &RECT { left: 0, top: 0, right: w, bottom: h }, bg);
        let _ = DeleteObject(bg.into());

        // Faint snap grid; stronger lines on halves and thirds.
        let faint = CreatePen(PS_SOLID, 1, rgb(44, 48, 58));
        let strong = CreatePen(PS_SOLID, 1, rgb(70, 76, 90));
        for i in 1..SNAP_COLS {
            let x = (w as f64 * i as f64 / SNAP_COLS as f64).round() as i32;
            SelectObject(mem, if i % 4 == 0 || i % 12 == 0 { strong } else { faint }.into());
            let _ = MoveToEx(mem, x, 0, None);
            let _ = LineTo(mem, x, h);
        }
        for i in 1..SNAP_ROWS {
            let y = (h as f64 * i as f64 / SNAP_ROWS as f64).round() as i32;
            SelectObject(mem, if i % 6 == 0 || i % 4 == 0 { strong } else { faint }.into());
            let _ = MoveToEx(mem, 0, y, None);
            let _ = LineTo(mem, w, y);
        }

        // Zones: biggest first so smaller (nested) ones stay visible on top.
        let mut order: Vec<usize> = (0..zones.len()).collect();
        order.sort_by(|a, b| (zones[*b].w * zones[*b].h).total_cmp(&(zones[*a].w * zones[*a].h)));
        // The selected zone is drawn last, filled, on top of everything.
        if let Some(sel) = selected {
            order.retain(|i| *i != sel);
            order.push(sel);
        }
        let label_font = font(36 * dpi / 96, 600);
        let small_font = font(15 * dpi / 96, 400);
        SetBkMode(mem, TRANSPARENT);
        for i in order {
            let r = to_client(work, zones[i].resolve(work));
            // Zones are drawn edge to edge: neighbours share a border, with no gap.
            let inset = r;
            let sel = selected == Some(i);
            let hot = hover == Some(i);
            // Unselected zones are outlines only, so overlapping zones stay visible.
            if sel {
                let fill = CreateSolidBrush(rgb(59, 130, 246));
                FillRect(mem, &inset, fill);
                let _ = DeleteObject(fill.into());
            }
            let edge = CreateSolidBrush(match (sel, hot) {
                (true, _) => rgb(255, 255, 255),
                (false, true) => rgb(250, 204, 21),
                _ => rgb(110, 150, 225),
            });
            for k in 0..(if sel || hot { 3 } else { 1 }) {
                FrameRect(mem, &RECT { left: inset.left + k, top: inset.top + k, right: inset.right - k, bottom: inset.bottom - k }, edge);
            }
            let _ = DeleteObject(edge.into());
            SetTextColor(mem, rgb(255, 255, 255));
            SelectObject(mem, label_font.into());
            let mut text: Vec<u16> = format!("{}", i + 1).encode_utf16().collect();
            let mut tr = inset;
            DrawTextW(mem, &mut text, &mut tr, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
            SelectObject(mem, small_font.into());
            let z = zones[i];
            let mut size: Vec<u16> = format!("{:.0}% × {:.0}%", z.w, z.h).encode_utf16().collect();
            let mut sr = RECT { top: inset.top + (inset.bottom - inset.top) / 2 + 26 * dpi / 96, ..inset };
            DrawTextW(mem, &mut size, &mut sr, DT_CENTER | DT_TOP | DT_SINGLELINE);
        }

        // The zone being drawn.
        if let Some(d) = drawing_rect {
            let r = to_client(work, d.resolve(work));
            let fill = CreateSolidBrush(rgb(250, 204, 21));
            FrameRect(mem, &r, fill);
            FrameRect(mem, &RECT { left: r.left + 1, top: r.top + 1, right: r.right - 1, bottom: r.bottom - 1 }, fill);
            FrameRect(mem, &RECT { left: r.left + 2, top: r.top + 2, right: r.right - 2, bottom: r.bottom - 2 }, fill);
            let _ = DeleteObject(fill.into());
        }

        // Help line at the bottom.
        SelectObject(mem, small_font.into());
        SetTextColor(mem, rgb(200, 205, 215));
        let mut help: Vec<u16> = "Drag to draw a zone (hold Alt to skip snapping)  ·  Click to select, click again for overlapping zones  ·  Delete removes the selected zone  ·  Enter saves  ·  Esc cancels"
            .encode_utf16()
            .collect();
        let mut hr = RECT { left: 0, top: h - 40 * dpi / 96, right: w, bottom: h - 12 * dpi / 96 };
        DrawTextW(mem, &mut help, &mut hr, DT_CENTER | DT_VCENTER | DT_SINGLELINE);

        let _ = BitBlt(hdc, 0, 0, w, h, Some(mem), 0, 0, SRCCOPY);
        SelectObject(mem, old_bmp);
        let _ = DeleteObject(bmp.into());
        let _ = DeleteObject(faint.into());
        let _ = DeleteObject(strong.into());
        let _ = DeleteObject(label_font.into());
        let _ = DeleteObject(small_font.into());
        let _ = DeleteDC(mem);
        let _ = EndPaint(hwnd, &ps);
    }
}

fn redraw() {
    let h = window();
    if !h.is_invalid() {
        unsafe {
            let _ = InvalidateRect(Some(h), None, false);
        }
    }
}

fn screen_pt(hwnd: HWND, lp: LPARAM) -> (i32, i32) {
    let mut p = POINT { x: (lp.0 & 0xFFFF) as i16 as i32, y: ((lp.0 >> 16) & 0xFFFF) as i16 as i32 };
    unsafe {
        let _ = ClientToScreen(hwnd, &mut p);
    }
    (p.x, p.y)
}

fn close() {
    let (hwnd, toolbar) = ED.with_borrow(|e| e.as_ref().map(|e| (e.hwnd, e.toolbar)).unwrap_or_default());
    unsafe {
        if !toolbar.is_invalid() {
            let _ = DestroyWindow(toolbar);
        }
        if !hwnd.is_invalid() {
            let _ = DestroyWindow(hwnd);
        }
    }
}

fn save() {
    let Some((zones, preview, key, scope)) =
        ED.with_borrow(|e| e.as_ref().map(|e| (e.zones.clone(), e.preview, e.monitor_key.clone(), e.scope)))
    else {
        return;
    };
    let this_monitor_only = unsafe { SendMessageW(scope, CB_GETCURSEL, None, None) }.0 == 1;
    if zones.is_empty() {
        app::message_box("Draw at least one zone, or pick a preset.", MB_ICONINFORMATION);
        return;
    }
    if !preview {
        if let Err(e) = app::save_zones(zones, &key, this_monitor_only) {
            app::message_box(&e, MB_ICONERROR);
            return;
        }
    }
    close();
}

fn command(id: usize) {
    match id {
        ID_SAVE => save(),
        ID_CANCEL => close(),
        ID_CLEAR => {
            ED.with_borrow_mut(|e| {
                if let Some(e) = e {
                    e.zones.clear();
                    e.selected = None;
                    e.hover = None;
                }
            });
            redraw();
        }
        _ => {
            if let Some((_, _, preset)) = BUTTONS.iter().find(|b| b.0 == id) {
                ED.with_borrow_mut(|e| {
                    if let Some(e) = e {
                        e.zones = layout::zone_preset(preset);
                        e.selected = None;
                        e.hover = None;
                    }
                });
                redraw();
            }
        }
    }
    // Keep keyboard focus on the canvas so Enter/Esc/Delete keep working.
    let h = window();
    if !h.is_invalid() {
        unsafe {
            let _ = SetFocus(Some(h));
        }
    }
}

fn delete_selected() {
    ED.with_borrow_mut(|e| {
        if let Some(e) = e {
            if let Some(i) = e.selected.take() {
                if i < e.zones.len() {
                    e.zones.remove(i);
                    e.hover = None;
                }
            }
        }
    });
    redraw();
}

unsafe extern "system" fn canvas_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => paint(hwnd),
        WM_ERASEBKGND => return LRESULT(1),
        WM_LBUTTONDOWN => {
            let p = screen_pt(hwnd, lp);
            ED.with_borrow_mut(|e| {
                if let Some(e) = e {
                    e.drawing = Some((p, p));
                }
            });
            unsafe {
                SetCapture(hwnd);
            }
        }
        WM_MOUSEMOVE => {
            let p = screen_pt(hwnd, lp);
            let hover_changed = ED.with_borrow_mut(|e| {
                let Some(e) = e.as_mut() else { return false };
                let h = if e.drawing.is_some() { None } else { layout::zone_at(e.work, &e.zones, p.0, p.1) };
                std::mem::replace(&mut e.hover, h) != h
            });
            if hover_changed {
                redraw();
            }
            let changed = ED.with_borrow_mut(|e| match e.as_mut().and_then(|e| e.drawing.as_mut()) {
                Some(d) => {
                    d.1 = p;
                    true
                }
                None => false,
            });
            if changed {
                redraw();
            }
        }
        WM_LBUTTONUP => {
            let _ = unsafe { ReleaseCapture() };
            let snap = unsafe { GetKeyState(VK_MENU) } >= 0;
            ED.with_borrow_mut(|e| {
                let Some(e) = e else { return };
                let Some((a, b)) = e.drawing.take() else { return };
                let moved = (a.0 - b.0).abs() > 6 || (a.1 - b.1).abs() > 6;
                if moved {
                    if let Some(z) = layout::rect_from_points(e.work, a, b, snap) {
                        e.zones.push(z);
                        e.selected = Some(e.zones.len() - 1);
                    }
                } else {
                    e.selected = layout::click_select(e.work, &e.zones, b.0, b.1, e.selected);
                }
            });
            redraw();
        }
        WM_RBUTTONUP => {
            let p = screen_pt(hwnd, lp);
            ED.with_borrow_mut(|e| {
                if let Some(e) = e {
                    let hits = layout::zones_at(e.work, &e.zones, p.0, p.1);
                    let target = e.selected.filter(|s| hits.contains(s)).or(hits.first().copied());
                    if let Some(i) = target {
                        e.zones.remove(i);
                        e.selected = None;
                        e.hover = None;
                    }
                }
            });
            redraw();
        }
        WM_KEYDOWN | WM_SYSKEYDOWN => match wp.0 {
            VK_ESCAPE => close(),
            VK_RETURN => save(),
            VK_DELETE | VK_BACK => delete_selected(),
            _ => {
                // Alt toggles snapping in the live preview.
                redraw();
                return unsafe { DefWindowProcW(hwnd, msg, wp, lp) };
            }
        },
        WM_KEYUP | WM_SYSKEYUP => {
            redraw();
            return unsafe { DefWindowProcW(hwnd, msg, wp, lp) };
        }
        WM_SYSCOMMAND if (wp.0 & 0xFFF0) == SC_KEYMENU as usize => {} // don't beep on Alt
        WM_DESTROY => {
            let f = ED.with_borrow_mut(|e| e.take().map(|e| e.toolbar_font));
            if let Some(f) = f {
                unsafe {
                    let _ = DeleteObject(f.into());
                }
            }
        }
        _ => return unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
    LRESULT(0)
}

unsafe extern "system" fn toolbar_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        // The drop-down keeps focus while open; hand it back to the canvas after.
        WM_COMMAND if wp.0 & 0xFFFF == ID_SCOPE => {
            if (wp.0 >> 16) & 0xFFFF == CBN_CLOSEUP {
                let h = window();
                if !h.is_invalid() {
                    unsafe {
                        let _ = SetFocus(Some(h));
                    }
                }
            }
        }
        WM_COMMAND if (wp.0 >> 16) & 0xFFFF == 0 => command(wp.0 & 0xFFFF),
        WM_CLOSE => close(),
        _ => return unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
    LRESULT(0)
}

fn register(class: PCWSTR, proc_: WNDPROC, bg: HBRUSH) {
    unsafe {
        let wc = WNDCLASSW {
            lpfnWndProc: proc_,
            hInstance: GetModuleHandleW(None).unwrap_or_default().into(),
            lpszClassName: class,
            hbrBackground: bg,
            hCursor: LoadCursorW(None, IDC_CROSS).unwrap_or_default(),
            ..Default::default()
        };
        RegisterClassW(&wc);
    }
}

/// Opens the editor on the monitor under the cursor, with that monitor's zones.
pub fn show(drag: &crate::config::DragSettings, preview: bool) {
    if !window().is_invalid() {
        unsafe {
            let _ = SetForegroundWindow(window());
        }
        return;
    }
    unsafe {
        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let Some(mon) = crate::win::monitor_at(pt.x, pt.y) else { return };
        let work = mon.work;
        let monitor_key = mon.key();
        let zones: Vec<Ratio> = drag.zones_for(&monitor_key).to_vec();
        let has_own = drag.per_monitor.contains_key(&monitor_key);
        let instance = GetModuleHandleW(None).unwrap_or_default();

        register(w!("SplitpadZoneEditor"), Some(canvas_proc), HBRUSH::default());
        let Ok(hwnd) = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            w!("SplitpadZoneEditor"),
            w!("Splitpad zone editor"),
            WS_POPUP,
            work.left,
            work.top,
            work.width(),
            work.height(),
            None,
            None,
            Some(instance.into()),
            None,
        ) else {
            return;
        };
        let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 215, LWA_ALPHA);

        // Toolbar: a small normal window with buttons, centred near the top.
        register(w!("SplitpadZoneToolbar"), Some(toolbar_proc), HBRUSH((COLOR_BTNFACE.0 + 1) as isize as *mut _));
        let dpi = GetDpiForWindow(hwnd).max(96) as i32;
        let s = |v: i32| v * dpi / 96;
        let widths = [80, 70, 130, 80, 64, 80, 80];
        let (gap, bh, pad) = (s(6), s(30), s(8));
        let scope_w = s(250);
        let total: i32 = scope_w + gap * 2 + widths.iter().map(|w| s(*w)).sum::<i32>() + gap * (widths.len() as i32 - 1) + pad * 2 + s(12);
        let th = bh + pad * 2;
        let tx = work.left + (work.width() - total) / 2;
        let ty = work.top + s(16);
        let toolbar = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_DLGMODALFRAME,
            w!("SplitpadZoneToolbar"),
            w!("Zones"),
            WS_POPUP | WS_BORDER,
            tx,
            ty,
            total,
            th,
            Some(hwnd),
            None,
            Some(instance.into()),
            None,
        )
        .unwrap_or_default();
        let mut ncm = NONCLIENTMETRICSW { cbSize: std::mem::size_of::<NONCLIENTMETRICSW>() as u32, ..Default::default() };
        let _ = SystemParametersInfoForDpi(SPI_GETNONCLIENTMETRICS.0, ncm.cbSize, Some(&mut ncm as *mut _ as *mut _), 0, dpi as u32);
        let tfont = CreateFontIndirectW(&ncm.lfMessageFont);
        let scope = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            w!("COMBOBOX"),
            w!(""),
            WINDOW_STYLE(0x3) | WS_CHILD | WS_VISIBLE | WS_VSCROLL, // CBS_DROPDOWNLIST
            pad,
            pad + (bh - s(24)) / 2,
            scope_w,
            s(120),
            Some(toolbar),
            Some(HMENU(ID_SCOPE as isize as *mut _)),
            None,
            None,
        )
        .unwrap_or_default();
        SendMessageW(scope, WM_SETFONT, Some(WPARAM(tfont.0 as usize)), Some(LPARAM(1)));
        let size = monitor_key.replace('x', " × ");
        for item in ["Zones for all monitors".to_string(), format!("Zones for this {size} monitor only")] {
            let text = HSTRING::from(item);
            SendMessageW(scope, CB_ADDSTRING, None, Some(LPARAM(text.as_ptr() as isize)));
        }
        SendMessageW(scope, CB_SETCURSEL, Some(WPARAM(has_own as usize)), None);
        let mut x = pad + scope_w + gap * 2;
        for ((id, label, _), bw) in BUTTONS.iter().zip(widths) {
            // Visual gap before Save/Cancel.
            if *id == ID_SAVE {
                x += s(12);
            }
            let style = if *id == ID_SAVE { 0x1 } else { 0x0 }; // BS_DEFPUSHBUTTON
            let b = CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                w!("BUTTON"),
                &HSTRING::from(*label),
                WINDOW_STYLE(style) | WS_CHILD | WS_VISIBLE,
                x,
                pad,
                s(bw),
                bh,
                Some(toolbar),
                Some(HMENU(*id as isize as *mut _)),
                None,
                None,
            )
            .unwrap_or_default();
            SendMessageW(b, WM_SETFONT, Some(WPARAM(tfont.0 as usize)), Some(LPARAM(1)));
            x += s(bw) + gap;
        }

        ED.with_borrow_mut(|e| {
            *e = Some(Editor {
                hwnd,
                toolbar,
                toolbar_font: tfont,
                work,
                monitor_key,
                scope,
                zones,
                selected: None,
                hover: None,
                drawing: None,
                preview,
            })
        });
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = ShowWindow(toolbar, SW_SHOWNOACTIVATE);
        let _ = SetForegroundWindow(hwnd);
        let _ = SetFocus(Some(hwnd));
    }
}
