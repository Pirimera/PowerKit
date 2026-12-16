//! Measurements stay in click order even when the active tool or monitor changes.
//! Only pinned rows of the current tool also participate in its automatic copy.
use super::{Controller, Kept, Mode};

#[derive(Debug)]
pub struct Measurement {
    pub id: usize,
    pub display: usize,
    pub mode: Mode,
    pub mark: Kept,
    pinned: bool,
}

#[derive(Debug, Default)]
pub(super) struct History {
    next_id: usize,
    rows: Vec<Measurement>,
    highlight: Option<usize>,
}

impl History {
    pub(super) fn record(&mut self, display: usize, mode: Mode, mark: Kept, pinned: bool) {
        let id = self.next_id;
        self.next_id += 1;
        self.rows.push(Measurement {
            id,
            display,
            mode,
            mark,
            pinned,
        });
    }

    pub(super) fn unpin(&mut self) {
        for row in &mut self.rows {
            row.pinned = false;
        }
        self.highlight = None;
    }

    pub(super) fn clear_pins(&mut self, display: usize) {
        self.rows
            .retain(|row| !row.pinned || row.display != display);
        self.highlight = None;
    }

    pub(super) fn clear(&mut self) {
        self.rows.clear();
        self.highlight = None;
    }
}

impl Controller {
    pub fn measurements(&self) -> &[Measurement] {
        &self.history.rows
    }

    pub fn highlight(&mut self, id: Option<usize>) -> bool {
        let previous = std::mem::replace(&mut self.history.highlight, id);
        previous != id
    }

    pub fn highlighted(&self, display: usize) -> Option<(Mode, Kept)> {
        let id = self.history.highlight?;
        let row = self
            .measurements()
            .iter()
            .find(|row| row.id == id && row.display == display)?;
        Some((row.mode, row.mark))
    }

    /// An identifier, rather than a list index or a span, disambiguates equal
    /// measurements and delayed clicks on rows already removed from the list.
    pub fn remove_measurement(&mut self, id: usize) {
        let Some(index) = self.measurements().iter().position(|row| row.id == id) else {
            return;
        };
        let row = self.history.rows.remove(index);
        if row.pinned {
            let pin = self.measurements()[..index]
                .iter()
                .filter(|m| m.pinned && m.display == row.display)
                .count();
            self.marks[row.display].kept.remove(pin);
        }
        if self.history.highlight == Some(id) {
            self.history.highlight = None;
        }
    }

    pub fn clear_measurements(&mut self) {
        self.history.clear();
        for marks in &mut self.marks {
            marks.kept.clear();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::controller::screen_ruler::Settings;
    use powerkit_core::{
        screen_ruler::{LineStyle, Span},
        settings::Preferences,
    };

    fn ruler() -> Controller {
        let mut state = Controller::new(Settings::from(&Preferences::default()), 2);
        state.select(Mode::Bounds);
        state
    }

    #[test]
    fn removal_tracks_pins_across_duplicates_displays_and_tools() {
        let mut state = ruler();
        for (display, shift, x) in [
            (1, true, 2),
            (0, true, 2),
            (1, false, 2),
            (1, true, 4),
            (1, true, 2),
        ] {
            state.press(display, (0, 0));
            state.release(display, (x, 3), shift, None).unwrap();
        }
        state.remove_measurement(0);
        state.remove_measurement(0);
        assert_eq!(state.marks(1).unwrap().kept[0].cursor_x, 4);
        assert_eq!(state.measurements().len(), 4);
        state.right_click(1);
        assert_eq!(state.marks(0).unwrap().kept.len(), 1);
        assert_eq!(state.measurements().len(), 2);
        state.select(Mode::Horizontal);
        assert!(state.marks(0).unwrap().kept.is_empty());
        state.press(0, (2, 2));
        state
            .release(0, (2, 2), true, Some(Span::bounds(1, 2, 8, 2)))
            .unwrap();
        state.highlight(Some(1));
        assert_eq!(state.highlighted(0).unwrap().0, Mode::Bounds);
        assert!(state.highlighted(1).is_none());
        state.remove_measurement(1);
        assert!(state.highlighted(0).is_none());
        assert_eq!(state.marks(0).unwrap().kept.len(), 1);
        state.clear_measurements();
        assert!(state.measurements().is_empty());
        assert!(state.marks(0).unwrap().kept.is_empty());
    }

    #[test]
    fn display_replacement_invalidates_positions_and_wheel_reset_uses_preference() {
        let mut state = ruler();
        state.press(1, (1, 2));
        state.release(1, (2, 3), true, None).unwrap();
        state.highlight(Some(0));
        state.reset_displays(1);
        assert!(state.highlighted(1).is_none());
        assert!(state.measurements().is_empty());
        state.apply(Settings {
            continuous: true,
            tolerance: 17,
            ..state.settings()
        });
        assert!(!state.periodic_capture());
        state.apply(Settings {
            line_style: LineStyle::Automatic,
            ..state.settings()
        });
        assert!(state.periodic_capture());
        state.wheel(3);
        state.reset_tolerance();
        assert_eq!(state.tolerance(), 17);
    }
}
