//! One request, on a worker thread: the real Windows backends and the
//! Esc-twice monitor, through the same runner as `freefall-windows`.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use freefall_client_core::protocol::Mode;
use freefall_client_core::runner::{self, FAKE_TARGET, LiveIo, RunHooks};
use freefall_client_core::session::{ActionObserver, Confirmer, SayObserver};
use freefall_client_core::show::ShowObserver;
use freefall_windows::win;

use crate::settings::{Request, Settings};

/// How the run talks to the app. Made on the worker thread.
pub struct Ui {
    /// Hears where each action lands (the companion).
    pub on_action: ActionObserver,
    pub on_show: ShowObserver,
    pub on_say: SayObserver,
    pub confirm: Box<dyn Confirmer>,
    /// The microphone and speaker, for a Live request.
    pub live: Option<Box<dyn LiveIo>>,
    /// Setting this stops the run as Esc twice does.
    pub stop: Arc<AtomicBool>,
    /// The token of the brain the app started.
    pub owner_token: Option<String>,
}

/// Run `request` to the end. Returns every line the run printed and how it
/// ended.
pub fn run(settings: &Settings, request: Request, ui: Ui) -> (Vec<String>, Result<(), String>) {
    let mut lines = Vec::new();
    let result = run_inner(settings, request, ui, &mut lines);
    (lines, result)
}

fn run_inner(settings: &Settings, request: Request, ui: Ui, lines: &mut Vec<String>) -> Result<(), String> {
    let args = settings.args(request);
    if args.mode == Mode::Drive {
        settings.validate()?; // Drive only while the user allows it
        if ui.owner_token.is_none() {
            return Err(
                "Drive works only with the brain Freefall starts itself. Stop the other brain, then \
                 choose Restart brain."
                    .into(),
            );
        }
    }
    // COM for this thread (UI Automation); DPI awareness is already set.
    win::init()?;
    let target = args.private.as_deref().map(win::find_target).transpose()?;
    let backends = win::backends(target, args.mode == Mode::Background)?;
    let monitor = win::monitor::Monitor::start()?;
    let stop = ui.stop;
    let hooks = RunHooks {
        target: target.unwrap_or(FAKE_TARGET),
        user_events: Box::new(move || {
            let mut events = monitor.drain();
            if stop.swap(false, Ordering::SeqCst) {
                events.extend(crate::panel::stop_events());
            }
            events
        }),
        on_action: Some(ui.on_action),
        on_show: Some(ui.on_show),
        on_say: Some(ui.on_say),
        confirm: Some(ui.confirm),
        open: Some(Box::new(super::opener::open)),
        drive_consent: settings.allow_drive,
        owner_token: ui.owner_token,
        live: ui.live,
    };
    lines.push(freefall_windows::disclosure(&args));
    runner::run_with_output(freefall_windows::CLIENT_NAME, &args, backends, hooks, |l| lines.push(l))
        .map_err(freefall_windows::explain)
}
