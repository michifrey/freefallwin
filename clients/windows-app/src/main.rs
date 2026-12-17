// A tray app: no console window on Windows.
#![cfg_attr(windows, windows_subsystem = "windows")]

fn main() {
    std::process::exit(freefall_windows_app::main());
}
