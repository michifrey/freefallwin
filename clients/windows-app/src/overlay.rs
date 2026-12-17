//! The on-screen marker: a ring where Freefall is about to act, a smaller
//! ring where a drag ends, and a short label. Drawn in code; the `win`
//! module puts it in click-through windows that screen capture leaves out.

use std::time::Duration;

use freefall_client_core::session::ActionMark;

/// How long a marker stays on screen.
pub const SHOW_FOR: Duration = Duration::from_millis(1400);
/// How long the session waits after telling the overlay, so the marker is on
/// screen before the input goes out (and, in dry run, so you can follow it).
pub fn lead_time(planned_only: bool) -> Duration {
    if planned_only {
        Duration::from_millis(450)
    } else {
        Duration::from_millis(180)
    }
}

/// Ring diameter at 96 dpi.
pub const RING: u32 = 44;
/// The smaller ring where a drag ends.
pub const END_RING: u32 = 26;

/// Blue for "would act" (dry run), amber for "acts now".
pub fn color(planned_only: bool) -> [u8; 3] {
    if planned_only {
        [0x1F, 0x6F, 0xEB]
    } else {
        [0xF5, 0x8A, 0x07]
    }
}

/// The label under the ring: `click` or `would click`.
pub fn label(mark: &ActionMark) -> String {
    let verb = if mark.verb.is_empty() {
        "act"
    } else {
        mark.verb.as_str()
    };
    if mark.planned_only {
        format!("would {verb}")
    } else {
        verb.to_string()
    }
}

/// Top-left of a `size`-pixel square centred on (x, y), in whole pixels.
pub fn centred(x: f64, y: f64, size: u32) -> (i32, i32) {
    let half = size as f64 / 2.0;
    ((x - half).round() as i32, (y - half).round() as i32)
}

/// A ring with a dot in the middle, `size`×`size`, top row first, BGRA
/// premultiplied (what UpdateLayeredWindow takes). Everything else is clear.
pub fn ring_pixels(size: u32, rgb: [u8; 3]) -> Vec<u8> {
    let s = size as f32;
    let c = (s - 1.0) / 2.0;
    let outer = s / 2.0 - 1.0;
    let width = (s / 11.0).max(2.0);
    let dot = (s / 14.0).max(1.5);
    let mut out = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            let d = ((x as f32 - c).powi(2) + (y as f32 - c).powi(2)).sqrt();
            // Anti-aliased band between outer - width and outer, plus the dot.
            let band = (outer - d + 0.5).clamp(0.0, 1.0) * (d - (outer - width) + 0.5).clamp(0.0, 1.0);
            let centre = (dot - d + 0.5).clamp(0.0, 1.0);
            // A soft white halo just inside the ring keeps it visible on any background.
            let halo =
                0.35 * (outer - width - d + 0.5).clamp(0.0, 1.0) * (d - (outer - width - 2.0) + 0.5).clamp(0.0, 1.0);
            let (a, white) = if band.max(centre) > 0.0 {
                (band.max(centre), false)
            } else {
                (halo, true)
            };
            let [r, g, b] = if white { [255, 255, 255] } else { rgb };
            let pm = |v: u8| (v as f32 * a).round() as u8;
            out.extend_from_slice(&[pm(b), pm(g), pm(r), (a * 255.0).round() as u8]);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mark(planned_only: bool) -> ActionMark {
        ActionMark {
            x: 10.0,
            y: 20.0,
            to: None,
            verb: "click".into(),
            planned_only,
        }
    }

    #[test]
    fn dry_run_says_would() {
        assert_eq!(label(&mark(true)), "would click");
        assert_eq!(label(&mark(false)), "click");
        let blank = ActionMark {
            verb: String::new(),
            ..mark(false)
        };
        assert_eq!(label(&blank), "act");
        assert_ne!(color(true), color(false));
        assert!(lead_time(true) > lead_time(false));
    }

    #[test]
    fn rings_are_centred_on_the_point() {
        assert_eq!(centred(100.0, 50.0, 44), (78, 28));
        assert_eq!(centred(0.0, 0.0, 26), (-13, -13));
    }

    #[test]
    fn the_ring_is_hollow_and_premultiplied() {
        let size = 44;
        let px = ring_pixels(size, color(false));
        assert_eq!(px.len(), (size * size * 4) as usize);
        let at = |x: u32, y: u32| &px[((y * size + x) * 4) as usize..][..4];
        assert_eq!(at(0, 0)[3], 0, "corners are clear");
        assert_eq!(at(21, 0)[3], 0, "outside the ring is clear");
        assert!(at(21, 2)[3] > 200, "the ring is drawn");
        assert!(at(21, 12)[3] < 10, "between ring and dot is see-through");
        assert!(at(21, 21)[3] > 200, "the dot marks the exact point");
        for p in px.chunks(4) {
            assert!(p[0] <= p[3] && p[1] <= p[3] && p[2] <= p[3], "premultiplied");
        }
    }
}
