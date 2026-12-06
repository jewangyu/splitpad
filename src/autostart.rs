//! "Start with Windows": a value under HKCU\...\CurrentVersion\Run.
//! The value holds the exe path, so it's only "on" if it points at *this* exe.

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::*;

const RUN_KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const VALUE: PCWSTR = w!("Splitpad");

fn command_line() -> String {
    let exe = std::env::current_exe().unwrap_or_default();
    format!("\"{}\"", exe.display())
}

fn read_value() -> Option<String> {
    let mut buf = [0u16; 1024];
    let mut len = (buf.len() * 2) as u32;
    let r = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            RUN_KEY,
            VALUE,
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr() as *mut _),
            Some(&mut len),
        )
    };
    (r == ERROR_SUCCESS).then(|| {
        let chars = (len as usize / 2).saturating_sub(1); // drop the trailing NUL
        String::from_utf16_lossy(&buf[..chars])
    })
}

pub fn is_enabled() -> bool {
    read_value().is_some_and(|v| v.eq_ignore_ascii_case(&command_line()))
}

pub fn set(enabled: bool) -> Result<(), String> {
    unsafe {
        if enabled {
            let mut key = HKEY::default();
            let r = RegCreateKeyW(HKEY_CURRENT_USER, RUN_KEY, &mut key);
            if r != ERROR_SUCCESS {
                return Err(format!("Couldn't open the Run key ({})", r.0));
            }
            let data: Vec<u8> = command_line()
                .encode_utf16()
                .chain(std::iter::once(0u16))
                .flat_map(|c| c.to_le_bytes())
                .collect();
            let r = RegSetValueExW(key, VALUE, None, REG_SZ, Some(&data));
            let _ = RegCloseKey(key);
            if r != ERROR_SUCCESS {
                return Err(format!("Couldn't write the Run value ({})", r.0));
            }
        } else if read_value().is_some() {
            let r = RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN_KEY, VALUE);
            if r != ERROR_SUCCESS {
                return Err(format!("Couldn't remove the Run value ({})", r.0));
            }
        }
    }
    Ok(())
}
