//! Restore only the strips and labels touched on the previous frame. Geometry
//! uses inclusive pixel coordinates, just like the measurement and clipboard.
use super::*;
use powerkit_core::screen_ruler::{Kept, LineStyle};
use std::ops::Range;

pub(super) struct Canvas<'a> {
    pub dib: &'a mut Dib,
    pub damage: &'a mut Vec<Span>,
    pub display: Display,
    pub state: &'a Controller,
}

fn rows(span: Span, d: Display) -> impl Iterator<Item = Range<usize>> {
    let left = span.left.clamp(0, d.width) as usize;
    let end = span.right.saturating_add(1).clamp(0, d.width) as usize;
    (span.top.max(0)..=span.bottom.min(d.height - 1)).map(move |y| {
        let offset = y as usize * d.width as usize;
        offset + left..offset + end
    })
}

#[derive(Clone, Copy)]
enum Stroke<'a> {
    Solid(u32),
    Automatic(&'a [u32]),
    Outlined { color: u32, radius: i32 },
}

fn stored_mark(mode: Mode, kept: Kept) -> Cross {
    let span = kept.span;
    let point = if mode == Mode::Bounds {
        (
            span.left.midpoint(span.right),
            span.top.midpoint(span.bottom),
        )
    } else {
        (kept.cursor_x, kept.cursor_y)
    };
    Cross { point, span }
}

fn expand(strip: Span, radius: i32, display: Display) -> Span {
    Span {
        left: strip.left.saturating_sub(radius).max(0),
        top: strip.top.saturating_sub(radius).max(0),
        right: strip.right.saturating_add(radius).min(display.width - 1),
        bottom: strip.bottom.saturating_add(radius).min(display.height - 1),
    }
}

/// Select opaque black or white by comparing the two contrast ratios.
/// Convert sRGB to linear light once for each possible channel value.
fn contrast(rgb: u32) -> u32 {
    static LINEAR: std::sync::LazyLock<[f32; 256]> = std::sync::LazyLock::new(|| {
        std::array::from_fn(|index| {
            let value = index as f32 / 255.0;
            if value <= 0.04045 {
                value / 12.92
            } else {
                ((value + 0.055) / 1.055).powf(2.4)
            }
        })
    });
    let [b, g, r, _] = rgb.to_le_bytes();
    let linear = &*LINEAR;
    let luminance =
        0.2126 * linear[r as usize] + 0.7152 * linear[g as usize] + 0.0722 * linear[b as usize];
    let level = luminance + 0.05;
    if level * level >= 1.05 * 0.05 {
        0xff00_0000
    } else {
        0xffff_ffff
    }
}

impl Canvas<'_> {
    pub fn compose(
        &mut self,
        frozen: Option<&Dib>,
        marks: &Marks,
        cross: Option<Cross>,
        all: bool,
        sample: Option<&Dib>,
        index: usize,
    ) -> io::Result<()> {
        let d = self.display;
        if [Some(&*self.dib), frozen, sample]
            .into_iter()
            .flatten()
            .any(|source| (source.width, source.height) != (d.width, d.height))
        {
            return Err(Fault::MeasureSurface.into());
        }
        let clear = if self.state.mode() == Mode::None {
            0
        } else {
            LIVE_BACKGROUND
        };
        let target = self.dib.pixels_mut();
        let background = frozen.map(Dib::pixels);
        let mut restore = |range: Range<usize>| {
            if let Some(pixels) = background {
                target[range.clone()].copy_from_slice(&pixels[range]);
            } else {
                target[range].fill(clear);
            }
        };
        if all {
            restore(0..d.width as usize * d.height as usize);
        } else {
            for span in self.damage.iter() {
                for row in rows(*span, d) {
                    restore(row);
                }
            }
        }
        self.damage.clear();
        let settings = self.state.settings();
        let mode = self.state.mode();
        let drag = marks.drag.map(|drag| Cross {
            point: (drag.x1, drag.y1),
            span: drag.span(),
        });
        let kept = marks.kept.iter().map(|&kept| stored_mark(mode, kept));
        let visible = drag.into_iter().chain(kept).chain(cross);
        for mark in visible.clone() {
            self.add_lines(mode, mark);
        }
        if !self.damage.is_empty() {
            let color = 0xff00_0000 | settings.color.hex();
            let stroke = match settings.line_style {
                LineStyle::Fixed => Stroke::Solid(color),
                LineStyle::Automatic => {
                    let source = background
                        .or_else(|| sample.map(Dib::pixels))
                        .ok_or(Fault::MeasureSurface)?;
                    Stroke::Automatic(source)
                }
                LineStyle::Outline => Stroke::Outlined { color, radius: 0 },
            };
            self.stroke(0, stroke);
        }
        for mark in visible {
            self.label(mode, mark)?;
        }
        // History can refer to a different tool. Use its original geometry
        // and axes and highlight it above other marks.
        if let Some((mode, kept)) = self.state.highlighted(index) {
            let mark = stored_mark(mode, kept);
            let first = self.damage.len();
            self.add_lines(mode, mark);
            self.stroke(
                first,
                Stroke::Outlined {
                    color: 0xffff_d700,
                    radius: 1,
                },
            );
            self.label(mode, mark)?;
        }
        Ok(())
    }

    /// Reuse the damage list for the unexpanded geometry of this pass.
    fn add_lines(
        &mut self,
        mode: Mode,
        Cross {
            point: (x, y),
            span,
        }: Cross,
    ) {
        let Span {
            left,
            top,
            right,
            bottom,
        } = span;
        if mode == Mode::Bounds {
            self.damage.extend([
                Span::bounds(left, top, right, top),
                Span::bounds(left, bottom, right, bottom),
                Span::bounds(left, top, left, bottom),
                Span::bounds(right, top, right, bottom),
            ]);
            return;
        }
        let (horizontal, vertical) = mode.axes();
        let feet = self.state.settings().feet;
        if horizontal {
            self.damage.push(Span::bounds(left, y, right, y));
            if feet {
                for end in [left, right] {
                    self.damage
                        .push(Span::bounds(end, y - FEET_HALF, end, y + FEET_HALF));
                }
            }
        }
        if vertical {
            self.damage.push(Span::bounds(x, top, x, bottom));
            if feet {
                for end in [top, bottom] {
                    self.damage
                        .push(Span::bounds(x - FEET_HALF, end, x + FEET_HALF, end));
                }
            }
        }
    }

    fn stroke(&mut self, first: usize, stroke: Stroke<'_>) {
        let display = self.display;
        let strips = &mut self.damage[first..];
        let pixels = self.dib.pixels_mut();
        // Paint all borders before any centers so crossings and endpoints
        // remain continuous, including where different measurements intersect.
        if let Stroke::Outlined { color, radius } = stroke {
            let border = contrast(color);
            for &strip in strips.iter() {
                for row in rows(expand(strip, radius + 1, display), display) {
                    pixels[row].fill(border);
                }
            }
        }
        for strip in strips {
            *strip = expand(*strip, 0, display);
            match stroke {
                Stroke::Solid(color) => {
                    for row in rows(*strip, display) {
                        pixels[row].fill(color);
                    }
                }
                Stroke::Automatic(source) => {
                    for row in rows(*strip, display) {
                        for i in row {
                            pixels[i] = contrast(source[i]);
                        }
                    }
                }
                Stroke::Outlined { color, radius } => {
                    for row in rows(expand(*strip, radius, display), display) {
                        pixels[row].fill(color);
                    }
                    *strip = expand(*strip, radius + 1, display);
                }
            }
        }
    }

    fn label(
        &mut self,
        mode: Mode,
        Cross {
            point: (x, y),
            span,
        }: Cross,
    ) -> io::Result<()> {
        let text = overlay_label(
            span,
            mode,
            self.state.settings().unit,
            self.display.px_to_mm,
            self.display.dpi,
        );
        let mut paint = wide(&text);
        let dpi = self.display.dpi as i32;
        let font = label_font(self.dib, dpi);
        if font.is_null() {
            return Err(Fault::MeasureSurface.into());
        }
        let dc = self.dib.dc;
        // SAFETY: the UI thread owns the DC. The selected font lives in the
        // DIB, the UTF-16 label and rectangles live through both DrawTextW
        // calls. Restore the original font on every path before returning.
        let rect = unsafe {
            let previous = SelectObject(dc, font);
            if previous.is_null() {
                return Err(Fault::MeasureSurface.into());
            }
            let mut bounds = RECT::default();
            if DrawTextW(
                dc,
                paint.as_mut_ptr(),
                -1,
                &mut bounds,
                DT_CALCRECT | DT_NOPREFIX,
            ) == 0
            {
                SelectObject(dc, previous);
                return Err(Fault::MeasureSurface.into());
            }
            let pad = (6 * dpi / 96).max(4);
            let width = bounds.right - bounds.left + pad * 2;
            let height = bounds.bottom - bounds.top + pad * 2;
            let mut left = if x < self.display.width / 2 {
                x + 16
            } else {
                x - width - 16
            };
            let mut top = if y < self.display.height / 2 {
                y + 16
            } else {
                y - height - 16
            };
            left = left.clamp(4, (self.display.width - width - 4).max(4));
            top = top.clamp(4, (self.display.height - height - 4).max(4));

            let rect = RECT {
                left,
                top,
                right: left + width,
                bottom: top + height,
            };
            let background = CreateSolidBrush(0x001E_1E1E);
            if background.is_null() {
                SelectObject(dc, previous);
                return Err(Fault::MeasureSurface.into());
            }
            let filled = FillRect(dc, &rect, background);
            DeleteObject(background);
            SetBkMode(dc, TRANSPARENT as i32);
            SetTextColor(dc, 0x00ff_ffff);
            let mut text_rect = RECT {
                left: left + pad,
                top: top + pad,
                right: left + width - pad,
                bottom: top + height - pad,
            };
            let written = DrawTextW(dc, paint.as_mut_ptr(), -1, &mut text_rect, DT_NOPREFIX);
            SelectObject(dc, previous);
            if filled == 0 || written == 0 {
                return Err(Fault::MeasureSurface.into());
            }
            rect
        };
        let label = Span::bounds(rect.left, rect.top, rect.right - 1, rect.bottom - 1);
        self.damage.push(expand(label, 0, self.display));
        if self.state.settings().continuous {
            // GDI writes BGRX. Only the label needs its alpha restored, the
            // lines were written as opaque pixels directly into the DIB.
            let pixels = self.dib.pixels_mut();
            for row in rows(label, self.display) {
                for pixel in &mut pixels[row] {
                    *pixel |= 0xff00_0000;
                }
            }
        }
        Ok(())
    }
}

/// Label font for `dpi`, created once per surface instead of once per label.
fn label_font(dib: &Dib, dpi: i32) -> HFONT {
    let (cached, cached_dpi) = dib.font.get();
    if !cached.is_null() && cached_dpi == dpi {
        return cached;
    }
    // SAFETY: the cached font has been selected out. The face name lives
    // through CreateFontW and the DIB owns the replacement until drop.
    unsafe {
        if !cached.is_null() {
            DeleteObject(cached);
        }
        let font = CreateFontW(
            -(14 * dpi / 96),
            0,
            0,
            0,
            FW_SEMIBOLD as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET as u32,
            OUT_DEFAULT_PRECIS as u32,
            CLIP_DEFAULT_PRECIS as u32,
            CLEARTYPE_QUALITY as u32,
            DEFAULT_PITCH as u32,
            wide("Segoe UI").as_ptr(),
        );
        dib.font.set((font, dpi));
        font
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WIDTH: usize = 240;
    const HEIGHT: usize = 120;
    const BLACK: u32 = 0xff00_0000;
    const WHITE: u32 = 0xffff_ffff;

    fn surface() -> Dib {
        Dib::new(WIDTH as i32, HEIGHT as i32).unwrap()
    }

    fn controller(mode: Mode, style: LineStyle, live: bool) -> Controller {
        let settings = Settings {
            default_mode: mode,
            line_style: style,
            continuous: live,
            ..Settings::from(&Preferences::default())
        };
        Controller::new(settings, 1)
    }

    fn canvas<'a>(
        state: &'a Controller,
        dib: &'a mut Dib,
        damage: &'a mut Vec<Span>,
    ) -> Canvas<'a> {
        Canvas {
            state,
            dib,
            damage,
            display: Display {
                width: WIDTH as i32,
                height: HEIGHT as i32,
                origin_x: 0,
                origin_y: 0,
                primary: true,
                dpi: 96.0,
                px_to_mm: 0.0,
            },
        }
    }

    #[test]
    fn automatic_ink_uses_each_source_pixel_even_where_lines_overlap() {
        let cross = Cross {
            point: (8, 8),
            span: Span::bounds(0, 0, 20, 20),
        };
        let mut source = surface();
        let i = 8 * WIDTH + 8;
        source.pixels_mut()[i..i + 4].copy_from_slice(&[0, 0x00ff_ffff, 0x8000_00ff, 0x0000_ff00]);
        let before = source.pixels().to_vec();
        for live in [false, true] {
            let state = controller(Mode::Spacing, LineStyle::Automatic, live);
            let marks = state.marks(0).unwrap();
            let mut output = surface();
            let mut damage = Vec::new();
            let mut ink = canvas(&state, &mut output, &mut damage);
            let frozen = (!live).then_some(&source);
            ink.compose(frozen, marks, Some(cross), true, Some(&source), 0)
                .unwrap();
            assert_eq!(&ink.dib.pixels()[i..i + 4], &[WHITE, BLACK, WHITE, BLACK]);
            assert_eq!(source.pixels(), before);
            ink.compose(frozen, marks, None, false, None, 0).unwrap();
            if live {
                assert!(ink.dib.pixels().iter().all(|&p| p == LIVE_BACKGROUND));
            } else {
                assert_eq!(ink.dib.pixels(), before);
            }
        }
    }

    #[test]
    fn live_bounds_waits_for_a_mark_and_tracks_changes_under_the_same_line() {
        let mut state = controller(Mode::Bounds, LineStyle::Automatic, true);
        let mut output = surface();
        let mut damage = Vec::new();
        canvas(&state, &mut output, &mut damage)
            .compose(None, state.marks(0).unwrap(), None, true, None, 0)
            .unwrap();
        state.press(0, (3, 4));
        state.drag_to(0, (50, 30));
        let marks = state.marks(0).unwrap();
        let mut ink = canvas(&state, &mut output, &mut damage);
        assert!(ink.compose(None, marks, None, false, None, 0).is_err());
        let mut source = surface();
        for (background, expected) in [(WHITE, BLACK), (BLACK, WHITE)] {
            source.pixels_mut().fill(background);
            ink.compose(None, marks, None, false, Some(&source), 0)
                .unwrap();
            assert_eq!(ink.dib.pixels()[4 * WIDTH + 10], expected);
        }
        let wrong_size = Dib::new(1, 1).unwrap();
        assert!(
            ink.compose(None, marks, None, false, Some(&wrong_size), 0)
                .is_err()
        );
    }

    #[test]
    fn outlines_preserve_crossings_clip_to_corners_and_clear_completely() {
        let state = controller(Mode::Spacing, LineStyle::Outline, true);
        let marks = state.marks(0).unwrap();
        let mut output = surface();
        let mut damage = Vec::new();
        let mut ink = canvas(&state, &mut output, &mut damage);
        let span = Span::bounds(0, 0, WIDTH as i32 - 1, HEIGHT as i32 - 1);
        for point in [(8, 8), (0, 0), (span.right, span.bottom)] {
            let cross = Cross { point, span };
            ink.compose(None, marks, Some(cross), point == (8, 8), None, 0)
                .unwrap();
            let (x, y) = point;
            let offset = y as usize * WIDTH + x as usize;
            let delta = if x == span.right { -1 } else { 1 };
            for index in [
                offset,
                offset.checked_add_signed(delta).unwrap(),
                offset.checked_add_signed(delta * WIDTH as isize).unwrap(),
            ] {
                assert_eq!(ink.dib.pixels()[index], 0xffff_4500);
            }
            let border = offset
                .checked_add_signed(delta * (WIDTH as isize + 1))
                .unwrap();
            assert_eq!(ink.dib.pixels()[border], BLACK);
            assert!(ink.damage.iter().all(|s| s.left >= 0
                && s.top >= 0
                && s.right <= span.right
                && s.bottom <= span.bottom));
        }
        ink.compose(None, marks, None, false, None, 0).unwrap();
        assert!(ink.dib.pixels().iter().all(|&p| p == LIVE_BACKGROUND));
    }

    #[test]
    fn highlighting_old_bounds_uses_the_original_tool_and_clears_the_entire_border() {
        let mut state = controller(Mode::Bounds, LineStyle::Fixed, true);
        state.press(0, (2, 2));
        state.release(0, (26, 24), false, None).unwrap();
        state.select(Mode::Horizontal);
        state.highlight(Some(state.measurements()[0].id));
        let mut output = surface();
        let mut damage = Vec::new();
        canvas(&state, &mut output, &mut damage)
            .compose(None, state.marks(0).unwrap(), None, true, None, 0)
            .unwrap();
        let row = 10 * WIDTH;
        assert_eq!(
            &output.pixels()[row..row + 5],
            &[BLACK, 0xffff_d700, 0xffff_d700, 0xffff_d700, BLACK]
        );
        assert_eq!(output.pixels()[2 * WIDTH + 10], 0xffff_d700);
        state.highlight(None);
        canvas(&state, &mut output, &mut damage)
            .compose(None, state.marks(0).unwrap(), None, false, None, 0)
            .unwrap();
        assert!(output.pixels().iter().all(|&p| p == LIVE_BACKGROUND));
    }
}
