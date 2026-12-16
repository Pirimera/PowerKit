//! Compose monitor-local frames. Live overlays retain nonzero alpha even
//! before the first mark so clicks cannot pass through to the desktop.
use super::*;
mod ink;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Cross {
    point: (i32, i32),
    span: Span,
}

pub(super) fn redraw() {
    if let Err(error) = render(true) {
        fail(error);
    }
}

pub(super) fn refresh() {
    if let Err(error) = render(false) {
        fail(error);
    }
}

/// Coalesce motion into one pending frame. Live edge tools and automatic
/// live ink already have a 33 ms capture tick. Avoid a second capture loop.
pub(super) fn request_refresh() {
    let Some(toolbar) = with_session(|s| {
        if s.frame_pending
            || s.rebuilding
            || s.state.capture() == Capture::Toolbar
            || s.state.periodic_capture()
        {
            return None;
        }
        s.frame_pending = true;
        Some(s.toolbar)
    })
    .flatten() else {
        return;
    };
    // SAFETY: this session owns the toolbar. A timer is armed at most once
    // until the pending frame has run or the session changes mode.
    if unsafe { SetTimer(toolbar, TIMER_PAINT, 16, None) } == 0 {
        fail(io::Error::last_os_error());
    }
}

pub(super) fn on_frame() {
    let Some(toolbar) =
        with_session(|s| std::mem::take(&mut s.frame_pending).then_some(s.toolbar)).flatten()
    else {
        return;
    };
    // SAFETY: kill only this UI thread's outstanding paint timer.
    unsafe {
        KillTimer(toolbar, TIMER_PAINT);
    }
    refresh();
}

pub(super) fn cursor(toolbar: HWND) -> Option<POINT> {
    let mut point = POINT::default();
    let mut rect = RECT::default();
    // SAFETY: both out-parameters live through the calls and the toolbar is
    // borrowed only for this synchronous query on its UI thread.
    unsafe {
        if GetCursorPos(&mut point) == 0
            || (GetWindowRect(toolbar, &mut rect) != 0 && PtInRect(&rect, point) != 0)
        {
            return None;
        }
    }
    Some(point)
}

pub(super) fn local_point(display: Display, point: POINT) -> Option<(i32, i32)> {
    let x = point.x.checked_sub(display.origin_x)?;
    let y = point.y.checked_sub(display.origin_y)?;
    ((0..display.width).contains(&x) && (0..display.height).contains(&y)).then_some((x, y))
}

pub(super) fn render(all: bool) -> io::Result<()> {
    let Some((toolbar, count, mode)) =
        with_session(|s| (s.toolbar, s.monitors.len(), s.state.mode()))
    else {
        return Ok(());
    };
    let cursor = if mode.edges() { cursor(toolbar) } else { None };
    for index in 0..count {
        let frame = with_session(|s| {
            if s.toolbar != toolbar || s.rebuilding {
                return Ok(None);
            }
            let monitor = &mut s.monitors[index];
            if monitor.hwnd.is_null() {
                return Ok(None);
            }
            let point = cursor.and_then(|p| local_point(monitor.display, p));
            prepare(monitor, &s.state, index, point, all)
        })
        .transpose()?
        .flatten();
        if let Some(frame) = frame {
            // UpdateLayeredWindow may dispatch window messages. Keep the DIB
            // alive on the stack and borrow the session again only afterwards.
            frame.present()?;
            with_session(|s| {
                if let Some(monitor) = s.monitors.get_mut(index)
                    && monitor.hwnd == frame.hwnd
                {
                    monitor.output = Some(frame.dib);
                }
            });
        }
    }
    Ok(())
}

struct Frame {
    hwnd: HWND,
    display: Display,
    dib: Dib,
    live: bool,
}

fn prepare(
    monitor: &mut Monitor,
    state: &Controller,
    index: usize,
    point: Option<(i32, i32)>,
    all: bool,
) -> io::Result<Option<Frame>> {
    let live = state.capture() != Capture::Frozen;
    let marks = state.marks(index).ok_or(Fault::NoDisplay)?;
    // Automatic ink follows the underlying pixels even if the geometry does
    // not change. Leave unmarked monitors and toolbar-only sessions idle.
    let sample = live
        && state.settings().line_style == LineStyle::Automatic
        && (point.is_some() || marks.drag.is_some() || !marks.kept.is_empty());
    if !all
        && !sample
        && !monitor.dirty
        && monitor.last_cross.map(|cross| cross.point) == point
        && (point.is_none() || !live)
    {
        return Ok(None);
    }
    let cross = match point {
        Some(point) => Some(Cross {
            point,
            span: monitor.measure(state, point)?,
        }),
        None => None,
    };
    if !all && !sample && !monitor.dirty && monitor.last_cross == cross {
        return Ok(None);
    }
    if sample && cross.is_none() {
        capture::grab(&monitor.display, &mut monitor.capture)?;
    }
    let display = monitor.display;
    let all = all || monitor.output.is_none();
    let dib = Dib::ensure(&mut monitor.output, display.width, display.height)?;
    let frozen = if live {
        None
    } else {
        Some(monitor.capture.as_ref().ok_or(Fault::MeasureSurface)?)
    };
    ink::Canvas {
        dib,
        display,
        state,
        damage: &mut monitor.damage,
    }
    .compose(frozen, marks, cross, all, monitor.capture.as_ref(), index)?;
    monitor.dirty = false;
    monitor.last_cross = cross;
    Ok(Some(Frame {
        hwnd: monitor.hwnd,
        display,
        live,
        dib: monitor.output.take().ok_or(Fault::MeasureSurface)?,
    }))
}

impl Frame {
    fn present(&self) -> io::Result<()> {
        let origin = POINT {
            x: self.display.origin_x,
            y: self.display.origin_y,
        };
        let size = SIZE {
            cx: self.display.width,
            cy: self.display.height,
        };
        let zero = POINT::default();
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        let (flags, alpha) = if self.live {
            (ULW_ALPHA, &raw const blend)
        } else {
            (ULW_OPAQUE, null())
        };
        // SAFETY: this UI thread owns the layered window and retains the DC
        // and all three stack structures until the synchronous update returns.
        if unsafe {
            UpdateLayeredWindow(
                self.hwnd,
                null_mut(),
                &origin,
                &size,
                self.dib.dc,
                &zero,
                0,
                alpha,
                flags,
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
}

// Premultiplied black with the smallest possible nonzero alpha. Windows
// passes clicks through zero-alpha pixels. The surface is excluded from capture.
const LIVE_BACKGROUND: u32 = 0x0100_0000;

#[cfg(test)]
mod tests {
    use super::*;

    fn display() -> Display {
        Display {
            origin_x: -160,
            origin_y: -20,
            width: 160,
            height: 100,
            dpi: 96.0,
            px_to_mm: 0.0,
            primary: false,
        }
    }

    fn controller(mode: Mode, live: bool) -> Controller {
        let settings = Settings {
            default_mode: mode,
            continuous: live,
            ..Settings::from(&Preferences::default())
        };
        Controller::new(settings, 1)
    }

    #[test]
    fn a_toolbar_preview_highlights_only_the_selected_row_without_a_desktop_sample() {
        let mut state = controller(Mode::Bounds, false);
        state.press(0, (12, 12));
        state.release(0, (44, 36), false, None).unwrap();
        state.select(Mode::Bounds);
        assert_eq!(state.mode(), Mode::None);
        let mut monitor = Monitor::new(display());
        state.highlight(Some(0));
        let preview = prepare(&mut monitor, &state, 0, None, true)
            .unwrap()
            .unwrap();
        assert!(monitor.capture.is_none());
        assert_eq!(preview.dib.pixels()[0], 0);
        assert_ne!(preview.dib.pixels()[12 * 160 + 12], 0);
        monitor.output = Some(preview.dib);
        state.highlight(None);
        let cleared = prepare(&mut monitor, &state, 0, None, true)
            .unwrap()
            .unwrap();
        assert!(cleared.dib.pixels().iter().all(|&p| p == 0));
    }

    #[test]
    fn live_bounds_never_has_zero_alpha_and_cancellation_restores_the_background() {
        let mut state = controller(Mode::Bounds, true);
        let mut monitor = Monitor::new(display());
        let frame = prepare(&mut monitor, &state, 0, None, true)
            .unwrap()
            .unwrap();
        assert!(frame.live);
        assert!(monitor.capture.is_none());
        assert!(frame.dib.pixels().iter().all(|p| *p == LIVE_BACKGROUND));
        monitor.output = Some(frame.dib);
        state.press(0, (10, 10));
        state.drag_to(0, (30, 30));
        monitor.dirty = true;
        let frame = prepare(&mut monitor, &state, 0, None, false)
            .unwrap()
            .unwrap();
        let pixels = frame.dib.pixels();
        assert!(pixels.iter().all(|p| p >> 24 != 0));
        assert_eq!(pixels[10 * 160 + 10], 0xffff4500);
        monitor.output = Some(frame.dib);
        assert!(state.cancel_press());
        monitor.dirty = true;
        let cleared = prepare(&mut monitor, &state, 0, None, false)
            .unwrap()
            .unwrap();
        assert!(cleared.dib.pixels().iter().all(|p| *p == LIVE_BACKGROUND));
        assert!(monitor.damage.is_empty());
    }

    #[test]
    fn frozen_pixels_preserve_magenta_and_measure_at_the_actual_edge() {
        let state = controller(Mode::Horizontal, false);
        let mut monitor = Monitor::new(display());
        let mut source = Dib::new(160, 100).unwrap();
        source.pixels_mut().fill(0x00ff00fe);
        source.pixels_mut()[0] = 0x00ff00ff;
        monitor.capture = Some(source);
        let frame = prepare(&mut monitor, &state, 0, None, true)
            .unwrap()
            .unwrap();
        assert!(!frame.live);
        assert_eq!(&frame.dib.pixels()[..2], &[0x00ff00ff, 0x00ff00fe]);
        let mut state = state;
        state.wheel(-2);
        assert_eq!(monitor.measure(&state, (0, 0)).unwrap().width_px(), 1.);
        assert!(monitor.measure(&state, (-1, 0)).is_err());
        monitor.capture = None;
        assert!(monitor.measure(&state, (0, 0)).is_err());
    }

    #[test]
    fn a_stationary_cross_is_skipped_and_departure_clears_it_once() {
        let state = controller(Mode::Spacing, false);
        let mut monitor = Monitor::new(display());
        monitor.capture = Some(Dib::new(160, 100).unwrap());
        let point = local_point(monitor.display, POINT { x: -150, y: -10 });
        assert_eq!(point, Some((10, 10)));
        let frame = prepare(&mut monitor, &state, 0, point, false)
            .unwrap()
            .unwrap();
        monitor.output = Some(frame.dib);
        assert!(
            prepare(&mut monitor, &state, 0, point, false)
                .unwrap()
                .is_none()
        );
        let away = local_point(monitor.display, POINT { x: 0, y: 40 });
        assert_eq!(away, None);
        let cleared = prepare(&mut monitor, &state, 0, away, false)
            .unwrap()
            .unwrap();
        assert_eq!(
            cleared.dib.pixels(),
            monitor.capture.as_ref().unwrap().pixels()
        );
        monitor.output = Some(cleared.dib);
        assert!(
            prepare(&mut monitor, &state, 0, away, false)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn moving_and_kept_crosses_match_a_full_repaint_including_monitor_corners() {
        let mut state = controller(Mode::Spacing, false);
        let mut monitor = Monitor::new(display());
        let mut source = Dib::new(160, 100).unwrap();
        source.pixels_mut().fill(0x0000_1234);
        monitor.capture = Some(source);
        state.press(0, (0, 0));
        state
            .release(0, (0, 0), true, Some(Span::bounds(0, 0, 159, 99)))
            .unwrap();
        for point in [(159, 99), (0, 99), (80, 50), (159, 0), (0, 0)] {
            let frame = prepare(&mut monitor, &state, 0, Some(point), false)
                .unwrap()
                .unwrap();
            let reference = prepare(&mut monitor, &state, 0, Some(point), true)
                .unwrap()
                .unwrap();
            assert!(
                frame.dib.pixels() == reference.dib.pixels(),
                "mismatch at {point:?}"
            );
            monitor.output = Some(frame.dib);
        }
    }

    #[test]
    #[ignore = "requires a Windows desktop with composition enabled"]
    fn hidden_layer_accepts_capture_exclusion_and_both_frame_kinds() {
        // SAFETY: create a hidden, unowned layered window on this test thread.
        // It receives synthetic pixels only. No screen capture, display,
        // cursor, clipboard or settings change is involved.
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                wide("STATIC").as_ptr(),
                null(),
                WS_POPUP,
                0,
                0,
                160,
                100,
                null_mut(),
                null_mut(),
                null_mut(),
                null(),
            )
        };
        assert!(!hwnd.is_null());
        let run = || -> io::Result<()> {
            // SAFETY: the window is live on its creating thread.
            if unsafe { SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE) } == 0 {
                return Err(io::Error::last_os_error());
            }
            let mut monitor = Monitor::new(display());
            monitor.hwnd = hwnd;
            for live in [false, true, false] {
                let state = controller(Mode::Bounds, live);
                if !live {
                    monitor.capture = Some(Dib::new(160, 100)?);
                }
                let frame = prepare(&mut monitor, &state, 0, None, true)?.unwrap();
                frame.present()?;
                monitor.output = Some(frame.dib);
            }
            Ok(())
        };
        let result = run();
        // SAFETY: release the test window on this thread even on failure.
        unsafe {
            DestroyWindow(hwnd);
        }
        result.unwrap();
    }
}
