//! Per-session native resources. Attach handles before fallible setup and detach
//! them before destruction so synchronous window callbacks cannot see stale ones.
use super::*;

pub(super) struct Session {
    pub state: Controller,
    pub monitors: Vec<Monitor>,
    pub toolbar: HWND,
    pub keyboard_drag: bool,
    pub expanded: bool,
    pub captured: Option<HWND>,
    pub wheel: input::Wheel,
    pub frame_pending: bool,
    pub rebuilding: bool,
    pub pending_copy: Option<copy::Pending>,
}

pub(super) struct Monitor {
    pub display: Display,
    pub hwnd: HWND,
    pub capture: Option<Dib>,
    pub output: Option<Dib>,
    /// Inclusive strips and labels to erase before drawing the next frame.
    pub damage: Vec<Span>,
    pub last_cross: Option<paint::Cross>,
    pub dirty: bool,
}

impl Monitor {
    pub fn new(display: Display) -> Self {
        Self {
            display,
            hwnd: null_mut(),
            capture: None,
            output: None,
            damage: Vec::new(),
            last_cross: None,
            dirty: true,
        }
    }

    /// A live sample always comes from a successful grab at this point in
    /// time, even if a previous frame is still allocated.
    pub fn measure(&mut self, state: &Controller, point: (i32, i32)) -> io::Result<Span> {
        if state.capture() == Capture::LiveEdges {
            capture::grab(&self.display, &mut self.capture)?;
        }
        let pixels = self.capture.as_ref().ok_or(Fault::MeasureSurface)?.pixels();
        detect_for_mode(
            pixels,
            self.display.width,
            self.display.height,
            point,
            state.mode(),
            state.settings().per_channel,
            state.tolerance(),
        )
        .ok_or_else(|| Fault::MeasureSurface.into())
    }
}

pub(super) fn open(previous: Option<Controller>) -> io::Result<()> {
    let (settings, toolbar) = RULER.with(|r| {
        let r = r.borrow();
        (r.settings, r.toolbar)
    });
    if toolbar.is_null() {
        return Err(Fault::MeasureSurface.into());
    }
    let displays = capture::displays()?;
    register_overlay()?;
    let state = match previous {
        Some(mut state) => {
            state.reset_displays(displays.len());
            state
        }
        None => Controller::new(settings, displays.len()),
    };
    RULER.with(|r| {
        r.borrow_mut().session = Some(Session {
            state,
            toolbar,
            keyboard_drag: false,
            expanded: false,
            monitors: displays.into_iter().map(Monitor::new).collect(),
            captured: None,
            wheel: input::Wheel::default(),
            frame_pending: false,
            rebuilding: false,
            pending_copy: None,
        });
    });
    if let Err(error) = toolbar::prepare(toolbar).and_then(|()| configure()) {
        close();
        return Err(error);
    }
    // SAFETY: the toolbar is a live window created on this UI thread, and
    // no session borrow spans these synchronous window callbacks.
    unsafe {
        ShowWindow(toolbar, SW_SHOW);
        SetForegroundWindow(toolbar);
    }
    refresh_toolbar();
    Ok(())
}

pub(super) fn close() -> Option<Controller> {
    let (app, session) = RULER.with(|r| {
        let mut r = r.borrow_mut();
        (r.app, r.session.take())
    });
    let session = session?;
    toolbar::stop_input(session.toolbar);
    input::release_pointer(session.captured);
    // SAFETY: this UI thread created these windows and timers. The detached
    // session owns all their DIBs until the corresponding windows are gone.
    unsafe {
        if !app.is_null() {
            KillTimer(app, TIMER);
        }
        KillTimer(session.toolbar, TIMER_PAINT);
        KillTimer(session.toolbar, TIMER_COPY);
        for monitor in &session.monitors {
            if !monitor.hwnd.is_null() {
                DestroyWindow(monitor.hwnd);
            }
        }
        // The WinUI component owns the toolbar and reuses it on the next launch.
        ShowWindow(session.toolbar, SW_HIDE);
    }
    Some(session.state)
}

pub(super) fn reconfigure() {
    if let Err(error) = configure() {
        fail(error);
    } else {
        refresh_toolbar();
    }
}

fn configure() -> io::Result<()> {
    let Some((capture, periodic, toolbar)) =
        with_session(|s| (s.state.capture(), s.state.periodic_capture(), s.toolbar))
    else {
        return Ok(());
    };
    let app = RULER.with(|r| r.borrow().app);
    // SAFETY: both timers target live windows on the current UI thread.
    unsafe {
        KillTimer(toolbar, TIMER_PAINT);
        if !app.is_null() {
            KillTimer(app, TIMER);
            if periodic && SetTimer(app, TIMER, 33, None) == 0 {
                return Err(io::Error::last_os_error());
            }
        }
    }
    reset_surfaces(capture)?;
    ensure_overlays(toolbar, capture == Capture::Toolbar)?;
    paint::render(true)
}

pub(super) fn reset_surfaces(capture: Capture) -> io::Result<()> {
    let old = with_session(|s| {
        s.frame_pending = false;
        prepare_monitors(&mut s.monitors, capture)
    })
    .transpose()?
    .unwrap_or_default();
    for hwnd in old {
        // SAFETY: this thread detached this HWND above, before any callbacks.
        unsafe {
            DestroyWindow(hwnd);
        }
    }
    Ok(())
}

/// A history preview with no active tool borrows one click-through layer.
/// Do not recapture a frozen desktop just because the user pointed at a row.
pub(super) fn update_marks() {
    if with_session(|s| s.state.capture()) == Some(Capture::Toolbar) {
        if let Err(error) = configure() {
            fail(error);
        }
    } else {
        redraw();
    }
}

fn prepare_monitors(monitors: &mut [Monitor], capture: Capture) -> io::Result<Vec<HWND>> {
    let mut detached = Vec::new();
    for monitor in monitors {
        monitor.dirty = true;
        monitor.last_cross = None;
        match capture {
            Capture::Toolbar => {
                if !monitor.hwnd.is_null() {
                    detached.push(std::mem::replace(&mut monitor.hwnd, null_mut()));
                }
                monitor.output = None;
                monitor.damage.clear();
                monitor.capture = None;
            }
            Capture::Frozen => capture::grab(&monitor.display, &mut monitor.capture)?,
            Capture::LiveBounds | Capture::LiveEdges => monitor.capture = None,
        }
    }
    Ok(detached)
}

fn ensure_overlays(toolbar: HWND, preview: bool) -> io::Result<()> {
    let pending = with_session(|s| {
        s.monitors
            .iter()
            .enumerate()
            .filter(|(i, m)| m.hwnd.is_null() && (!preview || s.state.highlighted(*i).is_some()))
            .map(|(i, m)| (i, m.display))
            .collect::<Vec<_>>()
    })
    .unwrap_or_default();
    if pending.is_empty() {
        return Ok(());
    }
    // SAFETY: all HWNDs are UI-thread owned. The class and title strings live
    // through creation. WM_CREATE receives no pointer into session state.
    unsafe {
        let instance = windows_sys::Win32::System::LibraryLoader::GetModuleHandleW(null());
        let mut style = WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
        if preview {
            style |= WS_EX_TRANSPARENT;
        }
        for (index, d) in pending {
            let hwnd = CreateWindowExW(
                style,
                wide(OVERLAY_CLASS).as_ptr(),
                wide("ScreenRuler").as_ptr(),
                WS_POPUP,
                d.origin_x,
                d.origin_y,
                d.width,
                d.height,
                null_mut(),
                null_mut(),
                instance,
                null(),
            );
            if hwnd.is_null() {
                return Err(io::Error::last_os_error());
            }
            with_session(|s| s.monitors[index].hwnd = hwnd);
            if SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE) == 0
                || SetWindowPos(
                    hwnd,
                    HWND_TOPMOST,
                    d.origin_x,
                    d.origin_y,
                    d.width,
                    d.height,
                    SWP_SHOWWINDOW | SWP_NOACTIVATE,
                ) == 0
            {
                return Err(io::Error::last_os_error());
            }
        }
        if SetWindowPos(
            toolbar,
            HWND_TOPMOST,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        ) == 0
        {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}

fn register_overlay() -> io::Result<()> {
    // SAFETY: the current module and system cursor are borrowed. Windows
    // copies the class name and the window procedure lives for the process.
    unsafe {
        let instance = windows_sys::Win32::System::LibraryLoader::GetModuleHandleW(null());
        let cursor = LoadCursorW(null_mut(), IDC_ARROW);
        let class_name = wide(OVERLAY_CLASS);
        let class = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(overlay_proc),
            hInstance: instance,
            hCursor: cursor,
            lpszClassName: class_name.as_ptr(),
            ..std::mem::zeroed()
        };
        if RegisterClassW(&class) == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toolbar_only_never_holds_bitmaps_or_owns_input_overlays() {
        let display = Display {
            origin_x: 0,
            origin_y: 0,
            width: 8,
            height: 8,
            dpi: 96.0,
            px_to_mm: 0.,
            primary: true,
        };
        let mut screens = [Monitor::new(display), Monitor::new(display)];
        assert!(
            prepare_monitors(&mut screens, Capture::Toolbar)
                .unwrap()
                .is_empty()
        );
        for monitor in &mut screens {
            assert!(monitor.capture.is_none() && monitor.output.is_none());
            // An opaque identity for the detach step only, never passed to Windows.
            monitor.hwnd = std::ptr::dangling_mut();
            monitor.capture = Some(Dib::new(8, 8).unwrap());
            monitor.output = Some(Dib::new(8, 8).unwrap());
            monitor.damage.push(Span::bounds(0, 0, 0, 7));
        }
        assert_eq!(
            prepare_monitors(&mut screens, Capture::Toolbar)
                .unwrap()
                .len(),
            2
        );
        for monitor in &screens {
            assert!(monitor.hwnd.is_null());
            assert!(monitor.output.is_none() && monitor.capture.is_none());
            assert!(monitor.damage.is_empty());
        }
        assert!(
            prepare_monitors(&mut screens, Capture::Toolbar)
                .unwrap()
                .is_empty()
        );
    }
}
