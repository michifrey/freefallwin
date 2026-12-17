//! The tray icon: the Drop, drawn in code (no resource compiler needed).
//! Its colour says what the app is doing.

use crate::drop::{self, Body, Glyph, Style};
use crate::state::Phase;

/// The Drop's colours for each phase.
pub fn body(phase: Phase) -> Body {
    match phase {
        Phase::Starting => Body::STONE,    // grey: not ready yet
        Phase::Idle => Body::CANOPY,       // orange: ready
        Phase::Recording => Body::CUTAWAY, // red: the microphone is on
        Phase::Working => Body::HOLD,      // amber: a request runs
    }
}

/// `size`×`size` pixels, top row first, as BGRA with straight alpha.
pub fn pixels(size: u32, phase: Phase) -> Vec<u8> {
    let k = size as f32 / 28.0;
    let style = Style {
        body: body(phase),
        glyph: Glyph::None,
        outline: false,
        glow: false,
    };
    let mut px = drop::pixels(k, style);
    let side = drop::canvas(k, false);
    // The canvas rounds up; keep exactly size × size.
    if side != size {
        let mut exact = vec![0u8; (size * size * 4) as usize];
        for y in 0..size.min(side) {
            let n = (size.min(side) * 4) as usize;
            let from = (y * side * 4) as usize;
            let to = (y * size * 4) as usize;
            exact[to..to + n].copy_from_slice(&px[from..from + n]);
        }
        px = exact;
    }
    drop::unpremultiply(&mut px);
    px
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drop_on_a_clear_background_at_every_tray_size() {
        for size in [16, 20, 24, 32, 48] {
            let px = pixels(size, Phase::Idle);
            assert_eq!(px.len(), (size * size * 4) as usize, "{size}");
            let at = |x: u32, y: u32| &px[((y * size + x) * 4) as usize..][..4];
            assert_eq!(at(size - 1, 0)[3], 0, "top right corner is clear");
            let c = size * 16 / 28;
            assert_eq!(at(c, c)[3], 255, "the body is opaque");
        }
    }

    #[test]
    fn each_phase_has_its_own_colour() {
        let all = [Phase::Starting, Phase::Idle, Phase::Recording, Phase::Working].map(body);
        for (i, a) in all.iter().enumerate() {
            assert!(all[i + 1..].iter().all(|b| b != a));
        }
    }
}
