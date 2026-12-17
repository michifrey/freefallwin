//! The marker's windows: per-pixel-alpha layered popups that never take
//! focus or clicks (disabled, click-through, so WindowFromPoint and the
//! pointer go to the app below) and that screen capture leaves out, so the
//! model never sees them in its frames.

use freefall_client_core::session::ActionMark;
use windows::Win32::Foundation::{COLORREF, HWND, POINT, RECT, SIZE};
use windows::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION, CreateCompatibleDC,
    CreateDIBSection, DIB_RGB_COLORS, DT_CENTER, DT_SINGLELINE, DT_VCENTER, DeleteDC, DeleteObject, DrawTextW,
    GetTextExtentPoint32W, HDC, HFONT, SelectObject, SetBkMode, SetTextColor, TRANSPARENT,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::w;

use crate::overlay;

/// Which of the marker's windows a part goes on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Which {
    Ring,
    End,
    Label,
}

/// One drawn piece of the marker: premultiplied BGRA, top row first,
/// `size.0`×`size.1` pixels with the top left corner at `at`.
pub struct Part {
    pub which: Which,
    pub at: (i32, i32),
    pub size: (i32, i32),
    pub pixels: Vec<u8>,
}

pub struct Overlay {
    ring: HWND,
    end: HWND,
    label: HWND,
    scale: f32,
    font: HFONT,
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

impl Overlay {
    pub fn new(scale: f32, font: HFONT) -> Overlay {
        Overlay {
            ring: popup(),
            end: popup(),
            label: popup(),
            scale,
            font,
        }
    }

    fn px(&self, v: u32) -> u32 {
        ((v as f32) * self.scale).round().max(1.0) as u32
    }

    /// What the marker draws for `mark`, in screen pixels: the ring, the
    /// drag's end ring, the label. `show` puts these on screen; a screenshot
    /// can lay them over a capture, which leaves the real windows out.
    pub fn parts(&self, mark: &ActionMark) -> Vec<Part> {
        let mut parts = Vec::new();
        let rgb = overlay::color(mark.planned_only);
        let size = self.px(overlay::RING);
        let at = overlay::centred(mark.x, mark.y, size);
        parts.push(Part {
            which: Which::Ring,
            at,
            size: (size as i32, size as i32),
            pixels: overlay::ring_pixels(size, rgb),
        });
        if let Some((x, y)) = mark.to {
            let end = self.px(overlay::END_RING);
            parts.push(Part {
                which: Which::End,
                at: overlay::centred(x, y, end),
                size: (end as i32, end as i32),
                pixels: overlay::ring_pixels(end, rgb),
            });
        }
        let text = overlay::label(mark);
        if let Some((w, h, pixels)) = self.text_pixels(&text, rgb) {
            let x = (mark.x - w as f64 / 2.0).round() as i32;
            let y = at.1 + size as i32 + self.px(4) as i32;
            parts.push(Part {
                which: Which::Label,
                at: (x, y),
                size: (w, h),
                pixels,
            });
        }
        parts
    }

    pub fn show(&self, mark: &ActionMark) {
        if mark.to.is_none() {
            hide(self.end);
        }
        for p in self.parts(mark) {
            let hwnd = match p.which {
                Which::Ring => self.ring,
                Which::End => self.end,
                Which::Label => self.label,
            };
            put(hwnd, p.at, p.size, &p.pixels);
        }
    }

    /// The label as a rounded-off pill: white text on the marker colour.
    fn text_pixels(&self, text: &str, rgb: [u8; 3]) -> Option<(i32, i32, Vec<u8>)> {
        let mut wide: Vec<u16> = text.encode_utf16().collect();
        // SAFETY: GDI drawing into a DIB of our own, released before returning.
        unsafe {
            let dc: HDC = CreateCompatibleDC(None);
            let old_font = SelectObject(dc, self.font.into());
            let mut extent = SIZE::default();
            let _ = GetTextExtentPoint32W(dc, &wide, &mut extent);
            let pad = self.px(8) as i32;
            let (w, h) = (extent.cx + 2 * pad, extent.cy + self.px(6) as i32);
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
            for p in buf.chunks_mut(4) {
                p.copy_from_slice(&[rgb[2], rgb[1], rgb[0], 0]);
            }
            SetBkMode(dc, TRANSPARENT);
            SetTextColor(dc, COLORREF(0x00FF_FFFF));
            let mut rect = RECT {
                left: 0,
                top: 0,
                right: w,
                bottom: h,
            };
            DrawTextW(dc, &mut wide, &mut rect, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
            // GDI leaves alpha alone: make the pill opaque, with clipped
            // corners, then premultiply.
            let r = h as f32 / 2.0;
            let mut pixels = Vec::with_capacity(n * 4);
            for (i, p) in buf.chunks(4).enumerate() {
                let (x, y) = ((i as i32 % w) as f32 + 0.5, (i as i32 / w) as f32 + 0.5);
                let cx = x.clamp(r, w as f32 - r);
                let d = ((x - cx).powi(2) + (y - r).powi(2)).sqrt();
                let a = (r - d + 0.5).clamp(0.0, 1.0) * 0.94;
                let pm = |v: u8| (v as f32 * a).round() as u8;
                pixels.extend_from_slice(&[pm(p[0]), pm(p[1]), pm(p[2]), (a * 255.0).round() as u8]);
            }
            SelectObject(dc, old_bmp);
            SelectObject(dc, old_font);
            let _ = DeleteObject(bmp.into());
            let _ = DeleteDC(dc);
            Some((w, h, pixels))
        }
    }

    pub fn hide(&self) {
        for hwnd in [self.ring, self.end, self.label] {
            hide(hwnd);
        }
    }
}

fn hide(hwnd: HWND) {
    // SAFETY: hides our own window.
    unsafe {
        let _ = ShowWindow(hwnd, SW_HIDE);
    }
}

impl Drop for Overlay {
    fn drop(&mut self) {
        for hwnd in [self.ring, self.end, self.label] {
            // SAFETY: destroys our own windows on the thread that made them.
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
        }
    }
}
