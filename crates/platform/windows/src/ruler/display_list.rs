//! Compose the WinUI view from the current session. Only the temporary copy
//! confirmation may outlive a session, never its rows or monitor surfaces.
use super::*;
use powerkit_core::screen_ruler::clipboard_text;

fn rows(state: &Controller, monitors: &[Monitor]) -> Vec<Row> {
    state
        .measurements()
        .iter()
        .filter_map(|entry| {
            let display = monitors.get(entry.display)?.display;
            Some(Row {
                id: entry.id,
                text: clipboard_text(
                    &[entry.mark.span],
                    entry.mode,
                    state.settings().unit,
                    display.px_to_mm,
                    display.dpi,
                ),
                mode: entry.mode,
            })
        })
        .collect()
}

pub fn toolbar_model() -> Model {
    let high_contrast = crate::theme::high_contrast();
    let dark = !crate::theme::apps_use_light_theme().unwrap_or(true);
    RULER.with(|r| {
        let r = r.borrow();
        let mut model = Model {
            language: r.language,
            theme: r.theme,
            dark,
            high_contrast,
            notice: r.notice.clone(),
            notice_only: r.session.is_none() && r.notice.is_some(),
            mode: r.settings.default_mode,
            ..Default::default()
        };
        if let Some(s) = &r.session {
            model.mode = s.state.mode();
            model.expanded = s.expanded;
            if s.expanded {
                model.rows = rows(&s.state, &s.monitors);
            }
        }
        model
    })
}

pub(super) fn refresh_toolbar() {
    let post = RULER.with(|r| {
        let mut r = r.borrow_mut();
        !r.toolbar.is_null() && !std::mem::replace(&mut r.update_pending, true)
    });
    if post {
        notify_app(UPDATED);
    }
}

/// Called by the app window outside the WinUI component that sent the action.
pub fn take_update() -> Option<Model> {
    let hwnd = RULER.with(|r| {
        let mut r = r.borrow_mut();
        std::mem::take(&mut r.update_pending).then_some(r.toolbar)
    })?;
    // A notice may expire during a drag. Rebuild the view and its bounds
    // together at release so the grip cannot move out from under the mouse.
    if hwnd.is_null() || toolbar::moving() {
        return None;
    }
    let mut model = toolbar_model();
    if (active() || model.notice_only)
        && let Err(error) = toolbar::place(hwnd, &mut model)
    {
        fail(error);
        return None;
    }
    Some(model)
}

pub fn dispatch(action: Action) {
    let hwnd = session_toolbar();
    if hwnd.is_null() {
        return;
    }
    match action {
        Action::BeginMove { x, y } => toolbar::begin_move(hwnd, x, y),
        Action::EndMove => toolbar::end_move(hwnd),
        Action::Select(tool) => select_tool(tool),
        Action::Close => end_session(),
        Action::Copy(_) | Action::CopyAll => {
            let text = with_session(|s| {
                rows(&s.state, &s.monitors)
                    .into_iter()
                    .filter(|row| action == Action::CopyAll || action == Action::Copy(row.id))
                    .map(|row| row.text)
                    .collect::<Vec<_>>()
                    .join("\n")
            });
            if let Some(text) = text.filter(|t| !t.is_empty()) {
                copy::submit(text, false);
            }
        }
        Action::Highlight(id) => {
            if with_session(|s| s.expanded && s.state.highlight(id)) == Some(true) {
                session::update_marks();
            }
        }
        Action::ToggleList | Action::Remove(_) | Action::Clear => {
            with_session(|s| match action {
                Action::Remove(id) => s.state.remove_measurement(id),
                Action::Clear => s.state.clear_measurements(),
                _ => {
                    s.expanded = !s.expanded;
                    s.state.highlight(None);
                }
            });
            refresh_toolbar();
            session::update_marks();
        }
    }
}

pub(super) fn show_tolerance(value: u8) {
    show_notice(Notice::Tolerance(value));
}

pub(super) fn copied(text: &str) {
    if RULER.with(|r| r.borrow().settings.copy_feedback) {
        show_notice(Notice::Copied(text.to_owned()));
    }
}

fn show_notice(notice: Notice) {
    let hwnd = RULER.with(|r| {
        let mut r = r.borrow_mut();
        r.notice = Some(notice);
        r.toolbar
    });
    // SAFETY: the toolbar belongs to this UI thread even after a successful
    // copy closes the measurement overlays. Setting the same timer restarts it.
    if hwnd.is_null() || unsafe { SetTimer(hwnd, TIMER_NOTICE, 1200, None) } == 0 {
        dismiss_notice();
    } else {
        refresh_toolbar();
    }
}

pub(super) fn dismiss_notice() {
    let Some((hwnd, hide)) = RULER.with(|r| {
        let mut r = r.borrow_mut();
        r.notice.take().map(|_| (r.toolbar, r.session.is_none()))
    }) else {
        return;
    };
    if !hwnd.is_null() {
        // SAFETY: remove our timer on its owning thread. Never hide an active session.
        unsafe {
            KillTimer(hwnd, TIMER_NOTICE);
            if hide {
                ShowWindow(hwnd, SW_HIDE);
            }
        }
        refresh_toolbar();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use powerkit_core::screen_ruler::Unit;

    #[test]
    fn rows_use_measurement_order_original_axes_and_per_monitor_units() {
        let display = Display {
            origin_x: 0,
            origin_y: 0,
            width: 800,
            height: 600,
            dpi: 96.,
            primary: true,
            px_to_mm: 0.,
        };
        let monitors = [
            Monitor::new(display),
            Monitor::new(Display {
                dpi: 192.,
                origin_x: 800,
                primary: false,
                ..display
            }),
        ];
        let mut state = Controller::new(
            Settings {
                default_mode: Mode::Bounds,
                unit: Unit::Dip,
                ..Settings::from(&Preferences::default())
            },
            2,
        );
        state.press(1, (0, 0));
        state.release(1, (19, 9), false, None).unwrap();
        state.select(Mode::Horizontal);
        state.press(0, (2, 0));
        state
            .release(0, (2, 0), true, Some(Span::bounds(0, 0, 19, 0)))
            .unwrap();
        let list = rows(&state, &monitors);
        assert_eq!(list[0].text, "10 × 5 dip");
        assert_eq!(list[1].text, "20 dip");
        state.remove_measurement(list[0].id);
        assert_eq!(rows(&state, &monitors), list[1..]);
    }
}
