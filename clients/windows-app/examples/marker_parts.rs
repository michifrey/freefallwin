//! Writes the on-screen marker's pixels to files, for the README's
//! screenshots (`scripts/screenshots.ps1`).
//!
//! The real marker windows are left out of every screen capture on purpose,
//! so the model never sees them. This draws the same parts with the app's
//! own code and leaves them for the script to lay over a capture.
//!
//! `marker_parts <out-dir> <x> <y> [<to-x> <to-y>] [--act]` writes
//! (`--guide <w> <h>`: Guide pointing at a spot, with a box of that size around it)
//! `part-N.bgra` (premultiplied BGRA, top row first) and `parts.txt`, one
//! line per part: `x y width height file`.

#[cfg(windows)]
fn main() {
    use freefall_client_core::session::ActionMark;
    use freefall_client_core::show::Shown;
    use freefall_windows_app::win::{forms::Look, overlay::Overlay};
    use std::path::PathBuf;

    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let guide = args.iter().position(|a| a == "--guide").map(|i| {
        let size = args.split_off(i);
        let n = |k: usize| size.get(k).and_then(|v| v.parse::<f64>().ok()).unwrap_or(100.0);
        (n(1), n(2))
    });
    let act = args.iter().any(|a| a == "--act");
    let rest: Vec<&String> = args.iter().filter(|a| *a != "--act").collect();
    let num = |i: usize| rest.get(i).and_then(|v| v.parse::<f64>().ok());
    let (Some(dir), Some(x), Some(y)) = (rest.first(), num(1), num(2)) else {
        eprintln!("usage: marker_parts <out-dir> <x> <y> [<to-x> <to-y>] [--act]");
        std::process::exit(2);
    };
    let to = num(3).zip(num(4));
    let mark = ActionMark {
        x,
        y,
        to,
        verb: if to.is_some() { "drag" } else { "click" }.into(),
        planned_only: !act,
    };
    // SAFETY: process-wide DPI setting before any window or font exists.
    unsafe {
        let _ = windows::Win32::UI::HiDpi::SetProcessDpiAwarenessContext(
            windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
        );
    }
    let look = Look::system();
    let overlay = Overlay::new(look.scale, look.font);
    let dir = PathBuf::from(dir.as_str());
    std::fs::create_dir_all(&dir).expect("out dir");
    let mut index = String::new();
    let parts = match guide {
        Some((w, h)) => overlay.guide_parts(
            &Shown::Highlight {
                x: x - w / 2.0,
                y: y - h / 2.0,
                w,
                h,
            },
            (x, y),
            "Press this to add it",
        ),
        None => overlay.parts(&mark),
    };
    for (i, p) in parts.into_iter().enumerate() {
        let file = format!("part-{i}.bgra");
        std::fs::write(dir.join(&file), &p.pixels).expect("write part");
        index.push_str(&format!("{} {} {} {} {file}\n", p.at.0, p.at.1, p.size.0, p.size.1));
    }
    std::fs::write(dir.join("parts.txt"), index).expect("write index");
}

#[cfg(not(windows))]
fn main() {
    eprintln!("marker_parts draws with the Windows app's own code: run it on Windows.");
    std::process::exit(2);
}
