//! The panel window: a borderless popup by the tray that hosts the page
//! (`ui/panel.html`) in Microsoft Edge WebView2.
//!
//! WebView2 calls back on this (the UI) thread. Its callbacks never touch the
//! app: they queue what happened here and post `WM_PANEL` to the app window,
//! which drains the queue while it holds the app. The page loads from a
//! string; it cannot navigate anywhere, open windows, show dev tools or a
//! context menu.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::path::Path;

use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{
    CoTaskMemPWSTR, CreateCoreWebView2ControllerCompletedHandler, CreateCoreWebView2EnvironmentCompletedHandler,
    NavigationStartingEventHandler, NewWindowRequestedEventHandler, ProcessFailedEventHandler,
    WebMessageReceivedEventHandler,
};
use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, PWSTR, w};

use super::wide;

/// Posted to the app window when the queue below has something.
pub const WM_PANEL: u32 = WM_APP + 5;
/// The panel's width in CSS (96 dpi) pixels.
const WIDTH: f64 = 360.0;
const MARGIN: f64 = 12.0;

pub enum Event {
    Environment(Result<ICoreWebView2Environment, String>),
    Controller(Result<ICoreWebView2Controller, String>),
    /// A message from the page (JSON text).
    Page(String),
    /// The page's process went away; the app falls back to its plain forms.
    Crashed,
}

thread_local! {
    static INBOX: RefCell<VecDeque<Event>> = const { RefCell::new(VecDeque::new()) };
}

fn queue(app: isize, e: Event) {
    INBOX.with(|q| q.borrow_mut().push_back(e));
    // SAFETY: posts to the app's own window on this thread.
    unsafe {
        let _ = PostMessageW(Some(HWND(app as *mut _)), WM_PANEL, WPARAM(0), LPARAM(0));
    }
}

/// Take what the callbacks queued.
pub fn drain() -> Vec<Event> {
    INBOX.with(|q| q.borrow_mut().drain(..).collect())
}

pub struct Panel {
    hwnd: HWND,
    app: HWND,
    controller: Option<ICoreWebView2Controller>,
    webview: Option<ICoreWebView2>,
    /// Content height from the page, in CSS pixels.
    height: f64,
    /// The latest message for the page, held until it says it is ready.
    pending: Option<String>,
    page_ready: bool,
    failed: Option<String>,
}

fn hr(e: windows::core::Error) -> String {
    format!("WebView2: {e}")
}

impl Panel {
    /// Make the (hidden) window and start WebView2 in it. WebView2 keeps its
    /// profile in `data` (under %LOCALAPPDATA%; the install folder is not
    /// writable). Ready when `Event::Controller` comes back Ok.
    pub fn create(app: HWND, class: PCWSTR, data: Option<&Path>) -> Panel {
        // SAFETY: our own popup of a class the app registered.
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
                class,
                w!("Freefall"),
                WS_POPUP | WS_CLIPCHILDREN,
                0,
                0,
                1,
                1,
                None,
                None,
                None,
                None,
            )
            .unwrap_or_default()
        };
        let mut panel = Panel {
            hwnd,
            app,
            controller: None,
            webview: None,
            height: 420.0,
            pending: None,
            page_ready: false,
            failed: None,
        };
        if hwnd.is_invalid() {
            panel.failed = Some("cannot create the panel window".into());
            return panel;
        }
        // SAFETY: plain DWM attribute on our own window (Windows 11 rounds
        // it; older Windows ignores the call).
        unsafe {
            let round = DWMWCP_ROUND;
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                &round as *const _ as *const _,
                std::mem::size_of_val(&round) as u32,
            );
        }
        let app_id = app.0 as isize;
        let data = data.map(|p| wide(&p.to_string_lossy()));
        let handler = CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(move |result, env| {
            let env = result
                .map_err(hr)
                .and_then(|_| env.ok_or_else(|| "WebView2: no environment".into()));
            queue(app_id, Event::Environment(env));
            Ok(())
        }));
        // SAFETY: starts WebView2; the handler runs later on this thread.
        let started = unsafe {
            CreateCoreWebView2EnvironmentWithOptions(
                PCWSTR::null(),
                data.as_ref().map_or(PCWSTR::null(), |d| PCWSTR(d.as_ptr())),
                None::<&ICoreWebView2EnvironmentOptions>,
                &handler,
            )
        };
        if let Err(e) = started {
            // Most often: no WebView2 Runtime on this computer.
            panel.failed = Some(hr(e));
        }
        panel
    }

    pub fn hwnd(&self) -> HWND {
        self.hwnd
    }

    /// Why the panel cannot be used (the app then uses its plain forms).
    pub fn failed(&self) -> Option<&str> {
        self.failed.as_deref()
    }

    pub fn ready(&self) -> bool {
        self.webview.is_some() && self.failed.is_none()
    }

    /// Handle one queued event. Page messages come back for the app.
    pub fn on_event(&mut self, e: Event) -> Option<String> {
        match e {
            Event::Environment(Ok(env)) => {
                let app_id = self.app.0 as isize;
                let handler = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(move |result, c| {
                    let c = result
                        .map_err(hr)
                        .and_then(|_| c.ok_or_else(|| "WebView2: no controller".into()));
                    queue(app_id, Event::Controller(c));
                    Ok(())
                }));
                // SAFETY: as above.
                if let Err(e) = unsafe { env.CreateCoreWebView2Controller(self.hwnd, &handler) } {
                    self.failed = Some(hr(e));
                }
                None
            }
            Event::Environment(Err(e)) | Event::Controller(Err(e)) => {
                self.failed = Some(e);
                None
            }
            Event::Controller(Ok(c)) => {
                if let Err(e) = self.set_up(c) {
                    self.failed = Some(hr(e));
                }
                None
            }
            Event::Page(json) => Some(json),
            Event::Crashed => {
                self.failed = Some("the panel's page stopped".into());
                self.hide();
                None
            }
        }
    }

    fn set_up(&mut self, controller: ICoreWebView2Controller) -> windows::core::Result<()> {
        let app_id = self.app.0 as isize;
        // SAFETY: WebView2 calls on our own controller and view, on this thread.
        unsafe {
            let webview = controller.CoreWebView2()?;
            let settings = webview.Settings()?;
            settings.SetAreDevToolsEnabled(false)?;
            settings.SetAreDefaultContextMenusEnabled(false)?;
            settings.SetAreDefaultScriptDialogsEnabled(false)?;
            settings.SetIsStatusBarEnabled(false)?;
            settings.SetIsZoomControlEnabled(false)?;
            settings.SetIsBuiltInErrorPageEnabled(false)?;
            settings.SetIsWebMessageEnabled(true)?;
            if let Ok(s3) = windows::core::Interface::cast::<ICoreWebView2Settings3>(&settings) {
                // No reload, find, print or zoom keys in a panel.
                let _ = s3.SetAreBrowserAcceleratorKeysEnabled(false);
            }
            if let Ok(c2) = windows::core::Interface::cast::<ICoreWebView2Controller2>(&controller) {
                // No white flash before the page paints (dark panels too).
                let _ = c2.SetDefaultBackgroundColor(COREWEBVIEW2_COLOR { A: 0, R: 0, G: 0, B: 0 });
            }
            let mut token = 0i64;
            webview.add_WebMessageReceived(
                &WebMessageReceivedEventHandler::create(Box::new(move |_, args| {
                    if let Some(args) = args {
                        let mut text = PWSTR::null();
                        // Strings only: the page sends JSON.stringify(...).
                        if args.TryGetWebMessageAsString(&mut text).is_ok() {
                            let text = CoTaskMemPWSTR::from(text).to_string();
                            queue(app_id, Event::Page(text));
                        }
                    }
                    Ok(())
                })),
                &mut token,
            )?;
            webview.add_NavigationStarting(
                &NavigationStartingEventHandler::create(Box::new(|_, args| {
                    if let Some(args) = args {
                        let mut uri = PWSTR::null();
                        let _ = args.Uri(&mut uri);
                        let uri = CoTaskMemPWSTR::from(uri).to_string();
                        // Only the page itself, loaded from a string.
                        if !(uri.starts_with("data:") || uri == "about:blank") {
                            args.SetCancel(true)?;
                        }
                    }
                    Ok(())
                })),
                &mut token,
            )?;
            webview.add_NewWindowRequested(
                &NewWindowRequestedEventHandler::create(Box::new(|_, args| {
                    if let Some(args) = args {
                        args.SetHandled(true)?;
                    }
                    Ok(())
                })),
                &mut token,
            )?;
            webview.add_ProcessFailed(
                &ProcessFailedEventHandler::create(Box::new(move |_, _| {
                    queue(app_id, Event::Crashed);
                    Ok(())
                })),
                &mut token,
            )?;
            let page = wide(crate::panel::PAGE);
            webview.NavigateToString(PCWSTR(page.as_ptr()))?;
            self.webview = Some(webview);
            self.controller = Some(controller);
        }
        self.fit();
        Ok(())
    }

    /// The page has said it is ready.
    pub fn page_loaded(&self) -> bool {
        self.page_ready
    }

    /// The page loaded and listens: send it what it missed.
    pub fn page_ready(&mut self) {
        self.page_ready = true;
        if let Some(json) = self.pending.take() {
            self.post(&json);
        }
    }

    /// Send the page a message (JSON). Kept for later until the page is ready.
    pub fn post(&mut self, json: &str) {
        match (&self.webview, self.page_ready) {
            (Some(w), true) => {
                let text = wide(json);
                // SAFETY: a plain call on our own view.
                unsafe {
                    let _ = w.PostWebMessageAsString(PCWSTR(text.as_ptr()));
                }
            }
            _ => self.pending = Some(json.to_string()),
        }
    }

    fn scale(&self) -> f64 {
        // SAFETY: plain query on our own window.
        let dpi = unsafe { GetDpiForWindow(self.hwnd) };
        if dpi == 0 { 1.0 } else { dpi as f64 / 96.0 }
    }

    /// The work area of the screen the pointer is on.
    fn work_area() -> RECT {
        // SAFETY: plain cursor and monitor queries.
        unsafe {
            let mut p = POINT::default();
            let _ = GetCursorPos(&mut p);
            let monitor = MonitorFromPoint(p, MONITOR_DEFAULTTONEAREST);
            let mut info = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            let _ = GetMonitorInfoW(monitor, &mut info);
            info.rcWork
        }
    }

    /// Size and place the window: bottom right of the work area, by the
    /// tray (top right when the taskbar is at the top).
    fn fit(&self) {
        let k = self.scale();
        let (w, h) = ((WIDTH * k).round() as i32, (self.height * k).round() as i32);
        let area = Self::work_area();
        let m = (MARGIN * k).round() as i32;
        let x = area.right - w - m;
        let y = if area.top > 0 && area.bottom - area.top < h + 2 * m {
            area.top + m
        } else {
            area.bottom - h - m
        };
        // SAFETY: moves our own window and sizes the view to fill it.
        unsafe {
            let _ = SetWindowPos(self.hwnd, Some(HWND_TOPMOST), x, y, w, h, SWP_NOACTIVATE);
            if let Some(c) = &self.controller {
                let _ = c.SetBounds(RECT {
                    left: 0,
                    top: 0,
                    right: w,
                    bottom: h,
                });
            }
        }
    }

    /// The page's content height changed (CSS pixels).
    pub fn set_height(&mut self, px: f64) {
        let px = px.clamp(120.0, 900.0);
        if (px - self.height).abs() >= 1.0 {
            self.height = px;
            self.fit();
        }
    }

    pub fn visible(&self) -> bool {
        // SAFETY: plain query on our own window.
        unsafe { IsWindowVisible(self.hwnd).as_bool() }
    }

    pub fn show(&mut self) {
        if !self.ready() {
            return;
        }
        self.fit();
        // SAFETY: shows and focuses our own window and view.
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_SHOW);
            let _ = SetForegroundWindow(self.hwnd);
            if let Some(c) = &self.controller {
                let _ = c.SetIsVisible(true);
                let _ = c.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC);
            }
        }
    }

    /// Show it without taking the keyboard: whatever the user types goes on
    /// where they were.
    pub fn show_quietly(&mut self) {
        if !self.ready() || self.visible() {
            return;
        }
        self.fit();
        // SAFETY: shows our own window and view.
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
            if let Some(c) = &self.controller {
                let _ = c.SetIsVisible(true);
            }
        }
    }

    pub fn hide(&self) {
        // SAFETY: hides our own window.
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
    }
}

impl Drop for Panel {
    fn drop(&mut self) {
        // SAFETY: closes our own view and window on the thread that made them.
        unsafe {
            if let Some(c) = self.controller.take() {
                let _ = c.Close();
            }
            let _ = DestroyWindow(self.hwnd);
        }
    }
}
