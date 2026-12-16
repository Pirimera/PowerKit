//! Edge detection on top-down, tightly packed RGB pixels.

use super::{DEFAULT_TOLERANCE, Mode, Span};

/// Only the three color channels participate. The high byte can be padding or alpha.
pub fn pixels_close(start: u32, next: u32, tolerance: u8, per_channel: bool) -> bool {
    difference(start, next, per_channel) <= u32::from(tolerance)
}

fn difference(start: u32, next: u32, per_channel: bool) -> u32 {
    // Large areas of a desktop often share one exact color.
    if (start ^ next) & 0x00ff_ffff == 0 {
        return 0;
    }
    let diffs =
        [0, 8, 16].map(|shift| ((start >> shift) & 0xffu32).abs_diff((next >> shift) & 0xff));
    if per_channel {
        diffs[0].max(diffs[1]).max(diffs[2])
    } else {
        diffs.into_iter().sum()
    }
}

/// A thin divider can be darker (or lighter) than both neighboring fills,
/// even if those fills are different. A ramp continues in the same direction.
fn reverses(a: u32, middle: u32, b: u32) -> bool {
    let rgb = |color: u32| [0, 8, 16].map(|s| ((color >> s) & 255u32) as i32);
    let (a, mid, b) = (rgb(a), rgb(middle), rgb(b));
    (0..3)
        .map(|i| (a[i] - mid[i]) * (b[i] - mid[i]))
        .sum::<i32>()
        > 0
}

/// Measure both axes of the contiguous region containing `(x, y)`.
pub fn detect_edges(
    pixels: &[u32],
    width: i32,
    height: i32,
    x: i32,
    y: i32,
    per_channel: bool,
    tolerance: u8,
) -> Option<Span> {
    detect_for_mode(
        pixels,
        width,
        height,
        (x, y),
        Mode::Spacing,
        per_channel,
        tolerance,
    )
}

/// Walk only the requested axes. An unused axis stays at the cursor coordinate.
/// Reject incomplete frames, points outside the frame and modes without edges.
pub fn detect_for_mode(
    pixels: &[u32],
    width: i32,
    height: i32,
    (x, y): (i32, i32),
    mode: Mode,
    per_channel: bool,
    tolerance: u8,
) -> Option<Span> {
    if !mode.edges() || !(0..width).contains(&x) || !(0..height).contains(&y) {
        return None;
    }
    let stride = width as usize;
    let count = stride.checked_mul(height as usize)?;
    let pixels = pixels.get(..count)?;
    let line = |length, lines, step, pitch| Scan {
        pixels,
        length,
        lines,
        step,
        pitch,
        per_channel,
        tolerance,
    };
    let mut span = Span::bounds(x, y, x, y);
    let (horizontal, vertical) = mode.axes();
    if horizontal {
        (span.left, span.right) = line(width, height, 1, stride).extent(x, y);
    }
    if vertical {
        (span.top, span.bottom) = line(height, width, stride, 1).extent(y, x);
    }
    Some(span)
}

/// Swap the strides to run the same scan horizontally and vertically,
/// without allocating or transposing a monitor-sized image.
struct Scan<'a> {
    pixels: &'a [u32],
    length: i32,
    lines: i32,
    step: usize,
    pitch: usize,
    per_channel: bool,
    tolerance: u8,
}

impl Scan<'_> {
    fn pixel(&self, x: i32, y: i32) -> u32 {
        self.pixels[x as usize * self.step + y as usize * self.pitch]
    }

    fn extent(&self, x: i32, y: i32) -> (i32, i32) {
        let seed = self.pixel(x, y);
        let walk = |dir: i32| {
            let mut pos = x;
            let mut previous = seed;
            while (0..self.length).contains(&(pos + dir)) {
                let next = self.pixel(pos + dir, y);
                if !pixels_close(seed, next, self.tolerance, self.per_channel)
                    || self.is_panel_edge(pos, dir, y, previous, next)
                {
                    break;
                }
                pos += dir;
                previous = next;
            }
            pos
        };
        (walk(-1), walk(1))
    }

    /// Flat surfaces can differ by just one RGB level. Confirm the change
    /// across neighboring scan lines to ignore isolated noise and gradients.
    /// Raising the tolerance progressively relaxes this extra check until
    /// only the original seed-relative comparison applies at twice the default.
    fn is_panel_edge(&self, x: i32, dir: i32, y: i32, a: u32, b: u32) -> bool {
        if (a ^ b) & 0xffffff == 0 || self.tolerance >= 2 * DEFAULT_TOLERANCE {
            return false;
        }
        let diff = |p, q| difference(p, q, self.per_channel);
        let jump = diff(a, b);
        let minimum = 2 * u32::from(self.tolerance.saturating_sub(DEFAULT_TOLERANCE));
        if jump <= minimum {
            return false;
        }
        let close = |p, q| 2 * diff(p, q) <= jump;
        let before = x - dir;
        let after = x + 2 * dir;
        let has_before = (0..self.length).contains(&before);
        let has_after = (0..self.length).contains(&after);
        // Require two flat runs, or a narrow divider with parallel evidence.
        let supported = |line| {
            let left = self.pixel(x, line);
            let right = self.pixel(x + dir, line);
            if !close(a, left) || !close(b, right) || diff(left, right) <= minimum {
                return false;
            }
            let flat_left = !has_before || close(left, self.pixel(before, line));
            let flat_right = !has_after || close(right, self.pixel(after, line));
            (flat_left && flat_right)
                || (has_before
                    && has_after
                    && self.lines >= 3
                    && ((flat_left && reverses(left, right, self.pixel(after, line)))
                        || (flat_right && reverses(right, left, self.pixel(before, line)))))
        };
        if !supported(y) {
            return false;
        }
        if self.lines < 3 {
            // In a single strip require three stable samples on either side.
            return has_before
                && has_after
                && (0..self.length).contains(&(before - dir))
                && (0..self.length).contains(&(after + dir))
                && close(a, self.pixel(before - dir, y))
                && close(b, self.pixel(after + dir, y));
        }
        let neighbors = (y - 2).max(0)..=y.saturating_add(2).min(self.lines - 1);
        neighbors
            .filter(|&line| line != y && supported(line))
            .take(2)
            .count()
            == 2
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::screen_ruler::{Unit, clipboard_text, overlay_label};

    const BLUE: u32 = 0x0000_00FF;
    const GREEN: u32 = 0x0000_FF00;

    #[test]
    fn shell_edges_are_consistent_from_either_side_and_in_both_axes() {
        // The first two colors were observed on PowerKit's acrylic surfaces.
        for (chrome, body) in [
            (0x272727, 0x242424),
            (0x202020, 0x212121),
            (0xf3f3f3, 0xf6f6f6),
        ] {
            let pixels: Vec<_> = (0..20 * 16)
                .map(|n| {
                    if n % 20 < 7 || n / 20 < 5 {
                        chrome
                    } else {
                        body
                    }
                })
                .collect();
            for per_channel in [false, true] {
                let at = |x, y| detect_edges(&pixels, 20, 16, x, y, per_channel, 30).unwrap();
                assert_eq!(at(12, 9), Span::bounds(7, 5, 19, 15));
                assert_eq!(at(7, 5), Span::bounds(7, 5, 19, 15));
                assert_eq!(at(6, 10).right, 6);
                assert_eq!(at(11, 4).bottom, 4);
                assert_eq!(at(19, 15), Span::bounds(7, 5, 19, 15));
                assert_eq!(
                    detect_edges(&pixels, 20, 16, 12, 9, per_channel, 45),
                    Some(Span::bounds(0, 0, 19, 15))
                );
            }
        }
    }

    #[test]
    fn a_dim_one_pixel_rule_separates_different_fills_in_both_directions() {
        let pixels: Vec<_> = (0..21 * 5)
            .map(|i| match i % 21 {
                0..=9 => 0x272727,
                10 => 0x232323,
                _ => 0x242424,
            })
            .collect();
        for y in 0..5 {
            let at = |x| detect_edges(&pixels, 21, 5, x, y, false, 30).unwrap();
            assert_eq!(at(2).right, 9);
            assert_eq!(at(18).left, 11);
            assert_eq!(at(10).width_px(), 1.0);
        }
    }

    #[test]
    fn weak_steps_survive_minor_noise_but_dithering_alone_is_not_a_border() {
        let pixels: Vec<_> = (0..24 * 7)
            .map(|i| {
                let base = if i % 24 < 12 { 0x202020 } else { 0x262626 };
                base + (i + i / 24) % 2 * 0x010101
            })
            .collect();
        for x in 0..24 {
            let span = detect_edges(&pixels, 24, 7, x, 3, false, 30).unwrap();
            assert_eq!(span.width_px(), 12.0);
            assert_eq!(span.height_px(), 7.0);
        }
    }

    #[test]
    fn faint_divider_is_distinct_from_speckles_and_gradients() {
        let mut pixels = [0x252525; 21 * 7];
        for row in pixels.as_chunks_mut::<21>().0 {
            row[12] = 0x272727;
        }
        pixels[3 * 21 + 5] = 0x272727;
        let at = |x| detect_for_mode(&pixels, 21, 7, (x, 3), Mode::Horizontal, false, 30).unwrap();
        assert_eq!(at(0).right, 11);
        assert_eq!(at(20).left, 13);
        assert_eq!(at(12).width_px(), 1.);
        let ramp: Vec<_> = (0..9 * 7).map(|i| (i % 9) * 0x010101).collect();
        assert_eq!(
            detect_edges(&ramp, 9, 7, 4, 3, false, 30),
            Some(Span::bounds(0, 0, 8, 6))
        );
    }

    fn square() -> Vec<u32> {
        let mut pixels = vec![BLUE; 40 * 120];
        for y in 100..=104 {
            for x in 20..=24 {
                pixels[y * 40 + x] = GREEN;
            }
        }
        pixels
    }

    #[test]
    fn edge_walk_matches_the_powertoys_inclusive_square() {
        let span = detect_edges(&square(), 40, 120, 22, 102, false, 30).unwrap();
        assert_eq!(
            span,
            Span {
                left: 20,
                top: 100,
                right: 24,
                bottom: 104
            }
        );
        assert_eq!(span.width_px(), 5.0);
        assert_eq!(span.height_px(), 5.0);
        assert_eq!(
            clipboard_text(&[span], Mode::Spacing, Unit::Pixel, 0.0, 96.0),
            "5 \u{00d7} 5"
        );
        assert_eq!(
            clipboard_text(&[span], Mode::Horizontal, Unit::Pixel, 0.0, 96.0),
            "5"
        );
        assert_eq!(
            overlay_label(span, Mode::Spacing, Unit::Pixel, 0.0, 96.0),
            "5 \u{00d7} 5 px"
        );
    }

    #[test]
    fn per_channel_and_sum_disagree_on_even_channel_deltas() {
        let close = pixels_close(0, 20 | (20 << 8) | (20 << 16), 30, true);
        let sum = pixels_close(0, 20 | (20 << 8) | (20 << 16), 30, false);
        assert!(close);
        assert!(!sum);
    }

    #[test]
    fn every_point_of_every_tiny_two_color_frame_is_measured_from_itself() {
        for width in 1..=3 {
            for height in 1..=3 {
                let size = width * height;
                for mask in 0..(1 << size) {
                    let pixels: Vec<_> = (0..size)
                        .map(|i| if mask & (1 << i) == 0 { BLUE } else { GREEN })
                        .collect();
                    for y in 0..height {
                        for x in 0..width {
                            let pixel = |x: i32, y: i32| pixels[(y * width + x) as usize];
                            let different_x = |&i: &i32| pixel(i, y) != pixel(x, y);
                            let different_y = |&i: &i32| pixel(x, i) != pixel(x, y);
                            let expected = Span {
                                left: (0..x).rfind(different_x).map_or(0, |i| i + 1),
                                top: (0..y).rfind(different_y).map_or(0, |i| i + 1),
                                right: (x..width).find(different_x).unwrap_or(width) - 1,
                                bottom: (y..height).find(different_y).unwrap_or(height) - 1,
                            };
                            assert_eq!(
                                detect_edges(&pixels, width, height, x, y, false, 0),
                                Some(expected),
                                "{width}x{height} mask {mask:b} at ({x},{y})"
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn single_axis_modes_stop_the_other_axis_at_the_cursor() {
        let frame = [BLUE; 15];
        let measure = |mode| detect_for_mode(&frame, 5, 3, (0, 2), mode, false, 0);
        assert_eq!(measure(Mode::Horizontal), Some(Span::bounds(0, 2, 4, 2)));
        assert_eq!(measure(Mode::Vertical), Some(Span::bounds(0, 0, 0, 2)));
        assert_eq!(measure(Mode::Spacing), Some(Span::bounds(0, 0, 4, 2)));
        assert_eq!(measure(Mode::Bounds), None);
        assert_eq!(measure(Mode::None), None);
    }

    #[test]
    fn short_frames_and_out_of_range_points_are_not_measured() {
        for (width, height, x, y) in [
            (0, 1, 0, 0),
            (1, -1, 0, 0),
            (2, 3, 0, 0),
            (i32::MAX, i32::MAX, 0, 0),
            (2, 2, -1, 0),
            (2, 2, 0, -1),
            (2, 2, 2, 0),
            (2, 2, 0, 2),
        ] {
            assert_eq!(
                detect_edges(&[BLUE; 4], width, height, x, y, false, 0),
                None
            );
        }
    }

    #[test]
    fn padding_is_ignored_and_magenta_keeps_all_rgb_bits() {
        let pixels = [0x00ff_00ff, 0xffff_00ff, 0x00ff_00fe];
        for per_channel in [true, false] {
            assert_eq!(
                detect_edges(&pixels, 3, 1, 0, 0, per_channel, 0),
                Some(Span::bounds(0, 0, 1, 0))
            );
            assert_eq!(
                detect_edges(&pixels, 3, 1, 0, 0, per_channel, 1),
                Some(Span::bounds(0, 0, 2, 0))
            );
        }
    }

    #[test]
    fn tolerance_is_inclusive_and_always_relative_to_the_start() {
        let gradient = [0, 10, 20, 30, 40];
        for per_channel in [true, false] {
            assert_eq!(
                detect_edges(&gradient, 5, 1, 2, 0, per_channel, 10),
                Some(Span::bounds(1, 0, 3, 0))
            );
        }
        assert!(pixels_close(0, 0xffffff, 255, true));
        assert!(!pixels_close(0, 0xffffff, 255, false));
    }
}
