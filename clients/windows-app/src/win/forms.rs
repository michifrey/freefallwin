//! The two small windows: the ask box (type a request) and Settings.
//! Plain Win32 controls; the app's window procedure handles their commands.

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Gdi::{CreateFontIndirectW, HFONT};
use windows::Win32::UI::HiDpi::GetDpiForSystem;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, w};

use super::wide;
use crate::providers::PROVIDERS;
use crate::settings::Settings;

pub const ID_OK: i32 = 1; // IDOK: Enter
pub const ID_CANCEL: i32 = 2; // IDCANCEL: Esc
pub const ID_ASK_TEXT: i32 = 101;
pub const ID_PROVIDER: i32 = 201;
pub const ID_MODEL: i32 = 202;
pub const ID_KEY: i32 = 203;
pub const ID_PRIVATE: i32 = 204;
pub const ID_LANGUAGE: i32 = 205;
pub const ID_TALK: i32 = 206;
pub const ID_ASK_KEY: i32 = 207;
pub const ID_FORGET_KEY: i32 = 208;
pub const ID_KEY_NOTE: i32 = 209;
pub const ID_STATUS: i32 = 210;

pub struct Look {
    pub scale: f32,
    pub font: HFONT,
}

impl Look {
    pub fn system() -> Look {
        // SAFETY: plain system queries; the font lives for the app's lifetime.
        unsafe {
            let scale = GetDpiForSystem() as f32 / 96.0;
            let mut m = NONCLIENTMETRICSW {
                cbSize: std::mem::size_of::<NONCLIENTMETRICSW>() as u32,
                ..Default::default()
            };
            let _ = SystemParametersInfoW(
                SPI_GETNONCLIENTMETRICS,
                m.cbSize,
                Some(&mut m as *mut _ as *mut _),
                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
            );
            Look {
                scale,
                font: CreateFontIndirectW(&m.lfMessageFont),
            }
        }
    }

    fn px(&self, v: i32) -> i32 {
        (v as f32 * self.scale).round() as i32
    }

    /// A child control at (x, y, w, h) in 96-dpi units.
    #[allow(clippy::too_many_arguments)]
    pub fn control(
        &self,
        parent: HWND,
        class: PCWSTR,
        text: &str,
        style: u32,
        (x, y, w, h): (i32, i32, i32, i32),
        id: i32,
    ) -> HWND {
        let text = wide(text);
        // SAFETY: creates a child of our own window.
        unsafe {
            let hwnd = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                class,
                PCWSTR(text.as_ptr()),
                WINDOW_STYLE(style) | WS_CHILD | WS_VISIBLE,
                self.px(x),
                self.px(y),
                self.px(w),
                self.px(h),
                Some(parent),
                Some(HMENU(id as isize as *mut _)),
                None,
                None,
            )
            .unwrap_or_default();
            SendMessageW(hwnd, WM_SETFONT, Some(WPARAM(self.font.0 as usize)), Some(LPARAM(1)));
            hwnd
        }
    }

    /// A top-level tool window of `class`, centred on the primary screen.
    pub fn window(&self, class: PCWSTR, title: &str, w: i32, h: i32) -> HWND {
        let title = wide(title);
        // SAFETY: plain window creation; the class is registered by the app.
        unsafe {
            let style = WS_CAPTION | WS_SYSMENU;
            // The same styles here and below, or the frame eats into the
            // client area and the right-hand column is cut off.
            let ex = WS_EX_TOPMOST | WS_EX_DLGMODALFRAME;
            let mut rect = windows::Win32::Foundation::RECT {
                left: 0,
                top: 0,
                right: self.px(w),
                bottom: self.px(h),
            };
            let _ = AdjustWindowRectEx(&mut rect, style, false, ex);
            let (ww, wh) = (rect.right - rect.left, rect.bottom - rect.top);
            let x = (GetSystemMetrics(SM_CXSCREEN) - ww) / 2;
            let y = (GetSystemMetrics(SM_CYSCREEN) - wh) / 3;
            CreateWindowExW(
                ex,
                class,
                PCWSTR(title.as_ptr()),
                style,
                x,
                y,
                ww,
                wh,
                None,
                None,
                None,
                None,
            )
            .unwrap_or_default()
        }
    }
}

const ES_AUTOHSCROLL: u32 = 0x80;
const ES_PASSWORD: u32 = 0x20;
const BS_DEFPUSHBUTTON: u32 = 0x1;
const CBS_DROPDOWNLIST: u32 = 0x3;
const EDIT: u32 = WS_BORDER.0 | WS_TABSTOP.0 | ES_AUTOHSCROLL;

pub fn text(hwnd: HWND) -> String {
    // SAFETY: reads a window's text into a buffer of the length it reports.
    unsafe {
        let n = GetWindowTextLengthW(hwnd).max(0) as usize;
        let mut buf = vec![0u16; n + 1];
        let got = GetWindowTextW(hwnd, &mut buf).max(0) as usize;
        String::from_utf16_lossy(&buf[..got])
    }
}

pub fn set_text(hwnd: HWND, value: &str) {
    let v = wide(value);
    // SAFETY: sets our own control's text.
    unsafe {
        let _ = SetWindowTextW(hwnd, PCWSTR(v.as_ptr()));
    }
}

pub fn item(form: HWND, id: i32) -> HWND {
    // SAFETY: looks up our own child control.
    unsafe { GetDlgItem(Some(form), id).unwrap_or_default() }
}

pub fn show(form: HWND, focus: i32) {
    // SAFETY: shows our own window and gives it the keyboard.
    unsafe {
        let _ = ShowWindow(form, SW_SHOW);
        let _ = SetForegroundWindow(form);
        let _ = windows::Win32::UI::Input::KeyboardAndMouse::SetFocus(Some(item(form, focus)));
    }
}

/// The ask box: one line of text, Send and Cancel.
pub fn ask(look: &Look, class: PCWSTR, hint: &str) -> HWND {
    let form = look.window(class, "Ask Freefall", 460, 112);
    look.control(form, w!("STATIC"), hint, 0, (12, 10, 436, 18), -1);
    look.control(form, w!("EDIT"), "", EDIT, (12, 32, 436, 24), ID_ASK_TEXT);
    let button = WS_TABSTOP.0;
    look.control(
        form,
        w!("BUTTON"),
        "Send",
        button | BS_DEFPUSHBUTTON,
        (268, 72, 86, 28),
        ID_OK,
    );
    look.control(form, w!("BUTTON"), "Cancel", button, (362, 72, 86, 28), ID_CANCEL);
    form
}

/// Settings: model, key, private app, language and shortcuts.
pub fn settings(look: &Look, class: PCWSTR, s: &Settings) -> HWND {
    let form = look.window(class, "Freefall Settings", 480, 446);
    let mut y = 12;
    let mut row = |label: &str, id: i32, style: u32, value: &str, help: &str| {
        look.control(form, w!("STATIC"), label, 0, (12, y + 4, 150, 20), -1);
        let class = if id == ID_PROVIDER { w!("COMBOBOX") } else { w!("EDIT") };
        let h = if id == ID_PROVIDER { 200 } else { 24 };
        look.control(form, class, value, style, (166, y, 302, h), id);
        if !help.is_empty() {
            let note_id = if id == ID_KEY { ID_KEY_NOTE } else { -1 };
            look.control(form, w!("STATIC"), help, 0, (166, y + 26, 302, 18), note_id);
            y += 20;
        }
        y += 34;
    };
    row(
        "Provider",
        ID_PROVIDER,
        CBS_DROPDOWNLIST | WS_TABSTOP.0 | WS_VSCROLL.0,
        "",
        "",
    );
    row(
        "Model (vendor:model)",
        ID_MODEL,
        EDIT,
        &s.provider,
        "Empty: the brain's default model.",
    );
    row("API key", ID_KEY, EDIT | ES_PASSWORD, "", "");
    row(
        "Private app",
        ID_PRIVATE,
        EDIT,
        &s.private_app,
        "e.g. notepad. Empty: the whole primary screen.",
    );
    row(
        "Spoken language",
        ID_LANGUAGE,
        EDIT,
        &s.stt_language,
        "e.g. de. Empty: detected.",
    );
    row("Hold to talk", ID_TALK, EDIT, &s.talk_hotkey, "");
    row("Type a request", ID_ASK_KEY, EDIT, &s.ask_hotkey, "");
    look.control(form, w!("STATIC"), "", 0, (12, y, 456, 20), ID_STATUS);
    y += 24;
    let button = WS_TABSTOP.0;
    look.control(
        form,
        w!("BUTTON"),
        "Forget saved key",
        button,
        (12, y + 8, 140, 28),
        ID_FORGET_KEY,
    );
    look.control(
        form,
        w!("BUTTON"),
        "Save",
        button | BS_DEFPUSHBUTTON,
        (288, y + 8, 86, 28),
        ID_OK,
    );
    look.control(form, w!("BUTTON"), "Cancel", button, (382, y + 8, 86, 28), ID_CANCEL);
    let combo = item(form, ID_PROVIDER);
    for p in PROVIDERS {
        let name = wide(p.name);
        // SAFETY: fills our own combo box.
        unsafe {
            SendMessageW(combo, CB_ADDSTRING, None, Some(LPARAM(name.as_ptr() as isize)));
        }
    }
    select_provider(form, crate::providers::index_for(&s.provider));
    form
}

pub fn select_provider(form: HWND, index: usize) {
    // SAFETY: selects in our own combo box.
    unsafe {
        SendMessageW(item(form, ID_PROVIDER), CB_SETCURSEL, Some(WPARAM(index)), None);
    }
}

pub fn selected_provider(form: HWND) -> usize {
    // SAFETY: reads our own combo box.
    let i = unsafe { SendMessageW(item(form, ID_PROVIDER), CB_GETCURSEL, None, None).0 };
    usize::try_from(i).unwrap_or(0).min(PROVIDERS.len() - 1)
}
