//! The history: the last requests with their steps and results, in
//! `%LOCALAPPDATA%\Freefall\history.json`. It stays on this computer; the
//! user can clear it or turn it off.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::panel::Task;
use crate::settings::AppMode;

/// The most requests kept.
pub const MAX_KEPT: usize = 100;
const MAX_TEXT: usize = 4000;

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Entry {
    pub id: u64,
    /// Seconds since 1970.
    pub when: u64,
    pub title: String,
    pub mode: AppMode,
    pub ok: bool,
    pub result: String,
    #[serde(default)]
    pub steps: Vec<String>,
    #[serde(default)]
    pub seconds: f64,
    /// Typed: it can be asked again. A spoken request keeps no recording.
    #[serde(default)]
    pub typed: bool,
}

#[derive(Default)]
pub struct History {
    path: Option<PathBuf>,
    /// Newest first.
    pub entries: Vec<Entry>,
}

impl History {
    /// A missing or broken file is an empty history.
    pub fn load(path: Option<PathBuf>) -> History {
        let entries = path
            .as_deref()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default();
        History { path, entries }
    }

    pub fn add(&mut self, task: &Task, mode: AppMode, typed: bool, when: u64) -> Result<(), String> {
        let id = self.entries.iter().map(|e| e.id).max().unwrap_or(0) + 1;
        let clip = |s: &str| crate::report::clip(s, MAX_TEXT);
        let result = if task.answer.is_empty() {
            &task.result
        } else {
            &task.answer
        };
        // The last step is the result itself.
        let steps = task.steps.split_last().map(|(_, s)| s).unwrap_or_default();
        let entry = Entry {
            id,
            when,
            title: clip(&task.title),
            mode,
            ok: task.ok,
            result: clip(result),
            steps: steps.iter().map(|s| s.text.clone()).collect(),
            seconds: task.steps.last().map_or(0.0, |s| s.at),
            typed,
        };
        self.entries.insert(0, entry);
        self.entries.truncate(MAX_KEPT);
        self.save()
    }

    pub fn clear(&mut self) -> Result<(), String> {
        self.entries.clear();
        match self.path.as_deref().map(std::fs::remove_file) {
            Some(Err(e)) if e.kind() != std::io::ErrorKind::NotFound => Err(format!("cannot clear the history: {e}")),
            _ => Ok(()),
        }
    }

    pub fn find(&self, id: u64) -> Option<&Entry> {
        self.entries.iter().find(|e| e.id == id)
    }

    fn save(&self) -> Result<(), String> {
        let Some(path) = &self.path else { return Ok(()) };
        let text = serde_json::to_string(&self.entries).map_err(|e| e.to_string())?;
        write_whole(path, &text)
    }
}

/// Write next to the file, then rename, so a crash never leaves half a file.
fn write_whole(path: &Path, text: &str) -> Result<(), String> {
    let fail = |e: std::io::Error| format!("cannot save {}: {e}", path.display());
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(fail)?;
    }
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, text).map_err(fail)?;
    std::fs::rename(&tmp, path).map_err(fail)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_keeps_the_newest_and_can_be_cleared() {
        let dir = std::env::temp_dir().join(format!("freefall-app-history-{}", std::process::id()));
        let path = dir.join("history.json");
        let mut h = History::load(Some(path.clone()));
        assert!(h.entries.is_empty());
        for i in 0..(MAX_KEPT + 5) {
            let mut t = Task::start(&format!("request {i}"));
            t.act("click", false, 0.5);
            t.finish(true, "2 of 2 steps went through.", 1.5);
            h.add(&t, AppMode::DryRun, true, 1000 + i as u64).unwrap();
        }
        let again = History::load(Some(path.clone()));
        assert_eq!(again.entries.len(), MAX_KEPT);
        let newest = &again.entries[0];
        assert_eq!(newest.title, "request 104");
        assert_eq!(
            (newest.steps.as_slice(), newest.seconds),
            (&["Click".to_string()][..], 1.5)
        );
        assert_eq!(again.find(newest.id), Some(newest));
        h.clear().unwrap();
        assert!(!path.exists());
        h.clear().unwrap();
        std::fs::write(&path, "{nope").unwrap();
        assert!(History::load(Some(path)).entries.is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn an_answer_is_kept_whole() {
        let mut t = Task::start("how?");
        t.say("Open the menu.");
        t.say("Then press Save.");
        t.finish(true, "short", 2.0);
        let mut h = History::default();
        h.add(&t, AppMode::Guide, false, 1).unwrap();
        assert_eq!(h.entries[0].result, "Open the menu.\nThen press Save.");
        assert!(!h.entries[0].typed);
    }
}
