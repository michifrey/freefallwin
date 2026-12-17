//! One request, on a worker thread: the real Windows backends and the
//! Esc-twice monitor, through the same runner as `freefall-windows`.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use freefall_client_core::runner::{self, FAKE_TARGET, RunHooks};
use freefall_client_core::session::ActionObserver;
use freefall_windows::win;

use crate::settings::{Request, Settings};

/// Run `request` to the end. Returns every line the run printed and how it
/// ended. `on_action` hears where each action lands (the companion).
/// Setting `stop` stops the run as Esc twice does.
pub fn run(
    settings: &Settings,
    request: Request,
    on_action: Option<ActionObserver>,
    stop: Arc<AtomicBool>,
) -> (Vec<String>, Result<(), String>) {
    let mut lines = Vec::new();
    let result = run_inner(settings, request, on_action, stop, &mut lines);
    (lines, result)
}

fn run_inner(
    settings: &Settings,
    request: Request,
    on_action: Option<ActionObserver>,
    stop: Arc<AtomicBool>,
    lines: &mut Vec<String>,
) -> Result<(), String> {
    let args = settings.args(request);
    // COM for this thread (UI Automation); DPI awareness is already set.
    win::init()?;
    let target = args.private.as_deref().map(win::find_target).transpose()?;
    let background = args.mode == freefall_client_core::protocol::Mode::Background;
    let backends = win::backends(target, background)?;
    let monitor = win::monitor::Monitor::start()?;
    let hooks = RunHooks {
        target: target.unwrap_or(FAKE_TARGET),
        user_events: Box::new(move || {
            let mut events = monitor.drain();
            if stop.swap(false, Ordering::SeqCst) {
                events.extend(crate::panel::stop_events());
            }
            events
        }),
        on_action,
    };
    lines.push(freefall_windows::disclosure(&args));
    runner::run_with_output(freefall_windows::CLIENT_NAME, &args, backends, hooks, |l| lines.push(l))
        .map_err(freefall_windows::explain)
}
