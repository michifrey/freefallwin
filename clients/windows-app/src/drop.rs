//! The Drop, Freefall's mark, drawn in code: the tray icon and the companion
//! that flies to where Freefall acts. The same shape as the macOS app's
//! `DropShape`: a disc of radius 9 at (16, 16) in a 28-unit box, drawn out
//! to a point at (3, 3), so the tip points up and left at the spot.

/// Colours (R, G, B) of the macOS theme.
pub mod palette {
    pub const CANOPY_HI: [u8; 3] = [0xFF, 0x8F, 0x61];
    pub const CANOPY: [u8; 3] = [0xFF, 0x62, 0x33];
    pub const CANOPY_DEEP: [u8; 3] = [0xE3, 0x4A, 0x1C];
    pub const HOLD: [u8; 3] = [0xF2, 0xA6, 0x00];
    pub const HOLD_DEEP: [u8; 3] = [0xD4, 0x8A, 0x00];
    pub const CUTAWAY: [u8; 3] = [0xE3, 0x36, 0x5A];
    pub const LANDED: [u8; 3] = [0x1F, 0xA9, 0x71];
    pub const SKY: [u8; 3] = [0x5E, 0x9B, 0xFF];
    pub const STONE_HI: [u8; 3] = [0xB4, 0xB8, 0xC0];
    pub const STONE: [u8; 3] = [0x8C, 0x91, 0x9C];
    pub const STONE_DEEP: [u8; 3] = [0x6D, 0x73, 0x80];
    /// The pill behind the companion's words.
    pub const PILL: [u8; 3] = [0x1D, 0x1F, 0x26];
}

/// The Drop's body: a diagonal gradient, light at the top left.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Body {
    pub hi: [u8; 3],
    pub mid: [u8; 3],
    pub deep: [u8; 3],
}

impl Body {
    pub const CANOPY: Body = Body {
        hi: palette::CANOPY_HI,
        mid: palette::CANOPY,
        deep: palette::CANOPY_DEEP,
    };
    pub const HOLD: Body = Body {
        hi: [0xF6, 0xBD, 0x4D],
        mid: palette::HOLD,
        deep: palette::HOLD_DEEP,
    };
    pub const CUTAWAY: Body = Body {
        hi: [0xEB, 0x6A, 0x86],
        mid: palette::CUTAWAY,
        deep: palette::CUTAWAY,
    };
    pub const STONE: Body = Body {
        hi: palette::STONE_HI,
        mid: palette::STONE,
        deep: palette::STONE_DEEP,
    };
}

/// What the Drop carries inside.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Glyph {
    None,
    Check,
    Bang,
    Pause,
}

/// How a Drop is drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Style {
    pub body: Body,
    pub glyph: Glyph,
    /// A white outline (the companion; tiny tray icons skip it).
    pub outline: bool,
    /// A soft glow of the body colour around it.
    pub glow: bool,
}

/// Units of margin around the 28-unit box when the Drop glows.
pub const GLOW_PAD: f32 = 6.0;
/// The tip, in units of the 28-unit box.
pub const TIP: (f32, f32) = (3.0, 3.0);
const CENTRE: (f32, f32) = (16.0, 16.0);
const RADIUS: f32 = 9.0;

/// Side in pixels of a Drop drawn with `units_px` pixels per unit.
pub fn canvas(units_px: f32, glow: bool) -> u32 {
    let units = 28.0 + if glow { 2.0 * GLOW_PAD } else { 0.0 };
    (units * units_px).ceil() as u32
}

/// Where the tip lands in a canvas from [`canvas`], in pixels from its top left.
pub fn tip_offset(units_px: f32, glow: bool) -> (f32, f32) {
    let pad = if glow { GLOW_PAD } else { 0.0 };
    ((TIP.0 + pad) * units_px, (TIP.1 + pad) * units_px)
}

/// Signed distance in units from (x, y) to the Drop's edge, negative inside.
/// The Drop is the convex hull of the disc and the tip: two straight sides
/// from the tip, tangent to the disc, then the far arc of the disc.
fn distance(x: f32, y: f32) -> f32 {
    let (cx, cy) = CENTRE;
    let (ax, ay) = (cx - TIP.0, cy - TIP.1);
    let len = (ax * ax + ay * ay).sqrt();
    let (ux, uy) = (ax / len, ay / len);
    let (px, py) = (x - TIP.0, y - TIP.1);
    let along = px * ux + py * uy;
    let across = (px * uy - py * ux).abs();
    let sin = RADIUS / len;
    let cos = (1.0 - sin * sin).sqrt();
    // Signed distance to the nearer side line, and how far along that side
    // the point's foot lands (the side ends where it touches the disc).
    let side = across * cos - along * sin;
    let foot = along * cos + across * sin;
    let disc = ((x - cx).powi(2) + (y - cy).powi(2)).sqrt() - RADIUS;
    let tangent = len * cos;
    if foot < 0.0 {
        (px * px + py * py).sqrt() // behind the tip
    } else if foot <= tangent {
        side
    } else {
        disc
    }
}

fn mix(a: [u8; 3], b: [u8; 3], t: f32) -> [f32; 3] {
    let t = t.clamp(0.0, 1.0);
    [0, 1, 2].map(|i| a[i] as f32 + (b[i] as f32 - a[i] as f32) * t)
}

fn body_colour(b: Body, x: f32, y: f32) -> [f32; 3] {
    // 0 at the tip, 1 at the far edge of the disc, along the diagonal.
    let t = ((x + y) / 2.0 - 3.0) / 22.0;
    if t < 0.5 {
        mix(b.hi, b.mid, t * 2.0)
    } else {
        mix(b.mid, b.deep, (t - 0.5) * 2.0)
    }
}

/// Coverage (0..1) of the glyph at (x, y), in units.
fn glyph(g: Glyph, x: f32, y: f32) -> f32 {
    let (cx, cy) = CENTRE;
    let seg = |x: f32, y: f32, (ax, ay): (f32, f32), (bx, by): (f32, f32), w: f32| {
        let (dx, dy) = (bx - ax, by - ay);
        let t = (((x - ax) * dx + (y - ay) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
        let d = ((x - ax - t * dx).powi(2) + (y - ay - t * dy).powi(2)).sqrt();
        (w / 2.0 - d + 0.5).clamp(0.0, 1.0)
    };
    match g {
        Glyph::None => 0.0,
        Glyph::Check => seg(x, y, (cx - 3.4, cy + 0.2), (cx - 1.0, cy + 2.6), 1.9).max(seg(
            x,
            y,
            (cx - 1.0, cy + 2.6),
            (cx + 3.6, cy - 2.4),
            1.9,
        )),
        Glyph::Bang => {
            seg(x, y, (cx, cy - 4.0), (cx, cy + 0.6), 2.0).max(seg(x, y, (cx, cy + 3.4), (cx, cy + 3.5), 2.2))
        }
        Glyph::Pause => seg(x, y, (cx - 1.9, cy - 3.2), (cx - 1.9, cy + 3.2), 2.0).max(seg(
            x,
            y,
            (cx + 1.9, cy - 3.2),
            (cx + 1.9, cy + 3.2),
            2.0,
        )),
    }
}

/// A Drop on a canvas from [`canvas`]: premultiplied BGRA, top row first.
pub fn pixels(units_px: f32, style: Style) -> Vec<u8> {
    let side = canvas(units_px, style.glow);
    let pad = if style.glow { GLOW_PAD } else { 0.0 };
    let mut out = Vec::with_capacity((side * side * 4) as usize);
    // 4×4 samples per pixel for smooth edges at tray sizes.
    const N: usize = 4;
    for py in 0..side {
        for px in 0..side {
            let mut acc = [0f32; 4]; // premultiplied r, g, b, a
            for sy in 0..N {
                for sx in 0..N {
                    let x = (px as f32 + (sx as f32 + 0.5) / N as f32) / units_px - pad;
                    let y = (py as f32 + (sy as f32 + 0.5) / N as f32) / units_px - pad;
                    let d = distance(x, y);
                    let (rgb, a) = if d <= 0.0 {
                        let mut c = body_colour(style.body, x, y);
                        // The highlight: a soft light spot up and left of centre.
                        let h = ((x - 12.6).powi(2) + (y - 12.6).powi(2)).sqrt();
                        let light = ((3.2 - h) / 1.4).clamp(0.0, 1.0) * 0.38;
                        c = c.map(|v| v + (255.0 - v) * light);
                        if style.outline && d > -1.1 {
                            c = [255.0; 3];
                        }
                        let g = glyph(style.glyph, x, y);
                        c = c.map(|v| v + (255.0 - v) * g);
                        (c, 1.0)
                    } else if style.glow && d < GLOW_PAD {
                        let a = 0.42 * (-d / 2.2).exp() * (1.0 - d / GLOW_PAD);
                        (body_colour(style.body, x, y), a)
                    } else {
                        ([0.0; 3], 0.0)
                    };
                    acc[0] += rgb[0] * a;
                    acc[1] += rgb[1] * a;
                    acc[2] += rgb[2] * a;
                    acc[3] += a;
                }
            }
            let n = (N * N) as f32;
            let [r, g, b, a] = acc.map(|v| v / n);
            out.extend_from_slice(&[
                b.round() as u8,
                g.round() as u8,
                r.round() as u8,
                (a * 255.0).round() as u8,
            ]);
        }
    }
    out
}

/// Premultiplied to straight alpha (what an HICON's colour bitmap wants).
pub fn unpremultiply(px: &mut [u8]) {
    for p in px.chunks_mut(4) {
        let a = p[3] as f32;
        if a > 0.0 {
            for c in &mut p[..3] {
                *c = ((*c as f32) * 255.0 / a).round().min(255.0) as u8;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(px: &[u8], side: u32, x: u32, y: u32) -> [u8; 4] {
        px[((y * side + x) * 4) as usize..][..4].try_into().unwrap()
    }

    #[test]
    fn the_shape_is_a_disc_drawn_out_to_the_tip() {
        assert!(distance(16.0, 16.0) < -5.0, "the centre is deep inside");
        assert!(distance(3.5, 3.5) < 0.0, "just inside the tip");
        assert!(distance(2.0, 2.0) > 0.0, "beyond the tip");
        assert!(distance(16.0, 26.0) > 0.0, "below the disc");
        assert!(distance(25.0, 16.0).abs() < 0.05, "on the disc's edge");
        assert!(distance(3.0, 16.0) > 0.0, "the sides are cut by the tangents");
        // The tangent point from the macOS path, (18.43, 7.34), is on the edge.
        assert!(distance(18.43, 7.34).abs() < 0.1);
    }

    #[test]
    fn a_tray_icon_is_a_drop_with_a_clear_background() {
        let side = canvas(1.0, false);
        assert_eq!(side, 28);
        let px = pixels(
            1.0,
            Style {
                body: Body::CANOPY,
                glyph: Glyph::None,
                outline: false,
                glow: false,
            },
        );
        assert_eq!(px.len(), (side * side * 4) as usize);
        assert_eq!(at(&px, side, 27, 0)[3], 0, "top right corner is empty");
        assert_eq!(at(&px, side, 0, 27)[3], 0, "bottom left corner is empty");
        assert_eq!(at(&px, side, 16, 16)[3], 255, "the body is opaque");
        let [b, g, r, _] = at(&px, side, 20, 20);
        assert!(r > g && g > b, "orange: {r} {g} {b}");
    }

    #[test]
    fn the_companion_glows_and_points_its_tip_at_the_spot() {
        let k = 2.0;
        let style = Style {
            body: Body::CANOPY,
            glyph: Glyph::Check,
            outline: true,
            glow: true,
        };
        let side = canvas(k, true);
        let px = pixels(k, style);
        let (tx, ty) = tip_offset(k, true);
        assert_eq!((tx, ty), (18.0, 18.0));
        let glow = at(&px, side, 2 * 16 + 12, 2 * 16 + 12 + 2 * 9 + 2);
        assert!(glow[3] > 0 && glow[3] < 128, "a faint glow just outside: {glow:?}");
        // Premultiplied: no channel above alpha.
        assert!(px.chunks(4).all(|p| p[..3].iter().all(|&c| c <= p[3])));
        // The check mark is white inside the body.
        let centre = at(&px, side, 2 * (16 + 6) - 2, 2 * (16 + 6) + 5);
        assert!(centre[..3].iter().all(|&c| c > 200), "{centre:?}");
    }

    #[test]
    fn straight_alpha_round_trips_an_opaque_pixel() {
        let mut p = [10, 20, 30, 255, 50, 50, 50, 128];
        unpremultiply(&mut p);
        assert_eq!(p[..4], [10, 20, 30, 255]);
        assert_eq!(p[4..], [100, 100, 100, 128]);
    }
}
