//! Pinned-window transparency: layered-style apply, step and restore.
use super::*;
use windows_sys::Win32::Foundation::{
    ERROR_INVALID_WINDOW_HANDLE, ERROR_NOT_SUPPORTED, GetLastError, SetLastError,
};

/// The opacity shortcuts step the foreground window when it is pinned.
pub fn step_foreground_opacity(delta: i32) -> io::Result<bool> {
    TOP.with(|top| top.step_foreground_opacity(&mut Desktop::current(), delta))
}

/// The tray opacity items use the controller's choice of pinned window.
pub fn step_tray_opacity(delta: i32) -> io::Result<bool> {
    TOP.with(|top| top.step_tray_opacity(&mut Desktop::current(), delta))
}

#[cfg(test)]
pub(super) fn step_window_opacity(hwnd: HWND, delta: i32) -> io::Result<bool> {
    match id_of(root_window(hwnd)) {
        Some(window) => TOP.with(|top| top.step_opacity(&mut Desktop::current(), window, delta)),
        None => Ok(false),
    }
}

/// The distinction between a plain window and a color-key-only window matters:
/// both are fully opaque, but only the latter needs its color key restored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum LayeredRestore {
    Plain,
    Layered {
        color_key: u32,
        alpha: u8,
        flags: u32,
    },
}

fn check_token(hwnd: HWND, token: usize) -> io::Result<()> {
    if matches_token(hwnd, token) {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(
            ERROR_INVALID_WINDOW_HANDLE as i32,
        ))
    }
}

fn active_token(hwnd: HWND) -> io::Result<usize> {
    let token = with_pin(hwnd, |pin| pin.token)
        .ok_or_else(|| io::Error::from_raw_os_error(ERROR_INVALID_WINDOW_HANDLE as i32))?;
    check_token(hwnd, token)?;
    Ok(token)
}

fn extended_style(hwnd: HWND) -> io::Result<isize> {
    // SAFETY: the UI thread reads a style value, never a pointer. Zero is a valid
    // style, so both GetWindowLongPtrW and its setter need a fresh last error.
    unsafe {
        SetLastError(0);
        let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        if style == 0 && GetLastError() != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(style)
    }
}

fn read_layered(hwnd: HWND) -> io::Result<LayeredRestore> {
    if extended_style(hwnd)? as u32 & WS_EX_LAYERED == 0 {
        return Ok(LayeredRestore::Plain);
    }
    let (mut color_key, mut alpha, mut flags) = (0, 255, 0);
    // SAFETY: all three outputs are live stack values on the pin's UI thread.
    // A per-pixel layered window may not expose restorable attributes.
    if unsafe { GetLayeredWindowAttributes(hwnd, &mut color_key, &mut alpha, &mut flags) } == 0
        || flags & (LWA_ALPHA | LWA_COLORKEY) == 0
    {
        return Err(super::super::fault::Fault::OpacityUnreadable.into());
    }
    Ok(LayeredRestore::Layered {
        color_key,
        alpha,
        flags,
    })
}

pub(super) fn current_opacity(hwnd: HWND) -> io::Result<i32> {
    active_token(hwnd)?;
    Ok(match read_layered(hwnd)? {
        LayeredRestore::Layered { alpha, flags, .. } if flags & LWA_ALPHA != 0 => {
            percent_from_alpha(alpha)
        }
        _ => MAX_OPACITY,
    })
}

fn set_layered_style(hwnd: HWND, token: usize, enabled: bool) -> io::Result<()> {
    check_token(hwnd, token)?;
    let style = extended_style(hwnd)?;
    if (style as u32 & WS_EX_LAYERED != 0) == enabled {
        return Ok(());
    }
    let next = style ^ WS_EX_LAYERED as isize;
    // SAFETY: the UI thread changes only the layered bit of the validated target.
    // No pin borrow spans either call, which may invoke a window procedure.
    unsafe {
        SetLastError(0);
        if SetWindowLongPtrW(hwnd, GWL_EXSTYLE, next) == 0 && GetLastError() != 0 {
            return Err(io::Error::last_os_error());
        }
        check_token(hwnd, token)?;
        if SetWindowPos(
            hwnd,
            null_mut(),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_FRAMECHANGED | SWP_NOACTIVATE,
        ) == 0
        {
            return Err(io::Error::last_os_error());
        }
    }
    // Either call may reenter. Continue only for the exact original pin.
    check_token(hwnd, token)?;
    // The target can veto the proposed bit in WM_STYLECHANGING.
    if (extended_style(hwnd)? as u32 & WS_EX_LAYERED != 0) != enabled {
        return Err(io::Error::from_raw_os_error(ERROR_NOT_SUPPORTED as i32));
    }
    Ok(())
}

fn write_attributes(hwnd: HWND, color_key: u32, alpha: u8, flags: u32) -> io::Result<()> {
    // SAFETY: the UI thread passes values only to the validated layered target.
    if unsafe { SetLayeredWindowAttributes(hwnd, color_key, alpha, flags) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

pub(super) fn apply_window_alpha(hwnd: HWND, percent: i32) -> io::Result<()> {
    let token = active_token(hwnd)?;
    let previous = read_layered(hwnd)?;
    // Save the first snapshot before the first mutation, including a change
    // which has to be undone later if immediate rollback also fails.
    let first = with_pin_mut(hwnd, |pin| {
        let first = pin.layered.is_none();
        pin.layered.get_or_insert(previous);
        first
    })
    .ok_or_else(|| io::Error::from_raw_os_error(ERROR_INVALID_WINDOW_HANDLE as i32))?;
    let alpha = alpha_from_percent(percent);
    let result = match previous {
        LayeredRestore::Plain => set_layered_style(hwnd, token, true)
            .and_then(|()| write_attributes(hwnd, 0, alpha, LWA_ALPHA)),
        // A single attribute write preserves any color key and avoids dropping
        // and re-adding the layered style on every keystroke.
        LayeredRestore::Layered {
            color_key, flags, ..
        } => write_attributes(hwnd, color_key, alpha, flags | LWA_ALPHA),
    };
    if let Err(error) = result {
        check_token(hwnd, token)?;
        // Only the plain case needed a separate style mutation before the write.
        if previous == LayeredRestore::Plain {
            restore_layered(hwnd, token, previous)?;
        }
        if first && matches_token(hwnd, token) {
            with_pin_mut(hwnd, |pin| pin.layered = None);
        }
        return Err(error);
    }
    Ok(())
}

/// The caller verifies the window identity before restoring a detached pin.
pub(super) fn restore_layered(
    hwnd: HWND,
    token: usize,
    original: LayeredRestore,
) -> io::Result<()> {
    match original {
        LayeredRestore::Plain => set_layered_style(hwnd, token, false),
        LayeredRestore::Layered {
            color_key,
            alpha,
            flags,
        } => {
            // Clear the alpha mode added to a color-key-only window before
            // reinstating its original flags. Other windows keep their style.
            if flags & LWA_ALPHA == 0 {
                set_layered_style(hwnd, token, false)?;
            }
            set_layered_style(hwnd, token, true)?;
            write_attributes(hwnd, color_key, alpha, flags)
        }
    }
}

pub(super) fn is_layered(hwnd: HWND) -> bool {
    extended_style(hwnd).is_ok_and(|style| style as u32 & WS_EX_LAYERED != 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};

    use crate::top::tests::{Window, desktop};

    impl Window {
        fn refuse_layered_changes(&self, refuse: bool) {
            // SAFETY: the test thread installs and removes this callback only
            // on its own hidden fixture, using the same callback ID both times.
            let result = unsafe {
                if refuse {
                    SetWindowSubclass(self.0, Some(refuse_layered_style), 1, 0)
                } else {
                    RemoveWindowSubclass(self.0, Some(refuse_layered_style), 1)
                }
            };
            assert_ne!(result, 0);
        }
    }

    #[test]
    fn steps_preserve_color_keys_and_unpin_restores_exact_layered_attributes() {
        let _desktop = desktop();
        let key = 0x00_32_46_59;
        for flags in [LWA_COLORKEY, LWA_ALPHA, LWA_ALPHA | LWA_COLORKEY] {
            let window = Window::new(WS_EX_LAYERED);
            let hwnd = window.0;
            write_attributes(hwnd, key, 153, flags).unwrap();
            let original = read_layered(hwnd).unwrap();
            pin_window(hwnd, null_mut()).unwrap();
            let start = if flags & LWA_ALPHA != 0 { 60 } else { 100 };
            assert_eq!(current_opacity(hwnd).unwrap(), start);
            for step in 1..=2 {
                assert!(step_window_opacity(hwnd, -OPACITY_STEP).unwrap());
                let LayeredRestore::Layered {
                    color_key,
                    alpha,
                    flags: actual,
                } = read_layered(hwnd).unwrap()
                else {
                    panic!("lost the layered style")
                };
                assert_eq!(actual, flags | LWA_ALPHA);
                assert_eq!(alpha, alpha_from_percent(start - step * OPACITY_STEP));
                if flags & LWA_COLORKEY != 0 {
                    assert_eq!(color_key, key);
                }
            }
            unpin_window(hwnd).unwrap();
            assert_eq!(read_layered(hwnd).unwrap(), original);
        }
    }

    #[test]
    fn an_unreadable_layered_window_is_left_untouched() {
        let _desktop = desktop();
        let window = Window::new(WS_EX_LAYERED);
        let hwnd = window.0;
        pin_window(hwnd, null_mut()).unwrap();
        assert!(step_window_opacity(hwnd, -OPACITY_STEP).is_err());
        assert_eq!(with_pin(hwnd, |pin| pin.layered), Some(None));
        assert!(is_layered(hwnd));
        assert!(read_layered(hwnd).is_err());
    }

    unsafe extern "system" fn refuse_layered_style(
        hwnd: HWND,
        msg: u32,
        w: WPARAM,
        l: LPARAM,
        _: usize,
        _: usize,
    ) -> LRESULT {
        if msg == WM_STYLECHANGING && w as i32 == GWL_EXSTYLE {
            // SAFETY: Windows provides a writable STYLESTRUCT for the duration
            // of WM_STYLECHANGING on the fixture's owning thread.
            let style = unsafe { &mut *(l as *mut STYLESTRUCT) };
            style.styleNew = (style.styleNew & !WS_EX_LAYERED) | (style.styleOld & WS_EX_LAYERED);
            return 0;
        }
        // SAFETY: forward the original arguments in this subclass callback.
        unsafe { DefSubclassProc(hwnd, msg, w, l) }
    }

    #[test]
    fn a_refused_style_reports_failure_and_leaves_no_restore_record() {
        let _desktop = desktop();
        let window = Window::new(0);
        let hwnd = window.0;
        pin_window(hwnd, null_mut()).unwrap();
        window.refuse_layered_changes(true);
        assert!(step_window_opacity(hwnd, -OPACITY_STEP).is_err());
        assert!(!is_layered(hwnd));
        assert_eq!(with_pin(hwnd, |pin| pin.layered), Some(None));
        window.refuse_layered_changes(false);
        assert!(step_window_opacity(hwnd, -OPACITY_STEP).unwrap());
        assert_eq!(current_opacity(hwnd).unwrap(), 90);
        unpin_window(hwnd).unwrap();
        assert!(!is_layered(hwnd));
    }

    #[test]
    fn release_retries_a_layered_restore_refused_at_unpin() {
        let _desktop = desktop();
        let window = Window::new(0);
        let hwnd = window.0;
        pin_window(hwnd, null_mut()).unwrap();
        assert!(step_window_opacity(hwnd, -OPACITY_STEP).unwrap());
        window.refuse_layered_changes(true);
        assert!(unpin_window(hwnd).is_err());
        assert!(!tracked(hwnd));
        assert!(is_layered(hwnd));
        window.refuse_layered_changes(false);
        release().unwrap();
        assert!(!is_layered(hwnd));
        assert!(!is_topmost(hwnd));
    }
}
