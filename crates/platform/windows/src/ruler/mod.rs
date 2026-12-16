//! ScreenRuler's application-window callbacks. The controller owns the choices
//! for an open session. The surfaces, HWNDs and timers stay on their UI thread.
mod capture;
mod copy;
mod display_list;
mod input;
mod paint;
mod session;
mod surface;
mod toolbar;

use super::{fault::Fault, wide};
use capture::Display;
pub use display_list::{dispatch, take_update, toolbar_model};
use display_list::{refresh_toolbar, show_tolerance};
use input::{on_key, on_wheel, overlay_proc};
use paint::{redraw, request_refresh};
use powerkit_app::controller::screen_ruler::{Capture, Controller, Settings};
use powerkit_app::view::ruler::{Action, Model, Notice, Row, shortcut};
use powerkit_core::{
    locale::UiLanguage,
    screen_ruler::{
        BoundsRight, FEET_HALF, LineStyle, Marks, Mode, Span, clipboard_text_by_display,
        detect_for_mode, escape_copies, overlay_label,
    },
    settings::{AppTheme, Preferences},
};
use session::{Monitor, Session};
use std::{
    cell::RefCell,
    io,
    ptr::{null, null_mut},
};
use surface::Dib;
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    UI::{
        HiDpi::*,
        Input::KeyboardAndMouse::{
            GetCapture, GetKeyState, ReleaseCapture, SetCapture, VK_CONTROL, VK_ESCAPE,
        },
        WindowsAndMessaging::*,
    },
};

/// Continuous capture belongs to the application window.
pub const TIMER: usize = 4;
/// Reserve private timer IDs away from the host window's own timers.
const TIMER_PAINT: usize = 0x504b01;
const TIMER_COPY: usize = 0x504b02;
const TIMER_NOTICE: usize = 0x504b03;
/// Report errors outside the window procedure, once overlays are gone.
pub const ENDED: u32 = WM_APP + 12;
pub const DISPLAY_CHANGED: u32 = WM_APP + 13;
pub const UPDATED: u32 = WM_APP + 18;
const OVERLAY_CLASS: &str = "PowerKit.ScreenRuler.Overlay";
const WDA_EXCLUDEFROMCAPTURE: u32 = 0x11;

thread_local! {
    static RULER: RefCell<Ruler> = RefCell::new(Ruler::default());
}

struct Ruler {
    app: HWND,
    settings: Settings,
    language: UiLanguage,
    theme: AppTheme,
    /// Borrowed from the WinUI host until WM_NCDESTROY.
    toolbar: HWND,
    notice: Option<Notice>,
    update_pending: bool,
    session: Option<Session>,
    /// The last drag position lives only until PowerKit exits.
    toolbar_at: Option<POINT>,
    failure: Option<io::Error>,
}

impl Default for Ruler {
    fn default() -> Self {
        Self {
            app: null_mut(),
            settings: Settings::from(&Preferences::default()),
            language: UiLanguage::default(),
            theme: AppTheme::System,
            toolbar: null_mut(),
            notice: None,
            update_pending: false,
            session: None,
            toolbar_at: None,
            failure: None,
        }
    }
}

/// Keep this borrow out of calls which can dispatch window messages.
fn with_session<T>(change: impl FnOnce(&mut Session) -> T) -> Option<T> {
    RULER.with(|ruler| ruler.borrow_mut().session.as_mut().map(change))
}

fn session_toolbar() -> HWND {
    with_session(|s| s.toolbar).unwrap_or(null_mut())
}

pub fn apply_prefs(prefs: &Preferences) {
    let settings = Settings::from(prefs);
    let language = super::language::resolve(prefs.language);
    let (before, presentation_changed) = RULER.with(|ruler| {
        let mut ruler = ruler.borrow_mut();
        let before = std::mem::replace(&mut ruler.settings, settings);
        let previous = std::mem::replace(&mut ruler.language, language);
        let theme = std::mem::replace(&mut ruler.theme, prefs.theme);
        (before, previous != language || theme != prefs.theme)
    });
    if presentation_changed || before != settings {
        refresh_toolbar();
    }
    if before.tolerance != settings.tolerance || !settings.copy_feedback && before.copy_feedback {
        display_list::dismiss_notice();
    }
    if before == settings {
        return;
    }
    let changed_capture = with_session(|s| {
        let before_capture = s.state.capture();
        let periodic = s.state.periodic_capture();
        if before.tolerance != settings.tolerance {
            s.wheel = input::Wheel::default();
        }
        s.state.apply(settings);
        before_capture != s.state.capture() || periodic != s.state.periodic_capture()
    });
    match changed_capture {
        Some(true) => session::reconfigure(),
        Some(false) => redraw(),
        None => {}
    }
}

pub fn listen(app: HWND) {
    RULER.with(|ruler| ruler.borrow_mut().app = app);
}

pub fn suspend() {
    end_session();
}

pub fn shutdown() {
    suspend();
    RULER.with(|ruler| ruler.borrow_mut().app = null_mut());
}

pub fn active() -> bool {
    RULER.with(|ruler| ruler.borrow().session.is_some())
}

pub fn toggle(toolbar: HWND) -> io::Result<()> {
    if active() {
        end_session();
        return Ok(());
    }
    display_list::dismiss_notice();
    toolbar::attach(toolbar)?;
    session::open(None)
}

pub fn take_failure() -> Option<io::Error> {
    RULER.with(|ruler| ruler.borrow_mut().failure.take())
}

/// Multiple overlays can receive DPI changes in the same broadcast.
fn request_display_change() {
    if with_session(|s| !std::mem::replace(&mut s.rebuilding, true)) == Some(true) {
        notify_app(DISPLAY_CHANGED);
    }
}

pub fn on_display_change() {
    if with_session(|s| s.rebuilding) != Some(true) {
        return;
    }
    if let Some(state) = session::close()
        && let Err(error) = session::open(Some(state))
    {
        fail(error);
    }
}

pub fn on_timer() {
    if with_session(|s| s.state.periodic_capture()) == Some(true) {
        paint::refresh();
    }
}

fn select_tool(mode: Mode) {
    toolbar::resume_measurement();
    input::cancel_drag();
    let Some((toolbar, from_toolbar)) = with_session(|s| {
        // A queued copy from the old tool must never close the next one.
        s.pending_copy = None;
        let from_toolbar = s.state.capture() == Capture::Toolbar;
        s.state.select(mode);
        (s.toolbar, from_toolbar)
    }) else {
        return;
    };
    // SAFETY: the current UI thread owns this session's timer.
    unsafe {
        KillTimer(toolbar, TIMER_COPY);
    }
    if from_toolbar {
        // Drop a possible click-through history preview before replacing
        // monitor identities or creating the interactive measurement layers.
        if let Err(error) = session::reset_surfaces(Capture::Toolbar) {
            return fail(error);
        }
        // A monitor can change its scale while no overlay exists to receive
        // WM_DPICHANGED. Refresh geometry before the first measurement.
        match capture::displays() {
            Ok(displays) => {
                with_session(|s| {
                    if s.monitors
                        .iter()
                        .map(|m| m.display)
                        .ne(displays.iter().copied())
                    {
                        s.state.reset_displays(displays.len());
                    }
                    s.monitors = displays.into_iter().map(Monitor::new).collect();
                });
            }
            Err(error) => return fail(error),
        }
    }
    session::reconfigure();
}

fn escape() {
    if with_session(|s| escape_copies(s.state.mode())) == Some(true) {
        // Include the drag in the text before releasing the pointer.
        let text = copy::measurements(None);
        input::cancel_drag();
        copy::submit(text, true);
        request_refresh();
    } else {
        end_session();
    }
}

fn end_session() {
    display_list::dismiss_notice();
    if session::close().is_some() {
        refresh_toolbar();
        notify_app(ENDED);
    }
}

fn fail(error: io::Error) {
    display_list::dismiss_notice();
    RULER.with(|ruler| ruler.borrow_mut().failure = Some(error));
    session::close();
    refresh_toolbar();
    notify_app(ENDED);
}

fn notify_app(message: u32) {
    let app = RULER.with(|ruler| ruler.borrow().app);
    if !app.is_null() {
        // SAFETY: app is the UI thread's listener. No pointers cross the queue.
        unsafe {
            PostMessageW(app, message, 0, 0);
        }
    }
}
