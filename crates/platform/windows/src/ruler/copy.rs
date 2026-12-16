//! Copy a snapshot of the measurement. Timer retries must never resample a
//! moving cursor or hold a session borrow while Windows dispatches messages.
use super::*;
use crate::clipboard;
use std::{
    rc::Rc,
    time::{Duration, Instant},
};

const RETRY_MS: u32 = 10;
const RETRY_WINDOW: Duration = Duration::from_millis(100);

pub(super) fn measurements(current: Option<(usize, Span)>) -> String {
    with_session(|s| format_measurements(&s.state, &s.monitors, current)).unwrap_or_default()
}

fn format_measurements(
    state: &Controller,
    monitors: &[Monitor],
    current: Option<(usize, Span)>,
) -> String {
    let groups: Vec<_> = monitors
        .iter()
        .enumerate()
        .filter_map(|(index, monitor)| {
            let marks = state.marks(index)?;
            let span = current.filter(|(i, _)| *i == index).map(|(_, span)| span);
            let display = monitor.display;
            Some((marks.spans(span), display.px_to_mm, display.dpi))
        })
        .collect();
    clipboard_text_by_display(&groups, state.mode(), state.settings().unit)
}

pub(super) struct Pending {
    // Identity survives a message box's nested message loop. Even a replacement
    // session copying the identical value owns a different allocation.
    text: Rc<String>,
    close: bool,
    // None while writing or prompting, so a queued timer cannot re-enter.
    retry_until: Option<Instant>,
}

impl Pending {
    fn new(text: String, close: bool) -> Self {
        Self {
            text: Rc::new(text),
            close,
            retry_until: Some(Instant::now() + RETRY_WINDOW),
        }
    }

    fn begin(&mut self) -> Option<(Rc<String>, Instant)> {
        Some((Rc::clone(&self.text), self.retry_until.take()?))
    }

    fn owns(&self, text: &Rc<String>) -> bool {
        Rc::ptr_eq(&self.text, text)
    }

    /// A retry can finish the old copy but must not end a new measurement.
    pub(super) fn keep_open(&mut self) {
        self.close = false;
    }
}

/// Escape with no marks closes immediately unless an earlier measurement
/// is still waiting for the clipboard. A new measurement replaces that one.
pub(super) fn submit(text: String, close: bool) {
    let close_now = with_session(|s| {
        if text.is_empty() {
            let Some(pending) = &mut s.pending_copy else {
                return close;
            };
            pending.close |= close;
        } else {
            s.pending_copy = Some(Pending::new(text, close));
        }
        false
    });
    if close_now == Some(true) {
        end_session();
    } else {
        retry();
    }
}

/// Only the matching successful copy may close the session. Cancellation
/// discards the request and leaves the ruler available for another measurement.
fn finish(slot: &mut Option<Pending>, text: &Rc<String>, copied: bool) -> bool {
    slot.take_if(|p| p.owns(text))
        .is_some_and(|p| copied && p.close)
}

pub(super) fn retry() {
    let Some((toolbar, (text, mut until))) =
        with_session(|s| Some((s.toolbar, s.pending_copy.as_mut()?.begin()?))).flatten()
    else {
        return;
    };
    let owner = RULER.with(|r| r.borrow().app);
    // SAFETY: this thread owns the toolbar. Consume the timer as a one-shot
    // before any call that can start another message loop.
    unsafe {
        KillTimer(toolbar, TIMER_COPY);
    }
    let current =
        || with_session(|s| s.pending_copy.as_ref().is_some_and(|p| p.owns(&text))) == Some(true);
    let copied = loop {
        if clipboard::try_set_text(owner, &text).is_ok() {
            break true;
        }
        if !current() {
            return;
        }
        // SAFETY: the original request still belongs to the live toolbar.
        // The timer delivers WM_TIMER on this thread with no callback pointer.
        if Instant::now() < until && unsafe { SetTimer(toolbar, TIMER_COPY, RETRY_MS, None) } != 0 {
            with_session(|s| {
                if let Some(p) = s.pending_copy.as_mut().filter(|p| p.owns(&text)) {
                    p.retry_until = Some(until);
                }
            });
            return;
        }
        if !ask_to_retry(toolbar) {
            break false;
        }
        if !current() {
            return;
        }
        until = Instant::now() + RETRY_WINDOW;
    };
    if !current() {
        return;
    }
    if with_session(|s| finish(&mut s.pending_copy, &text, copied)) == Some(true) {
        end_session();
    }
    if copied {
        display_list::copied(&text);
    }
}

fn ask_to_retry(toolbar: HWND) -> bool {
    let language = RULER.with(|r| r.borrow().language);
    let strings = language.strings();
    let mut flags = MB_RETRYCANCEL | MB_ICONERROR | MB_TOPMOST;
    if language == UiLanguage::Arabic {
        flags |= MB_RTLREADING | MB_RIGHT;
    }
    // SAFETY: the owner is this thread's toolbar. Both UTF-16 buffers live
    // through the modal call, which may dispatch other session commands.
    unsafe {
        MessageBoxW(
            toolbar,
            wide(strings.ruler_copy_failed).as_ptr(),
            wide(strings.ruler_title).as_ptr(),
            flags,
        ) == IDRETRY
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use powerkit_core::screen_ruler::Unit;

    #[test]
    fn a_retry_preserves_the_exact_text_and_fences_nested_timer_messages() {
        let mut pending = Pending::new("12 × 34 dip\n5 × 6 dip".into(), true);
        let (first, until) = pending.begin().unwrap();
        assert!(pending.begin().is_none());
        pending.retry_until = Some(until);
        let (second, _) = pending.begin().unwrap();
        assert!(Rc::ptr_eq(&first, &second));
        assert_eq!(second.as_str(), "12 × 34 dip\n5 × 6 dip");
        let mut slot = Some(pending);
        assert!(finish(&mut slot, &second, true));
        assert!(slot.is_none());
    }

    #[test]
    fn a_new_press_prevents_a_late_success_from_closing_the_ruler() {
        let mut old = Pending::new("20".into(), true);
        let (snapshot, _) = old.begin().unwrap();
        old.keep_open();
        let mut slot = Some(old);
        assert!(!finish(&mut slot, &snapshot, true));
        assert!(slot.is_none());
    }

    #[test]
    fn stale_success_or_cancel_cannot_consume_an_identical_new_request() {
        let old = Pending::new("5".into(), true);
        let mut slot = Some(Pending::new("5".into(), true));
        assert!(!finish(&mut slot, &old.text, true));
        assert!(!finish(&mut slot, &old.text, false));
        let new = slot.as_mut().unwrap().begin().unwrap().0;
        assert!(!finish(&mut slot, &new, false));
        assert!(slot.is_none());
    }

    #[test]
    fn current_measurement_follows_kept_marks_on_its_own_display() {
        let display = Display {
            origin_x: 0,
            origin_y: 0,
            width: 800,
            height: 600,
            dpi: 96.0,
            px_to_mm: 0.0,
            primary: true,
        };
        let monitors = [
            Monitor::new(display),
            Monitor::new(Display {
                origin_x: 800,
                dpi: 192.0,
                primary: false,
                ..display
            }),
        ];
        let settings = Settings {
            default_mode: Mode::Bounds,
            unit: Unit::Dip,
            ..Settings::from(&Preferences::default())
        };
        let mut state = Controller::new(settings, 2);
        for i in [1, 0] {
            state.press(i, (0, 0));
            state.release(i, (19, 9), true, None).unwrap();
        }
        let current = (1, Span::bounds(0, 0, 7, 3));
        assert_eq!(
            format_measurements(&state, &monitors, Some(current)),
            "20 × 10 dip\n10 × 5 dip\n4 × 2 dip"
        );
    }
}
