//! WinEvent hooks that keep pins topmost and borders in place across focus, minimize, move and destroy.
use super::*;
/// Marks a topmost re-apply in progress, so the events it causes are not handled again.
/// Dropping the guard clears the mark on every exit path, including early returns.
struct Holding;
impl Holding {
    fn acquire() -> Option<Self> {
        PIN.with(|s| {
            let mut s = s.borrow_mut();
            if s.holding {
                return None;
            }
            s.holding = true;
            Some(Self)
        })
    }
}
impl Drop for Holding {
    fn drop(&mut self) {
        PIN.with(|s| s.borrow_mut().holding = false);
    }
}
pub(super) fn restore_pin_if_dropped() {
    let Some(_hold) = Holding::acquire() else {
        return;
    };
    let hwnds: Vec<HWND> = PIN.with(|s| s.borrow().pins.iter().map(|pin| pin.hwnd).collect());
    for hwnd in hwnds {
        if owns_pin(hwnd) && !is_topmost(hwnd) {
            let _ = set_topmost(hwnd, true);
            show_border(hwnd);
        }
    }
}
pub(super) fn reapply_pin(hwnd: HWND) {
    if !owns_pin(hwnd) || is_topmost(hwnd) {
        return;
    }
    let Some(_hold) = Holding::acquire() else {
        return;
    };
    let _ = set_topmost(hwnd, true);
}
/// Event ranges: foreground through minimize end; destroy, show, hide, focus and
/// location change; cloak and uncloak. The cloak pair has its own hook so the
/// frequent name and value events between the ranges are never delivered.
const HOOK_RANGES: [(u32, u32); 3] = [
    (EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_MINIMIZEEND),
    (EVENT_OBJECT_DESTROY, EVENT_OBJECT_LOCATIONCHANGE),
    (EVENT_OBJECT_CLOAKED, EVENT_OBJECT_UNCLOAKED),
];
/// One timer covers missing rings, dropped events and detached restores.
/// Smoke fixtures run without a listener and can drive on_timer explicitly.
pub(super) fn sync_watches() {
    let (app, hooks, timer, active, pending) = PIN.with(|s| {
        let s = s.borrow();
        (
            s.app,
            s.hooks,
            s.timer,
            !s.pins.is_empty(),
            !s.pending.is_empty(),
        )
    });
    if app.is_null() {
        return;
    }
    if !active && hooks != [0; 3] {
        uninstall_hooks();
    } else if active && hooks.contains(&0) {
        let flags = WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS;
        for (i, (min, max)) in HOOK_RANGES.into_iter().enumerate() {
            if hooks[i] == 0 {
                // SAFETY: delivered on the UI thread that owns the pins. A
                // missing hook is retried on the next maintenance tick.
                let hook = unsafe {
                    SetWinEventHook(min, max, null_mut(), Some(on_win_event), 0, 0, flags)
                };
                PIN.with(|s| s.borrow_mut().hooks[i] = hook as isize);
            }
        }
    }
    if (active || pending) && !timer {
        // SAFETY: WM_TIMER is handled on this app window's owner thread.
        let started = unsafe { SetTimer(app, TIMER, 500, None) } != 0;
        PIN.with(|s| s.borrow_mut().timer = started);
    } else if !active && !pending && timer {
        stop_timer(app);
    }
}
fn stop_timer(app: HWND) {
    // SAFETY: timer and window belong to the UI thread, no callback pointer.
    unsafe {
        KillTimer(app, TIMER);
    }
    PIN.with(|s| s.borrow_mut().timer = false);
}
pub(super) fn uninstall() {
    uninstall_hooks();
    let (app, timer) = PIN.with(|s| {
        let mut s = s.borrow_mut();
        s.dirty = false;
        (std::mem::replace(&mut s.app, null_mut()), s.timer)
    });
    if timer {
        stop_timer(app);
    }
}
pub fn on_timer() {
    // A failed restore was already surfaced by the initiating command. Keep
    // retrying only the outstanding steps without repeated error dialogs.
    let _ = retry_restores();
    let targets: Vec<_> = PIN.with(|s| s.borrow().pins.iter().map(|pin| pin.hwnd).collect());
    for target in targets {
        sync_border(target);
    }
    sync_watches();
}
pub fn poll() {
    if PIN.with(|s| {
        let s = s.borrow();
        !s.timer && (!s.pins.is_empty() || !s.pending.is_empty())
    }) {
        on_timer();
    }
}
fn uninstall_hooks() {
    let hooks = PIN.with(|s| std::mem::take(&mut s.borrow_mut().hooks));
    // SAFETY: hooks were installed on this thread and are unhooked once.
    for hook in hooks.into_iter().filter(|&hook| hook != 0) {
        unsafe {
            UnhookWinEvent(hook as _);
        }
    }
}
unsafe extern "system" fn on_win_event(
    hook: windows_sys::Win32::UI::Accessibility::HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    id_object: i32,
    _: i32,
    _: u32,
    _: u32,
) {
    if id_object != OBJID_WINDOW {
        return;
    }
    if !hook.is_null() && PIN.with(|s| s.borrow().hooks.contains(&(hook as isize))) {
        on_event(event, hwnd);
    }
}
/// Window-event handling, separate from the hook callback so the smoke check can
/// drive it: the hooks skip PowerKit's own process and never see its fixtures.
pub(super) fn on_event(event: u32, hwnd: HWND) {
    match event {
        EVENT_SYSTEM_FOREGROUND => {
            restore_pin_if_dropped();
            // The backup timer is slow, so a focused pinned window restacks its ring here.
            let root = root_window(hwnd);
            if owns_pin(root) {
                show_border(root);
            }
        }
        EVENT_OBJECT_FOCUS => restore_pin_if_dropped(),
        EVENT_SYSTEM_MINIMIZESTART => {
            let target = root_window(hwnd);
            if owns_pin(target) {
                hide_border_for(target);
            }
        }
        EVENT_SYSTEM_MINIMIZEEND => {
            let target = root_window(hwnd);
            if owns_pin(target) {
                reapply_pin(target);
                show_border(target);
            }
        }
        // Destroy, show, hide and cloak name the window itself. Match it exactly: by
        // now a destroyed window has no root, and a child's root is not the target.
        EVENT_OBJECT_DESTROY if tracked(hwnd) && !owns_pin(hwnd) => {
            let _ = unpin_window(hwnd);
        }
        EVENT_OBJECT_SHOW | EVENT_OBJECT_HIDE | EVENT_OBJECT_CLOAKED | EVENT_OBJECT_UNCLOAKED
            if tracked(hwnd) =>
        {
            sync_border(hwnd);
        }
        EVENT_OBJECT_LOCATIONCHANGE | EVENT_SYSTEM_MOVESIZEEND => {
            let target = root_window(hwnd);
            if owns_pin(target) {
                show_border(target);
            }
        }
        _ => {}
    }
}
