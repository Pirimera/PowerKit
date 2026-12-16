//! Opt-in live WinUI check, run on its own with --ignored and --exact.
//! A message-only window replaces the product shell. The toolbar stays in
//! Mode::None throughout, so no screen pixels or clipboard contents are read.
mod drag;
mod shell_edges;
use super::*;
use powerkit_app::{
    controller::image_resizer::Job,
    ui::{DeviceImage, Host, HostHandle, MouseImageKind},
    view::ruler::{Action, Notice, Row, size},
};
use powerkit_core::{screen_ruler::Mode, settings::Preferences};
use std::{sync::mpsc, thread, time::Duration};
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;

struct TestHost;

impl Host for TestHost {
    fn send(&self, _: Intent) {}
    fn start_resize(&self, _: Job) {}
    fn mouse_image(&self, _: &'static str, _: MouseImageKind) -> Option<DeviceImage> {
        None
    }
}

const DEADLINE: usize = 1;
const CHECK: usize = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    Starting,
    Compact,
    Dragging,
    Wheel,
    Expired,
    Expanded,
    Collapsed,
    Closing,
    Reopened,
    Finished,
}

thread_local! {
    static STAGE: Cell<Stage> = const { Cell::new(Stage::Starting) };
    static OUTCOME: RefCell<Option<io::Result<()>>> = const { RefCell::new(None) };
}

#[test]
#[ignore = "requires an interactive Windows desktop and Windows App Runtime 2.4+"]
fn winui_ruler_toolbar() -> io::Result<()> {
    run_test(run_loop)
}

fn run_test(check: fn(HWND) -> io::Result<()>) -> io::Result<()> {
    // A separate UI thread also bounds startup and teardown failures that
    // could prevent the message loop from processing our own deadline.
    let (send, receive) = mpsc::channel();
    let ui = thread::Builder::new()
        .name("ruler-smoke".into())
        .stack_size(8 * 1024 * 1024)
        .spawn(move || {
            let _ = send.send(run(check));
        })?;
    let result = receive
        .recv_timeout(Duration::from_secs(30))
        .map_err(|error| {
            io::Error::other(format!("WinUI toolbar loop failed to finish ({error})"))
        })?;
    ui.join()
        .map_err(|_| io::Error::other("WinUI thread panicked"))?;
    result
}

fn run(check: fn(HWND) -> io::Result<()>) -> io::Result<()> {
    // SAFETY: the system STATIC class needs no custom registration. The class
    // name lives through creation. This thread owns the message-only HWND,
    // both timers and its subclass until cleanup after the reactor loop.
    let app = unsafe {
        CreateWindowExW(
            0,
            wide("STATIC").as_ptr(),
            null(),
            0,
            0,
            0,
            0,
            0,
            HWND_MESSAGE,
            null_mut(),
            null_mut(),
            null(),
        )
    };
    if app.is_null() {
        return Err(io::Error::last_os_error());
    }
    let result = check(app);
    // SAFETY: the listener outlives all callbacks and is destroyed on its
    // creating thread. Window destruction also removes outstanding timers.
    unsafe {
        RemoveWindowSubclass(app, Some(listener), 1);
        DestroyWindow(app);
    }
    result
}

fn run_loop(app: HWND) -> io::Result<()> {
    // SAFETY: this is our listener on the current thread. Neither callback
    // nor timer stores a pointer to the test stack.
    unsafe {
        if SetWindowSubclass(app, Some(listener), 1, 0) == 0
            || SetTimer(app, DEADLINE, 15_000, None) == 0
        {
            return Err(io::Error::last_os_error());
        }
    }
    ruler::listen(app);
    ruler::apply_prefs(&Preferences {
        ruler_mode: Mode::None,
        ..Preferences::default()
    });
    let _host = winui_host::install(app, true);
    let result = window::run(HostHandle::new(TestHost));
    ruler::shutdown();
    result?;
    OUTCOME
        .take()
        .ok_or_else(|| io::Error::other("WinUI exited before the toolbar checks"))??;
    if winui_host::ruler().is_some() || winui_host::settings().is_some() {
        return Err(io::Error::other("WinUI did not release the test windows"));
    }
    Ok(())
}

fn finish(result: io::Result<()>) {
    STAGE.set(Stage::Finished);
    OUTCOME.set(Some(result));
    // Let reactor close both components on its own thread. Posting WM_QUIT
    // while either window is alive bypasses WinUI teardown.
    ruler::shutdown();
    ruler_ui::close_for_exit();
    winui_host::close_for_exit();
}

unsafe extern "system" fn listener(
    app: HWND,
    msg: u32,
    w: WPARAM,
    l: LPARAM,
    _: usize,
    _: usize,
) -> LRESULT {
    if STAGE.get() != Stage::Finished
        && matches!(
            msg,
            winui_host::CREATED
                | winui_host::RULER_CREATED
                | ruler::UPDATED
                | ruler::ENDED
                | WM_TIMER
        )
    {
        if let Err(error) = handle(app, msg, w) {
            finish(Err(error));
        }
        return 0;
    }
    // SAFETY: Windows passed these parameters to the current thread's subclass.
    unsafe { DefSubclassProc(app, msg, w, l) }
}

fn handle(app: HWND, msg: u32, w: WPARAM) -> io::Result<()> {
    match msg {
        winui_host::CREATED => {
            let seed = ruler_ui::Seed {
                model: ruler::toolbar_model(),
                dispatch: ruler::dispatch,
            };
            if winui_host::settings() != Some(w as HWND) || !window::open_ruler(seed) {
                return Err(io::Error::other(
                    "Could not open the ruler from the hidden settings shell",
                ));
            }
        }
        winui_host::RULER_CREATED => {
            let hwnd = w as HWND;
            if hwnd.is_null()
                || winui_host::ruler() != Some(hwnd)
                || winui_host::settings() == Some(hwnd)
                || winui_host::dialog().is_some()
            {
                return Err(io::Error::other(
                    "The secondary HWND did not get the ruler role",
                ));
            }
            STAGE.set(Stage::Compact);
            winui_host::allow_ruler();
            ruler::toggle(hwnd)?;
        }
        ruler::UPDATED => {
            if let Some(mut model) = ruler::take_update() {
                // The empty list reserves one row, so a synthetic measurement
                // exercises the row controls without changing native sizing.
                if model.expanded {
                    model.rows.push(Row {
                        id: 1,
                        text: "16 × 32".into(),
                        mode: Mode::Bounds,
                    });
                }
                if !ruler_ui::refresh(model) {
                    return Err(io::Error::other("Toolbar component rejected the model"));
                }
                // SAFETY: let WinUI process the model before reading the HWND.
                // The timer targets only this thread's test listener.
                if unsafe { SetTimer(app, CHECK, 75, None) } == 0 {
                    return Err(io::Error::last_os_error());
                }
            }
        }
        WM_TIMER if w == drag::POLL => drag::poll(app)?,
        WM_TIMER if w == CHECK => {
            // SAFETY: consume only our own pending layout check.
            unsafe {
                KillTimer(app, CHECK);
            }
            let stage = STAGE.get();
            if stage == Stage::Dragging {
                return Ok(());
            }
            check_toolbar(stage)?;
            match stage {
                Stage::Compact if drag::ENABLED.get() => {
                    STAGE.set(Stage::Dragging);
                    return drag::start(app);
                }
                Stage::Compact => {
                    STAGE.set(Stage::Wheel);
                    return post_input(WM_MOUSEWHEEL, (WHEEL_DELTA as usize) << 16);
                }
                Stage::Wheel => {
                    STAGE.set(Stage::Expired);
                    // The notice timer requests another layout.
                    return Ok(());
                }
                Stage::Expired => STAGE.set(Stage::Expanded),
                Stage::Expanded => STAGE.set(Stage::Collapsed),
                Stage::Collapsed => {
                    STAGE.set(Stage::Closing);
                    return post_input(WM_KEYDOWN, VK_ESCAPE as usize);
                }
                Stage::Reopened => {
                    finish(Ok(()));
                    return Ok(());
                }
                _ => return Err(io::Error::other("Unexpected toolbar update")),
            }
            ruler::dispatch(Action::ToggleList);
        }
        WM_TIMER if w == DEADLINE => {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                format!("Toolbar check timed out in {:?}", STAGE.get()),
            ));
        }
        ruler::ENDED if STAGE.get() == Stage::Closing => {
            if let Some(error) = ruler::take_failure() {
                return Err(error);
            }
            STAGE.set(Stage::Reopened);
            ruler::toggle(
                winui_host::ruler().ok_or_else(|| io::Error::other("Lost hidden toolbar"))?,
            )?;
        }
        ruler::ENDED => {
            return Err(ruler::take_failure()
                .unwrap_or_else(|| io::Error::other("Ruler closed before the checks completed")));
        }
        _ => {}
    }
    Ok(())
}

fn post_input(message: u32, value: usize) -> io::Result<()> {
    let hwnd = winui_host::ruler().ok_or_else(|| io::Error::other("Missing test toolbar"))?;
    // SAFETY: synthetic messages go directly to our own test HWND on this
    // thread, with integer arguments. No device state or global input changes.
    if unsafe { PostMessageW(hwnd, message, value, 0) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

fn check_toolbar(stage: Stage) -> io::Result<()> {
    let hwnd = winui_host::ruler().ok_or_else(|| io::Error::other("Toolbar HWND was lost"))?;
    let model = ruler::toolbar_model();
    if !ruler::active()
        || model.mode != Mode::None
        || model.notice != (stage == Stage::Wheel).then_some(Notice::Tolerance(45))
        || model.expanded != (stage == Stage::Expanded)
        || winui_host::settings_visible()
    {
        return Err(io::Error::other(format!(
            "Unexpected session state in {stage:?}"
        )));
    }
    let mut client = RECT::default();
    // SAFETY: read-only queries of the secondary HWND on its UI thread. The
    // writable client rectangle lives until GetClientRect returns.
    let (style, ex, dpi) = unsafe {
        if IsWindowVisible(hwnd) == 0 || GetClientRect(hwnd, &mut client) == 0 {
            return Err(io::Error::other("The ruler window is not visible"));
        }
        (
            GetWindowLongPtrW(hwnd, GWL_STYLE) as u32,
            GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32,
            GetDpiForWindow(hwnd) as i32,
        )
    };
    let expected_ex = WS_EX_TOPMOST | WS_EX_TOOLWINDOW;
    if style & (WS_CAPTION | WS_THICKFRAME) != 0 || ex & expected_ex != expected_ex {
        return Err(io::Error::other(format!(
            "Unexpected toolbar styles {style:#x}/{ex:#x}"
        )));
    }
    let (width, height) = size(&model);
    let px = |dip| (dip * dpi + 48) / 96;
    let expected = (px(width), px(height));
    let actual = (client.right - client.left, client.bottom - client.top);
    if actual != expected {
        return Err(io::Error::other(format!(
            "{stage:?} toolbar client was {actual:?}, expected {expected:?}"
        )));
    }
    use windows_sys::Win32::Graphics::Dwm::{
        DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmGetWindowAttribute,
    };
    let mut corners = 0i32;
    // SAFETY: query the actual toolbar on this thread. The stack value
    // receives the same fixed-size enum that the native host requests.
    let hr = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE as u32,
            (&raw mut corners).cast(),
            size_of_val(&corners) as u32,
        )
    };
    if hr < 0 || corners != DWMWCP_ROUND {
        return Err(io::Error::other(format!(
            "{stage:?} expected rounded DWM corners, got {corners} ({hr:#x})"
        )));
    }
    Ok(())
}
