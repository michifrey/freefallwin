//! The panel: what the app shows in its popover (a web page in WebView2,
//! `ui/panel.html`) and what the page asks the app to do. Both directions
//! are JSON; everything here is OS-neutral and tested.
//!
//! The page only draws and reports clicks. It never sees a saved key: it is
//! told whether one is saved, and a key typed into it goes straight to the
//! Windows Credential Manager.

use freefall_client_core::safety::{UserEvent, UserEventKind};
use serde::{Deserialize, Serialize};

use crate::providers::{self, PROVIDERS};
use crate::settings::{AppMode, Settings};
use crate::state::Phase;

/// What the page asks for.
#[derive(Deserialize, Debug, Clone, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum FromPage {
    /// The page has loaded: send it the current view.
    Ready,
    Ask {
        text: String,
    },
    /// The microphone button is pressed and held, then let go.
    TalkDown,
    TalkUp,
    /// Stop the running request (as Esc twice).
    Stop,
    Mode {
        mode: AppMode,
    },
    Overlay {
        on: bool,
    },
    Save {
        form: SettingsForm,
    },
    ForgetKey {
        provider: usize,
    },
    OpenLog,
    RestartBrain,
    Quit,
    /// Esc, or a click outside: put the panel away.
    Hide,
    /// The page's content height in CSS pixels, to fit the window to it.
    Height {
        px: f64,
    },
}

/// Parse one message from the page. Anything else is refused.
pub fn parse(json: &str) -> Result<FromPage, String> {
    serde_json::from_str(json).map_err(|e| format!("panel message: {e}"))
}

/// The Settings view's fields, as the page sends them.
#[derive(Deserialize, Serialize, Debug, Clone, PartialEq, Default)]
#[serde(default)]
pub struct SettingsForm {
    pub provider: usize,
    pub model: String,
    /// Empty: keep the saved key.
    pub key: String,
    pub private_app: String,
    pub stt_language: String,
    pub talk_hotkey: String,
    pub ask_hotkey: String,
}

/// A key to save: the provider's variable and the key.
pub type NewKey = (&'static str, String);

/// Settings from the form, and the key to save (its variable and value),
/// or why the form cannot be saved.
pub fn apply_form(current: &Settings, form: &SettingsForm) -> Result<(Settings, Option<NewKey>), String> {
    let provider = PROVIDERS.get(form.provider).ok_or("Pick a provider.")?;
    let mut s = current.clone();
    s.provider = form.model.trim().to_string();
    s.private_app = form.private_app.trim().to_string();
    s.stt_language = form.stt_language.trim().to_string();
    s.talk_hotkey = form.talk_hotkey.trim().to_string();
    s.ask_hotkey = form.ask_hotkey.trim().to_string();
    if s.mode == AppMode::Background && s.private().is_none() {
        s.mode = AppMode::DryRun; // background needs the app it acts in
    }
    s.validate()?;
    let key = form.key.trim();
    let key = match provider.key_env {
        Some(env) if !key.is_empty() => Some((env, key.to_string())),
        _ => None,
    };
    Ok((s, key))
}

/// One line in the "Now" card.
#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct Step {
    pub text: String,
    /// `done`, `now` or `failed`.
    pub state: &'static str,
    /// Seconds since the request started.
    pub at: f64,
}

/// The request on screen: what was asked and the steps so far.
#[derive(Serialize, Debug, Clone, PartialEq, Default)]
pub struct Task {
    pub title: String,
    pub steps: Vec<Step>,
    pub running: bool,
    pub ok: bool,
    /// The result, once it ended.
    pub result: String,
}

impl Task {
    pub fn start(title: &str) -> Task {
        Task {
            title: title.to_string(),
            running: true,
            ok: true,
            ..Task::default()
        }
    }

    /// The agent is about to act (`verb` from the command, at `at` seconds).
    pub fn act(&mut self, verb: &str, planned_only: bool, at: f64) {
        for s in &mut self.steps {
            s.state = "done";
        }
        self.steps.push(Step {
            text: step_text(verb, planned_only),
            state: "now",
            at,
        });
    }

    /// The request ended: every step is done, and the result says how.
    pub fn finish(&mut self, ok: bool, result: &str, at: f64) {
        for s in &mut self.steps {
            s.state = "done";
        }
        self.steps.push(Step {
            text: result.to_string(),
            state: if ok { "done" } else { "failed" },
            at,
        });
        self.running = false;
        self.ok = ok;
        self.result = result.to_string();
    }
}

/// "Would click" in dry run, "Click" when acting; `double_click` reads
/// "Double-click".
pub fn step_text(verb: &str, planned_only: bool) -> String {
    let verb = match verb {
        "" => "act".to_string(),
        "double_click" => "double-click".to_string(),
        "right_click" => "right-click".to_string(),
        v => v.replace('_', " "),
    };
    if planned_only {
        format!("Would {verb}")
    } else {
        let mut c = verb.chars();
        c.next()
            .map(|f| f.to_uppercase().chain(c).collect())
            .unwrap_or_default()
    }
}

#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct ModeView {
    pub id: AppMode,
    pub title: &'static str,
    pub note: &'static str,
    pub enabled: bool,
}

#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct ProviderView {
    pub name: &'static str,
    pub example: &'static str,
    pub vendor: &'static str,
    pub needs_key: bool,
    pub key_saved: bool,
}

/// Everything the page draws.
#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct View {
    /// The word by the dot, and its tone: `ready`, `busy`, `listen`, `off`.
    pub status: String,
    pub tone: &'static str,
    pub mode: AppMode,
    pub modes: Vec<ModeView>,
    pub talk_key: String,
    pub ask_key: String,
    pub can_ask: bool,
    pub recording: bool,
    pub task: Option<Task>,
    /// Seconds the running request has taken so far.
    pub elapsed: f64,
    /// A note from the app (a brain that did not start, a saved key...).
    pub note: String,
    pub note_error: bool,
    pub show_overlay: bool,
    pub settings: SettingsForm,
    pub providers: Vec<ProviderView>,
}

pub fn mode_title(m: AppMode) -> &'static str {
    match m {
        AppMode::DryRun => "Dry-run",
        AppMode::Guide => "Guide",
        AppMode::Background => "Background",
    }
}

pub fn mode_note(m: AppMode) -> &'static str {
    match m {
        AppMode::DryRun => "Shows what it would do. Nothing is clicked.",
        AppMode::Guide => "Explains how to do it. Never acts.",
        AppMode::Background => "Works inside the private app. Your pointer stays put.",
    }
}

/// What the app knows, gathered for [`view`].
pub struct Facts<'a> {
    pub phase: Phase,
    pub settings: &'a Settings,
    pub talk_key: String,
    pub ask_key: String,
    pub task: Option<&'a Task>,
    pub elapsed: f64,
    pub note: Option<(&'a str, bool)>,
    /// Whether a key is saved for each provider's variable.
    pub key_saved: &'a dyn Fn(&str) -> bool,
}

pub fn view(f: &Facts) -> View {
    let (status, tone) = match f.phase {
        Phase::Starting => ("Starting", "off"),
        Phase::Idle => ("Ready", "ready"),
        Phase::Recording => ("Listening", "listen"),
        Phase::Working => ("Working", "busy"),
    };
    let s = f.settings;
    View {
        status: status.into(),
        tone,
        mode: s.mode,
        modes: AppMode::ALL
            .iter()
            .map(|&m| ModeView {
                id: m,
                title: mode_title(m),
                note: mode_note(m),
                enabled: m != AppMode::Background || s.private().is_some(),
            })
            .collect(),
        talk_key: f.talk_key.clone(),
        ask_key: f.ask_key.clone(),
        can_ask: f.phase == Phase::Idle,
        recording: f.phase == Phase::Recording,
        task: f.task.cloned(),
        elapsed: f.elapsed,
        note: f.note.map(|(n, _)| n.to_string()).unwrap_or_default(),
        note_error: f.note.is_some_and(|(_, e)| e),
        show_overlay: s.show_overlay,
        settings: SettingsForm {
            provider: providers::index_for(&s.provider),
            model: s.provider.clone(),
            key: String::new(),
            private_app: s.private_app.clone(),
            stt_language: s.stt_language.clone(),
            talk_hotkey: s.talk_hotkey.clone(),
            ask_hotkey: s.ask_hotkey.clone(),
        },
        providers: PROVIDERS
            .iter()
            .map(|p| ProviderView {
                name: p.name,
                example: p.example,
                vendor: p.vendor,
                needs_key: p.key_env.is_some(),
                key_saved: p.key_env.is_some_and(|e| (f.key_saved)(e)),
            })
            .collect(),
    }
}

/// The panel's Stop button: two Esc presses from the user, so it takes the
/// same path as Esc twice. Their clock is far ahead of the monitor's, so an
/// earlier real Esc cannot pair with them and they always pair with each other.
pub fn stop_events() -> [UserEvent; 2] {
    let at = |t: f64| UserEvent {
        kind: UserEventKind::KeyDown { escape: true },
        tag: 0,
        t,
    };
    [at(1.0e9), at(1.0e9 + 0.01)]
}

/// The page itself: HTML, CSS and script in one file, no network.
pub const PAGE: &str = include_str!("ui/panel.html");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_messages_parse_and_nothing_else_does() {
        assert_eq!(parse(r#"{"type":"ready"}"#), Ok(FromPage::Ready));
        assert_eq!(
            parse(r#"{"type":"ask","text":"open notepad"}"#),
            Ok(FromPage::Ask {
                text: "open notepad".into()
            })
        );
        assert_eq!(
            parse(r#"{"type":"mode","mode":"guide"}"#),
            Ok(FromPage::Mode { mode: AppMode::Guide })
        );
        assert_eq!(
            parse(r#"{"type":"height","px":412.5}"#),
            Ok(FromPage::Height { px: 412.5 })
        );
        let save = parse(r#"{"type":"save","form":{"provider":1,"model":"openai:gpt-6-luna","key":"k"}}"#).unwrap();
        let FromPage::Save { form } = save else {
            panic!("{save:?}")
        };
        assert_eq!(
            (form.provider, form.key.as_str(), form.talk_hotkey.as_str()),
            (1, "k", "")
        );
        assert!(parse(r#"{"type":"run_shell","cmd":"x"}"#).is_err());
        assert!(parse("not json").is_err());
        assert!(
            parse(r#"{"type":"mode","mode":"drive"}"#).is_err(),
            "no Drive mode in the app"
        );
    }

    fn form(s: &Settings) -> SettingsForm {
        SettingsForm {
            provider: providers::index_for(&s.provider),
            model: s.provider.clone(),
            key: String::new(),
            private_app: s.private_app.clone(),
            stt_language: s.stt_language.clone(),
            talk_hotkey: s.talk_hotkey.clone(),
            ask_hotkey: s.ask_hotkey.clone(),
        }
    }

    #[test]
    fn saving_the_form_checks_it_and_hands_over_the_key() {
        let s = Settings::default();
        let mut f = form(&s);
        f.provider = 1; // OpenAI
        f.model = " openai:gpt-6-luna ".into();
        f.key = " sk-test ".into();
        let (saved, key) = apply_form(&s, &f).unwrap();
        assert_eq!(saved.provider, "openai:gpt-6-luna");
        assert_eq!(key, Some(("OPENAI_API_KEY", "sk-test".to_string())));

        f.key = String::new();
        assert_eq!(apply_form(&s, &f).unwrap().1, None, "empty keeps the saved key");

        f.talk_hotkey = "not a key".into();
        assert!(apply_form(&s, &f).is_err());

        let background = Settings {
            mode: AppMode::Background,
            private_app: "notepad".into(),
            ..Settings::default()
        };
        let mut f = form(&background);
        f.private_app = String::new();
        assert_eq!(apply_form(&background, &f).unwrap().0.mode, AppMode::DryRun);

        let f = SettingsForm {
            provider: 99,
            ..form(&s)
        };
        assert!(apply_form(&s, &f).is_err());
    }

    #[test]
    fn the_task_card_follows_the_request() {
        let mut t = Task::start("Search for Jev");
        t.act("click", true, 0.4);
        t.act("double_click", true, 1.1);
        assert_eq!(t.steps[0].state, "done");
        assert_eq!(t.steps[1].state, "now");
        assert_eq!(t.steps[1].text, "Would double-click");
        t.finish(false, "Could not find Search", 2.0);
        assert!(t.steps.iter().take(2).all(|s| s.state == "done"));
        assert_eq!(t.steps[2].state, "failed");
        assert!(!t.running && !t.ok);
        assert_eq!(step_text("click", false), "Click");
        assert_eq!(step_text("", false), "Act");
    }

    #[test]
    fn the_view_never_carries_a_key() {
        let s = Settings::default();
        let saved = |env: &str| env == "OPENROUTER_API_KEY";
        let task = Task::start("hi");
        let v = view(&Facts {
            phase: Phase::Working,
            settings: &s,
            talk_key: "Ctrl+Space".into(),
            ask_key: "Ctrl+Shift+Space".into(),
            task: Some(&task),
            elapsed: 1.5,
            note: None,
            key_saved: &saved,
        });
        assert_eq!((v.status.as_str(), v.tone, v.can_ask), ("Working", "busy", false));
        assert_eq!(v.settings.key, "");
        assert!(v.providers[0].key_saved && !v.providers[1].key_saved);
        assert!(!v.modes[2].enabled, "background needs a private app");
        let json = serde_json::to_string(&v).unwrap();
        assert!(json.contains(r#""mode":"dry-run""#), "{json}");
    }

    #[test]
    fn stop_is_esc_twice_whatever_came_before() {
        use freefall_client_core::safety::{Decision, InputArbiter};
        let mut a = InputArbiter::new();
        let esc = UserEvent {
            kind: UserEventKind::KeyDown { escape: true },
            tag: 0,
            t: 12.0,
        };
        let _ = a.observe(esc, true);
        let [first, second] = stop_events();
        let _ = a.observe(first, true);
        assert_eq!(a.observe(second, true), Decision::KillAll);
        assert!(a.kill.stopped());
    }

    #[test]
    fn the_page_talks_only_through_the_web_message_bridge() {
        assert!(PAGE.contains("chrome.webview.postMessage"));
        assert!(PAGE.contains("Content-Security-Policy"));
        for banned in ["http://", "https://", "<iframe", "eval(", "innerHTML"] {
            assert!(!PAGE.contains(banned), "{banned}");
        }
    }
}
