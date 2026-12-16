//! Per-monitor unit conversion and shared measurement text for the overlay and clipboard.

use super::{Mode, Span};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Unit {
    #[default]
    Pixel = 0,
    Inch = 1,
    Centimetre = 2,
    Millimetre = 3,
    Dip = 4,
}
impl Unit {
    pub fn from_index(index: i32) -> Option<Self> {
        Some(match index {
            0 => Self::Pixel,
            1 => Self::Inch,
            2 => Self::Centimetre,
            3 => Self::Millimetre,
            4 => Self::Dip,
            _ => return None,
        })
    }
    pub fn index(self) -> i32 {
        self as i32
    }
    pub fn abbreviation(self) -> &'static str {
        match self {
            Self::Pixel => "px",
            Self::Inch => "in",
            Self::Centimetre => "cm",
            Self::Millimetre => "mm",
            Self::Dip => "dip",
        }
    }
}

pub fn convert(pixels: f32, unit: Unit, px_to_mm: f32, dpi: f32) -> f32 {
    match unit {
        Unit::Pixel => pixels,
        Unit::Dip => {
            if dpi > 0.0 {
                pixels * 96.0 / dpi
            } else {
                pixels
            }
        }
        Unit::Inch if px_to_mm > 0.0 => pixels * px_to_mm / 25.4,
        Unit::Centimetre if px_to_mm > 0.0 => pixels * px_to_mm / 10.0,
        Unit::Millimetre if px_to_mm > 0.0 => pixels * px_to_mm,
        Unit::Inch => pixels / 96.0,
        Unit::Centimetre => pixels / 96.0 * 2.54,
        Unit::Millimetre => pixels / 96.0 * 25.4,
    }
}

pub fn overlay_label(span: Span, mode: Mode, extra: Unit, px_to_mm: f32, dpi: f32) -> String {
    if mode == Mode::None {
        return String::new();
    }
    let mut label = measurement(span, mode, Unit::Pixel, px_to_mm, dpi);
    label.push_str(" px");
    if extra != Unit::Pixel {
        let separator = if mode.axes() == (true, true) {
            '\n'
        } else {
            ' '
        };
        label.push(separator);
        label.push('(');
        label.push_str(&measurement(span, mode, extra, px_to_mm, dpi));
        label.push(')');
    }
    label
}

pub fn clipboard_text(spans: &[Span], mode: Mode, unit: Unit, px_to_mm: f32, dpi: f32) -> String {
    let mut text = String::new();
    append_spans(&mut text, spans, mode, unit, px_to_mm, dpi);
    text
}

/// Clipboard text for spans kept on several displays. Each group is
/// `(spans, px_to_mm, dpi)` of one display and converts with that display's own
/// physical size and scale. Empty groups add no line.
pub fn clipboard_text_by_display(
    groups: &[(Vec<Span>, f32, f32)],
    mode: Mode,
    unit: Unit,
) -> String {
    let mut text = String::new();
    for (spans, px_to_mm, dpi) in groups {
        append_spans(&mut text, spans, mode, unit, *px_to_mm, *dpi);
    }
    text
}

fn append_spans(
    text: &mut String,
    spans: &[Span],
    mode: Mode,
    unit: Unit,
    px_to_mm: f32,
    dpi: f32,
) {
    for &span in spans {
        if !text.is_empty() {
            text.push('\n');
        }
        text.push_str(&measurement(span, mode, unit, px_to_mm, dpi));
    }
}

/// Pixels remain exact integers. Both outputs use the same precision for conversions.
fn measurement(span: Span, mode: Mode, unit: Unit, px_to_mm: f32, dpi: f32) -> String {
    let length = |pixels: i64| {
        if unit == Unit::Pixel {
            pixels.to_string()
        } else {
            format_g(convert(pixels as f32, unit, px_to_mm, dpi))
        }
    };
    let mut text = match mode.axes() {
        (true, true) => format!("{} × {}", length(span.width()), length(span.height())),
        (true, false) => length(span.width()),
        (false, true) => length(span.height()),
        (false, false) => return String::new(),
    };
    if unit != Unit::Pixel {
        text.push(' ');
        text.push_str(unit.abbreviation());
    }
    text
}

/// Six significant digits, trimming trailing fractional zeroes as in printf's %g.
/// Use the rounded exponent so a value such as 999999.5 crosses into scientific notation.
fn format_g(value: f32) -> String {
    if !value.is_finite() || value == 0.0 {
        return "0".into();
    }
    let scientific = format!("{value:.5e}");
    let (coefficient, exponent) = scientific
        .split_once('e')
        .expect("finite scientific number");
    let exponent = exponent.parse::<i32>().expect("decimal exponent");
    if !(-4..6).contains(&exponent) {
        let coefficient = coefficient.trim_end_matches('0').trim_end_matches('.');
        return format!("{coefficient}e{exponent:+03}");
    }
    let decimals = (5 - exponent) as usize;
    let mut text = format!("{value:.decimals$}");
    if decimals != 0 {
        text.truncate(text.trim_end_matches('0').trim_end_matches('.').len());
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inactive_tool_produces_no_text() {
        let span = Span::bounds(0, 0, 4, 4);
        assert!(overlay_label(span, Mode::None, Unit::Dip, 0.0, 96.0).is_empty());
        assert!(clipboard_text(&[span], Mode::None, Unit::Dip, 0.0, 96.0).is_empty());
    }

    #[test]
    fn units_follow_the_fallback_dpi() {
        let span = Span::bounds(0, 0, 95, 47);
        assert_eq!(
            overlay_label(span, Mode::Bounds, Unit::Inch, 0.0, 96.0),
            "96 \u{00d7} 48 px\n(1 \u{00d7} 0.5 in)"
        );
        assert_eq!(
            clipboard_text(&[span], Mode::Horizontal, Unit::Dip, 0.0, 192.0),
            "48 dip"
        );
        let inches = convert(254.0, Unit::Inch, 25.4 / 100.0, 96.0);
        assert!((inches - 2.54).abs() < 0.001);
    }

    #[test]
    fn each_display_converts_its_own_spans() {
        let at_100 = (vec![Span::bounds(0, 0, 47, 9)], 0.0, 96.0);
        let at_200 = (vec![Span::bounds(0, 0, 95, 19)], 0.0, 192.0);
        let empty = (Vec::new(), 0.0, 144.0);
        assert_eq!(
            clipboard_text_by_display(&[at_100, empty, at_200], Mode::Horizontal, Unit::Dip),
            "48 dip\n48 dip"
        );
        let physical = (vec![Span::bounds(0, 0, 99, 0)], 0.25, 96.0);
        assert_eq!(
            clipboard_text_by_display(&[physical], Mode::Horizontal, Unit::Millimetre),
            "25 mm"
        );
    }

    #[test]
    fn fractional_dips_match_on_screen_and_on_the_clipboard() {
        let span = Span::bounds(0, 0, 99, 0);
        assert_eq!(
            overlay_label(span, Mode::Horizontal, Unit::Dip, 0.0, 144.0),
            "100 px (66.6667 dip)"
        );
        assert_eq!(
            clipboard_text(&[span], Mode::Horizontal, Unit::Dip, 0.0, 144.0),
            "66.6667 dip"
        );

        for unit in [Unit::Dip, Unit::Inch, Unit::Centimetre, Unit::Millimetre] {
            let label = overlay_label(span, Mode::Bounds, unit, 0.1234567, 144.0);
            let copied = clipboard_text(&[span], Mode::Bounds, unit, 0.1234567, 144.0);
            assert_eq!(label, format!("100 × 1 px\n({copied})"));
        }
    }

    #[test]
    fn pixels_are_exact_even_beyond_float_integer_precision() {
        let span = Span::bounds(i32::MIN, 5, i32::MAX, 5);
        assert_eq!(
            overlay_label(span, Mode::Bounds, Unit::Pixel, 0.0, 96.0),
            "4294967296 × 1 px"
        );
        let span = Span::bounds(0, 0, 16_777_216, 0);
        assert_eq!(
            clipboard_text(&[span], Mode::Horizontal, Unit::Pixel, 0.0, 96.0),
            "16777217"
        );
    }

    #[test]
    fn significant_digits_match_printf_g() {
        assert_eq!(format_g(100.0), "100");
        assert_eq!(format_g(10.5), "10.5");
        assert_eq!(format_g(1920.0), "1920");
        assert_eq!(format_g(10000.0), "10000");
        assert_eq!(format_g(0.5), "0.5");
        assert_eq!(format_g(0.0001), "0.0001");
        assert_eq!(format_g(0.00001), "1e-05");
        assert_eq!(format_g(999999.5), "1e+06");
        assert_eq!(format_g(0.0), "0");
        assert_eq!(format_g(f32::NAN), "0");
    }
}
