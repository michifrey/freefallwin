//! The Windows side of the app: one UI thread with a hidden window that owns
//! the tray icon, the global shortcuts and the panel (a page in WebView2;
//! plain forms when WebView2 is missing). The brain starts, and each
//! request runs, on worker threads that post back when done.

pub mod autostart;
pub mod cred;
pub mod forms;
pub mod mic;
pub mod opener;
pub mod overlay;
pub mod panel;
pub mod speaker;
pub mod speech;
pub mod task;
pub mod tray;

use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use freefall_client_core::owner;
use freefall_client_core::runner::LiveIo;
use freefall_client_core::session::{ActionMark, Confirmer};
use freefall_client_core::show::Shown;
use freefall_windows::brain::{self, StartedBrain};
use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{COLOR_BTNFACE, HBRUSH};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{CreateMutexW, GetCurrentThreadId};
use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, HOT_KEY_MODIFIERS, MOD_NOREPEAT, RegisterHotKey, UnregisterHotKey,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, w};

use crate::applog::{self, AppLog};
use crate::history::History;
use crate::hotkey::Hotkey;
use crate::ink;
use crate::launch;
use crate::panel as ui;
use crate::providers::PROVIDERS;
use crate::report;
use crate::settings::{self, AppMode, Request, Settings};
use crate::state::{self, Effect, Input, Phase};

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

const WM_TRAY: u32 = WM_APP + 1;
const WM_BRAIN: u32 = WM_APP + 2;
const WM_DONE: u32 = WM_APP + 3;
const WM_MARK: u32 = WM_APP + 4;
// WM_APP + 5 is panel::WM_PANEL.
const WM_SAID: u32 = WM_APP + 6;
const WM_SHOWN: u32 = WM_APP + 7;
const WM_CONFIRM: u32 = WM_APP + 8;
const HOTKEY_TALK: i32 = 1;
const HOTKEY_ASK: i32 = 2;
const TIMER_TALK: usize = 1;
const TIMER_MARK: usize = 2;
const TIMER_FLY: usize = 3;
const TIMER_FOLLOW: usize = 4;
const TIMER_INK: usize = 5;
const TIMER_QUIT: usize = 6;
/// Shorter than this is a tap, not speech.
const MIN_TALK: Duration = Duration::from_millis(300);
/// The brain transcribes at most 60 s at a time.
const MAX_TALK: Duration = Duration::from_secs(60);

const MENU_ASK: usize = 1001;
const MENU_MODE: usize = 1010; // + index in AppMode::ALL
const MENU_SETTINGS: usize = 1020;
const MENU_LOG: usize = 1021;
const MENU_RESTART: usize = 1022;
const MENU_QUIT: usize = 1023;
const MENU_OVERLAY: usize = 1024;
const MENU_LIVE: usize = 1025;

/// What worker threads hand back to the UI thread.
#[derive(Default)]
struct Shared {
    brain: Option<StartedBrain>,
    /// Proves to that brain that this app started it.
    owner_token: Option<String>,
    /// The latest brain start: (generation, note or error).
    brain_result: Option<(u64, Result<Vec<String>, String>)>,
    task_result: Option<(Vec<String>, Result<(), String>)>,
    /// The latest place the running request acts on.
    mark: Option<ActionMark>,
    /// What the running request said and drew since the last look.
    said: Vec<Said>,
    shown: Vec<Shown>,
    /// The open question about a risky step.
    question: Option<ui::Question>,
    questions: u64,
    /// The newest start of the brain; an older one still waiting is skipped.
    generation: u64,
}

/// Held while a brain starts: one at a time, since they share a port.
static BRAIN_START: Mutex<()> = Mutex::new(());

enum Said {
    Reply(String),
    /// Live: the latest words of the user or the agent.
    Heard(String),
    Agent(String),
    LiveOn,
}

/// A worker thread's way to the UI thread.
#[derive(Clone)]
struct Post {
    hwnd: isize,
    shared: Arc<Mutex<Shared>>,
}

impl Post {
    fn with(&self, msg: u32, f: impl FnOnce(&mut Shared)) {
        f(&mut lock(&self.shared));
        // SAFETY: posts to our own window; it may be gone at exit (ignored).
        unsafe {
            let _ = PostMessageW(Some(HWND(self.hwnd as *mut _)), msg, WPARAM(0), LPARAM(0));
        }
    }
}

/// Puts the brain's questions on the panel and waits for the click.
struct AskUser(Post);

impl Confirmer for AskUser {
    fn ask(&mut self, summary: &str, wait: Duration) {
        self.0.with(WM_CONFIRM, |s| {
            s.questions += 1;
            s.question = Some(ui::Question {
                id: s.questions,
                summary: summary.to_string(),
                asked: Instant::now(),
                wait,
                answer: None,
            });
        });
    }
    fn answer(&mut self) -> Option<bool> {
        lock(&self.0.shared).question.as_ref().and_then(|q| q.answer)
    }
    fn close(&mut self) {
        self.0.with(WM_CONFIRM, |s| s.question = None);
    }
}

/// The microphone and speaker of a Live request.
struct LiveSession {
    post: Post,
    mic: mic::Recording,
    speaker: Option<speaker::Speaker>,
    provider: String,
}

impl LiveIo for LiveSession {
    fn provider(&self) -> Option<String> {
        let p = self.provider.trim();
        (!p.is_empty()).then(|| p.to_string())
    }
    fn speak(&self) -> bool {
        self.speaker.is_some()
    }
    fn heard(&mut self) -> Result<Vec<u8>, String> {
        let mut pcm = self.mic.drain();
        // No echo cancelling here: while it talks it hears silence, not itself.
        if self.speaker.as_mut().is_some_and(|s| s.playing()) {
            pcm.fill(0);
        }
        Ok(pcm)
    }
    fn play(&mut self, pcm: &[u8]) {
        if let Some(s) = &mut self.speaker {
            s.play(pcm);
        }
    }
    fn hush(&mut self) {
        if let Some(s) = &mut self.speaker {
            s.hush();
        }
    }
    fn started(&mut self) {
        self.post.with(WM_SAID, |s| s.said.push(Said::LiveOn));
    }
    fn transcript(&mut self, role: &str, text: &str, _is_final: bool) {
        let said = if role == "user" {
            Said::Heard(text.to_string())
        } else {
            Said::Agent(text.to_string())
        };
        self.post.with(WM_SAID, |s| s.said.push(said));
    }
}

struct App {
    hwnd: HWND,
    tray: tray::Tray,
    look: forms::Look,
    overlay: overlay::Overlay,
    settings: Settings,
    settings_path: Option<PathBuf>,
    log: AppLog,
    phase: Phase,
    recording: Option<(mic::Recording, Instant)>,
    talk: Hotkey,
    ask_form: Option<HWND>,
    settings_form: Option<HWND>,
    panel: panel::Panel,
    /// When the panel last went away because another window took over: a
    /// click on the tray icon then closes it rather than opening it again.
    panel_hidden_at: Option<Instant>,
    /// Asked for while WebView2 was still loading: opened once the page is.
    panel_wanted: Option<&'static str>,
    /// The request on the panel's card, and when it started.
    task: Option<ui::Task>,
    task_started: Instant,
    /// The mode it runs in, and whether it was typed.
    task_mode: AppMode,
    task_typed: bool,
    history: History,
    speech: speech::Speech,
    autostart: bool,
    /// No settings were saved yet: the app says hello and asks for a key.
    first_run: bool,
    /// The panel came up for a question; it goes when that is answered.
    panel_popped: bool,
    /// What was in front before the question.
    front: Option<HWND>,
    /// A line for the panel's banner (text, is an error).
    note: Option<(String, bool)>,
    /// The panel's microphone button is held.
    panel_talk: bool,
    /// Set by the panel's Stop button; the running request reads it.
    stop: Arc<AtomicBool>,
    shared: Arc<Mutex<Shared>>,
    generation: u64,
    taskbar_created: u32,
    /// The user quit while a request ran: the app ends once that has let go.
    quitting: bool,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

/// Run `f` on the app unless it is busy (a call made while it was
/// borrowed); None then.
fn with_app<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    APP.with(|a| a.try_borrow_mut().ok().and_then(|mut a| a.as_mut().map(f)))
}

fn lock(shared: &Arc<Mutex<Shared>>) -> std::sync::MutexGuard<'_, Shared> {
    shared.lock().unwrap_or_else(|e| e.into_inner())
}

/// End the app. A running request stops first: only its session can let go
/// of the keys and buttons the agent holds in Drive.
fn quit(hwnd: HWND) {
    let wait = with_app(|a| {
        if a.phase != Phase::Working || a.quitting {
            return false;
        }
        a.quitting = true;
        a.stop.store(true, Ordering::SeqCst);
        a.panel.hide();
        // SAFETY: a timer on our own window, for a request that does not end.
        unsafe { SetTimer(Some(hwnd), TIMER_QUIT, 3000, None) != 0 }
    });
    if wait != Some(true) {
        // SAFETY: ends our own window, outside the app borrow, so that
        // WM_DESTROY can end the loop.
        unsafe {
            let _ = DestroyWindow(hwnd);
        }
    }
}

fn message_box(text: &str, error: bool) {
    let text = wide(text);
    let style = if error { MB_ICONERROR } else { MB_ICONINFORMATION };
    // SAFETY: a plain modal message box with no owner.
    unsafe {
        MessageBoxW(None, PCWSTR(text.as_ptr()), w!("Freefall"), MB_OK | style);
    }
}

/// The question without a panel. No is the default button.
fn ask_box(summary: &str) -> bool {
    let text = wide(&format!(
        "Freefall wants to: {summary}\n\nGo ahead? Without an answer it does not."
    ));
    // SAFETY: a plain modal message box with no owner.
    unsafe {
        MessageBoxW(
            None,
            PCWSTR(text.as_ptr()),
            w!("Freefall asks"),
            MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2 | MB_TOPMOST | MB_SETFOREGROUND,
        ) == IDYES
    }
}

/// The question is over: close its message box, which answers no.
fn close_ask_box() {
    // SAFETY: a lookup by class and title, checked to be a window of this
    // thread before it is ended.
    unsafe {
        if let Ok(b) = FindWindowW(w!("#32770"), w!("Freefall asks"))
            && GetWindowThreadProcessId(b, None) == GetCurrentThreadId()
        {
            let _ = EndDialog(b, IDNO.0 as isize);
        }
    }
}

pub fn run() -> i32 {
    // SAFETY: process-wide setup before any window exists.
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        // WebView2 needs a single-threaded COM apartment on the UI thread.
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        // One app per user session: a second start says where the first one is.
        let _mutex = CreateMutexW(None, true, w!("Local\\Freefall.App"));
        if GetLastError() == ERROR_ALREADY_EXISTS {
            message_box(
                "Freefall is already running. Look for its icon in the notification area (bottom right).",
                false,
            );
            return 0;
        }
        match start() {
            Ok(()) => {}
            Err(e) => {
                message_box(&format!("Freefall could not start: {e}"), true);
                return 1;
            }
        }
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let forms = APP.with(|a| {
                a.try_borrow()
                    .ok()
                    .and_then(|a| a.as_ref().map(|a| [a.ask_form, a.settings_form]))
            });
            let handled = forms
                .into_iter()
                .flatten()
                .flatten()
                .any(|f| IsDialogMessageW(f, &msg).as_bool());
            if !handled {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        // Dropping the app removes the icon and stops the brain it started.
        APP.with(|a| a.borrow_mut().take());
    }
    0
}

/// # Safety
/// Called once, on the UI thread, from `run`.
unsafe fn start() -> Result<(), String> {
    // SAFETY: registers our own classes and creates the hidden window.
    unsafe {
        let instance = GetModuleHandleW(None).map_err(|e| e.to_string())?;
        let cursor = LoadCursorW(None, IDC_ARROW).unwrap_or_default();
        for (name, brush, style) in [
            (w!("FreefallApp"), HBRUSH::default(), WNDCLASS_STYLES(0)),
            (
                w!("FreefallForm"),
                HBRUSH((COLOR_BTNFACE.0 + 1) as isize as *mut _),
                WNDCLASS_STYLES(0),
            ),
            (w!("FreefallMark"), HBRUSH::default(), WNDCLASS_STYLES(0)),
            (w!("FreefallPanel"), HBRUSH::default(), CS_DROPSHADOW),
        ] {
            let class = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                style,
                lpfnWndProc: Some(wndproc),
                hInstance: instance.into(),
                hCursor: cursor,
                hbrBackground: brush,
                lpszClassName: name,
                ..Default::default()
            };
            if RegisterClassExW(&class) == 0 {
                return Err("cannot register the window class".into());
            }
        }
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("FreefallApp"),
            w!("Freefall"),
            WS_OVERLAPPED,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance.into()),
            None,
        )
        .map_err(|e| e.to_string())?;

        let env = |k: &str| std::env::var(k).ok();
        let settings_path = settings::app_dir("APPDATA", env).map(|d| d.join("settings.json"));
        let local = settings::app_dir("LOCALAPPDATA", env);
        let log = AppLog::new(local.as_ref().map(|d| d.join("app.log")));
        let panel = panel::Panel::create(
            hwnd,
            w!("FreefallPanel"),
            local.as_ref().map(|d| d.join("WebView2")).as_deref(),
        );
        if let Some(e) = panel.failed() {
            log.write(&applog::stamp(), &[format!("panel: {e}; using the plain forms")]);
        }
        let first_run = settings_path.as_deref().is_some_and(|p| !p.exists());
        let (mut s, problem) = settings_path.as_deref().map(Settings::load).unwrap_or_else(|| {
            (
                Settings::default(),
                Some("APPDATA is not set: settings are not saved".into()),
            )
        });
        if s.validate().is_err() {
            // An unusable file (edited by hand): start safe, say why.
            s.mode = AppMode::DryRun;
        }
        let size = GetSystemMetrics(SM_CXSMICON).max(16) as u32;
        let taskbar_created = RegisterWindowMessageW(w!("TaskbarCreated"));
        let app = App {
            hwnd,
            tray: tray::Tray::add(hwnd, WM_TRAY, size),
            overlay: {
                let look = forms::Look::system();
                overlay::Overlay::new(look.scale, look.font)
            },
            look: forms::Look::system(),
            talk: Hotkey::parse(&s.talk_hotkey).unwrap_or(Hotkey::parse("ctrl+space").unwrap()),
            settings: s,
            settings_path,
            log,
            phase: Phase::Starting,
            recording: None,
            ask_form: None,
            settings_form: None,
            panel,
            panel_hidden_at: None,
            panel_wanted: None,
            task: None,
            task_started: Instant::now(),
            task_mode: AppMode::DryRun,
            task_typed: false,
            history: History::load(local.as_ref().map(|d| d.join("history.json"))),
            speech: speech::Speech::default(),
            autostart: autostart::enabled(),
            first_run,
            panel_popped: false,
            front: None,
            note: None,
            panel_talk: false,
            stop: Arc::new(AtomicBool::new(false)),
            shared: Arc::new(Mutex::new(Shared::default())),
            generation: 0,
            taskbar_created,
            quitting: false,
        };
        APP.with(|a| *a.borrow_mut() = Some(app));
        with_app(|app| {
            if let Some(p) = problem {
                app.log.write(&applog::stamp(), &[format!("settings: {p}")]);
            }
            if let Err(e) = app.register_hotkeys() {
                app.tray.notify("Freefall shortcut", &e, true);
            }
            app.start_brain();
            app.set_following();
        });
    }
    Ok(())
}

impl App {
    fn tip(&self) -> String {
        let talk = self.talk.display();
        match self.phase {
            Phase::Starting => "Freefall: starting the brain…".into(),
            Phase::Idle => format!("Freefall: hold {talk} to talk ({})", mode_name(self.settings.mode)),
            Phase::Recording => format!("Freefall: listening, release {talk} to send"),
            Phase::Working => "Freefall: working (Esc twice stops)".into(),
        }
    }

    fn set_phase(&mut self, phase: Phase) {
        self.phase = phase;
        self.tray.show(phase, &self.tip());
        self.push_view();
    }

    /// What the panel shows now.
    fn view(&self) -> ui::View {
        let key = |k: &str| Hotkey::parse(k).map(|h| h.display()).unwrap_or_default();
        let elapsed = match &self.task {
            Some(t) if t.running => self.task_started.elapsed().as_secs_f64(),
            _ => 0.0,
        };
        let question = lock(&self.shared).question.clone();
        ui::view(&ui::Facts {
            phase: self.phase,
            settings: &self.settings,
            talk_key: key(&self.settings.talk_hotkey),
            ask_key: key(&self.settings.ask_hotkey),
            task: self.task.as_ref(),
            elapsed,
            note: self.note.as_ref().map(|(n, e)| (n.as_str(), *e)),
            question: question.as_ref(),
            autostart: self.autostart,
            key_saved: &|env| cred::load(env).is_some(),
        })
    }

    /// Send the panel a message with the current view and `extra` fields.
    fn post_view(&mut self, extra: serde_json::Value) {
        if self.panel.failed().is_some() {
            return;
        }
        let mut msg = serde_json::json!({ "view": self.view() });
        if let (Some(m), serde_json::Value::Object(extra)) = (msg.as_object_mut(), extra) {
            m.extend(extra);
        }
        self.panel.post(&msg.to_string());
    }

    fn push_view(&mut self) {
        self.post_view(serde_json::json!({}));
    }

    /// The panel can be used (it may still be loading); false means the
    /// plain forms.
    fn panel_ready(&self) -> bool {
        self.panel.failed().is_none()
    }

    /// Open the panel on `open` ("main" or "settings"), now or as soon as
    /// its page has loaded.
    fn open_panel(&mut self, open: &'static str) {
        self.panel_hidden_at = None;
        if !self.panel.ready() || !self.panel.page_loaded() {
            self.panel_wanted = Some(open);
            return;
        }
        self.post_view(serde_json::json!({ "open": open, "focus": open == "main" }));
        self.panel.show();
    }

    /// A click on the tray icon: open the panel, or put it away.
    fn toggle_panel(&mut self) {
        if !self.panel_ready() {
            self.on_ask();
            return;
        }
        let just_hidden = self
            .panel_hidden_at
            .take()
            .is_some_and(|t| t.elapsed() < Duration::from_millis(400));
        if self.panel.visible() || just_hidden {
            self.panel.hide();
        } else {
            self.open_panel("main");
        }
    }

    /// The panel lost to another window: put it away, unless it is asking.
    fn on_panel_inactive(&mut self) {
        if self.panel.visible() && lock(&self.shared).question.is_none() {
            self.panel_hidden_at = Some(Instant::now());
            self.panel.hide();
        }
    }

    /// What WebView2 and the page queued. True when the page asked to quit.
    fn on_panel(&mut self) -> bool {
        let mut quit = false;
        for e in panel::drain() {
            let Some(json) = self.panel.on_event(e) else {
                continue;
            };
            match ui::parse(&json) {
                Ok(m) => quit |= self.on_page(m),
                Err(e) => self.log.write(&applog::stamp(), &[e]),
            }
        }
        // WebView2 failed while a click waited for it: the plain forms.
        if let Some(e) = self.panel.failed().map(str::to_string)
            && let Some(open) = self.panel_wanted.take()
        {
            self.log
                .write(&applog::stamp(), &[format!("panel: {e}; using the plain forms")]);
            if open == "settings" {
                self.open_settings();
            } else {
                self.on_ask();
            }
        }
        quit
    }

    fn on_page(&mut self, m: ui::FromPage) -> bool {
        use ui::FromPage as F;
        if self.phase == Phase::Working && !m.while_working() {
            self.push_view();
            return false;
        }
        match m {
            F::Ready => {
                self.panel.page_ready();
                self.push_view();
                if let Some(open) = self.panel_wanted.take() {
                    self.open_panel(open);
                }
            }
            F::Ask { text } => {
                let text = text.trim().to_string();
                if text.is_empty() {
                } else if self.phase == Phase::Idle {
                    self.run(Request::Text(text), None);
                } else {
                    self.say_busy();
                }
            }
            F::TalkDown => {
                self.panel_talk = true;
                self.on_talk_pressed();
            }
            F::TalkUp => self.panel_talk = false,
            F::Stop => {
                if self.phase == Phase::Working {
                    self.stop.store(true, Ordering::SeqCst);
                }
            }
            F::Live => match self.phase {
                Phase::Idle => self.run(Request::Live, None),
                _ => self.say_busy(),
            },
            F::Confirm { id, approve } => self.answer(id, approve),
            F::History => {
                let entries = &self.history.entries;
                let extra = serde_json::json!({ "open": "history", "history": entries });
                self.post_view(extra);
            }
            F::HistoryClear => {
                let error = self.history.clear().err().unwrap_or_default();
                self.post_view(serde_json::json!({ "history": [], "error": error }));
            }
            F::Replay { id } => {
                let title = self.history.find(id).filter(|e| e.typed).map(|e| e.title.clone());
                match title {
                    Some(t) if self.phase == Phase::Idle => {
                        self.post_view(serde_json::json!({ "open": "main" }));
                        self.run(Request::Text(t), Some(AppMode::DryRun));
                    }
                    Some(_) => self.say_busy(),
                    None => {}
                }
            }
            F::Mode { mode } => self.set_mode(mode),
            F::Overlay { on } => {
                if on != self.settings.show_overlay {
                    self.toggle_overlay();
                }
            }
            F::Save { form } => match self.save_form(&form) {
                Ok(()) => self.post_view(serde_json::json!({ "open": "main" })),
                Err(e) => self.post_view(serde_json::json!({ "error": e })),
            },
            F::ForgetKey { provider } => {
                if let Some(p) = PROVIDERS.get(provider)
                    && let Some(env) = p.key_env
                {
                    let status = match cred::delete(env) {
                        Ok(()) => format!("The {} key was removed. Save to restart the brain.", p.name),
                        Err(e) => e,
                    };
                    self.post_view(serde_json::json!({ "saved_key": true, "error": status }));
                }
            }
            F::OpenLog => self.open_log(),
            F::RestartBrain => match self.phase {
                Phase::Idle | Phase::Starting => self.start_brain(),
                _ => self.say_busy(),
            },
            F::Quit => return true,
            F::Hide => {
                // Putting an open question away means no.
                let open = lock(&self.shared).question.as_ref().map(|q| q.id);
                match open {
                    Some(id) => self.answer(id, false),
                    None => self.panel.hide(),
                }
            }
            F::Height { px } => self.panel.set_height(px),
        }
        false
    }

    /// The panel's Settings view was saved.
    fn save_form(&mut self, form: &ui::SettingsForm) -> Result<(), String> {
        let (s, key) = ui::apply_form(&self.settings, form)?;
        let key_changed = key.is_some();
        if let Some((env, key)) = key {
            cred::save(env, &key)?;
        }
        if let Some(path) = &self.settings_path {
            s.save(path)?;
        }
        if form.autostart != self.autostart {
            autostart::set(form.autostart)?;
            self.autostart = form.autostart;
        }
        self.adopt(s, key_changed);
        Ok(())
    }

    /// A question opened or closed. Returns it when there is no panel to
    /// show it on (a plain message box asks then).
    fn on_confirm(&mut self) -> Option<ui::Question> {
        let open = lock(&self.shared).question.clone().filter(|q| q.answer.is_none());
        self.push_view();
        match open {
            Some(q) => {
                if !self.panel.ready() || !self.panel.page_loaded() {
                    return Some(q);
                }
                // SAFETY: plain query.
                let front = unsafe { GetForegroundWindow() };
                self.front = (front != self.panel.hwnd()).then_some(front);
                // The card is on the main view, whatever the panel shows now.
                self.post_view(serde_json::json!({ "open": "main" }));
                if !self.panel.visible() {
                    self.panel_popped = true;
                    self.panel.show_quietly();
                }
                self.speech.hush();
            }
            None => self.step_aside(),
        }
        None
    }

    /// After a question: put the panel away if it came up for it (always
    /// while Drive runs, whose keys go to the window in front) and bring back
    /// the window that was in front. When that was the panel itself, Windows
    /// activates the next one as the panel goes.
    fn step_aside(&mut self) {
        let front = self.front.take();
        let popped = std::mem::take(&mut self.panel_popped);
        let driving = self.phase == Phase::Working && self.task_mode == AppMode::Drive;
        if popped || (driving && self.panel.visible()) {
            self.panel.hide();
            if let Some(front) = front {
                // SAFETY: we are in front after the user's click; hand back.
                unsafe {
                    let _ = SetForegroundWindow(front);
                }
            }
        }
    }

    /// The user answered question `id`.
    fn answer(&mut self, id: u64, approve: bool) {
        let counts = lock(&self.shared)
            .question
            .clone()
            .is_some_and(|mut q| q.take(id, approve, Instant::now()));
        if counts {
            // Out of the way first: the session goes on as soon as it reads
            // the answer.
            self.step_aside();
            if let Some(q) = &mut lock(&self.shared).question {
                q.take(id, approve, Instant::now());
            }
        }
        self.push_view();
    }

    /// Start or stop the Drop beside the pointer, as the settings say.
    fn set_following(&mut self) {
        // SAFETY: a timer on our own window.
        unsafe {
            if self.settings.companion {
                SetTimer(Some(self.hwnd), TIMER_FOLLOW, 16, None);
            } else {
                let _ = KillTimer(Some(self.hwnd), TIMER_FOLLOW);
                self.overlay.stop_following();
            }
        }
    }

    fn on_follow_timer(&mut self) {
        if self.settings.companion {
            self.overlay.follow(crate::icon::body(self.phase));
        }
    }

    fn input(&mut self, input: Input) -> Effect {
        let (phase, effect) = state::step(self.phase, input);
        if phase != self.phase {
            self.set_phase(phase);
        }
        effect
    }

    fn register_hotkeys(&mut self) -> Result<(), String> {
        let talk = Hotkey::parse(&self.settings.talk_hotkey)?;
        let ask = Hotkey::parse(&self.settings.ask_hotkey)?;
        self.talk = talk;
        let mut problems = Vec::new();
        for (id, key, what) in [(HOTKEY_TALK, talk, "talk"), (HOTKEY_ASK, ask, "ask")] {
            // SAFETY: (re)registers our own window's shortcuts.
            unsafe {
                let _ = UnregisterHotKey(Some(self.hwnd), id);
                let mods = HOT_KEY_MODIFIERS(key.modifiers()) | MOD_NOREPEAT;
                if RegisterHotKey(Some(self.hwnd), id, mods, key.vk as u32).is_err() {
                    problems.push(format!(
                        "{} ({what}) is taken by another app. Pick another one in Settings.",
                        key.display()
                    ));
                }
            }
        }
        if problems.is_empty() {
            Ok(())
        } else {
            Err(problems.join(" "))
        }
    }

    /// (Re)start the brain on a worker thread with the current settings.
    fn start_brain(&mut self) {
        self.generation += 1;
        self.set_phase(Phase::Starting);
        let generation = self.generation;
        let settings = self.settings.clone();
        let shared = self.shared.clone();
        let hwnd = self.hwnd.0 as isize;
        lock(&shared).generation = generation;
        std::thread::spawn(move || {
            let _one = BRAIN_START.lock().unwrap_or_else(|e| e.into_inner());
            if lock(&shared).generation != generation {
                return; // a newer start is waiting its turn
            }
            // The brain we started before stops first and frees its port.
            let old = {
                let mut s = lock(&shared);
                s.owner_token = None;
                s.brain.take()
            };
            drop(old);
            let (brain, result) = start_brain(&settings);
            {
                let mut s = lock(&shared);
                let (brain, token) = brain.unzip();
                s.brain = brain;
                s.owner_token = token;
                s.brain_result = Some((generation, result));
            }
            // SAFETY: posts to our own window; it may be gone at exit (ignored).
            unsafe {
                let _ = PostMessageW(
                    Some(HWND(hwnd as *mut _)),
                    WM_BRAIN,
                    WPARAM(generation as usize),
                    LPARAM(0),
                );
            }
        });
    }

    fn on_brain(&mut self, generation: u64) {
        let result = {
            let mut s = lock(&self.shared);
            match s.brain_result.take() {
                Some((g, r)) if g == generation && g == self.generation => r,
                // An older start finished after a newer one began.
                other => {
                    s.brain_result = other;
                    return;
                }
            }
        };
        let stamp = applog::stamp();
        match result {
            Ok(notes) => {
                self.note = None;
                self.log
                    .write(&stamp, &notes.iter().map(|n| format!("brain: {n}")).collect::<Vec<_>>());
                if let Some(first) = notes.first() {
                    self.tray.notify("Freefall is ready", first, false);
                }
            }
            Err(e) => {
                self.log.write(&stamp, &[format!("brain: {e}")]);
                self.note = Some((report::clip(&e, report::BODY_CHARS), true));
                self.tray
                    .notify("Freefall: no brain", &report::clip(&e, report::BODY_CHARS), true);
            }
        }
        self.input(Input::BrainReady);
        self.tray.show(self.phase, &self.tip());
        // The very first start: the one thing Freefall needs is a key.
        let ours = lock(&self.shared).brain.is_some();
        if std::mem::take(&mut self.first_run)
            && ours
            && self.panel_ready()
            && launch::missing_key(&self.settings, &cred::load_all()).is_some()
        {
            self.open_panel("welcome");
        }
    }

    fn on_talk_pressed(&mut self) {
        self.speech.hush();
        match self.input(Input::TalkPressed) {
            Effect::StartRecording => match mic::Recording::start() {
                Ok(r) => {
                    self.recording = Some((r, Instant::now()));
                    // SAFETY: a timer on our own window.
                    unsafe {
                        SetTimer(Some(self.hwnd), TIMER_TALK, 30, None);
                    }
                }
                Err(e) => {
                    self.set_phase(Phase::Idle);
                    self.tray
                        .notify("Freefall cannot hear you", &report::clip(&e, report::BODY_CHARS), true);
                }
            },
            Effect::SayBusy => self.say_busy(),
            _ => {}
        }
    }

    /// While recording: send once the talk key is up (or the time is over).
    fn on_talk_timer(&mut self) {
        let Some((_, started)) = &self.recording else {
            // SAFETY: our own timer.
            unsafe {
                let _ = KillTimer(Some(self.hwnd), TIMER_TALK);
            }
            return;
        };
        // SAFETY: plain key state query.
        let held = self.panel_talk || unsafe { GetAsyncKeyState(self.talk.vk as i32) } < 0;
        if held && started.elapsed() < MAX_TALK {
            return;
        }
        // SAFETY: our own timer.
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER_TALK);
        }
        let (recording, started) = self.recording.take().expect("checked above");
        let held_for = started.elapsed();
        if self.input(Input::TalkReleased) != Effect::SendRecording {
            return;
        }
        match recording.stop() {
            Ok(pcm) if held_for >= MIN_TALK && !pcm.is_empty() => self.run(Request::Audio(pcm), None),
            Ok(_) => {
                self.set_phase(Phase::Idle);
                self.tray.notify(
                    "Freefall",
                    &format!("Hold {} while you speak, then let go.", self.talk.display()),
                    false,
                );
            }
            Err(e) => {
                self.set_phase(Phase::Idle);
                self.tray
                    .notify("Freefall cannot hear you", &report::clip(&e, report::BODY_CHARS), true);
            }
        }
    }

    fn say_busy(&self) {
        let body = if self.phase == Phase::Starting {
            "The brain is still starting. Try again in a moment."
        } else {
            "Still working on the last request. Press Esc twice to stop it."
        };
        self.tray.notify("Freefall is busy", body, false);
    }

    fn on_ask(&mut self) {
        match self.input(Input::AskPressed) {
            Effect::ShowAskBox if self.panel_ready() => self.open_panel("main"),
            Effect::ShowAskBox => {
                if self.ask_form.is_none() {
                    let hint = format!(
                        "What should Freefall do? Mode: {}. Esc twice stops it.",
                        mode_name(self.settings.mode)
                    );
                    self.ask_form = Some(forms::ask(&self.look, w!("FreefallForm"), &hint));
                }
                if let Some(f) = self.ask_form {
                    forms::show(f, forms::ID_ASK_TEXT);
                }
            }
            Effect::SayBusy => self.say_busy(),
            _ => {}
        }
    }

    /// Start one request on a worker thread, in `mode` when given.
    fn run(&mut self, request: Request, mode: Option<AppMode>) {
        self.speech.hush();
        self.hide_mark();
        self.hide_ink();
        let mut settings = self.settings.clone();
        settings.mode = mode.unwrap_or(settings.mode);
        self.task_mode = settings.mode;
        self.task_typed = matches!(request, Request::Text(_));
        self.set_phase(Phase::Working);
        // Drive types into the window in front: that must not be the panel.
        if settings.mode == AppMode::Drive {
            self.panel.hide();
        }
        let what = match &request {
            Request::Text(t) => format!("request: {t}"),
            Request::Audio(a) => format!("request: push to talk, {:.1} s", a.len() as f64 / 48_000.0),
            Request::Live => "request: Live".to_string(),
        };
        self.log.write(&applog::stamp(), &[what]);
        self.task = Some(ui::Task::start(&match &request {
            Request::Text(t) => t.clone(),
            Request::Audio(_) => "Voice request".to_string(),
            Request::Live => "Live".to_string(),
        }));
        if let Some(t) = &mut self.task {
            t.live = request == Request::Live;
        }
        self.task_started = Instant::now();
        self.note = None;
        self.stop.store(false, Ordering::SeqCst);
        let stop = self.stop.clone();
        self.push_view();
        let post = Post {
            hwnd: self.hwnd.0 as isize,
            shared: self.shared.clone(),
        };
        std::thread::spawn(move || {
            // Made on this thread: the observers run here, inside the session.
            // Each step goes on the panel's card; with the overlay on, the
            // companion is at the spot before the input goes out.
            let lead = settings.show_overlay;
            let (marks, shows, says) = (post.clone(), post.clone(), post.clone());
            let owner_token = lock(&post.shared).owner_token.clone();
            let live = match &request {
                Request::Live => match open_live(&settings, &post) {
                    Ok(l) => Some(Box::new(l) as Box<dyn LiveIo>),
                    Err(e) => {
                        post.with(WM_DONE, |s| s.task_result = Some((Vec::new(), Err(e))));
                        return;
                    }
                },
                _ => None,
            };
            let ui = task::Ui {
                on_action: Box::new(move |mark: &ActionMark| {
                    marks.with(WM_MARK, |s| s.mark = Some(mark.clone()));
                    if lead {
                        std::thread::sleep(crate::overlay::lead_time(mark.planned_only));
                    }
                }),
                on_show: Box::new(move |shown: &Shown| {
                    shows.with(WM_SHOWN, |s| s.shown.push(shown.clone()));
                    if matches!(shown, Shown::Point { .. }) {
                        std::thread::sleep(crate::overlay::lead_time(true));
                    }
                }),
                on_say: Box::new(move |text: &str| {
                    says.with(WM_SAID, |s| s.said.push(Said::Reply(text.to_string())));
                }),
                confirm: Box::new(AskUser(post.clone())),
                live,
                stop,
                owner_token,
            };
            let result = task::run(&settings, request, ui);
            post.with(WM_DONE, |s| {
                s.question = None;
                s.task_result = Some(result);
            });
        });
    }

    fn on_mark(&mut self) {
        let Some(mark) = lock(&self.shared).mark.take() else {
            return;
        };
        if self.phase != Phase::Working {
            return; // a late mark from a request that already ended
        }
        let at = self.task_started.elapsed().as_secs_f64();
        if let Some(t) = &mut self.task {
            t.act(&mark.verb, mark.planned_only, at);
        }
        self.push_view();
        if !self.settings.show_overlay {
            return;
        }
        let flies = self.overlay.show(&mark);
        // SAFETY: timers on our own window; setting one again restarts it.
        unsafe {
            if flies {
                SetTimer(Some(self.hwnd), TIMER_FLY, 15, None);
            }
            SetTimer(
                Some(self.hwnd),
                TIMER_MARK,
                crate::overlay::SHOW_FOR.as_millis() as u32,
                None,
            );
        }
    }

    /// What the running request said.
    fn on_said(&mut self) {
        let said = std::mem::take(&mut lock(&self.shared).said);
        if self.phase != Phase::Working {
            return;
        }
        for s in said {
            let Some(t) = &mut self.task else { break };
            match s {
                Said::Reply(text) => {
                    t.say(&text);
                    // Not in Live: the open microphone would hear it.
                    if self.settings.speak
                        && !t.live
                        && let Err(e) = self.speech.say(&text)
                    {
                        self.log.write(&applog::stamp(), &[e]);
                    }
                }
                Said::Heard(text) => t.heard = text,
                Said::Agent(text) => t.answer = text,
                Said::LiveOn => t.heard = "Listening. Just talk.".into(),
            }
        }
        self.push_view();
    }

    /// What Guide draws. On whatever the marker switch says: showing you
    /// where to click is all it does.
    fn on_shown(&mut self) {
        let shown = std::mem::take(&mut lock(&self.shared).shown);
        if self.phase != Phase::Working {
            return;
        }
        for s in &shown {
            if self.overlay.show_ink(s) {
                // SAFETY: a timer on our own window.
                unsafe {
                    SetTimer(Some(self.hwnd), TIMER_FLY, 15, None);
                }
            }
        }
        self.keep_ink();
    }

    /// Guide's drawings stay for a while from now.
    fn keep_ink(&self) {
        // SAFETY: timers on our own window; setting one again restarts it.
        unsafe {
            for timer in [TIMER_MARK, TIMER_INK] {
                SetTimer(Some(self.hwnd), timer, ink::SHOW_FOR.as_millis() as u32, None);
            }
        }
    }

    fn hide_ink(&mut self) {
        self.overlay.clear_ink();
        // SAFETY: our own timer.
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER_INK);
        }
    }

    fn hide_mark(&mut self) {
        self.overlay.hide();
        // SAFETY: our own timers.
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER_MARK);
            let _ = KillTimer(Some(self.hwnd), TIMER_FLY);
        }
    }

    fn on_fly_timer(&mut self) {
        if !self.overlay.tick() {
            // SAFETY: our own timer.
            unsafe {
                let _ = KillTimer(Some(self.hwnd), TIMER_FLY);
            }
        }
    }

    fn toggle_overlay(&mut self) {
        if self.phase == Phase::Working {
            self.say_busy();
            return;
        }
        let mut s = self.settings.clone();
        s.show_overlay = !s.show_overlay;
        if let Some(path) = &self.settings_path {
            let _ = s.save(path);
        }
        self.settings = s;
        if !self.settings.show_overlay {
            self.hide_mark();
        }
        self.push_view();
    }

    fn on_done(&mut self) {
        self.on_said();
        let Some((lines, outcome)) = lock(&self.shared).task_result.take() else {
            return;
        };
        self.step_aside();
        let mut logged = lines.clone();
        if let Err(e) = &outcome {
            logged.push(format!("error: {e}"));
        }
        self.log.write(&applog::stamp(), &logged);
        let mut n = report::notice(&lines, &outcome);
        if self.task.as_ref().is_some_and(|t| t.live) && outcome.is_ok() {
            n.title = "Live ended".into();
            n.body = "The microphone is off.".into();
        }
        let at = self.task_started.elapsed().as_secs_f64();
        if let Some(t) = &mut self.task {
            t.finish(!n.error, &n.body, at);
            let when = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_secs());
            if self.settings.keep_history
                && !t.live
                && let Err(e) = self.history.add(t, self.task_mode, self.task_typed, when)
            {
                self.log.write(&applog::stamp(), &[e]);
            }
        }
        // The open panel shows the result; otherwise a notification does.
        if !self.panel.visible() {
            self.tray.notify(&n.title, &n.body, n.error);
        }
        if self.task_mode == AppMode::Guide {
            // What it points at is the answer: leave it up for a while.
            self.keep_ink();
            self.input(Input::Finished);
            return;
        }
        // The companion says how it ended, where it last was, then goes.
        // SAFETY: timers on our own window.
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER_FLY);
            if self.overlay.finish(!n.error) {
                SetTimer(
                    Some(self.hwnd),
                    TIMER_MARK,
                    crate::overlay::SHOW_FOR.as_millis() as u32,
                    None,
                );
            }
        }
        self.input(Input::Finished);
    }

    fn close_form(&mut self, form: HWND) {
        if self.ask_form == Some(form) {
            self.ask_form = None;
        }
        if self.settings_form == Some(form) {
            self.settings_form = None;
        }
        // SAFETY: destroys our own form.
        unsafe {
            let _ = DestroyWindow(form);
        }
    }

    fn on_ask_ok(&mut self, form: HWND) {
        let text = forms::text(forms::item(form, forms::ID_ASK_TEXT)).trim().to_string();
        if text.is_empty() {
            return;
        }
        self.close_form(form);
        if self.phase == Phase::Idle {
            self.run(Request::Text(text), None);
        } else {
            self.say_busy();
        }
    }

    fn open_settings(&mut self) {
        if self.panel_ready() {
            self.open_panel("settings");
            return;
        }
        if self.settings_form.is_none() {
            let form = forms::settings(&self.look, w!("FreefallForm"), &self.settings);
            self.settings_form = Some(form);
            self.update_key_note(form);
        }
        if let Some(f) = self.settings_form {
            forms::show(f, forms::ID_MODEL);
        }
    }

    fn update_key_note(&self, form: HWND) {
        let p = PROVIDERS[forms::selected_provider(form)];
        let note = match p.key_env {
            None => "No key needed: the model runs on this computer.".to_string(),
            Some(env) if cred::load(env).is_some() => {
                "Saved in Windows Credential Manager. Leave empty to keep it.".to_string()
            }
            Some(_) => format!("No {} key saved yet: paste it here.", p.name),
        };
        forms::set_text(forms::item(form, forms::ID_KEY_NOTE), &note);
    }

    fn on_provider_changed(&self, form: HWND) {
        let p = PROVIDERS[forms::selected_provider(form)];
        let model = forms::item(form, forms::ID_MODEL);
        if crate::providers::vendor(&forms::text(model)) != p.vendor {
            forms::set_text(model, p.example);
        }
        self.update_key_note(form);
    }

    fn on_forget_key(&self, form: HWND) {
        if self.phase == Phase::Working {
            self.say_busy();
            return;
        }
        let p = PROVIDERS[forms::selected_provider(form)];
        if let Some(env) = p.key_env {
            let status = match cred::delete(env) {
                Ok(()) => format!("The {} key was removed. Save to restart the brain.", p.name),
                Err(e) => e,
            };
            forms::set_text(forms::item(form, forms::ID_STATUS), &status);
        }
        self.update_key_note(form);
    }

    fn on_settings_ok(&mut self, form: HWND) {
        if self.phase == Phase::Working {
            self.say_busy();
            return;
        }
        let field = |id| forms::text(forms::item(form, id)).trim().to_string();
        let mut s = self.settings.clone();
        s.provider = field(forms::ID_MODEL);
        s.private_app = field(forms::ID_PRIVATE);
        s.stt_language = field(forms::ID_LANGUAGE);
        s.talk_hotkey = field(forms::ID_TALK);
        s.ask_hotkey = field(forms::ID_ASK_KEY);
        if s.mode == AppMode::Background && s.private().is_none() {
            s.mode = AppMode::DryRun; // background needs the app it acts in
        }
        let status = forms::item(form, forms::ID_STATUS);
        if let Err(e) = s.validate() {
            forms::set_text(status, &e);
            return;
        }
        let key = forms::text(forms::item(form, forms::ID_KEY)).trim().to_string();
        let mut key_changed = false;
        if !key.is_empty()
            && let Some(env) = PROVIDERS[forms::selected_provider(form)].key_env
        {
            if let Err(e) = cred::save(env, &key) {
                forms::set_text(status, &e);
                return;
            }
            key_changed = true;
        }
        if let Some(path) = &self.settings_path
            && let Err(e) = s.save(path)
        {
            forms::set_text(status, &e);
            return;
        }
        self.close_form(form);
        self.adopt(s, key_changed);
    }

    /// Use saved settings: new shortcuts now, a new brain when it changed.
    fn adopt(&mut self, s: Settings, key_changed: bool) {
        let brain_changed = (&s.provider, &s.decider, &s.stt, &s.stt_language, &s.brain_url)
            != (
                &self.settings.provider,
                &self.settings.decider,
                &self.settings.stt,
                &self.settings.stt_language,
                &self.settings.brain_url,
            );
        self.settings = s;
        if let Err(e) = self.register_hotkeys() {
            self.tray.notify("Freefall shortcut", &e, true);
        }
        // A forgotten key also needs a fresh brain; restarting is cheap.
        if brain_changed || key_changed || self.phase == Phase::Idle {
            if self.phase == Phase::Idle || self.phase == Phase::Starting {
                self.start_brain();
            } else {
                self.tray
                    .notify("Freefall", "The new settings apply after the current request.", false);
            }
        }
        self.set_following();
        if !self.settings.speak {
            self.speech.hush();
        }
        self.tray.show(self.phase, &self.tip());
        self.push_view();
    }

    fn set_mode(&mut self, mode: AppMode) {
        // Not while the agent may be the one clicking.
        if self.phase == Phase::Working {
            self.say_busy();
            return;
        }
        let mut s = self.settings.clone();
        s.mode = mode;
        if let Err(e) = s.validate() {
            self.tray.notify("Freefall", &e, true);
            return;
        }
        if let Some(path) = &self.settings_path {
            let _ = s.save(path);
        }
        self.settings = s;
        self.tray.show(self.phase, &self.tip());
        self.push_view();
    }

    fn open_log(&self) {
        let Some(path) = self.log.path() else { return };
        if !path.exists() {
            self.log.write(&applog::stamp(), &["log started".to_string()]);
        }
        let p = wide(&path.to_string_lossy());
        // SAFETY: opens the log file with the user's text editor.
        unsafe {
            ShellExecuteW(None, w!("open"), PCWSTR(p.as_ptr()), None, None, SW_SHOWNORMAL);
        }
    }
}

fn mode_name(mode: AppMode) -> &'static str {
    match mode {
        AppMode::DryRun => "dry run",
        AppMode::Guide => "guide",
        AppMode::Background => "background",
        AppMode::Drive => "drive",
    }
}

/// On the worker thread of a Live request: the microphone, and the speaker
/// when spoken replies are on.
fn open_live(s: &Settings, post: &Post) -> Result<LiveSession, String> {
    Ok(LiveSession {
        post: post.clone(),
        mic: mic::Recording::start()?,
        speaker: s.speak.then(speaker::Speaker::open).transpose()?,
        provider: s.live_provider.clone(),
    })
}

/// A brain this app started, and the token that proves it.
type OwnBrain = (StartedBrain, String);

/// On the brain's worker thread: start the bundled brain, or use one that
/// already listens. Ok carries notes for the user.
fn start_brain(s: &Settings) -> (Option<OwnBrain>, Result<Vec<String>, String>) {
    let addr = match freefall_client_core::transport::loopback_addr(&s.brain_url) {
        Ok(a) => a,
        Err(e) => return (None, Err(e)),
    };
    // A brain we just stopped may hold the port for a moment.
    let free_by = Instant::now() + Duration::from_secs(5);
    while brain::listening(addr) && Instant::now() < free_by {
        std::thread::sleep(Duration::from_millis(200));
    }
    if brain::listening(addr) {
        return (
            None,
            Ok(vec![format!(
                "A brain already runs at {addr}. Freefall uses it with its own model and keys; \
                 the model and keys in Settings apply to a brain Freefall starts itself."
            )]),
        );
    }
    let exe = std::env::current_exe().unwrap_or_default();
    let Some(python) = brain::bundled_python(&exe) else {
        return (
            None,
            Err(format!(
                "No bundled brain next to freefall-app.exe. Start one at {addr} (freefall-brain.cmd, or \
                 freefall serve in a Python install), then choose Restart brain."
            )),
        );
    };
    let saved = cred::load_all();
    let token = match owner::random_hex() {
        Ok(t) => t,
        Err(e) => return (None, Err(e)),
    };
    let cmd = launch::command(&python, addr, s, &saved, &token);
    match StartedBrain::start(cmd, addr, brain::START_WAIT) {
        Ok(b) => {
            let mut notes = b.notes();
            notes.extend(launch::missing_key(s, &saved));
            if notes.is_empty() {
                notes.push("Ready. Hold the talk shortcut and speak, or click the icon to type.".into());
            }
            (Some((b, token)), Ok(notes))
        }
        Err(e) => (None, Err(e)),
    }
}

/// The tray's right-click menu. Built and shown without holding the app,
/// since the menu runs its own message loop.
fn show_menu(hwnd: HWND, x: i32, y: i32) {
    let Some((mode, background_ok, drive_ok, ask_key, show_overlay, live)) = with_app(|a| {
        (
            a.settings.mode,
            a.settings.private().is_some(),
            a.settings.allow_drive,
            Hotkey::parse(&a.settings.ask_hotkey)
                .map(|h| h.display())
                .unwrap_or_default(),
            a.settings.show_overlay,
            a.task.as_ref().is_some_and(|t| t.live && t.running),
        )
    }) else {
        return;
    };
    // SAFETY: a popup menu of our own, destroyed before returning.
    let chosen = unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        let add = |flags: MENU_ITEM_FLAGS, id: usize, text: &str| {
            let t = wide(text);
            let _ = AppendMenuW(menu, flags, id, PCWSTR(t.as_ptr()));
        };
        add(MF_STRING | MF_DEFAULT, MENU_ASK, &format!("Ask Freefall…\t{ask_key}"));
        add(MF_STRING, MENU_LIVE, if live { "Stop Live" } else { "Start Live" });
        add(MF_SEPARATOR, 0, "");
        for (i, m) in AppMode::ALL.iter().enumerate() {
            let mut flags = MF_STRING;
            if *m == mode {
                flags |= MF_CHECKED;
            }
            if (*m == AppMode::Background && !background_ok) || (*m == AppMode::Drive && !drive_ok) {
                flags |= MF_GRAYED;
            }
            add(flags, MENU_MODE + i, m.label());
        }
        add(MF_SEPARATOR, 0, "");
        let check = if show_overlay { MF_CHECKED } else { MF_UNCHECKED };
        add(MF_STRING | check, MENU_OVERLAY, "Show where Freefall acts");
        add(MF_STRING, MENU_SETTINGS, "Settings…");
        add(MF_STRING, MENU_LOG, "Open log");
        add(MF_STRING, MENU_RESTART, "Restart brain");
        add(MF_SEPARATOR, 0, "");
        add(MF_STRING, MENU_QUIT, "Quit Freefall");
        let _ = SetForegroundWindow(hwnd);
        let id = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN | TPM_RIGHTALIGN,
            x,
            y,
            None,
            hwnd,
            None,
        );
        let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(menu);
        id.0 as usize
    };
    match chosen {
        MENU_ASK => {
            with_app(|a| a.on_ask());
        }
        MENU_LIVE => {
            with_app(|a| match a.phase {
                Phase::Idle => a.run(Request::Live, None),
                Phase::Working if live => a.stop.store(true, Ordering::SeqCst),
                _ => a.say_busy(),
            });
        }
        MENU_OVERLAY => {
            with_app(|a| a.toggle_overlay());
        }
        MENU_SETTINGS => {
            with_app(|a| a.open_settings());
        }
        MENU_LOG => {
            with_app(|a| a.open_log());
        }
        MENU_RESTART => {
            with_app(|a| match a.phase {
                Phase::Idle | Phase::Starting => a.start_brain(),
                _ => a.say_busy(),
            });
        }
        MENU_QUIT => quit(hwnd),
        id if (MENU_MODE..MENU_MODE + AppMode::ALL.len()).contains(&id) => {
            with_app(|a| a.set_mode(AppMode::ALL[id - MENU_MODE]));
        }
        _ => {}
    }
}

const NIN_SELECT: u32 = WM_USER;
const NIN_KEYSELECT: u32 = WM_USER + 1;

fn loword(v: usize) -> u32 {
    (v & 0xFFFF) as u32
}

fn signed_word(v: usize) -> i32 {
    (v & 0xFFFF) as u16 as i16 as i32
}

/// Our own messages, when the app was busy, come back later instead of
/// being lost.
fn retry(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) {
    // SAFETY: re-posts to our own window.
    unsafe {
        let _ = PostMessageW(Some(hwnd), msg, wparam, lparam);
    }
}

extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let handled: Option<()> = match msg {
        WM_HOTKEY => {
            let r = match wparam.0 as i32 {
                HOTKEY_TALK => with_app(|a| a.on_talk_pressed()),
                HOTKEY_ASK => with_app(|a| a.on_ask()),
                _ => Some(()),
            };
            if r.is_none() {
                retry(hwnd, msg, wparam, lparam);
            }
            Some(())
        }
        WM_TIMER if wparam.0 == TIMER_FOLLOW => {
            with_app(|a| a.on_follow_timer());
            Some(())
        }
        WM_TIMER if wparam.0 == TIMER_INK => {
            with_app(|a| a.hide_ink());
            Some(())
        }
        WM_SAID | WM_SHOWN => {
            let r = with_app(|a| if msg == WM_SAID { a.on_said() } else { a.on_shown() });
            if r.is_none() {
                retry(hwnd, msg, wparam, lparam);
            }
            Some(())
        }
        WM_CONFIRM => {
            match with_app(|a| a.on_confirm()) {
                None => retry(hwnd, msg, wparam, lparam),
                // No panel: a plain message box, outside the app borrow.
                Some(Some(q)) => {
                    let yes = ask_box(&q.summary);
                    with_app(|a| a.answer(q.id, yes));
                }
                Some(None) => close_ask_box(),
            }
            Some(())
        }
        WM_TIMER if wparam.0 == TIMER_FLY => {
            with_app(|a| a.on_fly_timer());
            Some(())
        }
        WM_TIMER if wparam.0 == TIMER_MARK => {
            with_app(|a| a.hide_mark());
            Some(())
        }
        WM_MARK => {
            if with_app(|a| a.on_mark()).is_none() {
                retry(hwnd, msg, wparam, lparam);
            }
            Some(())
        }
        WM_TIMER if wparam.0 == TIMER_QUIT => {
            quit(hwnd);
            Some(())
        }
        WM_TIMER if wparam.0 == TIMER_TALK => {
            with_app(|a| a.on_talk_timer());
            Some(())
        }
        WM_BRAIN => {
            if with_app(|a| a.on_brain(wparam.0 as u64)).is_none() {
                retry(hwnd, msg, wparam, lparam);
            }
            Some(())
        }
        panel::WM_PANEL => {
            match with_app(|a| a.on_panel()) {
                None => retry(hwnd, msg, wparam, lparam),
                Some(true) => quit(hwnd),
                Some(false) => {}
            }
            Some(())
        }
        WM_ACTIVATE if loword(wparam.0) == WA_INACTIVE => {
            with_app(|a| {
                if a.panel.hwnd() == hwnd {
                    a.on_panel_inactive();
                }
            });
            None
        }
        WM_DONE => {
            match with_app(|a| {
                a.on_done();
                a.quitting
            }) {
                None => retry(hwnd, msg, wparam, lparam),
                Some(true) => quit(hwnd),
                Some(false) => {}
            }
            Some(())
        }
        WM_TRAY => {
            match loword(lparam.0 as usize) {
                WM_CONTEXTMENU => show_menu(hwnd, signed_word(wparam.0), signed_word(wparam.0 >> 16)),
                // NIN_SELECT (left click) and NIN_KEYSELECT (Enter on the icon).
                NIN_SELECT | NIN_KEYSELECT => {
                    with_app(|a| a.toggle_panel());
                }
                _ => {}
            }
            Some(())
        }
        WM_COMMAND => {
            let id = loword(wparam.0) as i32;
            let notify = (wparam.0 >> 16) as u32 & 0xFFFF;
            with_app(|a| {
                if a.ask_form == Some(hwnd) {
                    match id {
                        forms::ID_OK => a.on_ask_ok(hwnd),
                        forms::ID_CANCEL => a.close_form(hwnd),
                        _ => {}
                    }
                } else if a.settings_form == Some(hwnd) {
                    match id {
                        forms::ID_OK => a.on_settings_ok(hwnd),
                        forms::ID_CANCEL => a.close_form(hwnd),
                        forms::ID_FORGET_KEY => a.on_forget_key(hwnd),
                        forms::ID_PROVIDER if notify == CBN_SELCHANGE => a.on_provider_changed(hwnd),
                        _ => {}
                    }
                }
            })
        }
        WM_CLOSE => with_app(|a| {
            if a.hwnd != hwnd {
                a.close_form(hwnd);
            }
        }),
        WM_DESTROY => {
            let main = with_app(|a| a.hwnd == hwnd);
            if main == Some(true) {
                // SAFETY: ends the message loop.
                unsafe { PostQuitMessage(0) };
            }
            None
        }
        m if m != 0 && with_app(|a| a.taskbar_created == m) == Some(true) => {
            with_app(|a| a.tray.readd(WM_TRAY, a.phase));
            Some(())
        }
        _ => None,
    };
    match handled {
        Some(()) => LRESULT(0),
        // SAFETY: default handling for everything else.
        None => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}
