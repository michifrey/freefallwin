//! The app's log: `%LOCALAPPDATA%\Freefall\app.log`, local only, never sent
//! anywhere. It keeps the last run's details the notification has no room for.

use std::io::Write;
use std::path::{Path, PathBuf};

/// Past this size the log starts over (the previous one is kept as app.log.1).
pub const MAX_BYTES: u64 = 1024 * 1024;

pub struct AppLog {
    path: Option<PathBuf>,
}

impl AppLog {
    pub fn new(path: Option<PathBuf>) -> Self {
        AppLog { path }
    }

    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    /// Append lines, each with `stamp` in front. Logging never fails the app.
    pub fn write(&self, stamp: &str, lines: &[String]) {
        let Some(path) = &self.path else { return };
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if std::fs::metadata(path).is_ok_and(|m| m.len() > MAX_BYTES) {
            let _ = std::fs::rename(path, path.with_extension("log.1"));
        }
        let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) else {
            return;
        };
        for line in lines {
            // One line per entry: a reply with line breaks stays readable.
            let line = line.replace(['\r', '\n'], " ");
            let _ = writeln!(f, "{stamp} {line}");
        }
    }
}

/// Seconds since the Unix epoch, for the log (the clock, not a timezone).
pub fn stamp() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or_default();
    format!("[{secs}]")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn appends_one_line_per_entry_and_rolls_over() {
        let dir = std::env::temp_dir().join(format!("freefall-app-log-{}", std::process::id()));
        let path = dir.join("app.log");
        let log = AppLog::new(Some(path.clone()));
        log.write("[1]", &["a\nb".to_string(), "c".to_string()]);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "[1] a b\n[1] c\n");
        std::fs::write(&path, vec![b'x'; MAX_BYTES as usize + 1]).unwrap();
        log.write("[2]", &["d".to_string()]);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "[2] d\n");
        assert!(path.with_extension("log.1").exists());
        AppLog::new(None).write("[3]", &["ignored".to_string()]);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
