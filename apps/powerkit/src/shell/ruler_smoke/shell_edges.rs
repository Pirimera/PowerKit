//! Opt-in diagnostic for the Home pane. Read only the two thin strips in our
//! visible synthetic WinUI window. No input injection or image files.
use super::*;
use powerkit_core::screen_ruler::detect_for_mode;
use std::io::Write;
use windows_sys::Win32::Foundation::POINT;
use windows_sys::Win32::Graphics::Gdi::{
    CLR_INVALID, ClientToScreen, GetDC, GetPixel, HDC, ReleaseDC,
};

#[test]
#[ignore = "briefly shows a synthetic PowerKit window on an interactive Windows desktop"]
fn winui_shell_edges() -> io::Result<()> {
    run_test(probe_loop)
}

fn probe_loop(app: HWND) -> io::Result<()> {
    let _host = winui_host::install(app, false);
    window::publish(window::Snapshot {
        shell_opacity: Preferences::default().shell_opacity,
        ..window::Snapshot::default()
    });
    // SAFETY: the harness owns this message-only HWND on this UI thread and
    // destroys it after the loop returns. Both timers are local to the HWND.
    unsafe {
        if SetTimer(app, CHECK, 800, Some(timer)) == 0
            || SetTimer(app, DEADLINE, 15_000, Some(timer)) == 0
        {
            return Err(io::Error::last_os_error());
        }
    }
    window::run(HostHandle::new(TestHost))?;
    OUTCOME
        .take()
        .ok_or_else(|| io::Error::other("WinUI exited before the shell probe"))?
}

unsafe extern "system" fn timer(app: HWND, _: u32, id: usize, _: u32) {
    if id == CHECK && !winui_host::settings_visible() {
        return;
    }
    if id == CHECK
        && let Some(hwnd) = winui_host::settings()
    {
        // SAFETY: this short-lived synthetic window belongs to the test
        // thread. Allow composition to settle before checking ownership.
        unsafe {
            if GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST == 0
                && SetWindowPos(
                    hwnd,
                    HWND_TOPMOST,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                ) != 0
            {
                return;
            }
        }
    }
    // SAFETY: this callback runs on the window's thread. Stop both timers
    // before probing and let WinUI process its normal close even on error.
    unsafe {
        KillTimer(app, CHECK);
        KillTimer(app, DEADLINE);
    }
    OUTCOME.set(Some(if id == DEADLINE {
        Err(io::Error::new(io::ErrorKind::TimedOut, "No visible shell"))
    } else {
        probe()
    }));
    winui_host::close_for_exit();
}

fn probe() -> io::Result<()> {
    let hwnd = winui_host::settings().ok_or_else(|| io::Error::other("Missing test shell"))?;
    let mut rect = RECT::default();
    // SAFETY: settings() returns the live, non-null HWND claimed by this
    // thread's host. The stack rectangle outlives the synchronous query.
    let dpi = unsafe {
        if GetClientRect(hwnd, &mut rect) == 0 {
            return Err(io::Error::last_os_error());
        }
        GetDpiForWindow(hwnd) as i32
    };
    let px = |dip| (dip * dpi + 48) / 96;
    if dpi < 96
        || rect.right < px(400)
        || rect.bottom < px(120)
        || window::current_page() != window::Page::General
    {
        return Err(io::Error::other("Expected an unobstructed Home layout"));
    }
    // window::Shell lays out a 64 DIP rail with 4 DIP margins, a Standard
    // (32 DIP) title bar, and 28/16 DIP left/top Home padding. At y=100
    // the strip misses the selected chip and icons. The title midpoint
    // avoids branding, caption buttons and the pane's 12 DIP corner.
    // A WinUI client DC can return solid black. Read the composed colors,
    // enforcing HWND ownership of each point before querying the screen DC.
    // SAFETY: the DC remains on the owning thread and is released
    // after both bounded reads, including when either fails.
    let dc = unsafe { GetDC(null_mut()) };
    if dc.is_null() {
        return Err(io::Error::last_os_error());
    }
    let result = strip(hwnd, dc, Mode::Horizontal, px(72), px(100))
        .and_then(|_| strip(hwnd, dc, Mode::Vertical, px(32), rect.right / 2));
    unsafe { ReleaseDC(null_mut(), dc) };
    result
}

fn strip(hwnd: HWND, dc: HDC, mode: Mode, expected: i32, cross: i32) -> io::Result<()> {
    let horizontal = mode == Mode::Horizontal;
    let orient = |a, b| if horizontal { (a, b) } else { (b, a) };
    let (width, height) = orient(20, 7);
    let (left, top) = orient(expected - 10, cross - 3);
    let mut pixels = Vec::with_capacity((width * height) as usize);
    for y in 0..height {
        for x in 0..width {
            let mut pt = POINT {
                x: left + x,
                y: top + y,
            };
            // SAFETY: pt is local. Reject any point outside the test window.
            let color = unsafe {
                let mut owner = 0;
                if ClientToScreen(hwnd, &mut pt) == 0
                    || GetWindowThreadProcessId(WindowFromPoint(pt), &mut owner) == 0
                    || owner != std::process::id()
                {
                    return Err(io::Error::other("Test shell is obscured"));
                }
                GetPixel(dc, pt.x, pt.y)
            };
            if color == CLR_INVALID {
                return Err(io::Error::other("Cannot read the WinUI test pixels"));
            }
            let [r, g, b, _] = color.to_le_bytes();
            pixels.push(u32::from_be_bytes([0, r, g, b]));
        }
    }
    let prefs = Preferences::default();
    let at = |along| {
        detect_for_mode(
            &pixels,
            width,
            height,
            orient(along, 3),
            mode,
            prefs.ruler_per_channel,
            prefs.ruler_tolerance,
        )
        .ok_or_else(|| io::Error::other("Ruler rejected the client strip"))
    };
    let from_chrome = at(2)?;
    let from_body = at(17)?;
    let first = 1 + if horizontal {
        from_chrome.right
    } else {
        from_chrome.bottom
    };
    let last = if horizontal {
        from_body.left
    } else {
        from_body.top
    };
    let rgb = |i| {
        let (x, y) = orient(i, 3);
        pixels[(y * width + x) as usize]
    };
    // A Standard title bar can include a physical non-client pixel. Check
    // the painted transition within two pixels of the nominal DIP boundary,
    // and the reverse measurement on the other side of the theme stroke.
    if !(8..=12).contains(&first)
        || !(first..=16).contains(&last)
        || rgb(first - 1) == rgb(first)
        || rgb(last - 1) == rgb(last)
    {
        return Err(io::Error::other(format!(
            "{mode:?} did not stop at the rendered pane edges ({first}, {last}), center strip {:06X?}",
            (0..20).map(rgb).collect::<Vec<_>>()
        )));
    }
    writeln!(
        io::stderr(),
        "{mode:?} visible edge #{:06X} to #{:06X} at {} px, reverse boundary at {} px",
        rgb(first - 1),
        rgb(first),
        expected - 10 + first,
        expected - 10 + last
    )
}
