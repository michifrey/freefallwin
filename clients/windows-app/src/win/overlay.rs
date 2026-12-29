//! The companion's windows: per-pixel-alpha layered popups that never take
//! focus or clicks (disabled, click-through, so WindowFromPoint and the
//! pointer go to the app below) and that screen capture leaves out, so the
//! model never sees them in its frames. One holds the Drop, one the word
//! pill beside it, one the small Drop where a drag ends.

use std::time::Instant;

use freefall_client_core::session::ActionMark;
use windows::Win32::Foundation::{COLORREF, HWND, POINT, RECT, SIZE};
use windows::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION, CreateCompatibleDC,
    CreateDIBSection, DIB_RGB_COLORS, DT_LEFT, DT_SINGLELINE, DT_VCENTER, DeleteDC, DeleteObject, DrawTextW,
    GetTextExtentPoint32W, HDC, HFONT, SelectObject, SetBkMode, SetTextColor, TRANSPARENT,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::w;

use crate::drop::{self, palette};
use crate::ink::{self, Picture};
use crate::overlay::{self, Mood};
use freefall_client_core::show::Shown;

/// Which of the companion's windows a part goes on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Which {
    Drop,
    End,
    Label,
}

/// One drawn piece of the companion: premultiplied BGRA, top row first,
/// `size.0`×`size.1` pixels with the top left corner at `at`.
pub struct Part {
    pub which: Which,
    pub at: (i32, i32),
    pub size: (i32, i32),
    pub pixels: Vec<u8>,
}

struct Flight {
    from: (f64, f64),
    to: (f64, f64),
    start: Instant,
    secs: f64,
}

pub struct Overlay {
    drop: HWND,
    end: HWND,
    label: HWND,
    scale: f32,
    font: HFONT,
    /// Where the tip is now (screen pixels), while the companion is shown.
    tip: Option<(f64, f64)>,
    flight: Option<Flight>,
    /// The drawn Drop and pill, placed relative to the tip.
    drawn: Vec<Part>,
    /// Guide's drawings, oldest first, a window each.
    ink: Vec<HWND>,
    /// The small Drop that stays beside the pointer, and where its tip is.
    beside: HWND,
    beside_at: Option<(f64, f64)>,
    beside_body: Option<drop::Body>,
}

fn popup() -> HWND {
    // SAFETY: creates our own hidden popup of a class the app registered.
    unsafe {
        let ex = WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
        let hwnd = CreateWindowExW(
            ex,
            w!("FreefallMark"),
            w!(""),
            WS_POPUP | WS_DISABLED,
            0,
            0,
            1,
            1,
            None,
            None,
            None,
            None,
        )
        .unwrap_or_default();
        // Windows 10 2004 and later: left out of every screen capture,
        // Freefall's own frames included. Older Windows: shown in them.
        let _ = SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE);
        hwnd
    }
}

/// Put premultiplied BGRA `pixels` (`w`×`h`, top row first) on `hwnd` at (x, y).
fn put(hwnd: HWND, (x, y): (i32, i32), (w, h): (i32, i32), pixels: &[u8]) {
    if hwnd.is_invalid() || w <= 0 || h <= 0 || pixels.len() != (w * h * 4) as usize {
        return;
    }
    // SAFETY: a memory DC and DIB of our own, released before returning.
    unsafe {
        let dc = CreateCompatibleDC(None);
        let info = bitmap_info(w, h);
        let mut bits = std::ptr::null_mut();
        let Ok(bmp) = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0) else {
            let _ = DeleteDC(dc);
            return;
        };
        std::ptr::copy_nonoverlapping(pixels.as_ptr(), bits as *mut u8, pixels.len());
        let old = SelectObject(dc, bmp.into());
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        let at = POINT { x, y };
        let size = SIZE { cx: w, cy: h };
        let src = POINT { x: 0, y: 0 };
        let _ = UpdateLayeredWindow(
            hwnd,
            None,
            Some(&at),
            Some(&size),
            Some(dc),
            Some(&src),
            COLORREF(0),
            Some(&blend),
            ULW_ALPHA,
        );
        SelectObject(dc, old);
        let _ = DeleteObject(bmp.into());
        let _ = DeleteDC(dc);
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
    }
}

/// Move a shown window without redrawing it.
fn move_to(hwnd: HWND, (x, y): (i32, i32)) {
    // SAFETY: moves our own window.
    unsafe {
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            x,
            y,
            0,
            0,
            SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOREDRAW,
        );
    }
}

fn bitmap_info(w: i32, h: i32) -> BITMAPINFO {
    BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h, // top row first
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    }
}

fn hide(hwnd: HWND) {
    // SAFETY: hides our own window.
    unsafe {
        let _ = ShowWindow(hwnd, SW_HIDE);
    }
}

fn destroy(hwnd: HWND) {
    // SAFETY: destroys our own window on the thread that made it.
    unsafe {
        let _ = DestroyWindow(hwnd);
    }
}

fn cursor() -> Option<(f64, f64)> {
    let mut p = POINT::default();
    // SAFETY: plain cursor query.
    unsafe { GetCursorPos(&mut p).ok().map(|_| (p.x as f64, p.y as f64)) }
}

impl Overlay {
    pub fn new(scale: f32, font: HFONT) -> Overlay {
        Overlay {
            drop: popup(),
            end: popup(),
            label: popup(),
            scale,
            font,
            tip: None,
            flight: None,
            drawn: Vec::new(),
            ink: Vec::new(),
            beside: popup(),
            beside_at: None,
            beside_body: None,
        }
    }

    fn px(&self, v: f32) -> i32 {
        (v * self.scale).round().max(1.0) as i32
    }

    /// The Drop (tip on `tip`) and its word pill for `mood`, in screen pixels.
    fn draw(&self, tip: (f64, f64), mood: Mood, text: &str) -> Vec<Part> {
        let k = overlay::UNITS_PX * self.scale;
        let side = drop::canvas(k, true) as i32;
        let (ox, oy) = drop::tip_offset(k, true);
        let at = ((tip.0 - ox as f64).round() as i32, (tip.1 - oy as f64).round() as i32);
        let mut parts = vec![Part {
            which: Which::Drop,
            at,
            size: (side, side),
            pixels: drop::pixels(k, overlay::style(mood)),
        }];
        if let Some((w, h, pixels)) = self.pill(text, overlay::dot(mood)) {
            // Right of the Drop, level with its middle (as the macOS pill).
            let centre_y = tip.1 + (16.0 - drop::TIP.1 as f64) * k as f64;
            let x = (tip.0 + (25.0 - drop::TIP.0 as f64) * k as f64).round() as i32 + self.px(8.0);
            let y = (centre_y - h as f64 / 2.0).round() as i32;
            parts.push(Part {
                which: Which::Label,
                at: (x, y),
                size: (w, h),
                pixels,
            });
        }
        parts
    }

    /// What the companion draws for `mark` once it has landed. `show`
    /// puts these on screen; a screenshot can lay them over a capture,
    /// which leaves the real windows out.
    pub fn parts(&self, mark: &ActionMark) -> Vec<Part> {
        let mood = Mood::Acting {
            planned_only: mark.planned_only,
        };
        let mut parts = self.draw((mark.x, mark.y), mood, &overlay::label(mark));
        if let Some(end) = mark.to {
            let k = overlay::UNITS_PX * overlay::END_SCALE * self.scale;
            let mut style = overlay::style(mood);
            style.glow = false;
            let side = drop::canvas(k, false) as i32;
            let (ox, oy) = drop::tip_offset(k, false);
            parts.push(Part {
                which: Which::End,
                at: ((end.0 - ox as f64).round() as i32, (end.1 - oy as f64).round() as i32),
                size: (side, side),
                pixels: drop::pixels(k, style),
            });
        }
        parts
    }

    /// What Guide draws for `shown` and the companion pointing at `tip`, for
    /// a screenshot.
    pub fn guide_parts(&self, shown: &Shown, tip: (f64, f64), text: &str) -> Vec<Part> {
        let ink = ink::picture(shown, self.scale as f64).map(|p| Part {
            which: Which::End,
            at: p.at,
            size: p.size,
            pixels: p.pixels,
        });
        ink.into_iter().chain(self.draw(tip, Mood::Pointing, text)).collect()
    }

    /// The parts for how a request ended, with the tip at `tip`.
    pub fn finish_parts(&self, tip: (f64, f64), ok: bool) -> Vec<Part> {
        let (mood, text) = if ok {
            (Mood::Done, "Done")
        } else {
            (Mood::Failed, "Stopped")
        };
        self.draw(tip, mood, text)
    }

    fn put_all(&mut self, parts: Vec<Part>) {
        if !parts.iter().any(|p| p.which == Which::End) {
            hide(self.end);
        }
        for p in &parts {
            put(self.hwnd(p.which), p.at, p.size, &p.pixels);
        }
        self.drawn = parts;
    }

    fn hwnd(&self, which: Which) -> HWND {
        match which {
            Which::Drop => self.drop,
            Which::End => self.end,
            Which::Label => self.label,
        }
    }

    /// Fly to `mark` (from where the companion is, or from the pointer) and
    /// land there. Returns true while a flight needs `tick`.
    pub fn show(&mut self, mark: &ActionMark) -> bool {
        let parts = self.parts(mark);
        self.fly((mark.x, mark.y), parts, mark.planned_only)
    }

    /// Put one of Guide's drawings on screen. Returns true while a flight
    /// needs `tick` (a pointed-at spot: the companion goes there).
    pub fn show_ink(&mut self, shown: &Shown) -> bool {
        match shown {
            Shown::Point { x, y, label } => {
                let text = if label.is_empty() {
                    "Here".to_string()
                } else {
                    crate::report::clip(label, 60)
                };
                let parts = self.draw((*x, *y), Mood::Pointing, &text);
                self.fly((*x, *y), parts, true)
            }
            Shown::Clear => {
                self.hide();
                self.clear_ink();
                false
            }
            other => {
                if let Some(Picture { at, size, pixels }) = ink::picture(other, self.scale as f64) {
                    if self.ink.len() >= ink::MAX_KEPT {
                        destroy(self.ink.remove(0));
                    }
                    let hwnd = popup();
                    put(hwnd, at, size, &pixels);
                    self.ink.push(hwnd);
                }
                false
            }
        }
    }

    pub fn clear_ink(&mut self) {
        for hwnd in self.ink.drain(..) {
            destroy(hwnd);
        }
    }

    /// One frame of staying beside the pointer, in the colour of `body`.
    /// Out of the way while the companion shows an action.
    pub fn follow(&mut self, body: drop::Body) {
        let Some(pointer) = cursor().filter(|_| self.tip.is_none()) else {
            self.stop_following();
            return;
        };
        let to = (
            pointer.0 + overlay::BESIDE.0 * self.scale as f64,
            pointer.1 + overlay::BESIDE.1 * self.scale as f64,
        );
        let at = self.beside_at.map_or(to, |at| overlay::follow(at, to));
        if self.beside_at == Some(at) && self.beside_body == Some(body) {
            return;
        }
        let k = overlay::UNITS_PX * overlay::BESIDE_SCALE * self.scale;
        let (ox, oy) = drop::tip_offset(k, true);
        let corner = ((at.0 - ox as f64).round() as i32, (at.1 - oy as f64).round() as i32);
        if self.beside_body == Some(body) && self.beside_at.is_some() {
            move_to(self.beside, corner);
        } else {
            let side = drop::canvas(k, true) as i32;
            let mut style = overlay::style(Mood::Pointing);
            style.body = body;
            put(self.beside, corner, (side, side), &drop::pixels(k, style));
            self.beside_body = Some(body);
        }
        self.beside_at = Some(at);
    }

    pub fn stop_following(&mut self) {
        if self.beside_at.take().is_some() {
            hide(self.beside);
            self.beside_body = None;
        }
    }

    /// Fly from where the companion is to `to` and show `parts` (drawn for
    /// there). `slow` as in dry run, so it can be followed.
    fn fly(&mut self, to: (f64, f64), parts: Vec<Part>, slow: bool) -> bool {
        let from = self.tip.or(self.beside_at).or_else(cursor).unwrap_or(to);
        self.stop_following();
        self.tip = Some(to);
        let secs = overlay::flight_time(slow).as_secs_f64();
        let flies = (from.0 - to.0).hypot(from.1 - to.1) >= 4.0 && secs > 0.0;
        if flies {
            // Drawn for the landing spot, shown where the flight starts.
            let (dx, dy) = ((from.0 - to.0).round() as i32, (from.1 - to.1).round() as i32);
            let shifted = parts
                .into_iter()
                .map(|p| Part {
                    at: if p.which == Which::End {
                        p.at
                    } else {
                        (p.at.0 + dx, p.at.1 + dy)
                    },
                    ..p
                })
                .collect();
            self.put_all(shifted);
            for p in &mut self.drawn {
                if p.which != Which::End {
                    p.at = (p.at.0 - dx, p.at.1 - dy);
                }
            }
            self.flight = Some(Flight {
                from,
                to,
                start: Instant::now(),
                secs,
            });
        } else {
            self.put_all(parts);
            self.flight = None;
        }
        flies
    }

    /// Move the Drop and pill (drawn for the landing spot) so the tip is at `tip`.
    fn place(&self, tip: (f64, f64)) {
        let Some(to) = self.tip else { return };
        let (dx, dy) = ((tip.0 - to.0).round() as i32, (tip.1 - to.1).round() as i32);
        for p in self.drawn.iter().filter(|p| p.which != Which::End) {
            move_to(self.hwnd(p.which), (p.at.0 + dx, p.at.1 + dy));
        }
    }

    /// One frame of the flight. Returns true while it is still flying.
    pub fn tick(&mut self) -> bool {
        let Some(f) = &self.flight else { return false };
        let t = f.start.elapsed().as_secs_f64() / f.secs;
        let at = overlay::flight(f.from, f.to, t);
        let done = t >= 1.0;
        self.place(at);
        if done {
            self.flight = None;
        }
        !done
    }

    /// Show how the request ended where the companion last was. False when
    /// it was not on screen.
    pub fn finish(&mut self, ok: bool) -> bool {
        let Some(tip) = self.tip else { return false };
        self.flight = None;
        let parts = self.finish_parts(tip, ok);
        self.put_all(parts);
        true
    }

    /// The word pill: light text and a coloured dot on a dark rounded pill.
    fn pill(&self, text: &str, dot: [u8; 3]) -> Option<(i32, i32, Vec<u8>)> {
        let mut wide: Vec<u16> = text.encode_utf16().collect();
        // SAFETY: GDI drawing into a DIB of our own, released before returning.
        unsafe {
            let dc: HDC = CreateCompatibleDC(None);
            let old_font = SelectObject(dc, self.font.into());
            let mut extent = SIZE::default();
            let _ = GetTextExtentPoint32W(dc, &wide, &mut extent);
            let (pad, dot_d, gap) = (self.px(11.0), self.px(7.0), self.px(7.0));
            let h = extent.cy + self.px(12.0);
            let w = pad + dot_d + gap + extent.cx + pad;
            let info = bitmap_info(w, h);
            let mut bits = std::ptr::null_mut();
            let Ok(bmp) = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0) else {
                SelectObject(dc, old_font);
                let _ = DeleteDC(dc);
                return None;
            };
            let old_bmp = SelectObject(dc, bmp.into());
            let n = (w * h) as usize;
            let buf = std::slice::from_raw_parts_mut(bits as *mut u8, n * 4);
            let bg = palette::PILL;
            for p in buf.chunks_mut(4) {
                p.copy_from_slice(&[bg[2], bg[1], bg[0], 0]);
            }
            SetBkMode(dc, TRANSPARENT);
            SetTextColor(dc, COLORREF(0x00F7_F4F3)); // #F3F4F7, as BGR
            let mut rect = RECT {
                left: pad + dot_d + gap,
                top: 0,
                right: w,
                bottom: h,
            };
            DrawTextW(dc, &mut wide, &mut rect, DT_LEFT | DT_VCENTER | DT_SINGLELINE);
            // GDI leaves alpha alone: round the pill off, add the dot, then
            // premultiply.
            let r = h as f32 / 2.0;
            let (dcx, dcy, dr) = ((pad + dot_d / 2) as f32, h as f32 / 2.0, dot_d as f32 / 2.0);
            let mut pixels = Vec::with_capacity(n * 4);
            for (i, p) in buf.chunks(4).enumerate() {
                let (x, y) = ((i as i32 % w) as f32 + 0.5, (i as i32 / w) as f32 + 0.5);
                let cx = x.clamp(r, w as f32 - r);
                let d = ((x - cx).powi(2) + (y - r).powi(2)).sqrt();
                let a = (r - d + 0.5).clamp(0.0, 1.0) * 0.94;
                let on_dot = (dr - ((x - dcx).powi(2) + (y - dcy).powi(2)).sqrt() + 0.5).clamp(0.0, 1.0);
                let mixc = |c: u8, d: u8| (c as f32 + (d as f32 - c as f32) * on_dot).round() as u8;
                let (b, g, rr) = (mixc(p[0], dot[2]), mixc(p[1], dot[1]), mixc(p[2], dot[0]));
                let pm = |v: u8| (v as f32 * a).round() as u8;
                pixels.extend_from_slice(&[pm(b), pm(g), pm(rr), (a * 255.0).round() as u8]);
            }
            SelectObject(dc, old_bmp);
            SelectObject(dc, old_font);
            let _ = DeleteObject(bmp.into());
            let _ = DeleteDC(dc);
            Some((w, h, pixels))
        }
    }

    pub fn hide(&mut self) {
        self.tip = None;
        self.flight = None;
        for hwnd in [self.drop, self.end, self.label] {
            hide(hwnd);
        }
    }
}

impl Drop for Overlay {
    fn drop(&mut self) {
        self.clear_ink();
        for hwnd in [self.drop, self.end, self.label, self.beside] {
            destroy(hwnd);
        }
    }
}
