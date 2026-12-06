//! Remembered placement per app: when a new window of a remembered program
//! appears, move it to the saved spot.
//!
//! A WinEvent hook reports windows being shown. Each new top-level window is
//! queued and placed a moment later, after the app has finished positioning it
//! itself (many apps restore their own last position right after showing).
//! Every window is placed only once, so you can move it afterwards freely.

use crate::config::AppPlacement;
use crate::win;
use std::cell::RefCell;
use std::collections::{BTreeMap, HashSet};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::UI::WindowsAndMessaging::{GetAncestor, IsWindow, KillTimer, SetTimer, GA_ROOT};

pub const TIMER_ID: usize = 0x5E;
const EVENT_OBJECT_SHOW: u32 = 0x8002;
const WINEVENT_OUTOFCONTEXT: u32 = 0x0000;
const WINEVENT_SKIPOWNPROCESS: u32 = 0x0002;
/// How long to wait after a window appears before placing it.
const SETTLE: Duration = Duration::from_millis(300);

#[derive(Default)]
struct State {
    app: HWND,
    hook: Option<HWINEVENTHOOK>,
    apps: BTreeMap<String, AppPlacement>,
    /// Windows already handled (as raw handle values).
    seen: HashSet<isize>,
    queue: Vec<(HWND, String, Instant)>,
    timer_on: bool,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

unsafe extern "system" fn on_event(_: HWINEVENTHOOK, _event: u32, hwnd: HWND, id_object: i32, id_child: i32, _: u32, _: u32) {
    // Only whole top-level windows.
    if id_object != 0 || id_child != 0 || hwnd.is_invalid() {
        return;
    }
    if unsafe { GetAncestor(hwnd, GA_ROOT) } != hwnd {
        return;
    }
    shown(hwnd);
}

fn shown(hwnd: HWND) {
    let interested = STATE.with_borrow(|s| !s.apps.is_empty() && !s.seen.contains(&(hwnd.0 as isize)));
    if !interested || !win::is_app_window(hwnd) {
        return;
    }
    let Some(exe) = win::exe_name(hwnd) else { return };
    STATE.with_borrow_mut(|s| {
        s.seen.insert(hwnd.0 as isize);
        if s.seen.len() > 2000 {
            // Forget windows that no longer exist.
            s.seen.retain(|&h| unsafe { IsWindow(Some(HWND(h as *mut _))) }.as_bool());
        }
        if s.apps.contains_key(&exe) {
            s.queue.push((hwnd, exe, Instant::now()));
            if !s.timer_on {
                unsafe {
                    SetTimer(Some(s.app), TIMER_ID, 100, None);
                }
                s.timer_on = true;
            }
        }
    });
}

/// Called on WM_TIMER: places windows that have had time to settle.
pub fn tick() {
    let due: Vec<(HWND, AppPlacement, String)> = STATE.with_borrow_mut(|s| {
        let now = Instant::now();
        let (ready, waiting): (Vec<_>, Vec<_>) = s.queue.drain(..).partition(|(_, _, t)| now.duration_since(*t) >= SETTLE);
        s.queue = waiting;
        if s.queue.is_empty() && s.timer_on {
            unsafe {
                let _ = KillTimer(Some(s.app), TIMER_ID);
            }
            s.timer_on = false;
        }
        ready
            .into_iter()
            .filter_map(|(h, exe, _)| s.apps.get(&exe).map(|p| (h, p.clone(), exe)))
            .collect()
    });
    for (hwnd, placement, exe) in due {
        if !win::is_app_window(hwnd) {
            continue;
        }
        let result = win::apply_placement(hwnd, &placement);
        crate::app::log(&format!("auto-place {exe}: {}", result.map(|_| "ok".to_string()).unwrap_or_else(|e| e.to_string())));
    }
}

/// Installs the hook (once) and sets the remembered apps.
pub fn configure(app: HWND, apps: BTreeMap<String, AppPlacement>) {
    STATE.with_borrow_mut(|s| {
        s.app = app;
        s.apps = apps;
        if s.hook.is_none() {
            let hook = unsafe {
                SetWinEventHook(
                    EVENT_OBJECT_SHOW,
                    EVENT_OBJECT_SHOW,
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

/// Marks windows that already exist as seen, so only *new* windows get placed.
pub fn mark_existing_seen(windows: impl IntoIterator<Item = HWND>) {
    STATE.with_borrow_mut(|s| s.seen.extend(windows.into_iter().map(|h| h.0 as isize)));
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
