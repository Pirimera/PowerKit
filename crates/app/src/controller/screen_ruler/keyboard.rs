//! Precision measurement keys use the same press and release decisions as a mouse.
use super::{Controller, Mode};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arrow {
    Left,
    Right,
    Up,
    Down,
}

impl Arrow {
    /// Screen coordinates can be negative. The platform applies the desktop
    /// boundaries and confines a Bounds drag to its original display.
    pub fn step(self, (x, y): (i32, i32), ctrl: bool) -> (i32, i32) {
        let step = if ctrl { 10 } else { 1 };
        match self {
            Self::Left => (x.saturating_sub(step), y),
            Self::Right => (x.saturating_add(step), y),
            Self::Up => (x, y.saturating_sub(step)),
            Self::Down => (x, y.saturating_add(step)),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Enter {
    StartBounds,
    FinishBounds,
    MeasureSpacing,
}

impl Controller {
    /// A second Enter must finish on the display that owns the first corner.
    pub fn enter_at(&self, index: usize) -> Option<Enter> {
        self.marks(index)?;
        match (self.mode(), self.pressed()) {
            (Mode::None, _) => None,
            (Mode::Bounds, None) => Some(Enter::StartBounds),
            (Mode::Bounds, Some(start)) => (index == start).then_some(Enter::FinishBounds),
            _ => Some(Enter::MeasureSpacing),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::controller::screen_ruler::Settings;
    use powerkit_core::{screen_ruler::Span, settings::Preferences};

    #[test]
    fn arrows_move_by_physical_pixels_across_the_origin() {
        assert_eq!(Arrow::Left.step((0, 2), false), (-1, 2));
        assert_eq!(Arrow::Right.step((-5, 2), true), (5, 2));
        assert_eq!(Arrow::Up.step((4, 0), true), (4, -10));
        assert_eq!(Arrow::Down.step((4, -1), false), (4, 0));
        assert_eq!(Arrow::Right.step((i32::MAX, 0), true), (i32::MAX, 0));
    }

    #[test]
    fn enter_uses_the_same_bounds_and_spacing_release_as_a_click() {
        let mut state = Controller::new(Settings::from(&Preferences::default()), 2);
        assert_eq!(state.enter_at(0), None);
        state.select(Mode::Bounds);
        assert_eq!(state.enter_at(0), Some(Enter::StartBounds));
        assert!(state.press(0, (12, 2)));
        assert_eq!(state.enter_at(1), None);
        assert_eq!(state.enter_at(0), Some(Enter::FinishBounds));
        let end = Arrow::Left.step((12, 2), true);
        let kept = state.release(0, end, true, None).unwrap();
        assert!(!kept.close);
        assert_eq!(state.marks(0).unwrap().kept[0].span.width_px(), 11.0);
        assert!(state.press(0, end));
        assert!(state.cancel_press());
        assert_eq!(state.enter_at(0), Some(Enter::StartBounds));
        assert_eq!(state.marks(0).unwrap().kept.len(), 1);

        state.select(Mode::Horizontal);
        assert_eq!(state.enter_at(2), None);
        assert_eq!(state.enter_at(1), Some(Enter::MeasureSpacing));
        let span = Span::bounds(3, 1, 10, 1);
        for shift in [true, false] {
            state.press(1, (5, 1));
            let release = state.release(1, (5, 1), shift, Some(span)).unwrap();
            assert_eq!(release.close, !shift);
            assert_eq!(release.current, (!shift).then_some(span));
        }
        assert_eq!(state.marks(1).unwrap().kept.len(), 1);
    }
}
