//! ScreenRuler modes and inclusive pixel geometry. Capture and drawing belong to the platform.

use crate::primitives::Rgb;

mod edges;
mod marks;
mod units;

pub use edges::{detect_edges, detect_for_mode, pixels_close};
pub use marks::{
    AfterClick, BoundsRight, Drag, Kept, Marks, Release, bounds_right, escape_copies,
    spacing_after_click,
};
pub use units::{Unit, clipboard_text, clipboard_text_by_display, convert, overlay_label};

pub const DEFAULT_TOLERANCE: u8 = 30;
pub const WHEEL_STEP: i32 = 15;
pub const FEET_HALF: i32 = 2;
/// #FF4500, the PowerToys cross default.
pub const DEFAULT_LINE_COLOR: Rgb = Rgb::from_hex(0xFF4500);

/// Stored indices remain stable across preferences versions.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LineStyle {
    #[default]
    Fixed = 0,
    Automatic = 1,
    Outline = 2,
}

impl LineStyle {
    pub fn from_index(index: i32) -> Option<Self> {
        match index {
            0 => Some(Self::Fixed),
            1 => Some(Self::Automatic),
            2 => Some(Self::Outline),
            _ => None,
        }
    }

    pub fn index(self) -> i32 {
        self as i32
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    None = 0,
    Bounds = 1,
    Spacing = 2,
    Horizontal = 3,
    Vertical = 4,
}
impl Mode {
    pub fn from_index(index: i32) -> Option<Self> {
        Some(match index {
            0 => Self::None,
            1 => Self::Bounds,
            2 => Self::Spacing,
            3 => Self::Horizontal,
            4 => Self::Vertical,
            _ => return None,
        })
    }
    pub fn index(self) -> i32 {
        self as i32
    }
    pub fn edges(self) -> bool {
        matches!(self, Self::Spacing | Self::Horizontal | Self::Vertical)
    }
    pub fn axes(self) -> (bool, bool) {
        match self {
            Self::None => (false, false),
            Self::Bounds | Self::Spacing => (true, true),
            Self::Horizontal => (true, false),
            Self::Vertical => (false, true),
        }
    }
    /// PowerToys toggles the active toolbar button off instead of leaving it selected.
    pub fn toggled(self, chosen: Self) -> Self {
        if self == chosen { Self::None } else { chosen }
    }
}

/// Pixel coordinates include both ends. A single point measures one pixel on each axis.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}
impl Span {
    pub fn bounds(x0: i32, y0: i32, x1: i32, y1: i32) -> Self {
        Self {
            left: x0.min(x1),
            top: y0.min(y1),
            right: x0.max(x1),
            bottom: y0.max(y1),
        }
    }

    fn width(self) -> i64 {
        i64::from(self.right) - i64::from(self.left) + 1
    }

    fn height(self) -> i64 {
        i64::from(self.bottom) - i64::from(self.top) + 1
    }

    pub fn width_px(self) -> f32 {
        self.width() as f32
    }

    pub fn height_px(self) -> f32 {
        self.height() as f32
    }
}

/// Apply one wheel step in the given direction.
pub fn wheel_tolerance(current: u8, delta: i16) -> u8 {
    stepped_tolerance(current, i32::from(delta.signum()))
}

/// Apply the complete wheel steps supplied by the input adapter.
pub fn stepped_tolerance(current: u8, steps: i32) -> u8 {
    i32::from(current)
        .saturating_add(steps.saturating_mul(WHEEL_STEP))
        .clamp(0, 255) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wheel_steps_fifteen_and_stays_in_range() {
        assert_eq!(wheel_tolerance(30, 120), 45);
        assert_eq!(wheel_tolerance(30, -120), 15);
        assert_eq!(wheel_tolerance(250, 120), 255);
        assert_eq!(wheel_tolerance(10, -120), 0);
        assert_eq!(wheel_tolerance(25, 0), 25);
        assert_eq!(stepped_tolerance(30, 3), 75);
        assert_eq!(stepped_tolerance(75, -3), 30);
        assert_eq!(stepped_tolerance(30, i32::MAX), 255);
        assert_eq!(stepped_tolerance(30, i32::MIN), 0);
    }

    #[test]
    fn choosing_the_active_mode_deselects_it() {
        assert_eq!(Mode::None.toggled(Mode::Bounds), Mode::Bounds);
        assert_eq!(Mode::Bounds.toggled(Mode::Spacing), Mode::Spacing);
        assert_eq!(Mode::Bounds.toggled(Mode::Bounds), Mode::None);
    }
}
