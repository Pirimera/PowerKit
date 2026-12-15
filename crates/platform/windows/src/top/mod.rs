//! UI-thread topmost ownership. A per-pin property identifies each window lifetime.
//! Pin lifecycle, state and public commands; the module map is in docs/always-top.md.
//!
//! The `powerkit_app` AlwaysTop controller decides which window a command acts
//! on and whether it pins or unpins. This module is its Windows port
//! ([`Desktop`]): it owns the pins, their frames and their transparency.
mod border;
mod hook;
mod icon;
mod list;
mod opacity;
mod pin;
mod smoke;
use crate::foreground::{self, cloaked, eligible, live, own_process, owned_by, root_window};
use border::*;
use hook::*;
pub use hook::{on_timer, poll};
pub use list::{act, pinned_windows, refresh_list};
pub use opacity::step_foreground_opacity;
pub use opacity::step_tray_opacity;
use opacity::*;
use pin::*;
use powerkit_app::controller::always_top::{Controller, Cue, Error, PinAction, PinId, WindowId};
use powerkit_app::ports::PinnableWindows;
use powerkit_app::view::PinnedWindow;
#[cfg(test)]
use powerkit_core::always_top::OPACITY_STEP;
use powerkit_core::always_top::{
    DEFAULT_FRAME_OPACITY, DEFAULT_FRAME_THICKNESS, MAX_OPACITY, Pin, alpha_from_percent,
    percent_from_alpha,
};
use powerkit_core::settings::Preferences;
pub use smoke::smoke;
use std::{cell::RefCell, io, ptr::null_mut, sync::OnceLock};
use windows_sys::Win32::{
    Foundation::{ERROR_CLASS_ALREADY_EXISTS, HANDLE, HWND, LPARAM, LRESULT, RECT, WPARAM},
    Graphics::{
        Dwm::{
            DWM_BB_BLURREGION, DWM_BB_ENABLE, DWM_BLURBEHIND, DWMWA_EXCLUDED_FROM_PEEK,
            DWMWA_EXTENDED_FRAME_BOUNDS, DwmEnableBlurBehindWindow, DwmGetWindowAttribute,
            DwmSetWindowAttribute,
        },
        Gdi::{CreateRectRgn, DeleteObject},
    },
    Media::Audio::{PlaySoundW, SND_ASYNC, SND_FILENAME, SND_NODEFAULT},
    System::{LibraryLoader::GetModuleHandleW, SystemInformation::GetWindowsDirectoryW},
    UI::{
        Accessibility::{SetWinEventHook, UnhookWinEvent},
        WindowsAndMessaging::*,
    },
};
pub const TIMER: usize = 123;
pub const CHANGED: u32 = WM_APP + 17;
const BORDER_CLASS: &str = "PowerKit.AlwaysTop.Border";
thread_local! {
    static PIN: RefCell<PinState> = RefCell::new(PinState::default());
    /// Commands and callbacks may reenter on the UI thread.
    static TOP: Controller = const { Controller::new() };
}
fn id(hwnd: HWND) -> WindowId {
    WindowId(hwnd as usize as u64)
}
fn hwnd_of(window: WindowId) -> HWND {
    window.0 as usize as HWND
}
fn id_of(hwnd: HWND) -> Option<WindowId> {
    (!hwnd.is_null()).then(|| id(hwnd))
}
/// The controller's view of the desktop. `app` is the PowerKit app window,
/// which is never pinned.
struct Desktop {
    app: HWND,
}
impl Desktop {
    fn current() -> Self {
        Self {
            app: PIN.with(|s| s.borrow().app),
        }
    }
}
impl PinnableWindows for Desktop {
    fn foreground(&self) -> Option<WindowId> {
        // SAFETY: reads the borrowed foreground handle on the UI thread.
        id_of(root_window(unsafe { GetForegroundWindow() }))
    }
    fn remembered(&self) -> Option<WindowId> {
        id_of(foreground::remembered(self.app))
    }
    fn is_own(&self, window: WindowId) -> bool {
        let hwnd = hwnd_of(window);
        live(hwnd) && own_process(hwnd)
    }
    fn eligible(&self, window: WindowId) -> bool {
        eligible(hwnd_of(window), self.app)
    }
    fn pinned(&self) -> Vec<WindowId> {
        PIN.with(|s| s.borrow().pins.iter().map(|pin| id(pin.hwnd)).collect())
    }
    fn pin_summary(&self) -> (usize, Option<WindowId>) {
        PIN.with(|s| {
            let s = s.borrow();
            (
                s.pins.len(),
                match s.pins.as_slice() {
                    [pin] => Some(id(pin.hwnd)),
                    _ => None,
                },
            )
        })
    }
    fn is_pinned(&self, window: WindowId) -> bool {
        owns_pin(hwnd_of(window))
    }
    fn resolve_pin(&self, pin: PinId) -> Option<WindowId> {
        list::resolve(pin).map(id)
    }
    fn show(&mut self, window: WindowId) -> io::Result<()> {
        list::show(hwnd_of(window))
    }
    fn pin(&mut self, window: WindowId) -> io::Result<()> {
        pin_window(hwnd_of(window), self.app)
    }
    fn unpin(&mut self, window: WindowId) -> io::Result<()> {
        unpin_window(hwnd_of(window))
    }
    fn retry_restores(&mut self) -> io::Result<()> {
        retry_restores()
    }
    fn opacity(&self, window: WindowId) -> io::Result<i32> {
        current_opacity(hwnd_of(window))
    }
    fn set_opacity(&mut self, window: WindowId, percent: i32) -> io::Result<()> {
        let target = hwnd_of(window);
        apply_window_alpha(target, percent)?;
        if list::refresh_row(target) {
            notify_change();
        }
        Ok(())
    }
    fn title(&self, window: WindowId) -> String {
        title(hwnd_of(window))
    }
    fn play(&mut self, cue: Cue) {
        play(cue);
    }
}
/// The controller's refusal in the user's language; OS errors keep their text.
fn worded(error: Error) -> io::Error {
    match error {
        Error::NoWindow => io::Error::other(pin_none_message()),
        Error::Platform(error) => error,
    }
}
#[derive(Clone, Copy, PartialEq, Eq)]
struct FrameStyle {
    rounded: bool,
    color: Option<u32>,
    opacity: i32,
    thickness: i32,
}
struct PinState {
    pins: Vec<Tracked>,
    pending: Vec<Pending>,
    dirty: bool,
    timer: bool,
    app: HWND,
    /// Foreground/minimize, destroy..location change, and cloak hooks.
    hooks: [isize; 3],
    /// None disables drawing without changing the pins or their opacity.
    frame: Option<FrameStyle>,
    holding: bool,
}
impl Default for PinState {
    fn default() -> Self {
        Self {
            pins: Vec::new(),
            pending: Vec::new(),
            dirty: false,
            timer: false,
            app: null_mut(),
            hooks: [0; 3],
            frame: Some(FrameStyle {
                rounded: true,
                color: None,
                opacity: DEFAULT_FRAME_OPACITY,
                thickness: DEFAULT_FRAME_THICKNESS,
            }),
            holding: false,
        }
    }
}
// Rc's marker makes the guard !Send and !Sync: restore must stay on its creator's thread.
#[derive(Default)]
pub struct PinGuard(std::marker::PhantomData<std::rc::Rc<()>>);
impl Drop for PinGuard {
    fn drop(&mut self) {
        let _ = shutdown();
    }
}
pub fn session() -> Pin {
    TOP.with(|top| top.status(&Desktop::current()))
}
pub fn apply_prefs(prefs: &Preferences) -> io::Result<()> {
    if !prefs.modules.always_top {
        // Pending restores already have a timer. Unrelated settings edits
        // must not repeat a refusal once the active pins have been detached.
        if PIN.with(|s| s.borrow().pins.is_empty()) {
            return Ok(());
        }
        return release();
    }
    TOP.with(|top| top.set_sound(prefs.sound));
    let frame = prefs.frame_enabled.then_some(FrameStyle {
        rounded: prefs.frame_rounded,
        color: prefs.frame_color.map(super::color::colorref),
        opacity: prefs.frame_opacity,
        thickness: prefs.frame_thickness,
    });
    let previous = PIN.with(|s| std::mem::replace(&mut s.borrow_mut().frame, frame));
    if previous != frame {
        refresh_frames();
    }
    Ok(())
}
pub fn listen(app: HWND) {
    PIN.with(|s| s.borrow_mut().app = app);
    foreground::listen(app);
}
pub fn shutdown() -> io::Result<()> {
    foreground::shutdown();
    uninstall();
    let result = release().or_else(|_| retry_restores());
    super::frame::release_factory();
    result
}
/// The check and both opacity commands follow the same eligible root.
pub fn tray_target() -> (bool, bool) {
    let host = Desktop::current();
    let target = TOP.with(|top| top.target(&host, None));
    (
        target.is_some(),
        target.is_some_and(|id| host.is_pinned(id)),
    )
}
fn notify_change() {
    let app = PIN.with(|s| {
        let mut s = s.borrow_mut();
        if s.app.is_null() || s.dirty {
            return null_mut();
        }
        s.dirty = true;
        s.app
    });
    if !app.is_null() {
        // SAFETY: post only a signal to the UI owner, without borrowed data.
        // The shell poll also consumes the flag if the post fails.
        unsafe {
            PostMessageW(app, CHANGED, 0, 0);
        }
    }
}
pub fn take_changed() -> bool {
    PIN.with(|s| std::mem::take(&mut s.borrow_mut().dirty))
}
pub fn reconcile() -> bool {
    TOP.with(|top| top.reconcile(&mut Desktop::current()))
}
/// The pin shortcut: PowerToys ProcessCommand toggles only the foreground window.
pub fn toggle_hotkey(app: HWND) -> io::Result<Pin> {
    TOP.with(|top| top.toggle_shortcut(&mut Desktop { app }))
        .map_err(worded)
}
pub fn toggle(app: HWND) -> io::Result<Pin> {
    // SAFETY: the controller checks this borrowed fallback for eligibility.
    toggle_from(app, unsafe { GetForegroundWindow() })
}
/// Pins or unpins the remembered window, or `candidate` when none is remembered.
/// The smoke check passes null so that an unrelated foreground window is never pinned.
fn toggle_from(app: HWND, candidate: HWND) -> io::Result<Pin> {
    let candidate = id_of(root_window(candidate));
    TOP.with(|top| top.toggle_from(&mut Desktop { app }, candidate))
        .map_err(worded)
}
fn pin_none_message() -> String {
    let t = super::ui_strings();
    t.pin_none.replace(
        "{hotkey}",
        super::hotkeys::active_label(powerkit_app::controller::hotkeys::Slot::Pin)
            .as_deref()
            .unwrap_or(t.hotkey_pin),
    )
}
/// Unpins every window, even after one fails, and reports the first failure.
fn release() -> io::Result<()> {
    TOP.with(|top| top.release(&mut Desktop::current()))
}
/// Plays the Windows Media cue PowerToys uses; the controller decides whether
/// sound is on.
fn play(cue: Cue) {
    let name = match cue {
        Cue::PinOn => "Speech On.wav",
        Cue::PinOff => "Speech Sleep.wav",
        Cue::OpacityUp => "Windows Hardware Insert.wav",
        Cue::OpacityDown => "Windows Hardware Remove.wav",
    };
    let Some(path) = media_wav(name) else {
        return;
    };
    // SAFETY: path is a live NUL-terminated Windows Media file; PlaySound copies it when async.
    unsafe {
        PlaySoundW(
            path.as_ptr(),
            null_mut(),
            SND_FILENAME | SND_ASYNC | SND_NODEFAULT,
        );
    }
}
fn media_wav(name: &str) -> Option<Vec<u16>> {
    let mut buf = [0u16; 260];
    let len = unsafe { GetWindowsDirectoryW(buf.as_mut_ptr(), buf.len() as u32) };
    if len == 0 || (len as usize) >= buf.len() {
        return None;
    }
    let dir = String::from_utf16_lossy(&buf[..len as usize]);
    Some(super::wide(&format!("{dir}\\Media\\{name}")))
}
/// Whether exactly `hwnd` is pinned, even after it was destroyed.
fn tracked(hwnd: HWND) -> bool {
    !hwnd.is_null() && with_pin(hwnd, |_| ()).is_some()
}
/// Runs `f` on the pin of exactly `hwnd`. `f` must not call Win32 or D2D: the pin
/// state is borrowed while it runs.
fn with_pin<R>(hwnd: HWND, f: impl FnOnce(&Tracked) -> R) -> Option<R> {
    PIN.with(|s| s.borrow().pins.iter().find(|pin| pin.hwnd == hwnd).map(f))
}
/// Mutable counterpart of `with_pin`, with the same rule about Win32 and D2D calls.
fn with_pin_mut<R>(hwnd: HWND, f: impl FnOnce(&mut Tracked) -> R) -> Option<R> {
    PIN.with(|s| {
        s.borrow_mut()
            .pins
            .iter_mut()
            .find(|pin| pin.hwnd == hwnd)
            .map(f)
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    // Even hidden test windows share one desktop z-order. Keep related
    // creation and topmost transitions together across parallel test threads.
    pub(super) fn desktop() -> std::sync::MutexGuard<'static, ()> {
        static DESKTOP: std::sync::Mutex<()> = std::sync::Mutex::new(());
        DESKTOP.lock().unwrap_or_else(|error| error.into_inner())
    }

    pub(super) struct Window(pub(super) HWND);

    impl Window {
        pub(super) fn new(extra_style: u32) -> Self {
            let class = crate::wide("STATIC");
            // SAFETY: the class name is live throughout creation. The test thread
            // owns this hidden, non-activating system-class window until Drop.
            let hwnd = unsafe {
                CreateWindowExW(
                    WS_EX_NOACTIVATE | extra_style,
                    class.as_ptr(),
                    std::ptr::null(),
                    WS_POPUP,
                    0,
                    0,
                    64,
                    64,
                    null_mut(),
                    null_mut(),
                    GetModuleHandleW(std::ptr::null()),
                    std::ptr::null(),
                )
            };
            assert!(!hwnd.is_null());
            Self(hwnd)
        }

        pub(super) fn close(&mut self) {
            let hwnd = std::mem::replace(&mut self.0, null_mut());
            // SAFETY: the test thread created this hidden fixture and destroys it once.
            assert_ne!(unsafe { DestroyWindow(hwnd) }, 0);
        }
    }

    impl Drop for Window {
        fn drop(&mut self) {
            if !self.0.is_null() {
                let _ = unpin_window(self.0);
                self.close();
            }
        }
    }

    #[test]
    fn null_desktop_and_own_window_are_not_eligible() {
        assert!(!eligible(null_mut(), null_mut()));
        unsafe {
            let desktop = GetDesktopWindow();
            assert!(!eligible(desktop, desktop));
            assert!(!eligible(desktop, null_mut()));
        }
        let _guard = PinGuard::default();
        assert!(!session().active());
        assert_eq!(tray_target(), (false, false));
    }
    #[test]
    fn windows_of_this_process_are_never_eligible() {
        let _desktop = desktop();
        let mut window = Window::new(0);
        let hwnd = window.0;
        assert!(own_process(hwnd));
        assert!(!eligible(hwnd, null_mut()));
        // The controller ignores the pin shortcut over a window the port reports
        // as PowerKit's own, and reports the desktop as not pinnable.
        let desktop = Desktop { app: null_mut() };
        assert!(desktop.is_own(id(hwnd)) && live(hwnd));
        assert!(!desktop.eligible(id(hwnd)));
        assert_eq!(hwnd_of(id(hwnd)), hwnd);
        window.close();
        // SAFETY: the desktop window is borrowed for these queries only.
        unsafe {
            assert!(!own_process(GetDesktopWindow()));
            let shell = id(GetDesktopWindow());
            assert!(!desktop.is_own(shell) && !desktop.eligible(shell));
        }
        // A destroyed window is neither own nor live any more.
        assert!(!desktop.is_own(id(hwnd)) && !live(hwnd));
        assert_eq!(id_of(null_mut()), None);
    }
    #[test]
    fn destroy_publishes_the_change_even_when_reconcile_has_nothing_to_do() {
        let _desktop = desktop();
        let owner = Window::new(0);
        let _guard = PinGuard::default();
        let mut window = Window::new(0);
        let target = window.0;
        pin_window(target, owner.0).unwrap();
        // Only use our own window for notification. No real desktop hooks.
        PIN.with(|s| s.borrow_mut().app = owner.0);
        window.close();
        on_event(EVENT_OBJECT_DESTROY, target);
        assert_eq!(session(), Pin::Off);
        assert!(!reconcile());
        assert!(take_changed());
        assert!(!take_changed());
        let mut msg = MSG::default();
        // SAFETY: only inspect messages for the test-owned window on this thread.
        assert_ne!(
            unsafe { PeekMessageW(&mut msg, owner.0, CHANGED, CHANGED, PM_REMOVE) },
            0
        );
    }
    #[test]
    fn explorer_is_not_a_shell_surface() {
        use crate::foreground::shell_class;
        assert!(!shell_class("CabinetWClass"));
        assert!(!shell_class("ExploreWClass"));
        assert!(!shell_class("Notepad"));
        assert!(shell_class("Shell_TrayWnd"));
        assert!(shell_class("PowerKit.AlwaysTop.Border"));
    }
    #[test]
    fn frame_pad_scales_without_collapsing_to_zero() {
        assert_eq!(scaled_frame_pad(4, 1.0), 4);
        assert_eq!(scaled_frame_pad(4, 1.5), 6);
        assert_eq!(scaled_frame_pad(1, 0.1), 1);
    }
}
