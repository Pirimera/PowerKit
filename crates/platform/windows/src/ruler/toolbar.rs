//! Native hosting for the reactor-owned toolbar. WinUI owns grip capture,
//! button interaction, layout and focus. This thread moves the top-level HWND.
use super::*;
use powerkit_app::view::ruler::{BAR_HEIGHT, GRIP, size};
use std::cell::Cell;
use windows_sys::Win32::{
    Graphics::Dwm::{DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute},
    System::Threading::GetCurrentThreadId,
    UI::{
        Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_RBUTTON, VK_RETURN, VK_TAB},
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
    },
};

const SUBCLASS: usize = 0x504b;
const TIMER_MOVE: usize = 0x504b04;
thread_local! {
    static GRAB: Cell<Option<(f64, f64)>> = const { Cell::new(None) };
    static ABOVE: Cell<bool> = const { Cell::new(false) };
    static INPUT: Cell<HHOOK> = const { Cell::new(null_mut()) };
    static NAVIGATING: Cell<bool> = const { Cell::new(false) };
}

pub(super) fn attach(hwnd: HWND) -> io::Result<()> {
    if hwnd.is_null() {
        return Err(Fault::MeasureSurface.into());
    }
    if RULER.with(|r| r.borrow().toolbar == hwnd) {
        return Ok(());
    }
    // SAFETY: the composition root supplies the WinUI top-level handle on its
    // creating thread. Borrow it through NCDESTROY, never destroy it ourselves.
    unsafe {
        if GetWindowThreadProcessId(hwnd, null_mut()) != GetCurrentThreadId()
            || SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE) == 0
            || SetWindowSubclass(hwnd, Some(subclass), SUBCLASS, 0) == 0
        {
            return Err(io::Error::last_os_error());
        }
        let style = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32;
        SetWindowLongPtrW(
            hwnd,
            GWL_STYLE,
            ((style & !WS_OVERLAPPEDWINDOW) | WS_POPUP) as isize,
        );
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        SetWindowLongPtrW(
            hwnd,
            GWL_EXSTYLE,
            ((ex & !WS_EX_APPWINDOW) | WS_EX_TOOLWINDOW) as isize,
        );
    }
    RULER.with(|r| r.borrow_mut().toolbar = hwnd);
    Ok(())
}

fn position(work: RECT, dpi: i32, remembered: Option<POINT>, model: &mut Model) -> RECT {
    let px = |dip: i32| (dip * dpi + 48) / 96;
    let (width, height) = size(model);
    let (width, height) = (px(width), px(height));
    let anchor = remembered.unwrap_or(POINT {
        x: work.left + (work.right - work.left - width) / 2,
        y: work.top + px(12),
    });
    let left = anchor.x.min(work.right - width).max(work.left);
    // Remember the tool row, never the origin of the optional list or notice.
    // Flip the other rows above it if they would otherwise displace the grip.
    let extra = height - px(BAR_HEIGHT);
    model.above = extra > 0 && anchor.y + height > work.bottom && anchor.y - extra >= work.top;
    let y = if model.above {
        anchor.y - extra
    } else {
        anchor.y
    };
    let top = y.min(work.bottom - height).max(work.top);
    RECT {
        left,
        top,
        right: left + width,
        bottom: top + height,
    }
}

pub(super) fn place(hwnd: HWND, model: &mut Model) -> io::Result<()> {
    let remembered = RULER.with(|r| r.borrow().toolbar_at);
    // SAFETY: monitor handles are borrowed for these synchronous queries.
    // The work area and DPI out-parameters are stack-owned. A missing saved
    // location uses (0, 0), which belongs to the primary monitor.
    unsafe {
        let monitor = MonitorFromPoint(remembered.unwrap_or_default(), MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..std::mem::zeroed()
        };
        if GetMonitorInfoW(monitor, &mut info) == 0 {
            return Err(io::Error::last_os_error());
        }
        let mut dpi = 96;
        let mut vertical = 96;
        let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut vertical);
        let rect = position(info.rcWork, dpi.max(96) as i32, remembered, model);
        ABOVE.set(model.above);
        let mut flags = SWP_NOACTIVATE | SWP_FRAMECHANGED;
        if model.notice_only {
            flags |= SWP_SHOWWINDOW;
        }
        if SetWindowPos(
            hwnd,
            HWND_TOPMOST,
            rect.left,
            rect.top,
            rect.right - rect.left,
            rect.bottom - rect.top,
            flags,
        ) == 0
        {
            return Err(io::Error::last_os_error());
        }
        // Ask DWM to round the whole borderless window, including the
        // acrylic backing behind XAML. The preference is copied synchronously.
        let round = DWMWCP_ROUND;
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE as u32,
            (&raw const round).cast(),
            size_of_val(&round) as u32,
        );
    }
    Ok(())
}

pub(super) fn prepare(hwnd: HWND) -> io::Result<()> {
    place(hwnd, &mut toolbar_model())?;
    NAVIGATING.set(false);
    // SAFETY: the hook is local to this UI thread. Stop it before the next
    // session and before the WinUI window is released.
    let hook = unsafe {
        SetWindowsHookExW(
            WH_GETMESSAGE,
            Some(messages),
            null_mut(),
            GetCurrentThreadId(),
        )
    };
    if hook.is_null() {
        return Err(io::Error::last_os_error());
    }
    INPUT.set(hook);
    Ok(())
}

pub(super) fn stop_input(hwnd: HWND) {
    stop_move(hwnd);
    ABOVE.set(false);
    let hook = INPUT.replace(null_mut());
    if !hook.is_null() {
        // SAFETY: take the handle just once on the installing UI thread.
        unsafe {
            UnhookWindowsHookEx(hook);
        }
    }
}

/// The toolbar's visual grip and the move cursor share the same metrics.
/// The rect is in screen coordinates, including monitors left of the primary.
fn row_rect(window: RECT, dpi: i32, above: bool) -> RECT {
    let height = (BAR_HEIGHT * dpi + 48) / 96;
    let top = if above {
        window.bottom - height
    } else {
        window.top
    };
    RECT {
        top,
        bottom: top + height,
        ..window
    }
}

fn in_grip(row: RECT, point: POINT, dpi: i32, rtl: bool) -> bool {
    let x = if rtl {
        row.right - 1 - point.x
    } else {
        point.x - row.left
    };
    (0..(GRIP * dpi + 48) / 96).contains(&x) && (row.top..row.bottom).contains(&point.y)
}

fn row(hwnd: HWND) -> Option<(RECT, i32)> {
    let mut window = RECT::default();
    // SAFETY: caller runs on the owning thread. GetWindowRect fills this
    // stack buffer synchronously. The HWND stays with the WinUI host.
    unsafe {
        if GetWindowRect(hwnd, &mut window) == 0 {
            return None;
        }
        let dpi = GetDpiForWindow(hwnd).max(96) as i32;
        Some((row_rect(window, dpi, ABOVE.get()), dpi))
    }
}

fn over_grip(hwnd: HWND) -> bool {
    let Some((rect, dpi)) = row(hwnd) else {
        return false;
    };
    let mut at = POINT::default();
    let rtl = RULER.with(|r| r.borrow().language == UiLanguage::Arabic);
    // SAFETY: Windows fills this stack-owned screen point synchronously.
    unsafe { GetCursorPos(&mut at) != 0 && in_grip(rect, at, dpi, rtl) }
}

pub(super) fn moving() -> bool {
    GRAB.get().is_some()
}

fn primary_down() -> bool {
    // SAFETY: these queries have no borrowed data. The asynchronous key
    // state is physical, while XAML reports the logical primary button.
    unsafe {
        let key = if GetSystemMetrics(SM_SWAPBUTTON) != 0 {
            VK_RBUTTON
        } else {
            VK_LBUTTON
        };
        GetAsyncKeyState(key.into()) < 0
    }
}

pub(super) fn begin_move(hwnd: HWND, x: f64, y: f64) {
    // The WinUI event can arrive after a quick release. Never manufacture
    // another button press or take capture away from the XAML input site.
    if moving() || !primary_down() {
        return;
    }
    // SAFETY: the session borrows the live WinUI window on this thread.
    // Stop this private timer before hiding or releasing the window.
    if unsafe { SetTimer(hwnd, TIMER_MOVE, 10, None) } != 0 {
        GRAB.set(Some((x, y)));
        move_while_held(hwnd);
    }
}

fn drag_origin(at: POINT, grab: (f64, f64), dpi: u32) -> (i32, i32) {
    // Preserve fractional DIPs until we know the current monitor's scale.
    // Rounding twice can nudge a stationary toolbar by one pixel on press.
    let px = |dip: f64| (dip * f64::from(dpi.max(96)) / 96.0).round() as i32;
    (at.x - px(grab.0), at.y - px(grab.1))
}

fn move_while_held(hwnd: HWND) {
    let Some(grab) = GRAB.get() else { return };
    let mut at = POINT::default();
    let mut bounds = RECT::default();
    // SAFETY: both out-parameters are stack-owned. No session borrow spans
    // SetWindowPos, which can reenter WinUI on this thread during DPI changes.
    unsafe {
        if GetCursorPos(&mut at) == 0 || GetWindowRect(hwnd, &mut bounds) == 0 || !primary_down() {
            end_move(hwnd);
            return;
        }
        let (left, top) = drag_origin(at, grab, GetDpiForWindow(hwnd));
        if (bounds.left, bounds.top) != (left, top)
            && SetWindowPos(
                hwnd,
                null_mut(),
                left,
                top,
                0,
                0,
                SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOZORDER,
            ) == 0
        {
            end_move(hwnd);
        }
    }
}

fn stop_move(hwnd: HWND) -> bool {
    if GRAB.take().is_none() {
        return false;
    }
    // SAFETY: only the owning UI thread disarms its active drag timer.
    unsafe {
        KillTimer(hwnd, TIMER_MOVE);
    }
    true
}

pub(super) fn end_move(hwnd: HWND) {
    if !stop_move(hwnd) {
        return;
    }
    if let Some((rect, _)) = row(hwnd) {
        let at = POINT {
            x: rect.left,
            y: rect.top,
        };
        RULER.with(|r| r.borrow_mut().toolbar_at = Some(at));
        refresh_toolbar();
        request_refresh();
    }
}

fn route(message: &MSG) -> bool {
    match message.message {
        WM_MOUSEMOVE | WM_POINTERUPDATE => {
            if with_session(|s| s.monitors.iter().any(|m| m.last_cross.is_some())) == Some(true) {
                request_refresh();
            }
            false
        }
        WM_MOUSEWHEEL => {
            // Depending on Windows' wheel routing, the focused XAML child
            // may receive a notch intended for the overlay under the pointer.
            let Some((hwnd, expanded)) = with_session(|s| (s.toolbar, s.expanded)) else {
                return false;
            };
            if expanded && paint::cursor(hwnd).is_none() {
                return false;
            }
            on_wheel(message.wParam);
            true
        }
        WM_KEYDOWN | WM_SYSKEYDOWN => {
            // Tab hands Enter to the focused XAML button until the next
            // measurement key or pointer action. Space always stays native.
            match message.wParam as u16 {
                VK_TAB => {
                    NAVIGATING.set(true);
                    return false;
                }
                VK_RETURN if NAVIGATING.get() => return false,
                _ => {}
            }
            let handled = on_key(message.wParam, message.lParam);
            if handled {
                NAVIGATING.set(false);
            }
            handled
        }
        _ => false,
    }
}

pub(super) fn resume_measurement() {
    NAVIGATING.set(false);
}

/// XAML receives keys in child windows. Limit interception to the active
/// toolbar subtree, after the message is removed, before accelerator processing.
unsafe extern "system" fn messages(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    // SAFETY: for HC_ACTION the OS lends this hook a writable MSG. No pointer
    // or reference to that buffer survives this synchronous thread-local call.
    unsafe {
        if code == HC_ACTION as i32 && w == PM_REMOVE as usize {
            let message = &mut *(l as *mut MSG);
            if matches!(
                message.message,
                WM_KEYDOWN | WM_SYSKEYDOWN | WM_MOUSEWHEEL | WM_MOUSEMOVE | WM_POINTERUPDATE
            ) && !message.hwnd.is_null()
            {
                let toolbar = session_toolbar();
                if !toolbar.is_null()
                    && GetAncestor(message.hwnd, GA_ROOT) == toolbar
                    && route(message)
                {
                    message.message = WM_NULL;
                }
            }
        }
        CallNextHookEx(null_mut(), code, w, l)
    }
}

unsafe extern "system" fn subclass(
    hwnd: HWND,
    msg: u32,
    w: WPARAM,
    l: LPARAM,
    _: usize,
    _: usize,
) -> LRESULT {
    match msg {
        WM_CLOSE if active() => {
            end_session();
            return 0;
        }
        WM_MOUSEACTIVATE if !active() => return MA_NOACTIVATEANDEAT as LRESULT,
        WM_SETCURSOR if active() && over_grip(hwnd) => {
            // SAFETY: borrowed shared system cursor, owned by Windows.
            unsafe {
                SetCursor(LoadCursorW(null_mut(), IDC_SIZEALL));
            }
            return 1;
        }
        WM_CANCELMODE => end_move(hwnd),
        WM_ACTIVATE if (w & 0xffff) as u32 == WA_INACTIVE => {
            end_move(hwnd);
            if with_session(|s| s.state.pressed().is_some()) == Some(true) {
                input::cancel_drag();
                request_refresh();
            }
        }
        WM_DISPLAYCHANGE => request_display_change(),
        WM_THEMECHANGED | WM_SYSCOLORCHANGE | WM_SETTINGCHANGE if active() => refresh_toolbar(),
        WM_TIMER if w == TIMER_MOVE => {
            move_while_held(hwnd);
            return 0;
        }
        WM_TIMER if w == TIMER_PAINT => {
            paint::on_frame();
            return 0;
        }
        WM_TIMER if w == TIMER_COPY => {
            copy::retry();
            return 0;
        }
        WM_TIMER if w == TIMER_NOTICE => {
            display_list::dismiss_notice();
            return 0;
        }
        WM_NCDESTROY => {
            // SAFETY: this is the last callback before the borrowed HWND expires.
            unsafe {
                RemoveWindowSubclass(hwnd, Some(subclass), SUBCLASS);
            }
            suspend();
            RULER.with(|r| r.borrow_mut().toolbar = null_mut());
        }
        _ => {}
    }
    // SAFETY: forward each unconsumed message with the original arguments.
    unsafe { DefSubclassProc(hwnd, msg, w, l) }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn drag_keeps_fractional_grip_offsets_on_scaled_and_negative_monitors() {
        let grab = (15.5, 113.5);
        let at = POINT { x: -30, y: 10 };
        assert_eq!(drag_origin(at, grab, 192), (-61, -217));
        assert_eq!(drag_origin(at, grab, 144), (-53, -160));
        assert_eq!(drag_origin(at, grab, 120), (-49, -132));
    }

    #[test]
    fn native_grip_follows_the_visible_row_with_negative_coordinates_and_rtl() {
        let window = RECT {
            left: -480,
            right: 0,
            top: -250,
            bottom: 50,
        };
        let row = row_rect(window, 192, true);
        assert_eq!((row.top, row.bottom), (-50, 50));
        for rtl in [false, true] {
            let hit = |x, y| {
                in_grip(
                    row,
                    POINT {
                        x: if rtl { -1 - x } else { -480 + x },
                        y,
                    },
                    192,
                    rtl,
                )
            };
            assert!(hit(0, -50) && hit(53, 49));
            assert!(!hit(54, 20) && !hit(20, -51) && !hit(20, 50));
            assert!(!hit(95, 0));
        }
    }

    #[test]
    fn list_and_notices_expand_away_from_a_parked_grip() {
        let work = RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1080,
        };
        let mut model = Model::default();
        for y in [0, 1005] {
            for expanded in [false, true] {
                model.expanded = expanded;
                model.notice = Some(Notice::Tolerance(42));
                let window = position(work, 144, Some(POINT { x: 123, y }), &mut model);
                assert_eq!(model.above, y == 1005);
                let bar = row_rect(window, 144, model.above);
                assert_eq!((bar.left, bar.top), (123, y));
            }
        }
    }

    #[test]
    fn position_scales_and_constrains_the_whole_expanded_window() {
        let work = RECT {
            left: -1920,
            top: 0,
            right: 0,
            bottom: 1080,
        };
        let mut model = Model::default();
        let rect = position(work, 144, None, &mut model);
        assert_eq!(rect.top, 18);
        assert_eq!(rect.left + rect.right, -1920);
        model.expanded = true;
        model.notice = Some(Notice::Tolerance(255));
        let rect = position(work, 192, Some(POINT { x: 100, y: 1300 }), &mut model);
        assert_eq!((rect.right, rect.bottom), (0, 1080));
        let rect = position(work, 192, Some(POINT { x: -2200, y: -200 }), &mut model);
        assert_eq!((rect.left, rect.top), (-1920, 0));
    }
}
