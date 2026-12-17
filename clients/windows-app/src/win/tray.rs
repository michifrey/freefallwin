//! The notification-area icon: its picture and tooltip follow the app's
//! phase; finished requests show as a notification.

use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateBitmap, CreateDIBSection, DIB_RGB_COLORS, DeleteObject, HBITMAP,
};
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_ERROR, NIIF_INFO, NIM_ADD, NIM_DELETE, NIM_MODIFY, NIM_SETVERSION,
    NOTIFYICON_VERSION_4, NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::{CreateIconIndirect, DestroyIcon, HICON, ICONINFO};

use crate::icon;
use crate::state::Phase;

const ID: u32 = 1;

pub struct Tray {
    hwnd: HWND,
    icons: [HICON; 4],
}

fn copy(dst: &mut [u16], text: &str) {
    let w: Vec<u16> = text.encode_utf16().take(dst.len() - 1).collect();
    dst[..w.len()].copy_from_slice(&w);
    dst[w.len()] = 0;
}

fn phase_index(p: Phase) -> usize {
    match p {
        Phase::Starting => 0,
        Phase::Idle => 1,
        Phase::Recording => 2,
        Phase::Working => 3,
    }
}

/// An HICON from the drawn pixels.
fn make_icon(size: u32, phase: Phase) -> HICON {
    let px = icon::pixels(size, icon::color(phase));
    // SAFETY: GDI objects are created, copied into and released here; the
    // icon keeps its own copies.
    unsafe {
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: size as i32,
                biHeight: -(size as i32), // top row first
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        let Ok(color) = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0) else {
            return HICON::default();
        };
        std::ptr::copy_nonoverlapping(px.as_ptr(), bits as *mut u8, px.len());
        let mask: HBITMAP = CreateBitmap(size as i32, size as i32, 1, 1, None);
        let ii = ICONINFO {
            fIcon: true.into(),
            hbmMask: mask,
            hbmColor: color,
            ..Default::default()
        };
        let icon = CreateIconIndirect(&ii).unwrap_or_default();
        let _ = DeleteObject(color.into());
        let _ = DeleteObject(mask.into());
        icon
    }
}

impl Tray {
    pub fn add(hwnd: HWND, callback: u32, size: u32) -> Tray {
        let icons = [Phase::Starting, Phase::Idle, Phase::Recording, Phase::Working].map(|p| make_icon(size, p));
        let tray = Tray { hwnd, icons };
        let mut nid = tray.data();
        nid.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
        nid.uCallbackMessage = callback;
        nid.hIcon = icons[0];
        copy(&mut nid.szTip, "Freefall: starting the brain…");
        // SAFETY: plain shell calls with a filled struct.
        unsafe {
            let _ = Shell_NotifyIconW(NIM_ADD, &nid);
            nid.Anonymous.uVersion = NOTIFYICON_VERSION_4;
            let _ = Shell_NotifyIconW(NIM_SETVERSION, &nid);
        }
        tray
    }

    fn data(&self) -> NOTIFYICONDATAW {
        NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.hwnd,
            uID: ID,
            ..Default::default()
        }
    }

    pub fn show(&self, phase: Phase, tip: &str) {
        let mut nid = self.data();
        nid.uFlags = NIF_ICON | NIF_TIP;
        nid.hIcon = self.icons[phase_index(phase)];
        copy(&mut nid.szTip, tip);
        // SAFETY: as in `add`.
        unsafe {
            let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
        }
    }

    pub fn notify(&self, title: &str, body: &str, error: bool) {
        let mut nid = self.data();
        nid.uFlags = NIF_INFO;
        nid.dwInfoFlags = if error { NIIF_ERROR } else { NIIF_INFO };
        copy(&mut nid.szInfoTitle, title);
        copy(&mut nid.szInfo, body);
        // SAFETY: as in `add`.
        unsafe {
            let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
        }
    }

    /// Re-add after Explorer restarts (TaskbarCreated).
    pub fn readd(&self, callback: u32, phase: Phase) {
        let mut nid = self.data();
        nid.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
        nid.uCallbackMessage = callback;
        nid.hIcon = self.icons[phase_index(phase)];
        copy(&mut nid.szTip, "Freefall");
        // SAFETY: as in `add`.
        unsafe {
            let _ = Shell_NotifyIconW(NIM_ADD, &nid);
            nid.Anonymous.uVersion = NOTIFYICON_VERSION_4;
            let _ = Shell_NotifyIconW(NIM_SETVERSION, &nid);
        }
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        let nid = self.data();
        // SAFETY: removes our own icon and frees our own icon handles.
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
            for i in self.icons {
                if !i.is_invalid() {
                    let _ = DestroyIcon(i);
                }
            }
        }
    }
}
