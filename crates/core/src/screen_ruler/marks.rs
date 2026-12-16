//! Per-display interaction with Bounds drags and kept measurements.

use super::{Mode, Span};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AfterClick {
    Close,
    Keep,
}

pub fn spacing_after_click(shift: bool) -> AfterClick {
    if shift {
        AfterClick::Keep
    } else {
        AfterClick::Close
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BoundsRight {
    CancelDrag,
    ClearKept,
    Close,
}

pub fn bounds_right(dragging: bool, has_kept: bool) -> BoundsRight {
    if dragging {
        BoundsRight::CancelDrag
    } else if has_kept {
        BoundsRight::ClearKept
    } else {
        BoundsRight::Close
    }
}

pub fn escape_copies(mode: Mode) -> bool {
    mode == Mode::Bounds
}

/// A Bounds drag from the initial press to the current pointer in monitor pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Drag {
    pub x0: i32,
    pub y0: i32,
    pub x1: i32,
    pub y1: i32,
}
impl Drag {
    pub fn span(self) -> Span {
        Span::bounds(self.x0, self.y0, self.x1, self.y1)
    }
}

/// A measurement left on screen with Shift, drawn again at `cursor_x`/`cursor_y`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Kept {
    pub cursor_x: i32,
    pub cursor_y: i32,
    pub span: Span,
}

/// Result of a primary-button release that measured something.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Release {
    /// Span to copy in addition to the kept marks; `None` when the measurement was
    /// kept, because it is then already one of them.
    pub current: Option<Span>,
    /// True when the session ends (a spacing tool clicked without Shift).
    pub close: bool,
}

/// A single monitor's Bounds drag and kept measurements. The platform performs
/// any pointer capture, clipboard writes and closing requested by these methods.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Marks {
    pub drag: Option<Drag>,
    pub kept: Vec<Kept>,
}
impl Marks {
    /// A primary press starts a Bounds drag and asks the platform to capture the pointer.
    pub fn press(&mut self, mode: Mode, x: i32, y: i32) -> bool {
        if mode != Mode::Bounds {
            return false;
        }
        self.drag = Some(Drag {
            x0: x,
            y0: y,
            x1: x,
            y1: y,
        });
        true
    }

    /// Pointer moved while a drag may be in progress.
    pub fn drag_to(&mut self, x: i32, y: i32) {
        if let Some(drag) = self.drag.as_mut() {
            drag.x1 = x;
            drag.y1 = y;
        }
    }

    /// Use the button-up coordinates even if no final move event was delivered.
    /// Spacing tools supply an edge span sampled at the same point.
    pub fn release_at(
        &mut self,
        mode: Mode,
        shift: bool,
        (x, y): (i32, i32),
        measured: Option<Span>,
    ) -> Option<Release> {
        if mode == Mode::Bounds {
            self.drag_to(x, y);
        }
        self.release(mode, shift, measured.map(|span| (x, y, span)))
    }

    /// Primary button up. Bounds ends its drag. The spacing tools use `measured`,
    /// the cursor and the edge span found under it (`None` when the cursor is off
    /// this monitor or no span was found). Shift keeps the measurement on screen.
    /// Returns `None` when nothing was measured.
    pub fn release(
        &mut self,
        mode: Mode,
        shift: bool,
        measured: Option<(i32, i32, Span)>,
    ) -> Option<Release> {
        let (cursor_x, cursor_y, span, keep, close) = match mode {
            Mode::Bounds => {
                let drag = self.drag.take()?;
                (drag.x1, drag.y1, drag.span(), shift, false)
            }
            Mode::Spacing | Mode::Horizontal | Mode::Vertical => {
                let (x, y, span) = measured?;
                let keep = spacing_after_click(shift) == AfterClick::Keep;
                (x, y, span, keep, !keep)
            }
            Mode::None => return None,
        };
        if keep {
            self.kept.push(Kept {
                cursor_x,
                cursor_y,
                span,
            });
        }
        Some(Release {
            current: (!keep).then_some(span),
            close,
        })
    }

    /// Secondary button up. Bounds cancels a drag, clears kept marks or closes,
    /// in that order. Other tools close. The marks already reflect the action.
    pub fn right_click(&mut self, mode: Mode) -> BoundsRight {
        let action = if mode == Mode::Bounds {
            bounds_right(self.drag.is_some(), !self.kept.is_empty())
        } else {
            BoundsRight::Close
        };
        match action {
            BoundsRight::CancelDrag => self.drag = None,
            BoundsRight::ClearKept => self.kept.clear(),
            BoundsRight::Close => {}
        }
        action
    }

    /// A tool change starts with no marks.
    pub fn clear(&mut self) {
        self.drag = None;
        self.kept.clear();
    }

    /// Spans to copy from this monitor, in order: kept marks, the drag in
    /// progress, then `current`.
    pub fn spans(&self, current: Option<Span>) -> Vec<Span> {
        self.kept
            .iter()
            .map(|kept| kept.span)
            .chain(self.drag.map(Drag::span))
            .chain(current)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounds_are_inclusive_and_shift_keeps_them() {
        let span = Span::bounds(10, 4, 0, 8);
        assert_eq!(span.width_px(), 11.0);
        assert_eq!(span.height_px(), 5.0);
        assert_eq!(spacing_after_click(true), AfterClick::Keep);
        assert_eq!(spacing_after_click(false), AfterClick::Close);
        assert_eq!(bounds_right(true, true), BoundsRight::CancelDrag);
        assert_eq!(bounds_right(false, true), BoundsRight::ClearKept);
        assert_eq!(bounds_right(false, false), BoundsRight::Close);
        assert!(escape_copies(Mode::Bounds));
        assert!(!escape_copies(Mode::Spacing));
    }

    fn span(left: i32, top: i32, right: i32, bottom: i32) -> Span {
        Span {
            left,
            top,
            right,
            bottom,
        }
    }

    #[test]
    fn bounds_drag_copies_on_release_and_shift_keeps_it_once() {
        let mut marks = Marks::default();
        assert!(marks.press(Mode::Bounds, 30, 20));
        marks.drag_to(10, 5);
        assert_eq!(marks.spans(None), vec![span(10, 5, 30, 20)]);
        let first = marks.release(Mode::Bounds, false, None).unwrap();
        assert_eq!(
            first,
            Release {
                current: Some(span(10, 5, 30, 20)),
                close: false
            }
        );
        assert_eq!(marks, Marks::default());
        assert!(marks.press(Mode::Bounds, 0, 0));
        marks.drag_to(4, 4);
        let kept = marks.release(Mode::Bounds, true, None).unwrap();
        // Kept spans are copied from `kept`, so the release adds no second copy.
        assert_eq!(kept.current, None);
        assert_eq!(marks.spans(kept.current), vec![span(0, 0, 4, 4)]);
        assert_eq!(marks.kept[0].cursor_x, 4);
        assert_eq!(marks.release(Mode::Bounds, false, None), None);
    }

    #[test]
    fn release_at_uses_the_button_up_point_after_a_missed_move() {
        let mut marks = Marks::default();
        marks.press(Mode::Bounds, 12, 8);
        marks.drag_to(10, 9);
        let release = marks.release_at(Mode::Bounds, false, (0, 5), None).unwrap();
        assert_eq!(release.current, Some(span(0, 5, 12, 8)));
        assert!(marks.drag.is_none());

        marks.press(Mode::Bounds, 1, 1);
        marks.release_at(Mode::Bounds, true, (2, 4), None);
        assert_eq!(
            marks.kept,
            [Kept {
                cursor_x: 2,
                cursor_y: 4,
                span: span(1, 1, 2, 4),
            }]
        );
    }

    #[test]
    fn release_at_needs_an_edge_sample_and_keeps_its_origin() {
        let mut marks = Marks::default();
        assert_eq!(marks.release_at(Mode::Horizontal, true, (1, 2), None), None);
        let measured = span(0, 2, 5, 2);
        let release = marks
            .release_at(Mode::Horizontal, true, (1, 2), Some(measured))
            .unwrap();
        assert_eq!(
            release,
            Release {
                current: None,
                close: false
            }
        );
        assert_eq!(
            marks.kept,
            [Kept {
                cursor_x: 1,
                cursor_y: 2,
                span: measured,
            }]
        );
    }

    #[test]
    fn right_click_cancels_drag_then_clears_kept_then_closes() {
        let mut marks = Marks::default();
        marks.press(Mode::Bounds, 0, 0);
        marks.drag_to(9, 9);
        marks.release(Mode::Bounds, true, None);
        marks.press(Mode::Bounds, 20, 20);
        assert_eq!(marks.right_click(Mode::Bounds), BoundsRight::CancelDrag);
        assert_eq!(marks.drag, None);
        assert_eq!(marks.kept.len(), 1);
        assert_eq!(marks.right_click(Mode::Bounds), BoundsRight::ClearKept);
        assert!(marks.kept.is_empty());
        assert_eq!(marks.right_click(Mode::Bounds), BoundsRight::Close);
        let mut spacing = Marks::default();
        spacing.release(Mode::Spacing, true, Some((1, 1, span(0, 0, 2, 2))));
        assert_eq!(spacing.right_click(Mode::Spacing), BoundsRight::Close);
        assert_eq!(spacing.kept.len(), 1);
    }

    #[test]
    fn spacing_click_closes_unless_shift_keeps_the_mark() {
        let mut marks = Marks::default();
        assert!(!marks.press(Mode::Spacing, 5, 5));
        assert_eq!(marks.drag, None);
        let measured = Some((5, 6, span(0, 0, 10, 12)));
        assert_eq!(
            marks.release(Mode::Spacing, false, measured),
            Some(Release {
                current: Some(span(0, 0, 10, 12)),
                close: true
            })
        );
        assert!(marks.kept.is_empty());
        let kept = marks.release(Mode::Vertical, true, measured).unwrap();
        assert!(!kept.close);
        assert_eq!(
            marks.kept,
            vec![Kept {
                cursor_x: 5,
                cursor_y: 6,
                span: span(0, 0, 10, 12)
            }]
        );
        // Off this monitor or no edge found: nothing is measured or closed.
        assert_eq!(marks.release(Mode::Spacing, false, None), None);
        assert_eq!(marks.release(Mode::None, false, measured), None);
        marks.clear();
        assert_eq!(marks, Marks::default());
    }

    #[test]
    fn copied_spans_list_kept_then_drag_then_current() {
        let mut marks = Marks::default();
        marks.press(Mode::Bounds, 0, 0);
        marks.drag_to(1, 1);
        marks.release(Mode::Bounds, true, None);
        marks.press(Mode::Bounds, 5, 5);
        marks.drag_to(7, 8);
        assert_eq!(
            marks.spans(Some(span(9, 9, 9, 9))),
            vec![span(0, 0, 1, 1), span(5, 5, 7, 8), span(9, 9, 9, 9)]
        );
    }
}
