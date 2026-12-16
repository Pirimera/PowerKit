//! Measurement keys from an overlay or the toolbar. Unhandled keys stay with
//! the focused control so its normal keyboard navigation still works.
use super::*;
use powerkit_app::controller::screen_ruler::keyboard::{Arrow, Enter};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    VK_0, VK_1, VK_4, VK_DOWN, VK_L, VK_LEFT, VK_LWIN, VK_MENU, VK_NUMPAD0, VK_RETURN, VK_RIGHT,
    VK_RWIN, VK_SHIFT, VK_UP,
};

#[derive(Debug, PartialEq, Eq)]
enum Action {
    Escape,
    Select(Mode),
    ResetTolerance,
    ToggleList,
    Move(Arrow),
    Enter,
}

fn binding(vk: u16, ctrl: bool, measuring: bool) -> Option<Action> {
    Some(match vk {
        VK_ESCAPE => Action::Escape,
        VK_0 | VK_NUMPAD0 if ctrl => Action::ResetTolerance,
        VK_L if ctrl => Action::ToggleList,
        VK_1..=VK_4 if ctrl => Action::Select(super::super::shortcut(usize::from(vk - VK_0))?),
        _ if !measuring => return None,
        VK_RETURN if !ctrl => Action::Enter,
        VK_LEFT => Action::Move(Arrow::Left),
        VK_RIGHT => Action::Move(Arrow::Right),
        VK_UP => Action::Move(Arrow::Up),
        VK_DOWN => Action::Move(Arrow::Down),
        _ => return None,
    })
}

fn held(key: u16) -> bool {
    // SAFETY: query only the keyboard state of this UI thread's message queue.
    unsafe { GetKeyState(i32::from(key)) < 0 }
}

/// Bit 30 identifies a repeated keydown. Allow continuous arrow movement
/// while ensuring that holding Enter cannot also finish a new drag.
fn ignore_repeat(action: &Action, l: LPARAM) -> bool {
    l & (1 << 30) != 0 && !matches!(action, Action::Move(_))
}

pub(in crate::ruler) fn on_key(vk: WPARAM, l: LPARAM) -> bool {
    if l & (1 << 29) != 0 || held(VK_MENU) || held(VK_LWIN) || held(VK_RWIN) {
        return false;
    }
    let Some((measuring, keyboard_drag)) = with_session(|s| {
        (!s.rebuilding).then_some((s.state.mode() != Mode::None, s.keyboard_drag))
    })
    .flatten() else {
        return false;
    };
    let ctrl = held(VK_CONTROL);
    let Some(action) = binding(vk as u16, ctrl, measuring) else {
        return false;
    };
    if ignore_repeat(&action, l) {
        return true;
    }
    match action {
        Action::Escape if keyboard_drag => {
            cancel_drag();
            request_refresh();
        }
        Action::Escape => escape(),
        Action::Select(mode) => select_tool(mode),
        Action::ResetTolerance => adjust_tolerance(None),
        Action::ToggleList => super::super::dispatch(super::super::Action::ToggleList),
        Action::Move(arrow) => move_cursor(arrow, ctrl),
        Action::Enter => enter(held(VK_SHIFT)),
    }
    true
}

fn screen_position() -> Option<POINT> {
    let mut point = POINT::default();
    // SAFETY: GetCursorPos writes to this stack value before returning.
    (unsafe { GetCursorPos(&mut point) } != 0).then_some(point)
}

fn move_cursor(arrow: Arrow, ctrl: bool) {
    let Some(point) = screen_position() else {
        return;
    };
    let (x, y) = arrow.step((point.x, point.y), ctrl);
    // SAFETY: only an active measurement moves the pointer. Windows applies
    // the Bounds clip rectangle and virtual desktop limits to the new point.
    if unsafe { SetCursorPos(x, y) } == 0 {
        fail(io::Error::last_os_error());
        return;
    }
    // Read the actual position after clipping. Key messages can precede
    // WM_MOUSEMOVE, including an immediate second Enter.
    if let Some((hwnd, point, _)) = target() {
        on_move(hwnd, point);
    } else {
        request_refresh();
    }
}

fn target() -> Option<(HWND, (i32, i32), Enter)> {
    let (toolbar, captured) = with_session(|s| (s.toolbar, s.captured))?;
    let point = if captured.is_some() {
        screen_position()?
    } else {
        paint::cursor(toolbar)?
    };
    with_session(|s| {
        if s.rebuilding || s.toolbar != toolbar {
            return None;
        }
        s.monitors.iter().enumerate().find_map(|(i, monitor)| {
            let local = paint::local_point(monitor.display, point)?;
            let action = s.state.enter_at(i)?;
            (!monitor.hwnd.is_null()).then_some((monitor.hwnd, local, action))
        })
    })
    .flatten()
}

fn enter(shift: bool) {
    let Some((hwnd, point, action)) = target() else {
        // Tab navigation was handled before entering measurement mode. Do
        // not activate a previously focused Remove button over the toolbar.
        return;
    };
    match action {
        Enter::StartBounds => on_down(hwnd, point, true),
        Enter::FinishBounds => on_up(hwnd, point, shift),
        Enter::MeasureSpacing => {
            on_down(hwnd, point, true);
            on_up(hwnd, point, shift);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{VK_5, VK_TAB};

    #[test]
    fn tool_selection_and_tolerance_shortcuts_leave_navigation_alone() {
        assert_eq!(
            binding(VK_1, true, false),
            Some(Action::Select(Mode::Bounds))
        );
        assert_eq!(
            binding(VK_4, true, true),
            Some(Action::Select(Mode::Vertical))
        );
        assert_eq!(binding(VK_1, false, true), None);
        assert_eq!(binding(VK_5, true, true), None);
        assert_eq!(binding(VK_0, true, true), Some(Action::ResetTolerance));
        assert_eq!(binding(VK_0, false, true), None);
        assert_eq!(binding(VK_L, true, false), Some(Action::ToggleList));
        assert_eq!(binding(VK_L, false, true), None);
        assert_eq!(binding(VK_RETURN, false, false), None);
        assert_eq!(binding(VK_LEFT, true, false), None);
        assert_eq!(binding(VK_TAB, false, true), None);
        assert_eq!(binding(VK_RETURN, false, true), Some(Action::Enter));
    }

    #[test]
    fn only_arrows_can_auto_repeat() {
        for key in [
            VK_ESCAPE, VK_RETURN, VK_0, VK_1, VK_LEFT, VK_UP, VK_DOWN, VK_RIGHT,
        ] {
            let action = binding(key, matches!(key, VK_0 | VK_1), true).unwrap();
            assert!(!ignore_repeat(&action, 1));
            assert_eq!(
                ignore_repeat(&action, 1 << 30),
                !matches!(action, Action::Move(_))
            );
        }
    }
}
