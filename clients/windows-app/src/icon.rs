//! The tray icon, drawn in code (no resource compiler needed): a round
//! badge with a falling chevron. Its colour says what the app is doing.

use crate::state::Phase;

/// Badge colour (R, G, B) for each phase.
pub fn color(phase: Phase) -> [u8; 3] {
    match phase {
        Phase::Starting => [0x8A, 0x8F, 0x98],  // grey: not ready yet
        Phase::Idle => [0x1F, 0x6F, 0xEB],      // blue: ready
        Phase::Recording => [0xE5, 0x48, 0x4D], // red: the microphone is on
        Phase::Working => [0xF5, 0xA5, 0x24],   // amber: a request runs
    }
}

/// `size`×`size` pixels, top row first, as BGRA with straight alpha.
pub fn pixels(size: u32, rgb: [u8; 3]) -> Vec<u8> {
    let s = size as f32;
    let c = (s - 1.0) / 2.0;
    let r = s / 2.0 - 0.5;
    let mut out = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            let (fx, fy) = (x as f32 - c, y as f32 - c);
            // Anti-aliased disc edge.
            let d = (fx * fx + fy * fy).sqrt();
            let a = (r - d + 0.5).clamp(0.0, 1.0);
            // A down chevron: two strokes meeting below the centre.
            let (u, v) = (fx / s, fy / s);
            let stroke = 0.075;
            let on_chevron = v > -0.18 && v < 0.2 && ((v - (0.12 - u.abs())).abs() < stroke) && u.abs() < 0.26;
            let [r8, g8, b8] = if on_chevron { [255, 255, 255] } else { rgb };
            out.extend_from_slice(&[b8, g8, r8, (a * 255.0).round() as u8]);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_disc_with_a_white_mark_inside() {
        let size = 32;
        let px = pixels(size, color(Phase::Idle));
        assert_eq!(px.len(), (size * size * 4) as usize);
        let at = |x: u32, y: u32| &px[((y * size + x) * 4) as usize..][..4];
        assert_eq!(at(0, 0)[3], 0, "corners are transparent");
        assert_eq!(at(16, 2)[3], 255, "inside the disc is opaque");
        assert!(
            (0..size * size).any(|i| px[(i * 4) as usize..][..3] == [255, 255, 255]),
            "the chevron is drawn"
        );
        assert_eq!(at(16, 2)[..3], [0xEB, 0x6F, 0x1F], "blue, as BGR");
    }

    #[test]
    fn each_phase_has_its_own_colour() {
        let all = [Phase::Starting, Phase::Idle, Phase::Recording, Phase::Working].map(color);
        for (i, a) in all.iter().enumerate() {
            assert!(all[i + 1..].iter().all(|b| b != a));
        }
    }
}
