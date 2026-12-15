//! Active pins own a ring. A detached restore owns only the original window
//! attributes and the property token needed to retry on the same UI thread.
use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};

pub(super) struct Tracked {
    pub(super) hwnd: HWND,
    pub(super) token: usize,
    pub(super) row: Option<PinnedWindow>,
    restore: bool,
    pub(super) border: HWND,
    pub(super) drawer: Option<crate::frame::FrameDrawer>,
    pub(super) layered: Option<LayeredRestore>,
}

pub(super) struct Pending {
    hwnd: HWND,
    token: usize,
    topmost: bool,
    layered: Option<LayeredRestore>,
}

fn pinned_prop() -> *const u16 {
    static NAME: OnceLock<Vec<u16>> = OnceLock::new();
    NAME.get_or_init(|| crate::wide("PowerKit.AlwaysTop.Pinned"))
        .as_ptr()
}

fn claim(hwnd: HWND) -> io::Result<usize> {
    static NEXT: AtomicUsize = AtomicUsize::new(1);
    let token = loop {
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        if n != 0 {
            break n;
        }
    };
    // SAFETY: process-static property name. The opaque token is never
    // dereferenced or closed as a kernel handle.
    if unsafe { SetPropW(hwnd, pinned_prop(), token as HANDLE) } == 0 {
        return Err(io::Error::other(crate::ui_strings().pin_failed));
    }
    Ok(token)
}

pub(super) fn matches_token(hwnd: HWND, token: usize) -> bool {
    // SAFETY: GetPropW returns null for a stale HWND. The value only serves
    // as an identity check before changing another application's window.
    unsafe { GetPropW(hwnd, pinned_prop()) as usize == token }
}

pub(super) fn owns_pin(hwnd: HWND) -> bool {
    with_pin(hwnd, |pin| pin.token).is_some_and(|token| matches_token(hwnd, token))
}

pub(super) fn is_topmost(hwnd: HWND) -> bool {
    // SAFETY: reads a style word on the owning UI thread.
    unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST != 0 }
}

pub(super) fn set_topmost(hwnd: HWND, topmost: bool) -> io::Result<()> {
    let insert = if topmost {
        HWND_TOPMOST
    } else {
        HWND_NOTOPMOST
    };
    // Only an explicit pin of a visible window can request activation.
    // SAFETY: read the visibility of the same borrowed target on the UI thread.
    let activate = topmost && !tracked(hwnd) && unsafe { IsWindowVisible(hwnd) != 0 };
    // Keep the owner's placement independent of the target. Without
    // NOOWNERZORDER, Windows can accept the move of an already frontmost
    // popup but leave its topmost bit unchanged.
    let flags =
        SWP_NOMOVE | SWP_NOSIZE | SWP_NOOWNERZORDER | if activate { 0 } else { SWP_NOACTIVATE };
    // SAFETY: the calling UI thread has checked the target property. Keep
    // the synchronous Explorer-compatible pin order and never activate on release.
    if unsafe { SetWindowPos(hwnd, insert, 0, 0, 0, 0, flags) } == 0 || is_topmost(hwnd) != topmost
    {
        Err(io::Error::other(if topmost {
            crate::ui_strings().pin_failed
        } else {
            crate::ui_strings().unpin_failed
        }))
    } else {
        Ok(())
    }
}

pub(super) fn pin_window(target: HWND, app: HWND) -> io::Result<()> {
    let target = root_window(target);
    if !live(target) || target == app || owned_by(target, app) {
        return Err(io::Error::other(pin_none_message()));
    }
    if owns_pin(target) {
        return Ok(());
    }
    // A recycled HWND must lose its stale ring. Finish an earlier failed
    // restore before taking a new snapshot, even on an immediate re-pin.
    if tracked(target) {
        unpin_window(target)?;
    }
    retry_target(target)?;
    let already = is_topmost(target);
    let token = claim(target)?;
    let result = set_topmost(target, true);
    if !matches_token(target, token) {
        return Err(io::Error::other(crate::ui_strings().pin_failed));
    }
    if let Err(error) = result {
        let _ = finish(
            Pending {
                hwnd: target,
                token,
                topmost: !already && is_topmost(target),
                layered: None,
            },
            set_topmost,
        );
        return Err(error);
    }
    PIN.with(|s| {
        s.borrow_mut().pins.push(Tracked {
            hwnd: target,
            token,
            restore: !already,
            row: None,
            border: null_mut(),
            drawer: None,
            layered: None,
        });
    });
    sync_watches();
    show_border(target);
    list::refresh_row(target);
    Ok(())
}

pub(super) fn unpin_window(target: HWND) -> io::Result<()> {
    detach(target, set_topmost)
}

fn detach(target: HWND, change: impl FnOnce(HWND, bool) -> io::Result<()>) -> io::Result<()> {
    let pin = PIN.with(|s| {
        let mut s = s.borrow_mut();
        let index = s.pins.iter().position(|pin| pin.hwnd == target)?;
        Some(s.pins.remove(index))
    });
    let Some(pin) = pin else {
        return retry_target(target);
    };
    destroy_border(pin.border, pin.drawer);
    notify_change();
    finish(
        Pending {
            hwnd: target,
            token: pin.token,
            topmost: pin.restore,
            layered: pin.layered,
        },
        change,
    )
}

fn finish(
    mut pending: Pending,
    change: impl FnOnce(HWND, bool) -> io::Result<()>,
) -> io::Result<()> {
    let result = pending.restore(change);
    if result.is_err() && matches_token(pending.hwnd, pending.token) {
        PIN.with(|s| s.borrow_mut().pending.push(pending));
    }
    sync_watches();
    result
}

impl Pending {
    fn restore(&mut self, change: impl FnOnce(HWND, bool) -> io::Result<()>) -> io::Result<()> {
        let hwnd = self.hwnd;
        if !matches_token(hwnd, self.token) {
            return Ok(());
        }
        // Complete both independent operations, and retry only failed ones.
        let mut result = Ok(());
        if let Some(original) = self.layered {
            match restore_layered(hwnd, self.token, original) {
                Ok(()) => self.layered = None,
                Err(error) => result = Err(error),
            }
        }
        if self.topmost && matches_token(hwnd, self.token) {
            match change(hwnd, false) {
                Ok(()) => self.topmost = false,
                Err(error) => result = result.and(Err(error)),
            }
        }
        if !matches_token(hwnd, self.token) {
            return Ok(());
        }
        result?;
        // SAFETY: only remove our own marker, after all attributes were
        // restored, including on a window that started out topmost.
        if unsafe { RemovePropW(hwnd, pinned_prop()) }.is_null() && matches_token(hwnd, self.token)
        {
            return Err(io::Error::other(crate::ui_strings().unpin_failed));
        }
        Ok(())
    }
}

fn retry_target(target: HWND) -> io::Result<()> {
    let pending = PIN.with(|s| {
        let mut s = s.borrow_mut();
        let index = s.pending.iter().position(|p| p.hwnd == target)?;
        Some(s.pending.swap_remove(index))
    });
    match pending {
        Some(pending) => finish(pending, set_topmost),
        None => Ok(()),
    }
}

pub(super) fn retry_restores() -> io::Result<()> {
    let targets: Vec<_> = PIN.with(|s| s.borrow().pending.iter().map(|p| p.hwnd).collect());
    let mut first = Ok(());
    for hwnd in targets {
        first = first.and(retry_target(hwnd));
    }
    first
}

pub(super) fn title(hwnd: HWND) -> String {
    let mut buf = [0u16; 256];
    // SAFETY: a live stack buffer receives at most its capacity in UTF-16 units.
    let len = unsafe { GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32) };
    if len <= 0 {
        String::new()
    } else {
        String::from_utf16_lossy(&buf[..len as usize])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::top::tests::{Window, desktop};

    #[test]
    fn failed_notopmost_is_retried_by_the_shared_timer_without_releasing_other_pins() {
        let _desktop = desktop();
        let owner = Window::new(0);
        let _guard = PinGuard::default();
        let a = Window::new(0);
        pin_window(a.0, owner.0).unwrap();
        let b = Window::new(0);
        pin_window(b.0, owner.0).unwrap();
        let token = with_pin(a.0, |p| p.token).unwrap();
        assert!(
            detach(a.0, |h, topmost| {
                assert_eq!(h, a.0);
                assert!(!topmost && !tracked(h));
                Err(io::Error::other("simulated SetWindowPos failure"))
            })
            .is_err()
        );
        assert!(is_topmost(a.0) && matches_token(a.0, token));
        assert!(owns_pin(b.0));
        unpin_window(b.0).unwrap();
        // Only unfinished restores remain. They still need the shared timer.
        PIN.with(|s| s.borrow_mut().app = owner.0);
        sync_watches();
        assert!(PIN.with(|s| s.borrow().timer && s.borrow().hooks == [0; 3]));
        // Reapplying preferences for an already-disabled tool leaves the
        // retry to the timer, without repeating a modal error.
        let mut prefs = Preferences::default();
        prefs.modules.always_top = false;
        apply_prefs(&prefs).unwrap();
        assert!(is_topmost(a.0) && matches_token(a.0, token));
        on_timer();
        assert!(!is_topmost(a.0) && !is_topmost(b.0));
        assert!(!matches_token(a.0, token));
        assert!(PIN.with(|s| !s.borrow().timer && s.borrow().pending.is_empty()));
    }

    #[test]
    fn immediate_repin_restores_first_and_never_adopts_a_failed_pin_as_preexisting() {
        let _desktop = desktop();
        let a = Window::new(0);
        pin_window(a.0, null_mut()).unwrap();
        assert!(detach(a.0, |_, _| Err(io::Error::other("refused"))).is_err());
        pin_window(a.0, null_mut()).unwrap();
        release().unwrap();
        assert!(!is_topmost(a.0));
    }

    #[test]
    fn preexisting_topmost_is_preserved_but_our_marker_is_removed() {
        let _desktop = desktop();
        let a = Window::new(WS_EX_TOPMOST);
        assert!(is_topmost(a.0));
        pin_window(a.0, null_mut()).unwrap();
        let token = with_pin(a.0, |p| p.token).unwrap();
        unpin_window(a.0).unwrap();
        assert!(is_topmost(a.0));
        assert!(!matches_token(a.0, token));
    }

    #[test]
    fn a_replaced_marker_prevents_opacity_and_restore_writes_to_a_recycled_handle() {
        let _desktop = desktop();
        let a = Window::new(0);
        pin_window(a.0, null_mut()).unwrap();
        step_window_opacity(a.0, -OPACITY_STEP).unwrap();
        let replacement = claim(a.0).unwrap();
        assert!(!owns_pin(a.0));
        assert!(!step_window_opacity(a.0, -OPACITY_STEP).unwrap());
        on_timer();
        assert!(!tracked(a.0));
        assert!(is_layered(a.0) && is_topmost(a.0));
        assert!(matches_token(a.0, replacement));
        // SAFETY: remove the simulated replacement marker on our own fixture.
        unsafe {
            RemovePropW(a.0, pinned_prop());
        }
    }
}
