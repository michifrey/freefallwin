//! What `open "name"` may open in Drive mode: an app in the Start menu, one
//! of a few parts of Windows, or one of the user's own folders, by name.
//! Never a path, a web address, a file or a command line.

use std::path::{Path, PathBuf};

/// Parts of Windows with no Start menu shortcut file: (names, what to open).
const BUILT_IN: &[(&[&str], &str)] = &[
    (&["calculator", "calc", "rechner"], "calc.exe"),
    (&["notepad", "editor"], "notepad.exe"),
    (&["paint", "mspaint"], "mspaint.exe"),
    (
        &["explorer", "file explorer", "files", "windows explorer"],
        "explorer.exe",
    ),
    (&["settings", "windows settings", "einstellungen"], "ms-settings:"),
    (&["edge", "microsoft edge"], "msedge.exe"),
];

/// One of the user's own folders. Windows knows where each one is; OneDrive
/// may have moved it out of the profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Folder {
    Desktop,
    Documents,
    Downloads,
    Pictures,
    Music,
    Videos,
}

const FOLDERS: &[(&[&str], Folder)] = &[
    (&["desktop"], Folder::Desktop),
    (&["documents", "dokumente", "my documents"], Folder::Documents),
    (&["downloads"], Folder::Downloads),
    (&["pictures", "bilder"], Folder::Pictures),
    (&["music", "musik"], Folder::Music),
    (&["videos"], Folder::Videos),
];

fn plain(name: &str) -> String {
    let name = name.trim().to_lowercase();
    name.strip_suffix(".exe").unwrap_or(&name).to_string()
}

fn stem(p: &Path) -> String {
    p.file_stem().map(|s| plain(&s.to_string_lossy())).unwrap_or_default()
}

/// What to open for `name`: a shortcut from `shortcuts` (the Start menu), a
/// built-in part of Windows, or one of the user's folders, which `place` finds.
pub fn choose(name: &str, shortcuts: &[PathBuf], place: impl Fn(Folder) -> Option<PathBuf>) -> Result<String, String> {
    let want = plain(name);
    if want.is_empty() || want.contains(['\\', '/', ':', '"', '*', '?', '<', '>', '|', '%']) {
        return Err("bad_command: open takes the name of an app or folder, not a path or an address".into());
    }
    let named = |names: &&[&str]| names.contains(&want.as_str());
    let shown = |p: &PathBuf| p.to_string_lossy().into_owned();
    let usable: Vec<&PathBuf> = shortcuts
        .iter()
        .filter(|p| !stem(p).contains("uninstall") && !stem(p).contains("deinstall"))
        .collect();
    if let Some(p) = usable.iter().find(|p| stem(p) == want) {
        return Ok(shown(p));
    }
    if let Some((_, what)) = BUILT_IN.iter().find(|(n, _)| named(n)) {
        return Ok(what.to_string());
    }
    if let Some((_, folder)) = FOLDERS.iter().find(|(n, _)| named(n))
        && let Some(path) = place(*folder)
    {
        return Ok(shown(&path));
    }
    // "Chrome" for "Google Chrome": every word of the name, one match only.
    let words: Vec<&str> = want.split_whitespace().collect();
    let mut close: Vec<&&PathBuf> = usable
        .iter()
        .filter(|p| {
            let s = stem(p);
            let have: Vec<&str> = s.split_whitespace().collect();
            words.iter().all(|w| have.contains(w))
        })
        .collect();
    close.sort();
    close.dedup_by_key(|p| stem(p));
    match close.as_slice() {
        [one] => Ok(shown(one)),
        [] => Err(format!(
            "bad_command: no app or folder named {name:?} in the Start menu"
        )),
        many => Err(format!(
            "bad_command: {name:?} fits several apps: {}",
            many.iter()
                .take(5)
                .map(|p| p.file_stem().unwrap_or_default().to_string_lossy())
                .collect::<Vec<_>>()
                .join(", ")
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn menu() -> Vec<PathBuf> {
        [
            "Google Chrome",
            "Word",
            "Uninstall Word",
            "Visual Studio",
            "Visual Paint",
        ]
        .iter()
        .map(|n| Path::new("menu").join(format!("{n}.lnk")))
        .collect()
    }

    #[test]
    fn names_find_apps_and_folders() {
        let place = |f: Folder| Some(Path::new("home").join(format!("{f:?}")));
        let open = |n: &str| choose(n, &menu(), place);
        assert!(open("word").unwrap().ends_with("Word.lnk"));
        assert!(!open("word").unwrap().contains("Uninstall"));
        assert!(open("Chrome").unwrap().ends_with("Google Chrome.lnk"));
        assert_eq!(open("Notepad.exe").unwrap(), "notepad.exe");
        assert!(open("Downloads").unwrap().ends_with("Downloads"));
        assert!(open("visual").unwrap_err().contains("several"));
        assert!(open("nothing here").is_err());
    }

    #[test]
    fn paths_addresses_and_arguments_are_refused() {
        for bad in [
            r"C:\Windows\System32\cmd.exe",
            "https://example.com",
            "../x",
            "ms-settings:privacy",
            "%TEMP%",
            "",
            "cmd /c dir",
        ] {
            assert!(choose(bad, &menu(), |_| None).is_err(), "{bad}");
        }
        assert!(choose("cmd", &menu(), |_| None).is_err(), "not in this Start menu");
    }
}
