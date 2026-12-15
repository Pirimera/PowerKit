//! Responsive list filters and visible-selection actions.
use super::*;

impl Shell {
    pub(super) fn power_store_toolbar(&self, context: &ViewContext<Self>) -> View {
        let store = &self.snapshot.power_store;
        let t = self.t();
        let loading = matches!(store.status, Status::Loading) || store.refreshing;

        // Scope filter ComboBox
        let scope_labels = [
            t.power_store_scope_all.to_string(),
            t.power_store_scope_user.to_string(),
            t.power_store_scope_machine.to_string(),
        ];
        let current_scope = store.query.scope;
        let scope_combo = ComboBox::new()
            .is_enabled(self.installed_interactive())
            .width(FILTER_SCOPE_WIDTH)
            .min_width(FILTER_SCOPE_WIDTH)
            .items_source(scope_labels)
            .selected_index(current_scope.index())
            .on_selection_changed(context.callback(move |index: Option<usize>| {
                let next = index.and_then(ScopeFilter::from_index).unwrap_or_default();
                if next != current_scope {
                    Message::PowerStore(Action::SetScopeFilter(next))
                } else {
                    Message::Noop
                }
            }));

        // Every sort key in both directions; the arrow shows the direction.
        let sort_labels: Vec<String> = SortKey::ALL
            .iter()
            .flat_map(|key| {
                let label = power_store_sort_label(t, *key);
                [format!("{label} ↑"), format!("{label} ↓")]
            })
            .collect();
        let current_choice = sort_choice_index(store.query.sort_by, store.query.sort_ascending);
        let sort_combo = ComboBox::new()
            .is_enabled(self.installed_interactive())
            .width(FILTER_SORT_WIDTH)
            .min_width(FILTER_SORT_WIDTH)
            .items_source(sort_labels)
            .selected_index(current_choice)
            .on_selection_changed(context.callback(move |index: Option<usize>| {
                match index
                    .filter(|index| *index != current_choice)
                    .and_then(sort_choice_from_index)
                {
                    Some((key, ascending)) => Message::PowerStore(Action::SetSort(key, ascending)),
                    None => Message::Noop,
                }
            }));

        // Generous local filter input with leading search glyph and optional clear button
        let has_filter_text = !store.query.filter_text.is_empty();
        let clear_btn: View = if has_filter_text {
            Button::new()
                .is_enabled(self.installed_interactive())
                .grid_column(2)
                .width(icon_button_width(11.0, 32.0))
                .height(32.0)
                .style(ButtonStyle::Subtle)
                .on_click(
                    context.message(Message::PowerStore(Action::SetFilterText(String::new()))),
                )
                .content(sized_icon(GLYPH_IGNORE, 11.0))
                .tooltip(t.power_store_clear_filter)
        } else {
            StackPanel::new().grid_column(2).into()
        };
        let search_box = Grid::new()
            .grid_column(0)
            .columns([GridLength::Auto, GridLength::STAR, GridLength::Auto])
            .column_spacing(6.0)
            .children((
                StackPanel::new()
                    .grid_column(0)
                    .vertical_alignment(VerticalAlignment::Center)
                    .margin(Thickness::new(4.0, 0.0, 2.0, 0.0))
                    .opacity(0.6)
                    .children((sized_icon(GLYPH_SEARCH, 13.0),)),
                TextBox::new()
                    .is_enabled(self.installed_interactive())
                    .grid_column(1)
                    .automation_name(t.power_store_filter_hint)
                    .text(store.query.filter_text.clone())
                    .placeholder_text(t.power_store_filter_hint)
                    .on_text_changed(context.callback(Message::PowerStoreFilterText)),
                clear_btn,
            ));

        let filters_row = if self.store_width >= 810.0 {
            Grid::new()
                .columns([
                    GridLength::STAR,
                    GridLength::Pixel(FILTER_SOURCE_MIN_WIDTH + 16.0),
                    GridLength::Pixel(FILTER_SCOPE_WIDTH),
                    GridLength::Pixel(FILTER_SORT_WIDTH),
                ])
                .column_spacing(8.0)
                .children((
                    search_box,
                    StackPanel::new()
                        .grid_column(1)
                        .children((self.power_store_source_filter(context),)),
                    scope_combo.grid_column(2),
                    sort_combo.grid_column(3),
                ))
        } else {
            let active =
                store.query.sources.len() + usize::from(store.query.scope != ScopeFilter::All);
            let label = if active > 0 {
                format!("{} ({active})", t.power_store_filters)
            } else {
                t.power_store_filters.to_string()
            };
            let mut options = vec![scope_combo.into(), sort_combo.into()];
            options.extend(self.power_store_source_options(context));
            let flyout = ScrollViewer::new()
                .max_height(280.0)
                .horizontal_scroll_bar_visibility(ScrollBarVisibility::Disabled)
                .content(settings_ui::stack(options, 6.0));
            Grid::new()
                .columns([GridLength::STAR, GridLength::Auto])
                .column_spacing(8.0)
                .children((
                    search_box,
                    Button::new()
                        .is_enabled(self.installed_interactive())
                        .grid_column(1)
                        .style(if active > 0 {
                            ButtonStyle::Accent
                        } else {
                            ButtonStyle::Default
                        })
                        .content(icon_label(GLYPH_FILTER, &label))
                        .flyout_with(Flyout::rich(flyout)),
                ))
        };
        let actions = self.power_store_browse_bar(context, loading);
        Border::new()
            .background(ThemeBrush::CardBackground)
            .border_brush(ThemeBrush::CardStroke)
            .border_thickness(Thickness::uniform(1.0))
            .corner_radius(CornerRadius::uniform(8.0))
            .padding(Thickness::xy(12.0, 9.0))
            .content(
                StackPanel::new().spacing(7.0).children((
                    filters_row,
                    Border::new()
                        .height(1.0)
                        .background(ThemeBrush::CardStroke)
                        .opacity(0.55),
                    Grid::new().height(34.0).children((actions,)),
                )),
            )
    }

    fn power_store_browse_bar(&self, context: &ViewContext<Self>, loading: bool) -> View {
        let store = &self.snapshot.power_store;
        let t = self.t();
        let current = store.query.status;
        let options = [
            t.power_store_status_all,
            t.power_store_status_updates,
            t.power_store_status_current,
            t.power_store_status_pinned,
            t.power_store_unchecked,
        ];
        let statuses: View = if self.store_width >= 890.0 && store.selected_count == 0 {
            let pills = StatusFilter::ALL
                .into_iter()
                .zip(options)
                .map(|(filter, label)| {
                    let active = current == filter;
                    KeyedView::new(
                        filter.index(),
                        Button::new()
                            .is_enabled(self.installed_interactive())
                            .style(if active {
                                ButtonStyle::Accent
                            } else {
                                ButtonStyle::Subtle
                            })
                            .on_click(
                                context
                                    .message(Message::PowerStore(Action::SetStatusFilter(filter))),
                            )
                            .content(TextBlock::new().text(label).font_size(12.5).font_weight(
                                if active {
                                    FontWeight::SEMI_BOLD
                                } else {
                                    FontWeight::NORMAL
                                },
                            )),
                    )
                });
            StackPanel::new()
                .orientation(Orientation::Horizontal)
                .spacing(1.0)
                .keyed_children(pills)
        } else {
            ComboBox::new()
                .is_enabled(self.installed_interactive())
                .items_source(options.map(str::to_owned))
                .selected_index(current.index())
                .horizontal_alignment(HorizontalAlignment::Stretch)
                .on_selection_changed(context.callback(move |choice: Option<usize>| {
                    match choice.and_then(StatusFilter::from_index) {
                        Some(filter) if filter != current => {
                            Message::PowerStore(Action::SetStatusFilter(filter))
                        }
                        _ => Message::Noop,
                    }
                }))
                .into()
        };
        if store.selected_count > 0 {
            return self.power_store_selection_bar(context, statuses);
        }
        let count = store.visible_updatable_count;
        let update_label = format!("{} ({count})", t.power_store_update_visible);
        let compact = self.store_width < 1020.0;
        let mut actions = vec![
            Button::new()
                .style(ButtonStyle::Accent)
                .is_enabled(self.installed_interactive() && count > 0)
                .automation_name(update_label.clone())
                .on_click(context.message(Message::PowerStore(Action::QueueVisibleUpdates)))
                .content(if self.store_width < 710.0 {
                    icon_label(GLYPH_UPDATE, &count.to_string())
                } else {
                    TextBlock::new().text(&update_label).into()
                })
                .tooltip(update_label),
            Button::new()
                .is_enabled(self.installed_interactive() && !loading)
                .automation_name(t.power_store_refresh)
                .on_click(context.message(Message::Command(Command::PowerStoreRefresh)))
                .content(adaptive_label(GLYPH_SYNC, t.power_store_refresh, compact))
                .tooltip(t.power_store_refresh),
        ];
        if !store.query.filter_text.is_empty()
            || !store.query.sources.is_empty()
            || store.query.scope != ScopeFilter::All
            || current != StatusFilter::All
        {
            actions.push(
                Button::new()
                    .is_enabled(self.installed_interactive())
                    .style(ButtonStyle::Subtle)
                    .automation_name(t.power_store_reset_filters)
                    .on_click(context.message(Message::PowerStore(Action::ResetFilters)))
                    .content(sized_icon(GLYPH_CANCEL, 12.0))
                    .tooltip(t.power_store_reset_filters),
            );
        }
        action_line(statuses, actions)
    }

    fn power_store_selection_bar(&self, context: &ViewContext<Self>, statuses: View) -> View {
        let store = &self.snapshot.power_store;
        let t = self.t();
        let compact = self.store_width < 945.0;
        let stacked = self.store_width < 730.0 && store.selected_hidden_count > 0;
        let selected = t.power_store_selection_counts(
            store.selected_count,
            store.selected_hidden_count,
            stacked,
        );
        let left = TextBlock::new()
            .text(&selected)
            .font_weight(FontWeight::SEMI_BOLD)
            .font_size(if stacked { 11.5 } else { 13.0 })
            .vertical_alignment(VerticalAlignment::Center)
            .text_trimming(TextTrimming::CharacterEllipsis)
            .max_lines(if stacked { 2 } else { 1 });
        let bulk = |label: &str, glyph: &str, count: usize, action: Action, style: ButtonStyle| {
            let suffix = if matches!(action, Action::QueueSelected(OperationKind::Uninstall)) {
                "…"
            } else {
                ""
            };
            let label = format!("{label} ({count}){suffix}");
            Button::new()
                .style(style)
                .is_enabled(self.installed_interactive() && count > 0)
                .automation_name(label.clone())
                .on_click(context.message(Message::PowerStore(action)))
                .content(if compact {
                    icon_label(glyph, &count.to_string())
                } else {
                    TextBlock::new().text(&label).into()
                })
                .tooltip(label)
        };
        let actions = vec![
            bulk(
                t.power_store_update,
                GLYPH_UPDATE,
                store.selected_updatable_count,
                Action::QueueSelected(OperationKind::Update),
                ButtonStyle::Accent,
            ),
            bulk(
                t.power_store_ignore,
                GLYPH_IGNORE,
                store.selected_ignorable_count,
                Action::IgnoreSelected,
                ButtonStyle::Default,
            ),
            bulk(
                t.power_store_uninstall,
                GLYPH_DELETE,
                store.selected_removable_count,
                Action::QueueSelected(OperationKind::Uninstall),
                ButtonStyle::Default,
            ),
            Button::new()
                .is_enabled(self.installed_interactive())
                .style(ButtonStyle::Subtle)
                .automation_name(t.power_store_clear_selection)
                .on_click(context.message(Message::PowerStore(Action::ClearSelection)))
                .content(sized_icon(GLYPH_CANCEL, 12.0))
                .tooltip(t.power_store_clear_selection),
        ];
        let summary = Grid::new()
            .columns([
                GridLength::Pixel(if self.store_width < 750.0 {
                    110.0
                } else {
                    168.0
                }),
                GridLength::STAR,
            ])
            .column_spacing(10.0)
            .children((statuses, left.grid_column(1).tooltip(selected)));
        action_line(summary, actions)
    }

    /// Multi-select source filter: a dropdown-styled button whose flyout lists one
    /// icon-labelled checkbox per available source.
    fn power_store_source_filter(&self, context: &ViewContext<Self>) -> View {
        let store = &self.snapshot.power_store;
        let t = self.t();
        let picked = &store.query.sources;
        // Keep a stable caption shape ("Sources" / "Sources (n)") so the button
        // width does not jump when a single source name is selected.
        let label = match picked.len() {
            0 => t.power_store_all_sources.to_string(),
            count => format!("{} ({count})", t.power_store_sources_picked),
        };

        let rows = self.power_store_source_options(context);
        let button_content = Grid::new()
            .columns([GridLength::Auto, GridLength::STAR, GridLength::Auto])
            .column_spacing(7.0)
            .children((
                StackPanel::new()
                    .grid_column(0)
                    .vertical_alignment(VerticalAlignment::Center)
                    .children((sized_icon(GLYPH_FILTER, 12.0),)),
                TextBlock::new()
                    .grid_column(1)
                    .text(label)
                    .vertical_alignment(VerticalAlignment::Center)
                    .text_trimming(TextTrimming::CharacterEllipsis),
                StackPanel::new()
                    .grid_column(2)
                    .vertical_alignment(VerticalAlignment::Center)
                    .opacity(0.7)
                    .children((sized_icon(GLYPH_CHEVRON_DOWN, 10.0),)),
            ));

        Button::new()
            .is_enabled(self.installed_interactive())
            .min_width(FILTER_SOURCE_MIN_WIDTH)
            .horizontal_alignment(HorizontalAlignment::Stretch)
            .horizontal_content_alignment(HorizontalAlignment::Stretch)
            .style(if picked.is_empty() {
                ButtonStyle::Default
            } else {
                ButtonStyle::Accent
            })
            .content(button_content)
            .flyout_with(
                Flyout::rich(
                    StackPanel::new()
                        .min_width(210.0)
                        .children((settings_ui::stack(rows, 2.0),)),
                )
                .placement(FlyoutPlacement::BottomEdgeAlignedLeft),
            )
    }

    fn power_store_source_options(&self, context: &ViewContext<Self>) -> Vec<View> {
        let store = &self.snapshot.power_store;
        let picked = &store.query.sources;
        let t = self.t();
        let mut rows: Vec<View> = store
            .sources
            .iter()
            .map(|source| {
                let value = source.clone();
                let caption = source_caption(source);
                let item_content = StackPanel::new()
                    .orientation(Orientation::Horizontal)
                    .spacing(8.0)
                    .vertical_alignment(VerticalAlignment::Center)
                    .children((
                        source_badge_icon(source, 16.0),
                        TextBlock::new()
                            .text(caption)
                            .vertical_alignment(VerticalAlignment::Center),
                    ));
                selection_box(
                    caption,
                    picked.contains(&source.to_ascii_lowercase()),
                    self.installed_interactive(),
                    context.callback(move |checked| {
                        Message::PowerStore(Action::SetSourceChecked(value.clone(), checked))
                    }),
                    Some(item_content),
                )
            })
            .collect();
        rows.push(
            Border::new()
                .height(1.0)
                .background(ThemeBrush::CardStroke)
                .margin(Thickness::xy(0.0, 4.0))
                .into(),
        );
        rows.push(
            Button::new()
                .style(ButtonStyle::Subtle)
                .horizontal_alignment(HorizontalAlignment::Stretch)
                .is_enabled(self.installed_interactive() && !picked.is_empty())
                .on_click(context.message(Message::PowerStore(Action::ClearSourceFilter)))
                .content(t.power_store_clear_sources),
        );

        rows
    }
}
