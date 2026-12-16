//! Keep the 240 × 50 DIP toolbar geometry in one row, independent of the
//! optional session panel. The full-height grip owns pointer capture.
use super::*;

// Original vector outlines. WinUI reads the path data directly.
const SPACING_PATH: &str = "M12 16.5C12 16.2239 11.7761 16 11.5 16L9 16V9H16V11.5C16 11.7761 16.2239 12 16.5 12C16.7761 12 17 11.7761 17 11.5V8.5V5.5C17 5.22386 16.7761 5 16.5 5C16.2239 5 16 5.22386 16 5.5V8H9V1L11.5 1C11.7761 1 12 0.776142 12 0.5C12 0.223858 11.7761 0 11.5 0H8.5014H8.5H8.4986H5.5C5.22386 0 5 0.223858 5 0.5C5 0.776142 5.22386 1 5.5 1H8L8 8H1L1 5.5C1 5.22386 0.776142 5 0.5 5C0.223858 5 0 5.22386 0 5.5V8.5V11.5C0 11.7761 0.223858 12 0.500001 12C0.776143 12 1 11.7761 1 11.5L1 9H8L8 16H5.5C5.22386 16 5 16.2239 5 16.5C5 16.7761 5.22386 17 5.5 17H8.5H11.5C11.7761 17 12 16.7761 12 16.5Z";
const HORIZONTAL_PATH: &str = "M1 10.5C1 10.7761 0.776143 11 0.500001 11C0.223858 11 0 10.7761 0 10.5V7.5V4.5C0 4.22386 0.223858 4 0.5 4C0.776142 4 1 4.22386 1 4.5L1 7L15 7V4.5C15 4.22386 15.2239 4 15.5 4C15.7761 4 16 4.22386 16 4.5V7.4993C16 7.49953 16 7.49977 16 7.5C16 7.50023 16 7.50047 16 7.5007V10.5C16 10.7761 15.7761 11 15.5 11C15.2239 11 15 10.7761 15 10.5V8L1 8L1 10.5Z";
const VERTICAL_PATH: &str = "M10.5 0C10.7761 0 11 0.223858 11 0.5C11 0.776142 10.7761 1 10.5 1L8 1V15H10.5C10.7761 15 11 15.2239 11 15.5C11 15.7761 10.7761 16 10.5 16H7.5H4.5C4.22386 16 4 15.7761 4 15.5C4 15.2239 4.22386 15 4.5 15H7V1L4.5 1C4.22386 1 4 0.776143 4 0.500001C4 0.223858 4.22386 0 4.5 0H7.5H10.5Z";

pub(super) fn tool_icon(mode: Mode) -> View {
    let path = match mode {
        Mode::Spacing => SPACING_PATH,
        Mode::Horizontal => HORIZONTAL_PATH,
        Mode::Vertical => VERTICAL_PATH,
        Mode::Bounds | Mode::None => return FontIcon::new().glyph("\u{EF20}").into(),
    };
    PathIcon::new().data(path).into()
}

const BUTTON: f64 = 32.0;
const GAP: f64 = 8.0;
const CORNER: f64 = 4.0;
const SEPARATOR: usize = 1 + TOOLS.len();
const CLOSE: usize = SEPARATOR + 1;
const COUNT: usize = CLOSE + 2;

// Each button and the separator are centered in a slot with half a gap
// on either side. The final half gap leaves eight DIPs after Close.
fn slots(rtl: bool) -> [GridLength; COUNT] {
    let mut widths = [GridLength::Pixel(BUTTON + GAP); COUNT];
    widths[0] = GridLength::Pixel(GRIP.into());
    widths[SEPARATOR] = GridLength::Pixel(1.0 + GAP);
    widths[CLOSE + 1] = GridLength::Pixel(GAP / 2.0);
    if rtl {
        widths.reverse();
    }
    widths
}

struct Palette {
    dark: bool,
    high_contrast: bool,
}

impl Palette {
    fn gray(&self, light: u8, dark: u8) -> Color {
        let value = if self.dark { dark } else { light };
        Color::rgb(value, value, value)
    }

    fn line(&self) -> Brush {
        if self.high_contrast {
            ThemeBrush::PrimaryText.into()
        } else {
            self.gray(0xC8, 0x5A).into()
        }
    }

    fn button(&self, selected: bool, close: bool) -> Button {
        // Only Button exposes WinUI's borderless Subtle style in this version
        // of reactor. Keep the same focusable control across selection changes.
        let button = Button::new()
            .width(BUTTON)
            .height(BUTTON)
            .style(if selected {
                ButtonStyle::Accent
            } else {
                ButtonStyle::Subtle
            })
            .horizontal_alignment(HorizontalAlignment::Center)
            .vertical_alignment(VerticalAlignment::Center)
            .horizontal_content_alignment(HorizontalAlignment::Center)
            .vertical_content_alignment(VerticalAlignment::Center);
        if self.high_contrast {
            return button;
        }
        let mut resources = ResourceOverrides::new();
        if !selected {
            let color = if close {
                Color::rgb(0xC4, 0x2B, 0x1C)
            } else {
                self.gray(0x1A, 0xFF)
            };
            resources = resources
                .set("SubtleButtonForeground", color)
                .set("SubtleButtonForegroundPointerOver", color)
                .set("SubtleButtonForegroundPressed", color)
                .set("SubtleButtonBackgroundPointerOver", self.gray(0xFF, 0x45))
                .set("SubtleButtonBackgroundPressed", self.gray(0xEB, 0x3A));
        }
        button.resource_overrides(resources)
    }
}

/// A native WinUI button reserves 11 DIPs per horizontal edge as static
/// padding. Reclaim six on each side so a 17 DIP path fits a 32 DIP button.
pub(super) fn button_icon(child: impl Into<View>, size: f64) -> View {
    Border::new()
        .margin(Thickness::xy(-6.0, 0.0))
        .content(icon(child, size))
}

impl Toolbar {
    fn handle(&self, context: &ViewContext<Self>, colors: &Palette, column: i32) -> View {
        let hint = labels(self.model.language).grip;
        let rtl = self.model.language == UiLanguage::Arabic;
        let dot = || Ellipse::new().fill(colors.line()).width(2.0).height(2.0);
        let pair = || {
            StackPanel::new()
                .orientation(Orientation::Horizontal)
                .spacing(3.0)
                .children((dot(), dot()))
        };
        let fill = match (self.grip_hot, colors.high_contrast) {
            (false, _) => Color::transparent().into(),
            (true, true) => Brush::from(ThemeBrush::CardBackground),
            (true, false) => colors.gray(0xFF, 0x45).into(),
        };
        let handle = Border::new()
            .width(16.0)
            .height(BUTTON)
            .corner_radius(CornerRadius::uniform(CORNER))
            .background(fill)
            .vertical_alignment(VerticalAlignment::Center)
            .content(
                StackPanel::new()
                    .spacing(3.0)
                    .vertical_alignment(VerticalAlignment::Center)
                    .horizontal_alignment(HorizontalAlignment::Center)
                    .children((pair(), pair(), pair())),
            );
        let grip = Border::new()
            .grid_column(column)
            .background(Color::transparent())
            .padding(if rtl {
                Thickness::new(4.0, 0.0, 7.0, 0.0)
            } else {
                Thickness::new(7.0, 0.0, 4.0, 0.0)
            })
            .automation_name(hint)
            .capture_pointer_on_press(true)
            .on_pointer_pressed(context.callback(|point: PointerEventInfo| {
                if point.is_left_button_pressed {
                    Message::Activate(Action::BeginMove {
                        x: point.window_x,
                        y: point.window_y,
                    })
                } else {
                    Message::Grip(true)
                }
            }))
            .on_pointer_released(context.callback(|_| Message::Activate(Action::EndMove)))
            .on_pointer_canceled(context.message(Message::Activate(Action::EndMove)))
            .on_pointer_capture_lost(context.message(Message::Activate(Action::EndMove)))
            .on_pointer_entered(context.callback(|_| Message::Grip(true)))
            .on_pointer_exited(context.callback(|_| Message::Grip(false)))
            .content(handle);
        if self.grip_pressed {
            grip
        } else {
            grip.tooltip(hint)
        }
    }

    pub(super) fn bar(&self, context: &ViewContext<Self>) -> View {
        let language = self.model.language;
        let rtl = language == UiLanguage::Arabic;
        // Native tab order and button identities do not change when mirrored.
        let column = |i| if rtl { COUNT - 1 - i } else { i } as i32;
        let colors = Palette {
            dark: match self.model.theme {
                AppTheme::Dark => true,
                AppTheme::Light => false,
                AppTheme::System => self.model.dark,
            },
            high_contrast: self.model.high_contrast,
        };
        let mut controls = vec![self.handle(context, &colors, column(0))];
        for (index, mode) in TOOLS.into_iter().enumerate() {
            let selected = self.model.mode == mode;
            let (_, tip) = tool_labels(language, mode);
            let name = if selected {
                format!("{tip} · {}", labels(language).selected)
            } else {
                tip.to_owned()
            };
            let size = if mode == Mode::Spacing { 17.0 } else { 16.0 };
            controls.push(
                colors
                    .button(selected, false)
                    .grid_column(column(index + 1))
                    .automation_name(name)
                    .on_click(context.message(Message::Activate(Action::Select(mode))))
                    .content(button_icon(tool_icon(mode), size))
                    .tooltip(tip),
            );
        }
        controls.push(
            Border::new()
                .grid_column(column(SEPARATOR))
                .width(1.0)
                .height(24.0)
                .background(colors.line())
                .horizontal_alignment(HorizontalAlignment::Center)
                .vertical_alignment(VerticalAlignment::Center)
                .into(),
        );
        let close = language.strings().ruler_tip_close;
        controls.push(
            colors
                .button(false, true)
                .grid_column(column(CLOSE))
                .automation_name(close)
                .on_click(context.message(Message::Activate(Action::Close)))
                .content(button_icon(FontIcon::new().glyph("\u{E8BB}"), 12.0))
                .tooltip(close),
        );
        let background = if colors.high_contrast {
            Brush::from(ThemeBrush::SolidBackground)
        } else {
            colors.gray(0xF3, 0x20).into()
        };
        let tools = Grid::new()
            .height(f64::from(BAR_HEIGHT))
            .background(background)
            .automation_id("ruler-toolbar")
            .columns(slots(rtl))
            .keyed_children(
                controls
                    .into_iter()
                    .enumerate()
                    .map(|(i, view)| KeyedView::new(i, view)),
            );
        // Handle secondary presses in the same routed input tree as the
        // grip. WinUI's input site may never post a Win32 button message
        // to the hosting window. Leave primary input with each control.
        Border::new()
            .automation_id("ruler-row")
            .on_pointer_pressed(context.callback(Message::BarPress))
            .content(tools)
    }
}
