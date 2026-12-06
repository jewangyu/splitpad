//! Parsing hotkey strings like "ctrl+alt+num5". Pure, unit-tested.

pub const MOD_ALT: u32 = 0x0001;
pub const MOD_CONTROL: u32 = 0x0002;
pub const MOD_SHIFT: u32 = 0x0004;
pub const MOD_WIN: u32 = 0x0008;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hotkey {
    /// MOD_* flags (without MOD_NOREPEAT).
    pub modifiers: u32,
    /// Win32 virtual-key code.
    pub vk: u32,
}

fn key_code(name: &str) -> Option<u32> {
    let n = name.as_bytes();
    // Single letter or digit.
    if n.len() == 1 {
        let c = n[0].to_ascii_uppercase();
        if c.is_ascii_uppercase() || c.is_ascii_digit() {
            return Some(c as u32);
        }
    }
    // num0..num9 -> VK_NUMPAD0..9
    if let Some(d) = name.strip_prefix("num").and_then(|d| d.parse::<u32>().ok()) {
        if d <= 9 {
            return Some(0x60 + d);
        }
    }
    // f1..f24
    if let Some(d) = name.strip_prefix('f').and_then(|d| d.parse::<u32>().ok()) {
        if (1..=24).contains(&d) {
            return Some(0x70 + d - 1);
        }
    }
    Some(match name {
        "left" => 0x25,
        "up" => 0x26,
        "right" => 0x27,
        "down" => 0x28,
        "pageup" | "pgup" => 0x21,
        "pagedown" | "pgdn" => 0x22,
        "end" => 0x23,
        "home" => 0x24,
        "insert" | "ins" => 0x2D,
        "delete" | "del" => 0x2E,
        "space" => 0x20,
        "enter" | "return" => 0x0D,
        "tab" => 0x09,
        "backspace" => 0x08,
        "nummultiply" | "num*" => 0x6A,
        "numadd" | "num+" => 0x6B,
        "numsubtract" | "num-" => 0x6D,
        "numdecimal" | "num." => 0x6E,
        "numdivide" | "num/" => 0x6F,
        _ => return None,
    })
}

/// Parses "ctrl+alt+num5". Case and spaces are ignored. Needs exactly one
/// non-modifier key.
pub fn parse(s: &str) -> Result<Hotkey, String> {
    let mut modifiers = 0;
    let mut vk = None;
    for part in s.split('+').map(|p| p.trim().to_ascii_lowercase()) {
        if part.is_empty() {
            return Err(format!("\"{s}\": empty key name"));
        }
        match part.as_str() {
            "ctrl" | "control" => modifiers |= MOD_CONTROL,
            "alt" => modifiers |= MOD_ALT,
            "shift" => modifiers |= MOD_SHIFT,
            "win" | "super" => modifiers |= MOD_WIN,
            key => {
                if vk.is_some() {
                    return Err(format!("\"{s}\": more than one non-modifier key"));
                }
                vk = Some(key_code(key).ok_or_else(|| format!("\"{s}\": unknown key \"{key}\""))?);
            }
        }
    }
    let vk = vk.ok_or_else(|| format!("\"{s}\": no key, only modifiers"))?;
    Ok(Hotkey { modifiers, vk })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_numpad_combo() {
        assert_eq!(
            parse("Ctrl+Alt+Num5"),
            Ok(Hotkey { modifiers: MOD_CONTROL | MOD_ALT, vk: 0x65 })
        );
    }

    #[test]
    fn parses_misc_keys() {
        assert_eq!(parse("win+shift+left").unwrap(), Hotkey { modifiers: MOD_WIN | MOD_SHIFT, vk: 0x25 });
        assert_eq!(parse("ctrl + alt + k").unwrap().vk, 0x4B);
        assert_eq!(parse("alt+7").unwrap().vk, 0x37);
        assert_eq!(parse("f12").unwrap(), Hotkey { modifiers: 0, vk: 0x7B });
    }

    #[test]
    fn rejects_bad_input() {
        assert!(parse("ctrl+alt").is_err());
        assert!(parse("ctrl+a+b").is_err());
        assert!(parse("ctrl+banana").is_err());
        assert!(parse("ctrl++a").is_err());
        assert!(parse("num10").is_err());
        assert!(parse("f25").is_err());
    }
}
