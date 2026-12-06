//! The TOML config file: hotkey bindings, drag-to-zone, optional layout overrides.

use crate::keys::{self, Hotkey};
use crate::layout::{self, Ratio};
use serde::Deserialize;
use std::collections::BTreeMap;

/// What a hotkey does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Numpad slot 1–9.
    Slot(u8),
    ToggleMaximize,
    NextMonitor,
    PrevMonitor,
}

/// Every action, with its config name and a label for the settings window.
pub const ACTIONS: [(&str, &str, &str); 12] = [
    ("slot7", "Top left", "ctrl+alt+num7"),
    ("slot8", "Top", "ctrl+alt+num8"),
    ("slot9", "Top right", "ctrl+alt+num9"),
    ("slot4", "Left", "ctrl+alt+num4"),
    ("slot5", "Centre", "ctrl+alt+num5"),
    ("slot6", "Right", "ctrl+alt+num6"),
    ("slot1", "Bottom left", "ctrl+alt+num1"),
    ("slot2", "Bottom", "ctrl+alt+num2"),
    ("slot3", "Bottom right", "ctrl+alt+num3"),
    ("maximize", "Maximize / restore", "ctrl+alt+num0"),
    ("prev_monitor", "Previous monitor", "ctrl+alt+left"),
    ("next_monitor", "Next monitor", "ctrl+alt+right"),
];

impl Action {
    fn from_name(name: &str) -> Option<Action> {
        if let Some(d) = name.strip_prefix("slot").and_then(|d| d.parse::<u8>().ok()) {
            return (1..=9).contains(&d).then_some(Action::Slot(d));
        }
        Some(match name {
            "maximize" => Action::ToggleMaximize,
            "next_monitor" => Action::NextMonitor,
            "prev_monitor" => Action::PrevMonitor,
            _ => return None,
        })
    }
}

/// Key held while dragging a window to snap it into a zone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DragModifier {
    Shift,
    Ctrl,
    Alt,
}

impl DragModifier {
    pub const ALL: [DragModifier; 3] = [DragModifier::Shift, DragModifier::Ctrl, DragModifier::Alt];
    pub fn name(self) -> &'static str {
        match self {
            DragModifier::Shift => "shift",
            DragModifier::Ctrl => "ctrl",
            DragModifier::Alt => "alt",
        }
    }
    pub fn vk(self) -> i32 {
        match self {
            DragModifier::Shift => 0x10,
            DragModifier::Ctrl => 0x11,
            DragModifier::Alt => 0x12,
        }
    }
    fn from_name(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|m| m.name() == s.trim().to_ascii_lowercase())
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct DragSettings {
    pub enabled: bool,
    pub modifier: DragModifier,
    pub zones: Vec<Ratio>,
    /// True when zones came from the file rather than the defaults.
    pub custom_zones: bool,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct RawDrag {
    enabled: Option<bool>,
    modifier: Option<String>,
    zones: Option<Vec<[f64; 4]>>,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct RawGeneral {
    gap: Option<i32>,
}

/// Default space between windows: overlap by 1 px so the borders of
/// neighbouring windows stack into one line.
pub const DEFAULT_GAP: i32 = -1;
pub const GAP_RANGE: std::ops::RangeInclusive<i32> = -10..=100;

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct RawConfig {
    #[serde(default)]
    general: RawGeneral,
    #[serde(default)]
    hotkeys: BTreeMap<String, String>,
    #[serde(default)]
    drag: RawDrag,
    #[serde(default)]
    layouts: BTreeMap<String, Vec<[f64; 4]>>,
}

#[derive(Debug, Clone)]
pub struct Config {
    pub bindings: Vec<(Action, Hotkey, String)>,
    /// Hotkey text per action name, as written in the file ("" = disabled).
    pub hotkey_specs: BTreeMap<String, String>,
    pub cycles: [Vec<Ratio>; 9],
    /// Layouts from the file, kept so saving from the settings window preserves them.
    pub layout_overrides: BTreeMap<String, Vec<[f64; 4]>>,
    pub drag: DragSettings,
    /// Space between tiled windows in pixels; negative overlaps borders.
    pub gap: i32,
}

fn check_rects(what: &str, rects: &[[f64; 4]]) -> Result<Vec<Ratio>, String> {
    if rects.is_empty() {
        return Err(format!("{what}: needs at least one entry"));
    }
    // A little slack for rounding in hand-written values like 33.33 + 66.67.
    const SLACK: f64 = 0.05;
    if let Some(b) = rects.iter().find(|[x, y, w, h]| {
        *w <= 0.0 || *h <= 0.0 || *x < 0.0 || *y < 0.0 || x + w > 100.0 + SLACK || y + h > 100.0 + SLACK
    }) {
        return Err(format!("{what}: {b:?} must lie within 0–100%"));
    }
    Ok(rects.iter().map(|&[x, y, w, h]| Ratio::new(x, y, w.min(100.0 - x), h.min(100.0 - y))).collect())
}

impl Config {
    pub fn default_config() -> Config {
        Config::parse(DEFAULT_TOML).expect("default config is valid")
    }

    /// Parses the config text. Returns errors as human-readable lines.
    pub fn parse(text: &str) -> Result<Config, Vec<String>> {
        let raw: RawConfig = toml::from_str(text).map_err(|e| vec![e.to_string()])?;
        let mut errors = Vec::new();

        let mut bindings: Vec<(Action, Hotkey, String)> = Vec::new();
        for (name, spec) in &raw.hotkeys {
            let Some(action) = Action::from_name(name) else {
                errors.push(format!("[hotkeys] unknown action \"{name}\""));
                continue;
            };
            if spec.trim().is_empty() {
                continue;
            }
            match keys::parse(spec) {
                Ok(hk) => {
                    if let Some((other, _, _)) = bindings.iter().find(|(_, h, _)| *h == hk) {
                        errors.push(format!("[hotkeys] {name}: \"{spec}\" is already used by {other:?}"));
                    } else {
                        bindings.push((action, hk, spec.clone()));
                    }
                }
                Err(e) => errors.push(format!("[hotkeys] {name}: {e}")),
            }
        }

        let mut cycles = layout::default_cycles();
        for (name, steps) in &raw.layouts {
            let slot = match Action::from_name(name) {
                Some(Action::Slot(d)) => d,
                _ => {
                    errors.push(format!("[layouts] unknown slot \"{name}\" (use slot1..slot9)"));
                    continue;
                }
            };
            match check_rects(&format!("[layouts] {name}"), steps) {
                Ok(r) => cycles[slot as usize - 1] = r,
                Err(e) => errors.push(e),
            }
        }

        let modifier = match raw.drag.modifier.as_deref() {
            None => DragModifier::Shift,
            Some(m) => DragModifier::from_name(m).unwrap_or_else(|| {
                errors.push(format!("[drag] modifier \"{m}\": use shift, ctrl or alt"));
                DragModifier::Shift
            }),
        };
        let (zones, custom_zones) = match &raw.drag.zones {
            None => (layout::default_zones(), false),
            Some(z) => match check_rects("[drag] zones", z) {
                Ok(r) => (r, true),
                Err(e) => {
                    errors.push(e);
                    (layout::default_zones(), false)
                }
            },
        };
        let drag = DragSettings { enabled: raw.drag.enabled.unwrap_or(true), modifier, zones, custom_zones };
        let gap = raw.general.gap.unwrap_or(DEFAULT_GAP);
        if !GAP_RANGE.contains(&gap) {
            errors.push(format!("[general] gap = {gap}: use a number from {} to {}", GAP_RANGE.start(), GAP_RANGE.end()));
        }

        if errors.is_empty() {
            Ok(Config { bindings, hotkey_specs: raw.hotkeys, cycles, layout_overrides: raw.layouts, drag, gap })
        } else {
            Err(errors)
        }
    }

    /// Writes the config back as TOML (used by the settings window). Comments
    /// from the template are kept; layout and zone overrides are preserved.
    pub fn to_toml(&self) -> String {
        let mut out = String::from(HEADER);
        out.push_str("\n[general]\n");
        out.push_str(GENERAL_HELP);
        out.push_str(&format!("gap = {}\n", self.gap));
        out.push_str("\n[hotkeys]\n");
        out.push_str(HOTKEYS_HELP);
        for (name, label, _) in ACTIONS {
            let spec = self.hotkey_specs.get(name).map(String::as_str).unwrap_or("");
            out.push_str(&format!("{name} = {:?}   # {}\n", spec, label.to_lowercase()));
        }
        out.push_str("\n[drag]\n");
        out.push_str(DRAG_HELP);
        out.push_str(&format!("enabled = {}\nmodifier = \"{}\"\n", self.drag.enabled, self.drag.modifier.name()));
        if self.drag.custom_zones {
            out.push_str(&format!("zones = {}\n", rects_toml(self.drag.zones.iter().map(|r| [r.x, r.y, r.w, r.h]))));
        } else {
            out.push_str(DRAG_ZONES_EXAMPLE);
        }
        out.push_str("\n[layouts]\n");
        out.push_str(LAYOUTS_HELP);
        for (name, steps) in &self.layout_overrides {
            out.push_str(&format!("{name} = {}\n", rects_toml(steps.iter().copied())));
        }
        out
    }
}

fn rects_toml(rects: impl Iterator<Item = [f64; 4]>) -> String {
    let fmt = |v: f64| {
        let s = format!("{v:.4}");
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    };
    let items: Vec<String> = rects.map(|r| format!("[{}]", r.map(fmt).join(", "))).collect();
    format!("[{}]", items.join(", "))
}

const HEADER: &str = "# Splitpad configuration. Edit here or in the Settings window.\n\
# After editing this file, choose \"Reload config\" in the tray menu.\n";

const GENERAL_HELP: &str = "\
# Space between tiled windows, in pixels. 0 = windows touch (their 1 px
# borders show as a double line). -1 = overlap by a pixel so the borders
# stack into one line. 8 = an 8 px gap between windows and at screen edges.
";

const HOTKEYS_HELP: &str = "\
# Modifiers: ctrl, alt, shift, win. Keys: a-z, 0-9, num0-num9, f1-f24,
# left, right, up, down, home, end, pageup, pagedown, insert, delete, space.
# Numpad keys only work while NumLock is on. On a laptop without a numpad,
# try e.g. slot7 = \"ctrl+alt+u\", slot8 = \"ctrl+alt+i\", slot9 = \"ctrl+alt+o\".
# Set a hotkey to \"\" to disable it.
";

const DRAG_HELP: &str = "\
# Hold the modifier (shift, ctrl or alt) while dragging a window by its title
# bar: a highlight shows the zone under the cursor, release to snap into it.
";

const DRAG_ZONES_EXAMPLE: &str = "\
# Zones are [x, y, width, height] in percent of the work area. The zone
# picked is the one containing the cursor whose centre is nearest. Default:
# zones = [[0, 0, 50, 100], [50, 0, 50, 100], [0, 0, 100, 50], [0, 50, 100, 50],
#          [0, 0, 33.33, 100], [33.33, 0, 33.33, 100], [66.67, 0, 33.33, 100],
#          [0, 0, 50, 50], [50, 0, 50, 50], [0, 50, 50, 50], [50, 50, 50, 50]]
";

const LAYOUTS_HELP: &str = "\
# Pressing a slot's hotkey again steps through its sizes. Each size is
# [x, y, width, height] in percent of the screen's work area (the area
# without the taskbar). Add a line to override a slot's built-in cycle, e.g.:
# slot5 = [[0, 0, 100, 100], [10, 5, 80, 90], [25, 0, 50, 100]]
";

pub const DEFAULT_TOML: &str = concat!(
    "# Splitpad configuration. Edit here or in the Settings window.\n",
    "# After editing this file, choose \"Reload config\" in the tray menu.\n",
    "\n[general]\ngap = -1\n",
    "\n[hotkeys]\n",
    "slot7 = \"ctrl+alt+num7\"\nslot8 = \"ctrl+alt+num8\"\nslot9 = \"ctrl+alt+num9\"\n",
    "slot4 = \"ctrl+alt+num4\"\nslot5 = \"ctrl+alt+num5\"\nslot6 = \"ctrl+alt+num6\"\n",
    "slot1 = \"ctrl+alt+num1\"\nslot2 = \"ctrl+alt+num2\"\nslot3 = \"ctrl+alt+num3\"\n",
    "maximize = \"ctrl+alt+num0\"\nprev_monitor = \"ctrl+alt+left\"\nnext_monitor = \"ctrl+alt+right\"\n",
    "\n[drag]\nenabled = true\nmodifier = \"shift\"\n",
);

/// The file written on first run: defaults with all the help comments.
pub fn initial_file() -> String {
    Config::default_config().to_toml()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_config_parses() {
        let c = Config::default_config();
        assert_eq!(c.bindings.len(), 12);
        assert_eq!(c.cycles[4].len(), 3);
        assert!(c.drag.enabled);
        assert_eq!(c.drag.modifier, DragModifier::Shift);
        assert_eq!(c.drag.zones, layout::default_zones());
    }

    #[test]
    fn action_table_matches_defaults() {
        let c = Config::default_config();
        for (name, _, default) in ACTIONS {
            assert_eq!(c.hotkey_specs.get(name).map(String::as_str), Some(default));
        }
    }

    #[test]
    fn layout_override_and_disable() {
        let c = Config::parse(
            "[hotkeys]\nslot1 = \"\"\nslot2 = \"ctrl+alt+j\"\n[layouts]\nslot2 = [[0, 0, 100, 100]]\n",
        )
        .unwrap();
        assert_eq!(c.bindings.len(), 1);
        assert_eq!(c.bindings[0].0, Action::Slot(2));
        assert_eq!(c.cycles[1], vec![Ratio::new(0.0, 0.0, 100.0, 100.0)]);
    }

    #[test]
    fn reports_errors() {
        let e = Config::parse(
            "[hotkeys]\nslot1 = \"ctrl+q\"\nslot2 = \"ctrl+q\"\nslot0 = \"ctrl+w\"\n[layouts]\nslot3 = [[60, 0, 50, 100]]\n[drag]\nmodifier = \"meta\"\n",
        )
        .unwrap_err();
        assert_eq!(e.len(), 4, "{e:?}");
    }

    #[test]
    fn gap_setting() {
        assert_eq!(Config::default_config().gap, -1);
        assert_eq!(Config::parse("[general]\ngap = 8\n").unwrap().gap, 8);
        // Old config files without [general] get the default.
        assert_eq!(Config::parse("[hotkeys]\nslot1 = \"ctrl+alt+num1\"\n").unwrap().gap, -1);
        assert!(Config::parse("[general]\ngap = 500\n").is_err());
        let mut c = Config::default_config();
        c.gap = 12;
        assert_eq!(Config::parse(&c.to_toml()).unwrap().gap, 12);
    }

    #[test]
    fn rejects_unknown_section() {
        assert!(Config::parse("[hotkey]\nslot1 = \"ctrl+q\"\n").is_err());
    }

    #[test]
    fn round_trips_through_toml() {
        let mut c = Config::parse(
            "[hotkeys]\nslot5 = \"win+c\"\n[drag]\nenabled = false\nmodifier = \"alt\"\nzones = [[0, 0, 25, 100]]\n[layouts]\nslot5 = [[10, 5, 80, 90]]\n",
        )
        .unwrap();
        c.hotkey_specs.insert("slot1".into(), "ctrl+alt+1".into());
        let text = c.to_toml();
        let back = Config::parse(&text).unwrap_or_else(|e| panic!("{e:?}\n{text}"));
        assert_eq!(back.hotkey_specs.get("slot5").unwrap(), "win+c");
        assert_eq!(back.hotkey_specs.get("slot1").unwrap(), "ctrl+alt+1");
        assert_eq!(back.drag, c.drag);
        assert_eq!(back.cycles[4], vec![Ratio::new(10.0, 5.0, 80.0, 90.0)]);
        assert_eq!(back.bindings.len(), 2);
    }

    #[test]
    fn initial_file_is_valid_and_complete() {
        let c = Config::parse(&initial_file()).unwrap();
        assert_eq!(c.bindings.len(), 12);
        assert!(initial_file().contains("# Numpad keys only work while NumLock is on"));
    }
}
