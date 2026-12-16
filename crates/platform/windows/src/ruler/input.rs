//! Overlay input. Mouse messages carry monitor-local coordinates, including
//! the final point of a drag. Only Bounds confines and captures the pointer.
use super::*;
mod keys;
pub(super) use keys::on_key;

// WPARAM's Shift flag from WinUser.h (MK_SHIFT).
const SHIFT: WPARAM = 0x0004;

pub(super) unsafe extern "system" fn overlay_proc(
    hwnd: HWND,
    msg: u32,
    w: WPARAM,
    l: LPARAM,
) -> LRESULT {
    match msg {
        WM_ERASEBKGND => return 1,
        WM_SETCURSOR => {
            // SAFETY: the cross and arrow are shared system cursors. Only
            // the spacing tools draw their own pointer on the overlay.
            unsafe {
                let cursor = match with_session(|s| s.state.mode()) {
                    Some(Mode::Bounds) => LoadCursorW(null_mut(), IDC_CROSS),
                    Some(mode) if mode.edges() => null_mut(),
                    _ => LoadCursorW(null_mut(), IDC_ARROW),
                };
                SetCursor(cursor);
            }
            return 1;
        }
        WM_LBUTTONDOWN => on_down(hwnd, point_from(l), false),
        WM_MOUSEMOVE => on_move(hwnd, point_from(l)),
        WM_LBUTTONUP => on_up(hwnd, point_from(l), w & SHIFT != 0),
        WM_RBUTTONUP => on_right(hwnd),
        WM_MOUSEWHEEL => on_wheel(w),
        WM_CAPTURECHANGED | WM_CANCELMODE => {
            if with_session(|s| s.captured == Some(hwnd)) == Some(true) {
                cancel_drag();
                request_refresh();
            }
        }
        WM_DPICHANGED => request_display_change(),
        WM_CLOSE => end_session(),
        WM_KEYDOWN | WM_SYSKEYDOWN if on_key(w, l) => {}
        // SAFETY: forward the original message on the owning window thread.
        _ => return unsafe { DefWindowProcW(hwnd, msg, w, l) },
    }
    0
}

pub(super) fn point_from(l: LPARAM) -> (i32, i32) {
    (l as i16 as i32, (l >> 16) as i16 as i32)
}

fn index(s: &Session, hwnd: HWND) -> Option<usize> {
    if s.rebuilding || hwnd.is_null() {
        return None;
    }
    s.monitors.iter().position(|m| m.hwnd == hwnd)
}

fn bounded(point: (i32, i32), d: Display) -> (i32, i32) {
    (
        point.0.clamp(0, d.width - 1),
        point.1.clamp(0, d.height - 1),
    )
}

fn on_down(hwnd: HWND, point: (i32, i32), keyboard: bool) {
    // The overlays intentionally never activate. After an app switch, regain
    // the toolbar's keyboard focus before starting any cursor confinement.
    let toolbar = session_toolbar();
    // SAFETY: the toolbar is borrowed on its UI thread. Activation may send
    // window messages so the overlay is checked again in the session below.
    if toolbar.is_null()
        || unsafe { GetForegroundWindow() != toolbar && SetForegroundWindow(toolbar) == 0 }
    {
        return;
    }
    toolbar::resume_measurement();
    let drag = with_session(|s| {
        let Some(i) = index(s, hwnd) else {
            return false;
        };
        // A spacing release can land outside the overlay (e.g. on the bar).
        if s.captured.is_none() {
            s.state.cancel_press();
        }
        let started = s.state.press(i, point);
        if s.state.pressed() == Some(i)
            && let Some(pending) = &mut s.pending_copy
        {
            pending.keep_open();
        }
        if started {
            s.monitors[i].dirty = true;
            s.captured = Some(hwnd);
            s.keyboard_drag = keyboard;
        }
        started
    });
    if drag != Some(true) {
        return;
    }
    // SAFETY: this UI thread owns the pressed overlay. Capture can send
    // synchronous messages, so there is no active session borrow here.
    let ok = unsafe {
        SetCapture(hwnd);
        let mut rect = RECT::default();
        GetCapture() == hwnd && GetWindowRect(hwnd, &mut rect) != 0 && ClipCursor(&rect) != 0
    };
    if !ok {
        let error = io::Error::last_os_error();
        cancel_drag();
        fail(error);
        return;
    }
    request_refresh();
}

fn on_move(hwnd: HWND, point: (i32, i32)) {
    if with_session(|s| {
        let Some(i) = index(s, hwnd) else {
            return false;
        };
        if s.state.drag_to(i, bounded(point, s.monitors[i].display)) {
            s.monitors[i].dirty = true;
            true
        } else {
            s.state.mode().edges()
        }
    }) == Some(true)
    {
        request_refresh();
    }
}

/// Detach the logical drag first. ReleaseCapture itself sends WM_CAPTURECHANGED.
pub(super) fn cancel_drag() {
    let captured = with_session(|s| {
        s.keyboard_drag = false;
        let pressed = s.state.pressed();
        if s.state.cancel_press()
            && let Some(i) = pressed
        {
            s.monitors[i].dirty = true;
        }
        s.captured.take()
    });
    release_pointer(captured.flatten());
}

pub(super) fn release_pointer(captured: Option<HWND>) {
    if let Some(hwnd) = captured {
        // SAFETY: release only our own UI-thread confinement. On external
        // capture loss the new owner must keep its capture.
        unsafe {
            ClipCursor(null());
            if GetCapture() == hwnd {
                ReleaseCapture();
            }
        }
    }
}

fn on_up(hwnd: HWND, point: (i32, i32), shift: bool) {
    let result = with_session(|s| {
        let i = index(s, hwnd)?;
        if s.state.pressed() != Some(i) {
            return None;
        }
        let monitor = &mut s.monitors[i];
        let point = bounded(point, monitor.display);
        let measured = if s.state.mode().edges() {
            match monitor.measure(&s.state, point) {
                Ok(span) => Some(span),
                Err(error) => return Some(Err(error)),
            }
        } else {
            None
        };
        let release = s.state.release(i, point, shift, measured)?;
        s.keyboard_drag = false;
        monitor.dirty = true;
        Some(Ok((i, release, s.captured.take())))
    })
    .flatten();
    let Some(result) = result else {
        return;
    };
    match result {
        Ok((i, release, captured)) => {
            release_pointer(captured);
            let text = copy::measurements(release.current.map(|span| (i, span)));
            copy::submit(text, release.close);
            super::refresh_toolbar();
            request_refresh();
        }
        Err(error) => fail(error),
    }
}

fn on_right(hwnd: HWND) {
    let action = with_session(|s| {
        let i = index(s, hwnd)?;
        s.monitors[i].dirty = true;
        Some(s.state.right_click(i))
    })
    .flatten();
    match action {
        Some(BoundsRight::CancelDrag) => {
            cancel_drag();
            request_refresh();
        }
        Some(BoundsRight::ClearKept) => request_refresh(),
        Some(BoundsRight::Close) => end_session(),
        None => {}
    }
    if action.is_some() {
        super::refresh_toolbar();
    }
}

#[derive(Default)]
pub(super) struct Wheel(i32);

impl Wheel {
    fn steps(&mut self, delta: i16) -> i32 {
        self.0 += i32::from(delta);
        let steps = self.0 / WHEEL_DELTA as i32;
        self.0 %= WHEEL_DELTA as i32;
        steps
    }

    /// Ctrl+0 also drops any fractional notch left by a high-resolution wheel.
    fn adjust(&mut self, state: &mut Controller, delta: Option<i16>) -> Option<u8> {
        if let Some(delta) = delta {
            if !state.wheel(self.steps(delta)) {
                return None;
            }
        } else {
            self.0 = 0;
            state.reset_tolerance();
        }
        Some(state.tolerance())
    }
}

pub(super) fn on_wheel(w: WPARAM) {
    adjust_tolerance(Some((w >> 16) as i16));
}

fn adjust_tolerance(delta: Option<i16>) {
    if let Some(value) = with_session(|s| {
        let value = s.wheel.adjust(&mut s.state, delta)?;
        for monitor in &mut s.monitors {
            monitor.dirty |= monitor.last_cross.is_some();
        }
        Some(value)
    })
    .flatten()
    {
        super::show_tolerance(value);
        request_refresh();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn precise_and_batched_wheels_preserve_notches_and_direction() {
        let mut wheel = Wheel::default();
        assert_eq!([30, 30, 30, 30].map(|v| wheel.steps(v)), [0, 0, 0, 1]);
        assert_eq!(wheel.steps(240), 2);
        assert_eq!(wheel.steps(-150), -1);
        assert_eq!(wheel.steps(30), 0);
        assert_eq!(wheel.steps(-90), 0);
        assert_eq!(wheel.steps(-30), -1);
    }

    #[test]
    fn resetting_shows_the_saved_tolerance_and_discards_partial_steps() {
        let mut wheel = Wheel::default();
        let settings = Settings {
            tolerance: 42,
            ..Settings::from(&Preferences::default())
        };
        let mut state = Controller::new(settings, 1);
        assert_eq!(wheel.adjust(&mut state, Some(180)), Some(57));
        assert_eq!(wheel.adjust(&mut state, None), Some(42));
        assert_eq!(wheel.adjust(&mut state, Some(60)), None);
        assert_eq!(wheel.adjust(&mut state, Some(60)), Some(57));
        assert_eq!(state.settings().tolerance, 42);
    }

    #[test]
    fn mouse_points_are_signed() {
        assert_eq!(point_from(0xfffd_0004), (4, -3));
        assert_eq!(point_from(0x0009_fffc), (-4, 9));
    }
}
