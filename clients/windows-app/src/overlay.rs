//! The companion: the Drop flies to where Freefall is about to act and
//! points its tip at the spot, with a short word beside it, as on macOS.
//! Drawn in code (`drop`); the `win` module puts it in click-through windows
//! that screen capture leaves out, so the model never sees it.

use std::time::Duration;

use freefall_client_core::session::ActionMark;

use crate::drop::{Body, Glyph, Style, palette};

/// How long the companion stays after the last action, or after the result.
pub const SHOW_FOR: Duration = Duration::from_millis(1600);
/// How long the session waits after telling the companion, so it has landed
/// before the input goes out (and, in dry run, so you can follow it).
pub fn lead_time(planned_only: bool) -> Duration {
    if planned_only {
        Duration::from_millis(650)
    } else {
        Duration::from_millis(320)
    }
}
/// The flight takes the lead time less a moment to settle on the spot.
pub fn flight_time(planned_only: bool) -> Duration {
    lead_time(planned_only).saturating_sub(Duration::from_millis(70))
}

/// Pixels per Drop unit at 96 dpi (the Drop is 28 units across).
pub const UNITS_PX: f32 = 1.25;
/// The smaller Drop where a drag ends, as a share of the companion.
pub const END_SCALE: f32 = 0.6;

/// What the companion shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mood {
    /// On its way, or about to act (`planned_only`: dry run, it only shows).
    Acting { planned_only: bool },
    /// Guide: showing the user a spot.
    Pointing,
    /// The request finished.
    Done,
    /// The request stopped with an error.
    Failed,
}

/// How the Drop is drawn for `mood`.
pub fn style(mood: Mood) -> Style {
    let (body, glyph) = match mood {
        Mood::Acting { .. } | Mood::Pointing => (Body::CANOPY, Glyph::None),
        Mood::Done => (Body::CANOPY, Glyph::Check),
        Mood::Failed => (Body::CUTAWAY, Glyph::Bang),
    };
    Style {
        body,
        glyph,
        outline: true,
        glow: true,
    }
}

/// The dot in the word pill: blue for "would", orange for acting, green
/// for done, red for an error (the macOS status colours).
pub fn dot(mood: Mood) -> [u8; 3] {
    match mood {
        Mood::Acting { planned_only: true } | Mood::Pointing => palette::SKY,
        Mood::Acting { planned_only: false } => palette::CANOPY,
        Mood::Done => palette::LANDED,
        Mood::Failed => palette::CUTAWAY,
    }
}

/// The word beside the Drop: `Would click` in dry run, `Click` when acting.
pub fn label(mark: &ActionMark) -> String {
    let verb = match mark.verb.as_str() {
        "" => "act".to_string(),
        v => v.replace('_', " "),
    };
    if mark.planned_only {
        format!("Would {verb}")
    } else {
        let mut c = verb.chars();
        c.next()
            .map(|f| f.to_uppercase().chain(c).collect())
            .unwrap_or_default()
    }
}

/// The companion beside the pointer: where its tip rests, in points.
pub const BESIDE: (f64, f64) = (18.0, 20.0);
/// Its size there, as a share of the companion.
pub const BESIDE_SCALE: f32 = 0.62;

/// One frame of following: a share of the way from `at` to `to`, and there
/// once it is close.
pub fn follow(at: (f64, f64), to: (f64, f64)) -> (f64, f64) {
    let (dx, dy) = (to.0 - at.0, to.1 - at.1);
    if dx.hypot(dy) < 0.75 {
        to
    } else {
        (at.0 + dx * 0.28, at.1 + dy * 0.28)
    }
}

/// Where the tip is `t` (0..1) of the way through a flight from `from` to
/// `to`: eased in and out, on an arc that lifts with the distance (up to 110
/// points, as on macOS).
pub fn flight(from: (f64, f64), to: (f64, f64), t: f64) -> (f64, f64) {
    let t = t.clamp(0.0, 1.0);
    let e = if t < 0.5 {
        4.0 * t * t * t
    } else {
        1.0 - (-2.0 * t + 2.0).powi(3) / 2.0
    };
    let (dx, dy) = (to.0 - from.0, to.1 - from.1);
    let d = (dx * dx + dy * dy).sqrt();
    let lift = (d * 0.22).min(110.0) * 4.0 * e * (1.0 - e);
    (from.0 + dx * e, from.1 + dy * e - lift)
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
        assert_eq!(label(&mark(true)), "Would click");
        assert_eq!(label(&mark(false)), "Click");
        let other = |verb: &str| ActionMark {
            verb: verb.into(),
            ..mark(false)
        };
        assert_eq!(label(&other("")), "Act");
        assert_eq!(label(&other("double_click")), "Double click");
        assert_ne!(
            dot(Mood::Acting { planned_only: true }),
            dot(Mood::Acting { planned_only: false })
        );
        assert!(lead_time(true) > lead_time(false));
        assert!(flight_time(false) < lead_time(false));
    }

    #[test]
    fn the_companion_catches_up_with_the_pointer() {
        let mut at = (0.0, 0.0);
        for _ in 0..40 {
            at = follow(at, (300.0, 200.0));
        }
        assert_eq!(at, (300.0, 200.0));
    }

    #[test]
    fn the_drop_says_how_it_ended() {
        assert_eq!(style(Mood::Done).glyph, Glyph::Check);
        assert_eq!(style(Mood::Failed).glyph, Glyph::Bang);
        assert_eq!(style(Mood::Acting { planned_only: true }).glyph, Glyph::None);
        assert!(style(Mood::Done).glow && style(Mood::Done).outline);
    }

    #[test]
    fn a_flight_starts_and_lands_exactly_and_arcs_up_between() {
        let (from, to) = ((0.0, 500.0), (400.0, 500.0));
        assert_eq!(flight(from, to, 0.0), from);
        assert_eq!(flight(from, to, 1.0), to);
        let mid = flight(from, to, 0.5);
        assert!((mid.0 - 200.0).abs() < 1e-9);
        assert!((mid.1 - (500.0 - 88.0)).abs() < 1e-9, "lifted 0.22 × 400: {mid:?}");
        let far = flight((0.0, 0.0), (2000.0, 0.0), 0.5);
        assert!((far.1 + 110.0).abs() < 1e-9, "the lift is capped");
        assert_eq!(flight(from, to, 2.0), to, "past the end it stays put");
    }
}
