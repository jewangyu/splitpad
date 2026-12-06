//! Drag-to-zone: while the user drags a window with the modifier held, show a
//! translucent highlight over the zone under the cursor; on release, snap the
//! window into it.
//!
//! A WinEvent hook reports when any window's move/size loop starts and ends.
//! In between, a 20 ms timer on the app window polls the cursor and modifier.

use crate::config::DragSettings;
use crate::layout::{self, Rect};
use crate::win;
use std::cell::RefCell;
use windows::core::w;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const TIMER_ID: usize = 0x5D;
/// Posted to the app window to snap after the move loop has fully ended.
pub const WM_DRAG_DROP: u32 = WM_APP + 2;

const EVENT_SYSTEM_MOVESIZESTART: u32 = 0x000A;
const EVENT_SYSTEM_MOVESIZEEND: u32 = 0x000B;
const WINEVENT_OUTOFCONTEXT: u32 = 0x0000;
const WINEVENT_SKIPOWNPROCESS: u32 = 0x0002;

struct Drag {
    window: HWND,
    start_size: (i32, i32),
    /// Dragging a maximized or snapped window restores its size once at the
    /// start; that first size change is allowed. A second one means a resize.
    size_change_allowed: bool,
    resizing: bool,
    zone: Option<Rect>,
}

#[derive(Default)]
struct State {
    app: HWND,
    hook: Option<HWINEVENTHOOK>,
    overlay: HWND,
    settings: Option<DragSettings>,
    drag: Option<Drag>,
    pending_drop: Option<(HWND, Rect)>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

unsafe extern "system" fn overlay_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_PAINT {
        unsafe {
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(hwnd, &mut ps);
            let mut rc = RECT::default();
            let _ = GetClientRect(hwnd, &mut rc);
            let fill = CreateSolidBrush(COLORREF(0x00F6_823B)); // BGR of #3B82F6
            FillRect(hdc, &rc, fill);
            let edge = CreateSolidBrush(COLORREF(0x00FF_FFFF));
            for i in 0..3 {
                let r = RECT { left: rc.left + i, top: rc.top + i, right: rc.right - i, bottom: rc.bottom - i };
                FrameRect(hdc, &r, edge);
            }
            let _ = DeleteObject(fill.into());
            let _ = DeleteObject(edge.into());
            let _ = EndPaint(hwnd, &ps);
        }
        return LRESULT(0);
    }
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}

fn create_overlay() -> HWND {
    unsafe {
        let instance = GetModuleHandleW(None).unwrap_or_default().into();
        let class = WNDCLASSW {
            lpfnWndProc: Some(overlay_proc),
            hInstance: instance,
            lpszClassName: w!("SplitpadZone"),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            ..Default::default()
        };
        RegisterClassW(&class);
        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
            w!("SplitpadZone"),
            w!(""),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance),
            None,
        )
        .unwrap_or_default();
        let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 90, LWA_ALPHA);
        hwnd
    }
}

fn show_overlay(overlay: HWND, r: Option<Rect>) {
    unsafe {
        match r {
            Some(r) => {
                let _ = SetWindowPos(
                    overlay,
                    Some(HWND_TOPMOST),
                    r.left,
                    r.top,
                    r.width(),
                    r.height(),
                    SWP_NOACTIVATE | SWP_SHOWWINDOW,
                );
                let _ = InvalidateRect(Some(overlay), None, true);
            }
            None => {
                let _ = ShowWindow(overlay, SW_HIDE);
            }
        }
    }
}

unsafe extern "system" fn on_event(_: HWINEVENTHOOK, event: u32, hwnd: HWND, id_object: i32, _: i32, _: u32, _: u32) {
    if id_object != 0 {
        return; // OBJID_WINDOW only
    }
    match event {
        EVENT_SYSTEM_MOVESIZESTART => start(hwnd),
        EVENT_SYSTEM_MOVESIZEEND => end(hwnd),
        _ => {}
    }
}

fn start(hwnd: HWND) {
    if let Err(e) = win::check_eligible(hwnd) {
        crate::app::log(&format!("drag start {:?}: {e}", hwnd.0));
        return;
    }
    let Ok(frame) = win::visible_frame(hwnd) else { return };
    STATE.with_borrow_mut(|s| {
        if !s.settings.as_ref().is_some_and(|d| d.enabled) {
            return;
        }
        s.drag = Some(Drag {
            window: hwnd,
            start_size: (frame.width(), frame.height()),
            size_change_allowed: true,
            resizing: false,
            zone: None,
        });
        unsafe {
            SetTimer(Some(s.app), TIMER_ID, 20, None);
        }
    });
}

/// Called on WM_TIMER while a drag is in progress.
pub fn tick() {
    STATE.with_borrow_mut(|s| {
        let (Some(drag), Some(settings)) = (s.drag.as_mut(), s.settings.as_ref()) else { return };
        let held = unsafe { GetAsyncKeyState(settings.modifier.vk()) } < 0;
        // Resizing never snaps; only moving does.
        if !drag.resizing {
            match win::visible_frame(drag.window).map(|f| (f.width(), f.height())) {
                Ok(size) if size == drag.start_size => {}
                Ok(size) if drag.size_change_allowed => {
                    drag.start_size = size;
                    drag.size_change_allowed = false;
                }
                _ => drag.resizing = true,
            }
        }
        let zone = if held && !drag.resizing {
            let mut pt = POINT::default();
            unsafe {
                let _ = GetCursorPos(&mut pt);
            }
            let mon = unsafe { MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST) };
            let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
            unsafe { GetMonitorInfoW(mon, &mut mi) }
                .as_bool()
                .then(|| layout::pick_zone(mi.rcWork.into(), &settings.zones, pt.x, pt.y))
                .flatten()
        } else {
            None
        };
        if zone != drag.zone {
            if drag.zone.is_none() {
                crate::app::log(&format!("drag {:?}: zone {zone:?}", drag.window.0));
            }
            drag.zone = zone;
            if s.overlay.is_invalid() && zone.is_some() {
                s.overlay = create_overlay();
            }
            if !s.overlay.is_invalid() {
                show_overlay(s.overlay, zone);
            }
        }
    });
}

fn end(hwnd: HWND) {
    // Take one last look so a quick drop still counts.
    tick();
    STATE.with_borrow_mut(|s| {
        let Some(drag) = s.drag.take() else { return };
        unsafe {
            let _ = KillTimer(Some(s.app), TIMER_ID);
        }
        if !s.overlay.is_invalid() {
            show_overlay(s.overlay, None);
        }
        if let (Some(zone), true) = (drag.zone, drag.window == hwnd) {
            s.pending_drop = Some((hwnd, zone));
            unsafe {
                let _ = PostMessageW(Some(s.app), WM_DRAG_DROP, WPARAM(0), LPARAM(0));
            }
        }
    });
}

/// Called on WM_DRAG_DROP: snaps the dropped window into its zone.
pub fn drop_pending(gap: i32) -> Option<Result<(), win::PlaceError>> {
    let (hwnd, zone) = STATE.with_borrow_mut(|s| s.pending_drop.take())?;
    let cx = (zone.left + zone.right) / 2;
    let cy = (zone.top + zone.bottom) / 2;
    let target = win::work_area_at(cx, cy).map_or(zone, |work| layout::apply_gap(zone, work, gap));
    Some(win::place(hwnd, target))
}

/// Installs the hook (once) and applies new settings.
pub fn configure(app: HWND, settings: DragSettings) {
    STATE.with_borrow_mut(|s| {
        s.app = app;
        s.settings = Some(settings);
        if s.hook.is_none() {
            let hook = unsafe {
                SetWinEventHook(
                    EVENT_SYSTEM_MOVESIZESTART,
                    EVENT_SYSTEM_MOVESIZEEND,
                    None,
                    Some(on_event),
                    0,
                    0,
                    WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
                )
            };
            if !hook.is_invalid() {
                s.hook = Some(hook);
            }
        }
    });
}

pub fn shutdown() {
    STATE.with_borrow_mut(|s| {
        if let Some(h) = s.hook.take() {
            unsafe {
                let _ = UnhookWinEvent(h);
            }
        }
    });
}

/// True if the hook is installed (for the log).
pub fn hooked() -> bool {
    STATE.with_borrow(|s| s.hook.is_some())
}
