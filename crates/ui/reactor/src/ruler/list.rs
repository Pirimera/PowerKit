//! Rows are keyed by measurement identity so deleting one keeps the original
//! copy/remove targets and keyboard focus on the remaining measurements.
use super::*;
use powerkit_app::view::ruler::{HEADER_HEIGHT, ROW_HEIGHT, Row, rows_height};

pub(super) fn panel(model: &Model, hover: Option<usize>, context: &ViewContext<Toolbar>) -> View {
    let rtl = model.language == UiLanguage::Arabic;
    let text = labels(model.language);
    let populated = !model.rows.is_empty();
    let mut columns = [GridLength::STAR, GridLength::Auto];
    if rtl {
        columns.reverse();
    }
    let actions = |row: Option<(usize, &Row)>| {
        let button = |column, label: &str, glyph: &str, action| {
            let name = match row {
                Some((n, row)) => {
                    let (mode, _) = tool_labels(model.language, row.mode);
                    format!("{label} · {n} · {mode} · {}", row.text)
                }
                None => label.to_owned(),
            };
            Button::new()
                .grid_column(column)
                .width(34.0)
                .height(32.0)
                .style(ButtonStyle::Subtle)
                .is_enabled(populated || action == Action::ToggleList)
                .horizontal_content_alignment(HorizontalAlignment::Center)
                .vertical_content_alignment(VerticalAlignment::Center)
                .automation_name(name)
                .on_click(context.message(Message::Activate(action)))
                .content(bar::button_icon(FontIcon::new().glyph(glyph), 14.0))
                .tooltip(label)
        };
        let grid = Grid::new().vertical_alignment(VerticalAlignment::Center);
        if let Some((_, row)) = row {
            grid.grid_column(if rtl { 0 } else { 2 })
                .columns([GridLength::Auto; 2])
                .children((
                    button(i32::from(rtl), text.copy, "\u{E8C8}", Action::Copy(row.id)),
                    button(
                        i32::from(!rtl),
                        text.remove,
                        "\u{E711}",
                        Action::Remove(row.id),
                    ),
                ))
        } else {
            grid.grid_column(i32::from(!rtl))
                .columns([GridLength::Auto; 3])
                .children((
                    button(
                        if rtl { 2 } else { 0 },
                        text.copy_all,
                        "\u{E8C8}",
                        Action::CopyAll,
                    ),
                    button(1, text.clear, "\u{E74D}", Action::Clear),
                    button(
                        if rtl { 0 } else { 2 },
                        text.close_list,
                        if model.above { "\u{E70D}" } else { "\u{E70E}" },
                        Action::ToggleList,
                    ),
                ))
        }
    };
    let heading = |text: String| {
        TextBlock::new()
            .text(text)
            .max_lines(1)
            .text_trimming(TextTrimming::CharacterEllipsis)
            .vertical_alignment(VerticalAlignment::Center)
            .horizontal_alignment(if rtl {
                HorizontalAlignment::Right
            } else {
                HorizontalAlignment::Left
            })
    };
    let title = format!("{} ({})", text.list, model.rows.len());
    let header = Border::new()
        .height(f64::from(HEADER_HEIGHT))
        .background(ThemeBrush::CardBackground)
        .border_brush(ThemeBrush::CardStroke)
        .border_thickness(Thickness::new(0.0, 1.0, 0.0, 1.0))
        .padding(Thickness::xy(8.0, 0.0))
        .content(
            Grid::new().columns(columns).children((
                heading(title.clone())
                    .grid_column(i32::from(rtl))
                    .font_size(12.0)
                    .font_weight(FontWeight::SEMI_BOLD)
                    .tooltip(title),
                actions(None),
            )),
        );
    let body = if populated {
        let rows = model.rows.iter().enumerate().map(|(index, row)| {
            let id = row.id;
            let icon = Border::new()
                .grid_column(if rtl { 2 } else { 0 })
                .vertical_alignment(VerticalAlignment::Center)
                .content(icon(bar::tool_icon(row.mode), 14.0))
                .tooltip(tool_labels(model.language, row.mode).0);
            let content = Grid::new()
                .columns([GridLength::Auto, GridLength::STAR, GridLength::Auto])
                .column_spacing(6.0)
                .children((
                    icon,
                    heading(row.text.clone())
                        .font_size(13.0)
                        .grid_column(1)
                        .tooltip(&row.text),
                    actions(Some((index + 1, row))),
                ));
            let background = if hover == Some(id) {
                Brush::from(ThemeBrush::CardBackground)
            } else {
                Color::transparent().into()
            };
            let view = Border::new()
                .height(f64::from(ROW_HEIGHT))
                .padding(Thickness::xy(8.0, 0.0))
                .background(background)
                .automation_id(format!("ruler-row-{id}"))
                .on_pointer_entered(context.callback(move |_| Message::Hover(id, true)))
                .on_pointer_exited(context.callback(move |_| Message::Hover(id, false)))
                .content(content);
            KeyedView::new(id, view)
        });
        ScrollViewer::new()
            .horizontal_scroll_bar_visibility(ScrollBarVisibility::Disabled)
            .vertical_scroll_bar_visibility(ScrollBarVisibility::Auto)
            .height(f64::from(rows_height(model)))
            .content(StackPanel::new().keyed_children(rows))
    } else {
        Border::new().height(f64::from(ROW_HEIGHT)).content(
            TextBlock::new()
                .text(text.empty)
                .vertical_alignment(VerticalAlignment::Center)
                .horizontal_alignment(HorizontalAlignment::Center),
        )
    };
    StackPanel::new().children((header, body))
}
