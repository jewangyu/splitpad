//! Win32 window placement: finding the target window, its monitor, and moving it
//! so its *visible* frame lands exactly on the target rect.

use crate::layout::{self, Rect};
use std::mem::size_of;
use windows::core::BOOL;
use windows::Win32::Foundation::{HWND, LPARAM, RECT};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, MonitorFromWindow, HDC, HMONITOR, MONITORINFO,
    MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::UI::WindowsAndMessaging::*;

impl From<RECT> for Rect {
    fn from(r: RECT) -> Self {
        Rect::new(r.left, r.top, r.right, r.bottom)
    }
}

/// Why a window can't be placed.
#[derive(Debug)]
pub enum PlaceError {
    NoWindow,
    NotEligible(&'static str),
    Win32(windows::core::Error),
}

impl std::fmt::Display for PlaceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PlaceError::NoWindow => write!(f, "no active window"),
            PlaceError::NotEligible(why) => write!(f, "window skipped: {why}"),
            PlaceError::Win32(e) => write!(f, "{e}"),
        }
    }
}

impl From<windows::core::Error> for PlaceError {
    fn from(e: windows::core::Error) -> Self {
        PlaceError::Win32(e)
    }
}

fn class_name(hwnd: HWND) -> String {
    let mut buf = [0u16; 128];
    let n = unsafe { GetClassNameW(hwnd, &mut buf) };
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

fn style(hwnd: HWND) -> WINDOW_STYLE {
    WINDOW_STYLE(unsafe { GetWindowLongW(hwnd, GWL_STYLE) } as u32)
}

fn is_cloaked(hwnd: HWND) -> bool {
    let mut cloaked: u32 = 0;
    unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            &mut cloaked as *mut u32 as *mut _,
            size_of::<u32>() as u32,
        )
    }
    .is_ok()
        && cloaked != 0
}

/// Checks the window is a normal, visible, resizable top-level app window.
pub fn check_eligible(hwnd: HWND) -> Result<(), PlaceError> {
    if hwnd.is_invalid() {
        return Err(PlaceError::NoWindow);
    }
    unsafe {
        if !IsWindow(Some(hwnd)).as_bool() || !IsWindowVisible(hwnd).as_bool() {
            return Err(PlaceError::NotEligible("not a visible window"));
        }
        if hwnd == GetShellWindow() {
            return Err(PlaceError::NotEligible("desktop"));
        }
    }
    if matches!(
        class_name(hwnd).as_str(),
        "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd" | "Windows.UI.Core.CoreWindow"
    ) {
        return Err(PlaceError::NotEligible("shell window"));
    }
    if is_cloaked(hwnd) {
        return Err(PlaceError::NotEligible("cloaked window"));
    }
    let st = style(hwnd);
    if st.contains(WS_CHILD) {
        return Err(PlaceError::NotEligible("child window"));
    }
    if !st.contains(WS_THICKFRAME) {
        return Err(PlaceError::NotEligible("window isn't resizable"));
    }
    Ok(())
}

/// The foreground window, if it's one we can place.
pub fn foreground() -> Result<HWND, PlaceError> {
    let hwnd = unsafe { GetForegroundWindow() };
    check_eligible(hwnd)?;
    Ok(hwnd)
}

/// Visible frame (without the invisible resize borders), in physical pixels.
pub fn visible_frame(hwnd: HWND) -> Result<Rect, PlaceError> {
    let mut r = RECT::default();
    let dwm = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            &mut r as *mut RECT as *mut _,
            size_of::<RECT>() as u32,
        )
    };
    if dwm.is_err() {
        unsafe { GetWindowRect(hwnd, &mut r)? };
    }
    Ok(r.into())
}

fn window_rect(hwnd: HWND) -> Result<Rect, PlaceError> {
    let mut r = RECT::default();
    unsafe { GetWindowRect(hwnd, &mut r)? };
    Ok(r.into())
}

#[derive(Debug, Clone, Copy)]
pub struct Monitor {
    pub handle: HMONITOR,
    pub work: Rect,
}

fn monitor_info(h: HMONITOR) -> Option<Monitor> {
    let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    unsafe { GetMonitorInfoW(h, &mut mi) }
        .as_bool()
        .then(|| Monitor { handle: h, work: mi.rcWork.into() })
}

pub fn monitor_of(hwnd: HWND) -> Option<Monitor> {
    monitor_info(unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) })
}

/// All monitors, ordered left to right (then top to bottom).
pub fn monitors() -> Vec<Monitor> {
    unsafe extern "system" fn cb(h: HMONITOR, _: HDC, _: *mut RECT, data: LPARAM) -> BOOL {
        let list = unsafe { &mut *(data.0 as *mut Vec<Monitor>) };
        if let Some(m) = monitor_info(h) {
            list.push(m);
        }
        true.into()
    }
    let mut list: Vec<Monitor> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(cb), LPARAM(&mut list as *mut _ as isize));
    }
    list.sort_by_key(|m| (m.work.left, m.work.top));
    list
}

/// Moves `hwnd` so its visible frame is `target`. Restores maximized/minimized
/// windows first. Does a second pass when the first move changed the window's
/// DPI (and with it the invisible border width).
pub fn place(hwnd: HWND, target: Rect) -> Result<(), PlaceError> {
    unsafe {
        if IsZoomed(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
    }
    for _ in 0..2 {
        let outer = window_rect(hwnd)?;
        let frame = visible_frame(hwnd)?;
        if frame == target {
            break;
        }
        let x = target.left - (frame.left - outer.left);
        let y = target.top - (frame.top - outer.top);
        let w = target.width() + (frame.left - outer.left) + (outer.right - frame.right);
        let h = target.height() + (frame.top - outer.top) + (outer.bottom - frame.bottom);
        unsafe {
            SetWindowPos(hwnd, None, x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER)?;
        }
    }
    Ok(())
}

/// Puts the window in the next size of `cycle` on its current monitor.
pub fn apply_cycle(hwnd: HWND, cycle: &[layout::Ratio], gap: i32) -> Result<Rect, PlaceError> {
    let mon = monitor_of(hwnd).ok_or(PlaceError::NotEligible("no monitor"))?;
    // A maximized window never matches a cycle step, so start from the first.
    let current = if unsafe { IsZoomed(hwnd) }.as_bool() {
        Rect::new(0, 0, 0, 0)
    } else {
        visible_frame(hwnd)?
    };
    let target = layout::next_rect(mon.work, cycle, current, gap).ok_or(PlaceError::NotEligible("empty layout"))?;
    place(hwnd, target)?;
    Ok(target)
}

/// Work area of the monitor containing the point.
pub fn work_area_at(x: i32, y: i32) -> Option<Rect> {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::Graphics::Gdi::MonitorFromPoint;
    monitor_info(unsafe { MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST) }).map(|m| m.work)
}

pub fn toggle_maximize(hwnd: HWND) {
    unsafe {
        let cmd = if IsZoomed(hwnd).as_bool() { SW_RESTORE } else { SW_MAXIMIZE };
        let _ = ShowWindow(hwnd, cmd);
    }
}

/// Moves the window to the next (`step = 1`) or previous (`step = -1`) monitor,
/// keeping its relative position and size, or its maximized state.
pub fn move_to_monitor(hwnd: HWND, step: isize) -> Result<(), PlaceError> {
    let mons = monitors();
    if mons.len() < 2 {
        return Ok(());
    }
    let cur = monitor_of(hwnd).ok_or(PlaceError::NotEligible("no monitor"))?;
    let i = mons.iter().position(|m| m.handle == cur.handle).unwrap_or(0) as isize;
    let next = mons[(i + step).rem_euclid(mons.len() as isize) as usize];
    let was_max = unsafe { IsZoomed(hwnd) }.as_bool();
    if was_max {
        // Restore, move the restored rect, then maximize on the new monitor.
        unsafe {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
    }
    let frame = visible_frame(hwnd)?;
    place(hwnd, layout::map_between(frame, cur.work, next.work))?;
    if was_max {
        unsafe {
            let _ = ShowWindow(hwnd, SW_MAXIMIZE);
        }
    }
    Ok(())
}
