//! Opens an app or folder by name (Drive mode); `openable` decides which.

use std::path::{Path, PathBuf};

use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{PCWSTR, w};

use super::wide;

/// Every shortcut below `dir`, a few folders deep.
fn shortcuts(dir: &Path, depth: u32, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let path = e.path();
        match e.file_type() {
            Ok(t) if t.is_dir() && depth > 0 => shortcuts(&path, depth - 1, out),
            Ok(t) if t.is_file() && path.extension().is_some_and(|x| x.eq_ignore_ascii_case("lnk")) => out.push(path),
            _ => {}
        }
    }
}

pub fn open(name: &str) -> Result<&'static str, String> {
    let mut found = Vec::new();
    for var in ["APPDATA", "ProgramData"] {
        if let Some(base) = std::env::var_os(var) {
            let menu = PathBuf::from(base).join(r"Microsoft\Windows\Start Menu\Programs");
            shortcuts(&menu, 4, &mut found);
        }
    }
    let profile = std::env::var_os("USERPROFILE").map(PathBuf::from);
    let what = wide(&crate::openable::choose(name, &found, profile.as_deref())?);
    // SAFETY: opens one file, folder or part of Windows; no arguments.
    let code = unsafe { ShellExecuteW(None, w!("open"), PCWSTR(what.as_ptr()), None, None, SW_SHOWNORMAL) };
    if code.0 as usize > 32 {
        Ok("launch")
    } else {
        Err(format!(
            "bad_command: Windows could not open {name:?} (error {})",
            code.0 as usize
        ))
    }
}
