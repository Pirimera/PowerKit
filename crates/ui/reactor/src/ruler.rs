//! WinUI toolbar for the ruler. The host owns placement and measurement input.
//! The compact toolbar keeps native keyboard focus and announces selection.
mod bar;
mod list;
#[cfg(test)]
mod tests;

use powerkit_app::view::ruler::{
    Action, BAR_HEIGHT, GRIP, Model, NOTICE_HEIGHT, Notice, TOOLS, labels, size, tool_labels,
};
use powerkit_core::{locale::UiLanguage, screen_ruler::Mode, settings::AppTheme};
use std::cell::RefCell;
use windows_reactor::*;

#[derive(Clone)]
pub struct Seed {
    pub model: Model,
    pub dispatch: fn(Action),
}

impl PartialEq for Seed {
    fn eq(&self, other: &Self) -> bool {
        self.model == other.model && std::ptr::fn_addr_eq(self.dispatch, other.dispatch)
    }
}

thread_local! {
    static SENDER: RefCell<Option<LocalSender<Message>>> = const { RefCell::new(None) };
}

/// A false result means there is no live component to receive the model.
pub fn refresh(model: Model) -> bool {
    let sender = SENDER.with(|s| s.borrow().clone());
    sender.is_some_and(|sender| sender.send(Message::Refresh(model)))
}

pub fn close_for_exit() {
    let sender = SENDER.with(|s| s.borrow_mut().take());
    if let Some(sender) = sender {
        sender.send(Message::Exit);
    }
}

#[derive(Clone)]
pub enum Message {
    Refresh(Model),
    Activate(Action),
    Hover(usize, bool),
    Grip(bool),
    BarPress(PointerEventInfo),
    Exit,
}

pub struct Toolbar {
    model: Model,
    dispatch: fn(Action),
    hover: Option<usize>,
    grip_hot: bool,
    grip_pressed: bool,
}

impl Component for Toolbar {
    type Input = Seed;
    type Message = Message;

    fn create(seed: &Seed, context: &ComponentContext<Self>) -> Self {
        SENDER.with(|s| *s.borrow_mut() = Some(context.sender()));
        Self {
            model: seed.model.clone(),
            dispatch: seed.dispatch,
            hover: None,
            grip_hot: false,
            grip_pressed: false,
        }
    }

    fn update(&mut self, message: Message, context: &ComponentContext<Self>) {
        match message {
            Message::Refresh(model) => {
                // The host defers refreshes until movement ends. Also reset
                // on native cancellation when WinUI missed the release.
                self.grip_pressed = false;
                if model.notice_only
                    || !model.expanded
                    || self
                        .hover
                        .is_some_and(|id| !model.rows.iter().any(|row| row.id == id))
                {
                    self.hover = None;
                }
                self.model = model;
            }
            Message::Exit => {
                let _ = context.window().request_close();
            }
            _ if self.model.notice_only => {}
            Message::Activate(action) => {
                match action {
                    Action::BeginMove { .. } => self.grip_pressed = true,
                    Action::EndMove => self.grip_pressed = false,
                    _ => {}
                }
                (self.dispatch)(action);
            }
            Message::BarPress(point) => {
                if point.is_right_button_pressed && !point.is_left_button_pressed {
                    (self.dispatch)(Action::ToggleList);
                }
            }
            Message::Hover(id, entered) => {
                if !self.model.expanded
                    || (!entered && self.hover != Some(id))
                    || (entered && !self.model.rows.iter().any(|row| row.id == id))
                {
                    return;
                }
                self.hover = entered.then_some(id);
                (self.dispatch)(Action::Highlight(self.hover));
            }
            Message::Grip(hot) => self.grip_hot = hot,
        }
    }

    fn view(&self, seed: &Seed, context: &mut ViewContext<Self>) -> View {
        context.window_title(self.model.language.strings().nav_screen_ruler);
        // Declare the initial size once. The host applies subsequent size
        // changes in place, preserving the user's position and monitor DPI.
        let (width, height) = size(&seed.model);
        let theme = match self.model.theme {
            AppTheme::Light => WindowTheme::Light,
            AppTheme::Dark => WindowTheme::Dark,
            AppTheme::System => WindowTheme::System,
        };
        context.window_visuals(
            WindowVisuals::new()
                .backdrop(WindowBackdrop::Acrylic)
                .theme(theme)
                .client_size(width.into(), height.into()),
        );
        let mut parts = Vec::new();
        if !self.model.notice_only {
            parts.push(KeyedView::new("toolbar", self.bar(context)));
            if self.model.expanded {
                parts.push(KeyedView::new(
                    "list",
                    list::panel(&self.model, self.hover, context),
                ));
            }
        }
        // Keep hit targets stationary when a transient notice appears.
        if let Some(notice) = &self.model.notice {
            parts.push(KeyedView::new(
                "notice",
                feedback(self.model.language, notice),
            ));
        }
        if self.model.above {
            parts.reverse();
        }
        StackPanel::new()
            .automation_id("ruler-root")
            .keyed_children(parts)
    }
}

fn icon(child: impl Into<View>, size: f64) -> View {
    Viewbox::new()
        .width(size)
        .height(size)
        .stretch(Stretch::Uniform)
        .vertical_alignment(VerticalAlignment::Center)
        .horizontal_alignment(HorizontalAlignment::Center)
        .slot(ViewboxSlot::Child, child)
}

fn feedback(language: UiLanguage, notice: &Notice) -> View {
    let rtl = language == UiLanguage::Arabic;
    let mut columns = [GridLength::Auto, GridLength::STAR];
    if rtl {
        columns.reverse();
    }
    let start = i32::from(rtl);
    let end = 1 - start;
    let content = match notice {
        Notice::Tolerance(value) => {
            let label = format!("{}  {value}", language.strings().ruler_tolerance);
            Grid::new().columns(columns).column_spacing(8.0).children((
                TextBlock::new()
                    .grid_column(start)
                    .text(&label)
                    .font_size(12.0)
                    .max_width(146.0)
                    .horizontal_alignment(if rtl {
                        HorizontalAlignment::Right
                    } else {
                        HorizontalAlignment::Left
                    })
                    .max_lines(1)
                    .text_trimming(TextTrimming::CharacterEllipsis)
                    .vertical_alignment(VerticalAlignment::Center)
                    .tooltip(&label),
                ProgressBar::new()
                    .grid_column(end)
                    .automation_name(label)
                    .vertical_alignment(VerticalAlignment::Center)
                    .minimum(0.0)
                    .maximum(255.0)
                    .value(f64::from(*value)),
            ))
        }
        Notice::Copied(text) => {
            let mut lines = text.lines();
            let first = lines.next().unwrap_or_default();
            let other = lines.count();
            let summary = if other > 0 {
                format!("{first}  +{other}")
            } else {
                first.to_owned()
            };
            let copied = labels(language).copied;
            let mut check = [
                icon(FontIcon::new().glyph("\u{E73E}"), 13.0),
                TextBlock::new()
                    .text(copied)
                    .font_size(12.0)
                    .font_weight(FontWeight::SEMI_BOLD)
                    .into(),
            ];
            if rtl {
                check.reverse();
            }
            Grid::new().columns(columns).column_spacing(6.0).children((
                StackPanel::new()
                    .grid_column(start)
                    .orientation(Orientation::Horizontal)
                    .vertical_alignment(VerticalAlignment::Center)
                    .spacing(4.0)
                    .children(check),
                TextBlock::new()
                    .grid_column(end)
                    .text(summary)
                    .automation_name(text)
                    .font_size(12.0)
                    .max_lines(1)
                    .text_trimming(TextTrimming::CharacterEllipsis)
                    .vertical_alignment(VerticalAlignment::Center)
                    .horizontal_alignment(if rtl {
                        HorizontalAlignment::Right
                    } else {
                        HorizontalAlignment::Left
                    })
                    .tooltip(text),
            ))
        }
    };
    Border::new()
        .height(f64::from(NOTICE_HEIGHT))
        .padding(Thickness::xy(8.0, 0.0))
        .background(ThemeBrush::CardBackground)
        .content(content)
}
