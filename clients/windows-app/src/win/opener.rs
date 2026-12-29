//! Opens an app or folder by name (Drive mode); `openable` decides which.

use std::path::{Path, PathBuf};

use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::{
    FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads, FOLDERID_Music, FOLDERID_Pictures, FOLDERID_Videos,
    KF_FLAG_DEFAULT, SHGetKnownFolderPath, ShellExecuteW,
};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{PCWSTR, w};

use super::wide;
use crate::openable::Folder;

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

/// Where Windows keeps `folder` for this user.
fn place(folder: Folder) -> Option<PathBuf> {
    let id = match folder {
        Folder::Desktop => FOLDERID_Desktop,
        Folder::Documents => FOLDERID_Documents,
        Folder::Downloads => FOLDERID_Downloads,
        Folder::Pictures => FOLDERID_Pictures,
        Folder::Music => FOLDERID_Music,
        Folder::Videos => FOLDERID_Videos,
    };
    // SAFETY: the returned string is read, then freed as documented.
    unsafe {
        let path = SHGetKnownFolderPath(&id, KF_FLAG_DEFAULT, None).ok()?;
        let text = path.to_string().ok();
        CoTaskMemFree(Some(path.0 as *const _));
        text.map(PathBuf::from)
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
    let what = wide(&crate::openable::choose(name, &found, place)?);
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
