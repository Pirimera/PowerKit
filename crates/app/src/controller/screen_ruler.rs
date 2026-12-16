//! Decisions for one open ruler. The platform owns windows, capture surfaces,
//! cursor confinement and timers. No measurement survives the session.
use powerkit_core::{
    primitives::Rgb,
    screen_ruler::{
        BoundsRight, Kept, LineStyle, Marks, Mode, Release, Span, Unit, stepped_tolerance,
    },
    settings::Preferences,
};

mod history;
pub mod keyboard;
use history::History;
pub use history::Measurement;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settings {
    pub default_mode: Mode,
    pub tolerance: u8,
    pub per_channel: bool,
    pub feet: bool,
    pub continuous: bool,
    pub unit: Unit,
    pub color: Rgb,
    pub line_style: LineStyle,
    pub copy_feedback: bool,
}

impl From<&Preferences> for Settings {
    fn from(prefs: &Preferences) -> Self {
        Self {
            default_mode: prefs.ruler_mode,
            tolerance: prefs.ruler_tolerance,
            per_channel: prefs.ruler_per_channel,
            feet: prefs.ruler_feet,
            continuous: prefs.ruler_continuous,
            unit: prefs.ruler_unit,
            color: prefs.ruler_color,
            line_style: prefs.ruler_line_style,
            copy_feedback: prefs.ruler_copy_feedback,
        }
    }
}

/// LiveBounds only samples the desktop to determine automatic line contrast.
/// Toolbar never captures pixels or intercepts desktop input.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Capture {
    Toolbar,
    Frozen,
    LiveBounds,
    LiveEdges,
}

#[derive(Debug)]
pub struct Controller {
    settings: Settings,
    mode: Mode,
    tolerance: u8,
    marks: Vec<Marks>,
    history: History,
    pressed: Option<usize>,
}

impl Controller {
    pub fn new(settings: Settings, count: usize) -> Self {
        Self {
            mode: settings.default_mode,
            tolerance: settings.tolerance,
            settings,
            marks: vec![Marks::default(); count],
            history: History::default(),
            pressed: None,
        }
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }
    pub fn settings(&self) -> Settings {
        self.settings
    }
    pub fn tolerance(&self) -> u8 {
        self.tolerance
    }
    pub fn marks(&self, index: usize) -> Option<&Marks> {
        self.marks.get(index)
    }
    pub fn pressed(&self) -> Option<usize> {
        self.pressed
    }

    pub fn capture(&self) -> Capture {
        match (self.mode, self.settings.continuous) {
            (Mode::None, _) => Capture::Toolbar,
            (_, false) => Capture::Frozen,
            (Mode::Bounds, true) => Capture::LiveBounds,
            (_, true) => Capture::LiveEdges,
        }
    }

    pub fn select(&mut self, tool: Mode) {
        self.mode = self.mode.toggled(tool);
        self.pressed = None;
        self.history.unpin();
        for marks in &mut self.marks {
            marks.clear();
        }
    }

    /// A layout change invalidates monitor-local coordinates, not session choices.
    pub fn reset_displays(&mut self, count: usize) {
        self.pressed = None;
        self.history.clear();
        self.marks = vec![Marks::default(); count];
    }

    /// A different saved tolerance supersedes a wheel adjustment. The saved
    /// default mode only applies when starting the next session.
    pub fn apply(&mut self, settings: Settings) {
        if self.settings.tolerance != settings.tolerance {
            self.tolerance = settings.tolerance;
        }
        self.settings = settings;
    }

    pub fn wheel(&mut self, steps: i32) -> bool {
        let previous = self.tolerance;
        self.tolerance = stepped_tolerance(previous, steps);
        previous != self.tolerance
    }

    pub fn reset_tolerance(&mut self) {
        self.tolerance = self.settings.tolerance;
    }

    pub fn periodic_capture(&self) -> bool {
        match self.capture() {
            Capture::LiveBounds => self.settings.line_style == LineStyle::Automatic,
            Capture::LiveEdges => true,
            _ => false,
        }
    }

    /// A spacing click must start and finish on the same display. A Bounds
    /// press additionally asks the platform to capture the pointer.
    pub fn press(&mut self, index: usize, point: (i32, i32)) -> bool {
        if self.mode == Mode::None || self.pressed.is_some() {
            return false;
        }
        let Some(marks) = self.marks.get_mut(index) else {
            return false;
        };
        self.pressed = Some(index);
        marks.press(self.mode, point.0, point.1)
    }

    pub fn drag_to(&mut self, index: usize, point: (i32, i32)) -> bool {
        if self.pressed != Some(index) || self.mode != Mode::Bounds {
            return false;
        }
        let marks = &mut self.marks[index];
        let before = marks.drag;
        marks.drag_to(point.0, point.1);
        before != marks.drag
    }

    pub fn cancel_press(&mut self) -> bool {
        self.pressed
            .take()
            .is_some_and(|index| self.marks[index].drag.take().is_some())
    }

    pub fn release(
        &mut self,
        index: usize,
        point: (i32, i32),
        shift: bool,
        measured: Option<Span>,
    ) -> Option<Release> {
        if self.pressed != Some(index) {
            self.cancel_press();
            return None;
        }
        self.pressed = None;
        let marks = &mut self.marks[index];
        let release = marks.release_at(self.mode, shift, point, measured)?;
        let kept = match release.current {
            Some(span) => Kept {
                cursor_x: point.0,
                cursor_y: point.1,
                span,
            },
            None => *marks.kept.last()?,
        };
        self.history.record(index, self.mode, kept, shift);
        Some(release)
    }

    pub fn right_click(&mut self, index: usize) -> BoundsRight {
        self.pressed = None;
        let action = self
            .marks
            .get_mut(index)
            .map_or(BoundsRight::Close, |m| m.right_click(self.mode));
        if action == BoundsRight::ClearKept {
            self.history.clear_pins(index);
        }
        action
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn controller() -> Controller {
        Controller::new(Settings::from(&Preferences::default()), 2)
    }

    #[test]
    fn clearing_a_tool_returns_to_toolbar_and_a_new_tool_discards_old_marks() {
        let mut ruler = controller();
        assert_eq!(ruler.capture(), Capture::Toolbar);
        ruler.select(Mode::Bounds);
        assert_eq!(ruler.capture(), Capture::Frozen);
        assert!(ruler.press(0, (1, 1)));
        ruler.drag_to(0, (2, 2));
        ruler.release(0, (4, 4), true, None).unwrap();
        assert_eq!(ruler.marks(0).unwrap().kept[0].span.width_px(), 4.0);
        ruler.select(Mode::Bounds);
        assert_eq!(ruler.capture(), Capture::Toolbar);
        assert!(ruler.marks(0).unwrap().kept.is_empty());
        ruler.select(Mode::Spacing);
        assert_eq!(ruler.capture(), Capture::Frozen);
    }

    #[test]
    fn live_bounds_needs_input_but_only_live_edge_tools_need_a_timer() {
        let mut ruler = controller();
        ruler.apply(Settings {
            continuous: true,
            ..ruler.settings()
        });
        assert_eq!(ruler.capture(), Capture::Toolbar);
        ruler.select(Mode::Bounds);
        assert_eq!(ruler.capture(), Capture::LiveBounds);
        ruler.press(0, (4, 5));
        ruler.select(Mode::Horizontal);
        assert_eq!(ruler.capture(), Capture::LiveEdges);
        assert!(
            ruler
                .release(0, (4, 5), false, Some(Span::bounds(0, 0, 5, 5)))
                .is_none()
        );
        assert!(ruler.marks(0).unwrap().drag.is_none());
    }

    #[test]
    fn normal_release_and_capture_loss_do_not_cancel_kept_marks() {
        let mut ruler = controller();
        ruler.select(Mode::Bounds);
        ruler.press(1, (1, 1));
        ruler.release(1, (2, 2), true, None).unwrap();
        assert!(!ruler.cancel_press());
        ruler.press(1, (5, 6));
        assert!(ruler.cancel_press());
        assert_eq!(ruler.marks(1).unwrap().kept.len(), 1);
        assert!(ruler.release(1, (7, 8), false, None).is_none());
    }

    #[test]
    fn only_a_changed_saved_tolerance_overrides_the_wheel() {
        let mut ruler = controller();
        ruler.select(Mode::Spacing);
        assert!(ruler.wheel(1));
        ruler.apply(Settings {
            default_mode: Mode::Bounds,
            feet: false,
            ..ruler.settings()
        });
        ruler.reset_displays(1);
        assert_eq!(ruler.mode(), Mode::Spacing);
        assert_eq!(ruler.tolerance(), 45);
        assert!(ruler.marks(1).is_none());
        ruler.apply(Settings {
            tolerance: 35,
            ..ruler.settings()
        });
        assert_eq!(ruler.tolerance(), 35);
        ruler.wheel(i32::MAX);
        assert_eq!(ruler.tolerance(), 255);
        ruler.wheel(i32::MIN);
        assert_eq!(ruler.tolerance(), 0);
    }
}
