//! What Guide draws on the screen: circles, arrows and boxes in Freefall's
//! orange over a white edge, so they read on any background. Drawn in code;
//! the `win` module puts each one in a click-through window of its own.

use std::time::Duration;

use freefall_client_core::show::Shown;

use crate::drop::palette;

/// How long a drawing or a pointed-at spot stays.
pub const SHOW_FOR: Duration = Duration::from_secs(8);
/// The most drawings at once; the oldest goes first.
pub const MAX_KEPT: usize = 8;
/// No drawing is larger than this on a side (a very large screen).
const MAX_SIDE: f64 = 8192.0;

/// Premultiplied BGRA, top row first, with its top left corner at `at`.
pub struct Picture {
    pub at: (i32, i32),
    pub size: (i32, i32),
    pub pixels: Vec<u8>,
}

fn to_segment(p: (f64, f64), a: (f64, f64), b: (f64, f64)) -> f64 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len = dx * dx + dy * dy;
    let t = if len > 0.0 {
        (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / len).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (p.0 - a.0 - dx * t).hypot(p.1 - a.1 - dy * t)
}

/// Distance to the outline of a box with rounded corners.
fn to_box(p: (f64, f64), x: f64, y: f64, w: f64, h: f64, r: f64) -> f64 {
    let r = r.min(w / 2.0).min(h / 2.0);
    let qx = (p.0 - x - w / 2.0).abs() - w / 2.0 + r;
    let qy = (p.1 - y - h / 2.0).abs() - h / 2.0 + r;
    (qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - r).abs()
}

/// The two strokes of an arrow's head at `to`.
fn head(from: (f64, f64), to: (f64, f64), len: f64) -> [(f64, f64); 2] {
    let back = (from.1 - to.1).atan2(from.0 - to.0);
    [back + 0.5, back - 0.5].map(|a| (to.0 + len * a.cos(), to.1 + len * a.sin()))
}

/// The drawing for `shown` at `scale` (1.0 at 96 dpi). None for a pointed-at
/// spot (the companion goes there) and for `clear`.
pub fn picture(shown: &Shown, scale: f64) -> Option<Picture> {
    let line = 4.0 * scale; // full width of the orange stroke
    let edge = 1.5 * scale; // the white edge on each side
    let reach = line / 2.0 + edge + 1.0;
    let arrow = 18.0 * scale;
    let (x0, y0, x1, y1) = match shown {
        Shown::Circle { x, y, r } => (x - r, y - r, x + r, y + r),
        Shown::Highlight { x, y, w, h } => (*x, *y, x + w, y + h),
        Shown::Arrow { from, to } => (
            from.0.min(to.0) - arrow,
            from.1.min(to.1) - arrow,
            from.0.max(to.0) + arrow,
            from.1.max(to.1) + arrow,
        ),
        Shown::Point { .. } | Shown::Clear => return None,
    };
    let (left, top) = ((x0 - reach).floor(), (y0 - reach).floor());
    let (w, h) = ((x1 + reach).ceil() - left, (y1 + reach).ceil() - top);
    if !(1.0..=MAX_SIDE).contains(&w) || !(1.0..=MAX_SIDE).contains(&h) {
        return None;
    }
    let distance = |p: (f64, f64)| match shown {
        Shown::Circle { x, y, r } => ((p.0 - x).hypot(p.1 - y) - r).abs(),
        Shown::Highlight { x, y, w, h } => to_box(p, *x, *y, *w, *h, 8.0 * scale),
        Shown::Arrow { from, to } => {
            let [a, b] = head(*from, *to, arrow);
            to_segment(p, *from, *to)
                .min(to_segment(p, *to, a))
                .min(to_segment(p, *to, b))
        }
        _ => f64::MAX,
    };
    let inside = |p: (f64, f64)| match shown {
        Shown::Highlight { x, y, w, h } => p.0 > *x && p.0 < x + w && p.1 > *y && p.1 < y + h,
        _ => false,
    };
    let ink = palette::CANOPY;
    let mut pixels = vec![0u8; (w * h) as usize * 4];
    for (i, px) in pixels.chunks_mut(4).enumerate() {
        let i = i as f64;
        let p = (left + (i % w) + 0.5, top + (i / w).floor() + 0.5);
        let d = distance(p);
        let all = (line / 2.0 + edge - d + 0.5).clamp(0.0, 1.0);
        let core = (line / 2.0 - d + 0.5).clamp(0.0, 1.0);
        let (mut a, mut c) = (all, core);
        if inside(p) && all < 1.0 {
            // A highlight is lightly tinted inside.
            a = all.max(0.12);
            c = if all > 0.12 { core } else { 1.0 };
        }
        for (k, v) in [(0, ink[2]), (1, ink[1]), (2, ink[0])] {
            px[k] = ((255.0 + (v as f64 - 255.0) * c) * a).round() as u8;
        }
        px[3] = (a * 255.0).round() as u8;
    }
    Some(Picture {
        at: (left as i32, top as i32),
        size: (w as i32, h as i32),
        pixels,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(p: &Picture, x: f64, y: f64) -> [u8; 4] {
        let (px, py) = (x as i32 - p.at.0, y as i32 - p.at.1);
        let i = ((py * p.size.0 + px) * 4) as usize;
        p.pixels[i..i + 4].try_into().unwrap()
    }

    #[test]
    fn shapes_are_drawn_where_they_belong() {
        let c = picture(
            &Shown::Circle {
                x: 100.0,
                y: 100.0,
                r: 30.0,
            },
            1.0,
        )
        .unwrap();
        assert_eq!(at(&c, 130.0, 100.0)[3], 255, "on the ring");
        assert_eq!(at(&c, 100.0, 100.0)[3], 0, "the middle stays clear");
        assert_eq!(c.pixels.len(), (c.size.0 * c.size.1 * 4) as usize);

        let a = picture(
            &Shown::Arrow {
                from: (10.0, 10.0),
                to: (110.0, 10.0),
            },
            1.0,
        )
        .unwrap();
        assert_eq!(at(&a, 60.0, 10.0)[3], 255);
        assert_eq!(at(&a, 60.0, 24.0)[3], 0);

        let h = picture(
            &Shown::Highlight {
                x: 50.0,
                y: 50.0,
                w: 80.0,
                h: 40.0,
            },
            1.0,
        )
        .unwrap();
        assert_eq!(at(&h, 90.0, 50.0)[3], 255, "the edge");
        let mid = at(&h, 90.0, 70.0)[3];
        assert!(mid > 0 && mid < 60, "a light tint, the content stays readable: {mid}");
    }

    #[test]
    fn colours_are_premultiplied_and_nothing_huge_is_drawn() {
        let c = picture(&Shown::Circle { x: 0.0, y: 0.0, r: 9.0 }, 1.5).unwrap();
        assert!(c.pixels.chunks(4).all(|p| p[..3].iter().all(|v| *v <= p[3])));
        assert!(picture(&Shown::Circle { x: 0.0, y: 0.0, r: 1e6 }, 1.0).is_none());
        assert!(picture(&Shown::Clear, 1.0).is_none());
    }
}
