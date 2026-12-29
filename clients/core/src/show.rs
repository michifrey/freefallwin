//! Lines that show something on the user's screen and never act: `point` and
//! the v1 ink lines (`circle`, `arrow`, `highlight`, `clear`). A client
//! without the `draw` capability gets only these.

use crate::plan::Mapping;

/// A drawing in frame pixels, as the line wrote it.
#[derive(Debug, Clone, PartialEq)]
pub enum Show {
    Point {
        x: i64,
        y: i64,
        label: String,
    },
    /// `point #N`: an element of the turn's table.
    PointElement {
        n: u32,
        label: String,
    },
    Circle {
        x: i64,
        y: i64,
        r: i64,
    },
    Arrow {
        from: (i64, i64),
        to: (i64, i64),
    },
    Highlight {
        x: i64,
        y: i64,
        w: i64,
        h: i64,
    },
    Clear,
}

/// A drawing in global points (physical pixels on Windows).
#[derive(Debug, Clone, PartialEq)]
pub enum Shown {
    Point { x: f64, y: f64, label: String },
    Circle { x: f64, y: f64, r: f64 },
    Arrow { from: (f64, f64), to: (f64, f64) },
    Highlight { x: f64, y: f64, w: f64, h: f64 },
    Clear,
}

/// Told about every drawing.
pub type ShowObserver = Box<dyn FnMut(&Shown)>;

const MAX_LABEL: usize = 120;

fn numbers<const N: usize>(rest: &str) -> Option<[i64; N]> {
    let mut out = [0i64; N];
    let mut toks = rest
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter(|t| !t.is_empty());
    for slot in &mut out {
        let v: f64 = toks.next()?.parse().ok()?;
        if !v.is_finite() || v.abs() > i32::MAX as f64 {
            return None;
        }
        *slot = v.round_ties_even() as i64;
    }
    toks.next().is_none().then_some(out)
}

/// The quoted label: one printable line, or nothing.
fn label(s: &str) -> Option<String> {
    let s = s.trim();
    if s.is_empty() {
        return Some(String::new());
    }
    let q = s.chars().next().filter(|c| matches!(c, '"' | '\''))?;
    let inner = s.strip_prefix(q)?.strip_suffix(q)?;
    let mut out = String::new();
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        out.push(if c == '\\' { chars.next().unwrap_or('\\') } else { c });
    }
    Some(
        out.split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .filter(|c| !c.is_control())
            .take(MAX_LABEL)
            .collect(),
    )
}

/// The drawing a line asks for. None for every other line (`point "text"`,
/// the pointer lane, included).
pub fn parse(line: &str) -> Option<Show> {
    let line = line.trim();
    let end = line.find(|c: char| !c.is_ascii_alphabetic()).unwrap_or(line.len());
    let (verb, rest) = line.split_at(end);
    let rest = rest.trim();
    match verb.to_ascii_lowercase().as_str() {
        "point" => {
            if let Some(tail) = rest.strip_prefix('#') {
                let end = tail.find(|c: char| !c.is_ascii_digit()).unwrap_or(tail.len());
                return Some(Show::PointElement {
                    n: tail[..end].parse().ok()?,
                    label: label(&tail[end..])?,
                });
            }
            let q = rest.find(['"', '\'']).unwrap_or(rest.len());
            let [x, y] = numbers(&rest[..q])?;
            Some(Show::Point {
                x,
                y,
                label: label(&rest[q..])?,
            })
        }
        "circle" => numbers(rest).map(|[x, y, r]| Show::Circle { x, y, r }),
        "arrow" => numbers(rest).map(|[a, b, c, d]| Show::Arrow {
            from: (a, b),
            to: (c, d),
        }),
        "highlight" => numbers(rest).map(|[x, y, w, h]| Show::Highlight { x, y, w, h }),
        "clear" if rest.is_empty() => Some(Show::Clear),
        _ => None,
    }
}

impl Show {
    /// Where the drawing lands. `element` finds the centre of element #N.
    pub fn place(&self, m: &Mapping, element: impl Fn(u32) -> Option<(i64, i64)>) -> Result<Shown, String> {
        let sx = m.region[2] / m.frame[0].max(1) as f64;
        let sy = m.region[3] / m.frame[1].max(1) as f64;
        Ok(match self {
            Show::Point { x, y, label } => {
                let (x, y) = m.to_global(*x, *y)?;
                Shown::Point {
                    x,
                    y,
                    label: label.clone(),
                }
            }
            Show::PointElement { n, label } => {
                let (x, y) = element(*n).ok_or("stale_target")?;
                let (x, y) = m.to_global(x, y)?;
                Shown::Point {
                    x,
                    y,
                    label: label.clone(),
                }
            }
            Show::Circle { x, y, r } => {
                if *r <= 0 || *r > m.frame[0].max(m.frame[1]) as i64 {
                    return Err("bad_command: bad radius".into());
                }
                let (x, y) = m.to_global(*x, *y)?;
                Shown::Circle {
                    x,
                    y,
                    r: *r as f64 * sx,
                }
            }
            Show::Arrow { from, to } => Shown::Arrow {
                from: m.to_global(from.0, from.1)?,
                to: m.to_global(to.0, to.1)?,
            },
            Show::Highlight { x, y, w, h } => {
                let (gx, gy) = m.to_global(*x, *y)?;
                // The far corner must be on the frame too.
                if *w <= 0 || *h <= 0 || x + w > m.frame[0] as i64 || y + h > m.frame[1] as i64 {
                    return Err("bad_command: rectangle outside the frame".into());
                }
                Shown::Highlight {
                    x: gx - sx / 2.0,
                    y: gy - sy / 2.0,
                    w: *w as f64 * sx,
                    h: *h as f64 * sy,
                }
            }
            Show::Clear => Shown::Clear,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_v1_lines_parse_and_nothing_else() {
        assert_eq!(
            parse(r#"point 10, 20 "Click \"Save\"""#),
            Some(Show::Point {
                x: 10,
                y: 20,
                label: "Click \"Save\"".into()
            })
        );
        assert_eq!(
            parse("point #7"),
            Some(Show::PointElement {
                n: 7,
                label: String::new()
            })
        );
        assert_eq!(parse("circle 5 6 7"), Some(Show::Circle { x: 5, y: 6, r: 7 }));
        assert_eq!(parse("clear"), Some(Show::Clear));
        for other in [
            r#"point "the save button""#,
            "circle 5 6",
            "circle 5 6 7 8",
            "circle 5 6 inf",
            "click 1 2",
            "clear all",
            "",
        ] {
            assert_eq!(parse(other), None, "{other}");
        }
    }

    #[test]
    fn drawings_land_in_screen_points_and_stay_on_the_frame() {
        let m = Mapping {
            region: [100.0, 50.0, 200.0, 100.0],
            frame: [100, 50],
        };
        let none = |_| None;
        assert_eq!(
            parse("highlight 0 0 10 5").unwrap().place(&m, none),
            Ok(Shown::Highlight {
                x: 100.0,
                y: 50.0,
                w: 20.0,
                h: 10.0
            })
        );
        assert_eq!(
            parse(r#"point #3 "Here""#)
                .unwrap()
                .place(&m, |n| (n == 3).then_some((1, 1))),
            Ok(Shown::Point {
                x: 103.0,
                y: 53.0,
                label: "Here".into()
            })
        );
        for bad in ["point 100 0", "highlight 95 0 10 5", "circle 5 5 0", "point #3"] {
            assert!(parse(bad).unwrap().place(&m, none).is_err(), "{bad}");
        }
    }
}
