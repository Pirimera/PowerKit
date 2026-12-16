//! Explicit opt-in only. Drive the real WinUI input site, including capture,
//! instead of sending a hit test to its parent and assuming the bar moved.
use super::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;

pub(super) const POLL: usize = 3;
thread_local! {
    pub(super) static ENABLED: Cell<bool> = const { Cell::new(false) };
    static WORKER: RefCell<Option<thread::JoinHandle<io::Result<()>>>> = const { RefCell::new(None) };
}

#[test]
#[ignore = "moves the system pointer and clicks and drags the test grip; run alone on an idle interactive desktop"]
fn winui_ruler_drag() -> io::Result<()> {
    run_test(|app| {
        ENABLED.set(true);
        run_loop(app)
    })
}

pub(super) fn start(app: HWND) -> io::Result<()> {
    let hwnd = winui_host::ruler().ok_or_else(|| io::Error::other("Missing ruler"))?;
    let rtl = ruler::toolbar_model().language == powerkit_core::locale::UiLanguage::Arabic;
    // SAFETY: this listener owns the timer. The worker only queries the
    // toolbar by handle. Keep pumping WinUI until it releases the button.
    if unsafe { SetTimer(app, POLL, 50, None) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let handle = hwnd as usize;
    WORKER.set(Some(thread::spawn(move || exercise(handle as HWND, rtl))));
    Ok(())
}

pub(super) fn poll(app: HWND) -> io::Result<()> {
    if WORKER.with_borrow(|worker| worker.as_ref().is_some_and(thread::JoinHandle::is_finished)) {
        // SAFETY: the timer belongs to this thread's listener.
        unsafe {
            KillTimer(app, POLL);
        }
        let result = WORKER
            .take()
            .unwrap()
            .join()
            .map_err(|_| io::Error::other("Drag worker panicked"))?;
        finish(result);
    }
    Ok(())
}

struct Pointer {
    saved: POINT,
    release: Option<MOUSE_EVENT_FLAGS>,
}

impl Drop for Pointer {
    fn drop(&mut self) {
        if let Some(release) = self.release {
            let _ = button(release);
        }
        // SAFETY: restore the screen position saved before the trial.
        unsafe {
            SetCursorPos(self.saved.x, self.saved.y);
        }
    }
}

fn button(flags: MOUSE_EVENT_FLAGS) -> io::Result<()> {
    let input = INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dwFlags: flags,
                ..Default::default()
            },
        },
    };
    // SAFETY: SendInput reads one initialized INPUT synchronously. The caller
    // verifies the topmost window under the pointer before pressing.
    if unsafe { SendInput(1, &input, size_of::<INPUT>() as i32) } != 1 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

fn bounds(hwnd: HWND) -> io::Result<RECT> {
    let mut rect = RECT::default();
    // SAFETY: no cross-thread window mutation. The output is stack-owned.
    if unsafe { GetWindowRect(hwnd, &mut rect) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(rect)
}

fn exercise(hwnd: HWND, rtl: bool) -> io::Result<()> {
    let initial = bounds(hwnd)?;
    let mut saved = POINT::default();
    // SAFETY: synchronous queries only. Refuse to disturb an active gesture.
    let dpi = unsafe {
        if GetCursorPos(&mut saved) == 0
            || GetSystemMetrics(SM_SWAPBUTTON) != 0
            || [
                VK_LBUTTON, VK_RBUTTON, VK_MBUTTON, VK_CONTROL, VK_SHIFT, VK_MENU,
            ]
            .iter()
            .any(|&key| GetAsyncKeyState(key.into()) < 0)
        {
            return Err(io::Error::other(
                "Drag test needs idle, unswapped mouse input",
            ));
        }
        GetDpiForWindow(hwnd) as i32
    };
    let mut pointer = Pointer {
        saved,
        release: None,
    };
    let grip = POINT {
        x: initial.left + ((if rtl { 225 } else { 15 }) * dpi + 48) / 96,
        y: initial.top + (25 * dpi + 48) / 96,
    };
    let move_to = |dx, dy| -> io::Result<()> {
        // SAFETY: use screen coordinates relative to our own test toolbar.
        if unsafe { SetCursorPos(grip.x + dx, grip.y + dy) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    };
    let press = |dx, dy, flags| -> io::Result<()> {
        move_to(dx, dy)?;
        thread::sleep(Duration::from_millis(120));
        let mut at = POINT::default();
        let mut process = 0;
        // SAFETY: check the actual target (which can be a WinUI input child)
        // and its owning process immediately before each button-down.
        unsafe {
            if GetCursorPos(&mut at) == 0
                || (at.x, at.y) != (grip.x + dx, grip.y + dy)
                || GetAncestor(WindowFromPoint(at), GA_ROOT) != hwnd
                || GetWindowThreadProcessId(hwnd, &mut process) == 0
                || process != std::process::id()
                || GetAsyncKeyState(VK_LBUTTON.into()) < 0
                || GetAsyncKeyState(VK_RBUTTON.into()) < 0
            {
                return Err(io::Error::other(
                    "The isolated grip is not under the cursor",
                ));
            }
        }
        button(flags)
    };
    press(0, 0, MOUSEEVENTF_LEFTDOWN)?;
    pointer.release = Some(MOUSEEVENTF_LEFTUP);
    thread::sleep(Duration::from_millis(140));
    let check = |dx: i32, dy: i32| -> io::Result<()> {
        thread::sleep(Duration::from_millis(180));
        let current = bounds(hwnd)?;
        let delta = (current.left - initial.left, current.top - initial.top);
        if (delta.0 - dx).abs() > 1 || (delta.1 - dy).abs() > 1 {
            return Err(io::Error::other(format!(
                "Toolbar moved {delta:?}, expected ({dx}, {dy})"
            )));
        }
        Ok(())
    };
    // Move farther than the grip width, reverse direction, then release.
    move_to(72, 56)?;
    check(72, 56)?;
    move_to(-32, 31)?;
    check(-32, 31)?;
    button(MOUSEEVENTF_LEFTUP)?;
    pointer.release = None;
    move_to(40, 16)?;
    check(-32, 31)?;
    // A click with no motion must not arm a delayed move after release.
    press(-32, 31, MOUSEEVENTF_LEFTDOWN)?;
    pointer.release = Some(MOUSEEVENTF_LEFTUP);
    button(MOUSEEVENTF_LEFTUP)?;
    pointer.release = None;
    move_to(80, 90)?;
    check(-32, 31)?;
    // Capturing on press must not steal the secondary click from the list.
    press(-32, 31, MOUSEEVENTF_RIGHTDOWN)?;
    pointer.release = Some(MOUSEEVENTF_RIGHTUP);
    button(MOUSEEVENTF_RIGHTUP)?;
    pointer.release = None;
    check(-32, 31)?;
    let expanded = bounds(hwnd)?;
    if expanded.bottom - expanded.top <= initial.bottom - initial.top {
        return Err(io::Error::other(
            "Right-clicking the grip did not open the list",
        ));
    }
    Ok(())
}
