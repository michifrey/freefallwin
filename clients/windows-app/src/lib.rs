//! Freefall for Windows, the desktop app.
//!
//! A tray app around the Windows client (`freefall-windows`): it starts the
//! bundled brain with the model and keys you picked, and turns a held
//! shortcut (push to talk) or a typed request into one run of the shared
//! session, with the same safety rules, modes and Esc-twice stop as the
//! command line client.
//!
//! Everything that decides something is OS-neutral and tested on any OS:
//! settings, shortcuts, providers and keys, the brain command, the state
//! machine, the notification text, the icon and the on-screen marker. The `win` module only calls
//! the Windows APIs (tray, windows, microphone, Credential Manager).

pub mod applog;
pub mod drop;
pub mod history;
pub mod hotkey;
pub mod icon;
pub mod ink;
pub mod launch;
pub mod openable;
pub mod overlay;
pub mod panel;
pub mod providers;
pub mod report;
pub mod settings;
pub mod state;

#[cfg(windows)]
pub mod win;

/// The binary's entry point.
pub fn main() -> i32 {
    #[cfg(windows)]
    {
        win::run()
    }
    #[cfg(not(windows))]
    {
        eprintln!("freefall-app is the Windows desktop app; on this OS use freefall-windows --fake or the brain.");
        2
    }
}
