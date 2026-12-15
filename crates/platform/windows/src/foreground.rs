//! Last eligible foreground root for AlwaysTop and AlwaysOn process binding.
//! Focus is observed even with no pins. The shell poll also samples it in
//! case Windows could not install the foreground hook or missed a change.
use std::{cell::Cell, ptr::null_mut};
use windows_sys::Win32::{
    Foundation::HWND,
    Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute},
    System::Threading::GetCurrentProcessId,
    UI::{
        Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent},
        WindowsAndMessaging::*,
    },
};

#[derive(Clone, Copy, PartialEq, Eq)]
struct Target {
    hwnd: HWND,
    process: u32,
    thread: u32,
}
impl Target {
    fn read(hwnd: HWND) -> Option<Self> {
        let mut process = 0;
        // SAFETY: the output DWORD lives through the call, no handle is owned.
        let thread = unsafe { GetWindowThreadProcessId(hwnd, &mut process) };
        (thread != 0).then_some(Self {
            hwnd,
            process,
            thread,
        })
    }
}
thread_local! {
    static LAST: Cell<Option<Target>> = const { Cell::new(None) };
    static HOOK: Cell<HWINEVENTHOOK> = const { Cell::new(null_mut()) };
    static APP: Cell<HWND> = const { Cell::new(null_mut()) };
}

pub(crate) fn listen(app: HWND) {
    shutdown();
    APP.set(app);
    // SAFETY: the hook delivers events on the calling UI thread. shutdown
    // removes it on this same thread before the app HWND is destroyed.
    let hook = unsafe {
        SetWinEventHook(
            EVENT_SYSTEM_FOREGROUND,
            EVENT_SYSTEM_FOREGROUND,
            null_mut(),
            Some(changed),
            0,
            0,
            WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
        )
    };
    HOOK.set(hook);
    sample(app);
}

pub(crate) fn shutdown() {
    APP.set(null_mut());
    let hook = HOOK.replace(null_mut());
    if !hook.is_null() {
        // SAFETY: take the hook exactly once on its installing thread.
        unsafe { UnhookWinEvent(hook) };
    }
    LAST.set(None);
}

unsafe extern "system" fn changed(
    hook: HWINEVENTHOOK,
    _: u32,
    hwnd: HWND,
    object: i32,
    _: i32,
    _: u32,
    _: u32,
) {
    if object == OBJID_WINDOW && !hook.is_null() && hook == HOOK.get() {
        offer(hwnd, APP.get());
    }
}

fn offer(hwnd: HWND, app: HWND) {
    let root = root_window(hwnd);
    if eligible(root, app) {
        LAST.set(Target::read(root));
    }
}

pub fn sample(app: HWND) {
    // SAFETY: reads a borrowed system handle. offer validates the root.
    offer(unsafe { GetForegroundWindow() }, app);
}

pub(crate) fn remembered(app: HWND) -> HWND {
    LAST.get()
        .filter(|w| Target::read(w.hwnd) == Some(*w) && eligible(w.hwnd, app))
        .map_or(null_mut(), |w| w.hwnd)
}

pub(crate) fn live(hwnd: HWND) -> bool {
    // SAFETY: Windows accepts stale handle values for this query.
    !hwnd.is_null() && unsafe { IsWindow(hwnd) } != 0
}
pub(crate) fn root_window(hwnd: HWND) -> HWND {
    if hwnd.is_null() {
        return hwnd;
    }
    // SAFETY: queries a borrowed HWND, never taking ownership.
    let ancestor = unsafe { GetAncestor(hwnd, GA_ROOT) };
    if ancestor.is_null() { hwnd } else { ancestor }
}
pub(crate) fn owned_by(hwnd: HWND, owner: HWND) -> bool {
    let mut current = hwnd;
    while !current.is_null() {
        if current == owner {
            return true;
        }
        // SAFETY: owner handles are borrowed and only queried here.
        current = unsafe { GetWindow(current, GW_OWNER) };
    }
    false
}
pub(crate) fn cloaked(hwnd: HWND) -> bool {
    let mut value = 0u32;
    // SAFETY: value is a live DWORD; hwnd is a window IsWindow accepted.
    unsafe {
        DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED as u32, (&raw mut value).cast(), 4) == 0
            && value != 0
    }
}
fn class_name(hwnd: HWND) -> String {
    let mut buf = [0u16; 256];
    // SAFETY: the stack buffer has room for the requested UTF-16 units.
    let len = unsafe { GetClassNameW(hwnd, buf.as_mut_ptr(), buf.len() as i32) };
    if len <= 0 {
        String::new()
    } else {
        String::from_utf16_lossy(&buf[..len as usize])
    }
}
pub(crate) fn shell_class(name: &str) -> bool {
    matches!(
        name,
        "Shell_TrayWnd"
            | "Shell_SecondaryTrayWnd"
            | "NotifyIconOverflowWindow"
            | "Progman"
            | "WorkerW"
            | "ForegroundStaging"
            | "#32768"
            | "PowerKit.AlwaysTop.Border"
            | "PowerKit.ScreenRuler.Overlay"
            | "PowerKit.ScreenRuler.Toolbar"
    )
}
fn shell_surface(hwnd: HWND) -> bool {
    shell_class(&class_name(hwnd))
}
/// True for any window of this process: the unowned WinUI settings window and
/// dialogs as well as the hidden app window and Win32 overlays.
pub(crate) fn own_process(hwnd: HWND) -> bool {
    let mut pid = 0u32;
    // SAFETY: pid is a live DWORD; a stale hwnd only yields thread id 0.
    unsafe { GetWindowThreadProcessId(hwnd, &mut pid) != 0 && pid == GetCurrentProcessId() }
}
pub(crate) fn eligible(hwnd: HWND, app: HWND) -> bool {
    if !live(hwnd) || hwnd == app || owned_by(hwnd, app) || own_process(hwnd) {
        return false;
    }
    // SAFETY: only queries the borrowed root. A stale HWND is not visible.
    unsafe {
        if IsWindowVisible(hwnd) == 0 || hwnd == GetDesktopWindow() {
            return false;
        }
        let style = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32;
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        if style & WS_CHILD != 0 || ex & WS_EX_TOOLWINDOW != 0 {
            return false;
        }
    }
    !cloaked(hwnd) && !shell_surface(hwnd)
}
