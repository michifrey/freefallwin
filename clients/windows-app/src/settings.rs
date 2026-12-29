//! The app's settings: a small JSON file in `%APPDATA%\Freefall`.
//!
//! API keys are never stored here. They live in the Windows Credential
//! Manager (`win::cred`) and reach only the brain the app starts, as that
//! process's environment, as on macOS (Keychain).

use std::path::{Path, PathBuf};

use freefall_client_core::protocol::{DEFAULT_BRAIN_URL, Mode};
use freefall_client_core::runner::Args;
use serde::{Deserialize, Serialize};

use crate::hotkey::Hotkey;

/// How the app acts.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
#[serde(rename_all = "kebab-case")]
pub enum AppMode {
    /// Plans every step and shows it, acts on nothing. The default.
    #[default]
    DryRun,
    /// Explains and answers, never acts.
    Guide,
    /// Acts inside one app (the private app) without moving the pointer.
    Background,
    /// Uses the real pointer and keyboard. Only once the user allowed it.
    Drive,
}

impl AppMode {
    pub fn mode(self) -> Mode {
        match self {
            AppMode::DryRun => Mode::DryRun,
            AppMode::Guide => Mode::Guide,
            AppMode::Background => Mode::Background,
            AppMode::Drive => Mode::Drive,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            AppMode::DryRun => "Dry run (show, never act)",
            AppMode::Guide => "Guide (explain, never act)",
            AppMode::Background => "Background (act in the private app)",
            AppMode::Drive => "Drive (use your pointer and keyboard)",
        }
    }

    pub const ALL: [AppMode; 4] = [AppMode::DryRun, AppMode::Guide, AppMode::Background, AppMode::Drive];
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(default)]
pub struct Settings {
    /// The planner, `vendor:model`. Empty: the brain's own default.
    pub provider: String,
    /// The fast decision model. Empty: the brain's own default.
    pub decider: String,
    /// Speech to text for push to talk. Empty: the brain's own default.
    pub stt: String,
    /// The language you speak (e.g. `de`). Empty: detected.
    pub stt_language: String,
    pub mode: AppMode,
    /// Private mode: the executable name of the one app Freefall sees and
    /// acts in (e.g. `notepad`). Empty: the full primary screen.
    pub private_app: String,
    /// Hold to talk.
    pub talk_hotkey: String,
    /// Opens the box to type a request.
    pub ask_hotkey: String,
    pub brain_url: String,
    /// How long one request may run.
    pub seconds: u64,
    /// Show a marker where Freefall is about to act.
    pub show_overlay: bool,
    /// The Drop stays beside the pointer between requests.
    pub companion: bool,
    /// The user turned Drive mode on.
    pub allow_drive: bool,
    /// Read replies aloud with the voice of Windows (and play the model's
    /// own voice in Live).
    pub speak: bool,
    /// Keep the last requests in the history.
    pub keep_history: bool,
    /// The model for Live. Empty: the brain's own default.
    pub live_provider: String,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            provider: String::new(),
            decider: String::new(),
            stt: String::new(),
            stt_language: String::new(),
            mode: AppMode::DryRun,
            private_app: String::new(),
            talk_hotkey: "ctrl+space".into(),
            ask_hotkey: "ctrl+shift+space".into(),
            brain_url: DEFAULT_BRAIN_URL.into(),
            seconds: 120,
            show_overlay: true,
            companion: true,
            allow_drive: false,
            speak: false,
            keep_history: true,
            live_provider: String::new(),
        }
    }
}

/// What one request carries to the brain.
#[derive(Debug, Clone, PartialEq)]
pub enum Request {
    Text(String),
    /// PCM16 little endian, 24 kHz mono.
    Audio(Vec<u8>),
    /// Live: the microphone and the screen until it is stopped.
    Live,
}

impl Settings {
    /// Everything that must hold before the settings are saved or used.
    pub fn validate(&self) -> Result<(), String> {
        for (what, spec) in [("Model", &self.provider), ("Decision model", &self.decider)] {
            if !spec.is_empty() && !spec.contains(':') {
                return Err(format!("{what} is vendor:model, for example openai:gpt-6-luna"));
            }
        }
        if self.mode == AppMode::Drive && !self.allow_drive {
            return Err("Drive uses your real mouse and keyboard: allow it in Settings first".into());
        }
        let app = self.private_app.trim();
        if self.mode == AppMode::Background && app.is_empty() {
            return Err("Background mode acts in one app: set the private app first (for example notepad)".into());
        }
        if app.contains(['\\', '/']) {
            return Err("Private app is the program's name, for example notepad, not a path".into());
        }
        let talk = Hotkey::parse(&self.talk_hotkey).map_err(|e| format!("Talk shortcut: {e}"))?;
        let ask = Hotkey::parse(&self.ask_hotkey).map_err(|e| format!("Ask shortcut: {e}"))?;
        if talk == ask {
            return Err("Talk and ask need different shortcuts".into());
        }
        freefall_client_core::transport::loopback_addr(&self.brain_url)?;
        if self.seconds == 0 {
            return Err("A request needs at least one second".into());
        }
        Ok(())
    }

    /// The private app as `--private` takes it (`notepad.exe` -> `notepad`).
    pub fn private(&self) -> Option<String> {
        let app = self.private_app.trim();
        let app = app
            .strip_suffix(".exe")
            .or_else(|| app.strip_suffix(".EXE"))
            .unwrap_or(app);
        (!app.is_empty()).then(|| app.to_string())
    }

    /// The run for one request, as the command line client would make it.
    pub fn args(&self, request: Request) -> Args {
        let (text, audio) = match request {
            Request::Text(t) => (Some(t), None),
            Request::Audio(a) => (None, Some(a)),
            Request::Live => (None, None),
        };
        Args {
            brain: self.brain_url.clone(),
            text,
            mode: self.mode.mode(),
            private: self.private(),
            fake: false,
            seconds: self.seconds,
            audio,
        }
    }

    /// Settings from `path`. A missing file gives the defaults; a broken one
    /// too, with the reason (the app says it and keeps the file untouched
    /// until the next save).
    pub fn load(path: &Path) -> (Settings, Option<String>) {
        match std::fs::read_to_string(path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (Settings::default(), None),
            Err(e) => (
                Settings::default(),
                Some(format!("cannot read {}: {e}", path.display())),
            ),
            Ok(text) => match serde_json::from_str(&text) {
                Ok(s) => (s, None),
                Err(e) => (
                    Settings::default(),
                    Some(format!("{} is not valid, using defaults: {e}", path.display())),
                ),
            },
        }
    }

    /// Write next to the file, then rename, so a crash never leaves half a file.
    pub fn save(&self, path: &Path) -> Result<(), String> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
        }
        let text = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, text).map_err(|e| format!("cannot write {}: {e}", tmp.display()))?;
        std::fs::rename(&tmp, path).map_err(|e| format!("cannot save {}: {e}", path.display()))
    }
}

/// `%APPDATA%\Freefall` (roaming settings) or, for the log, `%LOCALAPPDATA%\Freefall`.
pub fn app_dir(var: &str, env: impl Fn(&str) -> Option<String>) -> Option<PathBuf> {
    env(var)
        .filter(|v| !v.is_empty())
        .map(|v| PathBuf::from(v).join("Freefall"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_safe_and_valid() {
        let s = Settings::default();
        assert_eq!(s.mode, AppMode::DryRun);
        assert!(s.validate().is_ok());
        let a = s.args(Request::Text("hi".into()));
        assert_eq!(a.mode, Mode::DryRun);
        assert_eq!(a.private, None);
        assert_eq!(a.text.as_deref(), Some("hi"));
        assert!(a.audio.is_none());
    }

    #[test]
    fn background_needs_a_private_app() {
        let mut s = Settings {
            mode: AppMode::Background,
            ..Settings::default()
        };
        assert!(s.validate().unwrap_err().contains("private app"));
        s.private_app = " notepad.exe ".into();
        assert!(s.validate().is_ok());
        assert_eq!(s.private().as_deref(), Some("notepad"));
        s.private_app = r"C:\Windows\notepad.exe".into();
        assert!(s.validate().is_err(), "a path is refused");
    }

    #[test]
    fn bad_specs_hotkeys_and_brains_are_refused() {
        let bad = [
            Settings {
                provider: "gpt".into(),
                ..Settings::default()
            },
            Settings {
                talk_hotkey: "ctrl+shift+space".into(),
                ..Settings::default()
            },
            Settings {
                ask_hotkey: "hyper+q".into(),
                ..Settings::default()
            },
            Settings {
                brain_url: "ws://example.com:8765/v1/session".into(),
                ..Settings::default()
            },
            Settings {
                seconds: 0,
                ..Settings::default()
            },
        ];
        for s in bad {
            assert!(s.validate().is_err(), "{s:?}");
        }
    }

    #[test]
    fn audio_requests_carry_no_text() {
        let a = Settings::default().args(Request::Audio(vec![0, 0]));
        assert_eq!(a.text, None);
        assert_eq!(a.audio, Some(vec![0, 0]));
    }

    #[test]
    fn save_and_load_round_trip_and_broken_files_fall_back() {
        let dir = std::env::temp_dir().join(format!("freefall-app-settings-{}", std::process::id()));
        let path = dir.join("settings.json");
        assert_eq!(Settings::load(&path), (Settings::default(), None));
        let s = Settings {
            provider: "openai:gpt-6-luna".into(),
            mode: AppMode::Guide,
            ..Settings::default()
        };
        s.save(&path).unwrap();
        assert_eq!(Settings::load(&path), (s, None));
        // Older files miss newer fields: the defaults fill them in.
        std::fs::write(&path, r#"{"mode":"guide"}"#).unwrap();
        assert_eq!(Settings::load(&path).0.talk_hotkey, "ctrl+space");
        assert!(Settings::load(&path).0.show_overlay, "the marker is on by default");
        std::fs::write(&path, "{nope").unwrap();
        let (fallback, why) = Settings::load(&path);
        assert_eq!(fallback, Settings::default());
        assert!(why.unwrap().contains("not valid"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn app_dir_is_under_the_profile_folder() {
        let env = |k: &str| (k == "APPDATA").then(|| r"D:\profile\roaming".to_string());
        assert_eq!(
            app_dir("APPDATA", env),
            Some(PathBuf::from(r"D:\profile\roaming").join("Freefall"))
        );
        assert_eq!(app_dir("LOCALAPPDATA", env), None);
    }
}
