// Hide the console window in release builds; it's a tray app.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod autoplace;
mod autostart;
mod config;
mod drag;
mod keys;
mod layout;
mod settings;
mod win;
mod zone_editor;

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};

/// Debug command line, for testing placement without hotkeys:
///   splitpad --apply <1-9> --hwnd <N>     step the window through a slot's cycle
///   splitpad --monitor <next|prev> --hwnd <N>
///   splitpad --frame --hwnd <N>           print the visible frame and work area
fn cli(args: &[String]) -> Result<(), String> {
    let get = |flag: &str| args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1));
    let hwnd = match get("--hwnd") {
        Some(h) => HWND(h.parse::<isize>().map_err(|e| e.to_string())? as *mut _),
        None => win::foreground().map_err(|e| e.to_string())?,
    };
    win::check_eligible(hwnd).map_err(|e| e.to_string())?;
    let cfg = config::Config::parse(config::DEFAULT_TOML).map_err(|e| e.join("\n"))?;
    if let Some(d) = get("--apply") {
        let slot = d.parse::<u8>().ok().and_then(layout::Slot::from_digit).ok_or("slot must be 1-9")?;
        let t = win::apply_cycle(hwnd, &cfg.cycles[slot.index()], cfg.gap).map_err(|e| e.to_string())?;
        println!("target {t:?}");
    } else if let Some(dir) = get("--monitor") {
        win::move_to_monitor(hwnd, if dir == "prev" { -1 } else { 1 }).map_err(|e| e.to_string())?;
    }
    let frame = win::visible_frame(hwnd).map_err(|e| e.to_string())?;
    let work = win::monitor_of(hwnd).map(|m| m.work);
    println!("frame {frame:?}\nwork  {work:?}");
    println!("exe   {:?}\napp window {}", win::exe_name(hwnd), win::is_app_window(hwnd));
    println!("placement {:?}", win::current_placement(hwnd).map_err(|e| e.to_string()));
    println!("monitor key {:?}", win::monitor_of(hwnd).map(|m| m.key()));
    Ok(())
}

fn main() {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("--settings-only") {
        app::run_settings_only();
        return;
    }
    if args.first().map(String::as_str) == Some("--zones-only") {
        app::run_zone_editor_only();
        return;
    }
    if args.first().map(String::as_str) == Some("--mosaic-preview") {
        // Lists the windows Mosaic would tile and where, without moving anything.
        for m in win::monitors() {
            let wins = win::windows_on_monitor(m.handle);
            let frames: Vec<layout::Rect> = wins.iter().map(|&h| win::visible_frame(h).unwrap_or(m.work)).collect();
            let tiles = layout::mosaic_rects(m.work, wins.len());
            println!("monitor {} ({} windows):", m.key(), wins.len());
            for (tile, i) in tiles.iter().zip(layout::assign_tiles(&frames, &tiles)) {
                println!("  {:?} -> {:?}", win::exe_name(wins[i]), tile);
            }
        }
        return;
    }
    if !args.is_empty() {
        if let Err(e) = cli(&args) {
            eprintln!("error: {e}");
            std::process::exit(1);
        }
        return;
    }
    app::run();
}
