//! A virtualized installed row and its overflow actions.
use super::*;

impl Shell {
    pub(super) fn power_store_table_row(
        context: &RowScope,
        package: &PackageRow,
        is_last: bool,
    ) -> View {
        let t = context.t;
        let own = package.key.is_own_package();

        // Column 1: Framed 32px logo + single-line App Name with crisp pill tags + subtle metadata.
        // Keep the name TextBlock out of a horizontal StackPanel so CharacterEllipsis measures
        // against finite column width rather than clipping mid-glyph.
        let mut badge_items: Vec<View> = Vec::new();
        if package.ignored {
            badge_items.push(row_pill_badge(
                t.power_store_badge_ignored,
                BadgeTone::Muted,
            ));
        } else if package.skipped {
            badge_items.push(row_pill_badge(
                t.power_store_badge_skipped,
                BadgeTone::Warning,
            ));
        }
        if package.ambiguous || package.store_unverified {
            badge_items.push(row_pill_badge(
                t.power_store_verification_required,
                BadgeTone::Muted,
            ));
        } else if package.unchecked && !package.store_managed && !own {
            badge_items.push(row_pill_badge(t.power_store_unchecked, BadgeTone::Muted));
        }
        if package.configured {
            badge_items.push(row_pill_badge(t.power_store_configured, BadgeTone::Subtle));
        }
        let name_block = TextBlock::new()
            .text(package.name.as_str())
            .font_size(13.5)
            .font_weight(FontWeight::SEMI_BOLD)
            .text_trimming(TextTrimming::CharacterEllipsis)
            .max_lines(1)
            .vertical_alignment(VerticalAlignment::Center);
        let title_line: View = if !context.layout.badges || badge_items.is_empty() {
            name_block.into()
        } else {
            Grid::new()
                .columns([GridLength::STAR, GridLength::Auto])
                .column_spacing(6.0)
                .children((
                    name_block.grid_column(0),
                    StackPanel::new()
                        .grid_column(1)
                        .orientation(Orientation::Horizontal)
                        .spacing(5.0)
                        .vertical_alignment(VerticalAlignment::Center)
                        .keyed_children(
                            badge_items
                                .into_iter()
                                .enumerate()
                                .map(|(index, view)| KeyedView::new(index, view)),
                        ),
                ))
        };

        let mut metadata = Vec::new();
        if !context.layout.source {
            metadata.push(if package.store_managed {
                t.power_store_source_store
            } else {
                &package.key.source
            });
        }
        if !context.layout.version {
            metadata.push(&package.version);
            if package.actionable_update {
                metadata.push(&package.available);
            }
        }
        if !context.layout.badges {
            if package.ignored {
                metadata.push(t.power_store_badge_ignored);
            } else if package.skipped {
                metadata.push(t.power_store_badge_skipped);
            } else if package.ambiguous || package.store_unverified {
                metadata.push(t.power_store_verification_required);
            } else if package.unchecked && !package.store_managed && !own {
                metadata.push(t.power_store_unchecked);
            }
            if package.configured {
                metadata.push(t.power_store_configured);
            }
        }
        if context.show_ids {
            metadata.push(&package.key.id);
        }
        if context.show_dates {
            let date = if context.sort_by == SortKey::UpdatedDate {
                &package.updated_at
            } else {
                &package.install_date
            };
            if !date.is_empty() {
                metadata.push(date);
            }
        }
        let mut lines = vec![title_line];
        if !metadata.is_empty() {
            lines.push(
                TextBlock::new()
                    .text(metadata.join("  ·  "))
                    .font_size(11.5)
                    .opacity(0.72)
                    .text_trimming(TextTrimming::CharacterEllipsis)
                    .max_lines(1)
                    .into(),
            );
        }
        let name_text = settings_ui::stack(lines, if context.compact { 0.0 } else { 2.0 });
        let open_details = Button::new()
            .automation_name(format!("{} · {}", t.power_store_show_details, package.name))
            .is_enabled(context.interactive)
            .grid_column(1)
            .style(ButtonStyle::Subtle)
            .horizontal_alignment(HorizontalAlignment::Stretch)
            .horizontal_content_alignment(HorizontalAlignment::Left)
            .on_click(context.message(Message::PowerStore(Action::OpenInspector(
                package.key.clone(),
            ))))
            .content(name_text)
            .tooltip(format!(
                "{} · {} · {} · {}",
                t.power_store_show_details, package.name, package.key.source, package.key.id
            ));
        let app_cell = Grid::new()
            .grid_column(1)
            .columns([GridLength::Auto, GridLength::STAR])
            .column_spacing(8.0)
            .vertical_alignment(VerticalAlignment::Center)
            .children((
                StackPanel::new()
                    .grid_column(0)
                    .vertical_alignment(VerticalAlignment::Center)
                    .children((package_logo_tile(
                        &package.name,
                        package.icon.as_ref(),
                        LOGO_TILE_SIZE,
                    ),)),
                open_details,
            ));

        // Column 2: Version (stacked current -> available with AccentText when actionable)
        fn dash(value: &str) -> &str {
            if value.is_empty() { "—" } else { value }
        }
        let version_cell: View = if package.installed && !package.available.is_empty() {
            let available_text = TextBlock::new()
                .text(format!("→ {}", package.available))
                .font_size(12.5)
                .font_weight(if package.actionable_update {
                    FontWeight::SEMI_BOLD
                } else {
                    FontWeight::NORMAL
                })
                .text_trimming(TextTrimming::CharacterEllipsis)
                .max_lines(1);
            let available_view: View = if package.actionable_update {
                available_text.foreground(ThemeBrush::AccentText).into()
            } else {
                available_text.opacity(0.75).into()
            };
            StackPanel::new()
                .grid_column(2)
                .spacing(1.0)
                .vertical_alignment(VerticalAlignment::Center)
                .children((
                    TextBlock::new()
                        .text(dash(&package.version))
                        .font_size(11.5)
                        .opacity(0.58)
                        .text_trimming(TextTrimming::CharacterEllipsis)
                        .max_lines(1),
                    available_view,
                ))
        } else {
            let shown = if package.installed {
                dash(&package.version)
            } else {
                dash(&package.available)
            };
            TextBlock::new()
                .grid_column(2)
                .text(shown)
                .font_size(12.5)
                .opacity(0.82)
                .vertical_alignment(VerticalAlignment::Center)
                .text_trimming(TextTrimming::CharacterEllipsis)
                .max_lines(1)
                .into()
        };

        // Column 3: Source (+ subtle scope)
        let scope_caption =
            (!package.scope.is_empty()).then(|| t.power_store_scope_label(&package.scope));
        let source_name = if package.store_managed {
            t.power_store_source_store
        } else {
            source_caption(&package.key.source)
        };
        let source_text: View = match scope_caption {
            Some(scope_label) => StackPanel::new()
                .spacing(1.0)
                .vertical_alignment(VerticalAlignment::Center)
                .children((
                    TextBlock::new()
                        .text(source_name)
                        .font_size(12.5)
                        .text_trimming(TextTrimming::CharacterEllipsis)
                        .max_lines(1),
                    TextBlock::new()
                        .text(scope_label)
                        .font_size(10.5)
                        .opacity(0.58)
                        .text_trimming(TextTrimming::CharacterEllipsis)
                        .max_lines(1),
                )),
            None => TextBlock::new()
                .text(source_name)
                .font_size(12.5)
                .vertical_alignment(VerticalAlignment::Center)
                .text_trimming(TextTrimming::CharacterEllipsis)
                .max_lines(1)
                .into(),
        };
        let source_icon: View = if package.store_managed {
            sized_icon(GLYPH_STORE, SOURCE_ICON_SIZE - 2.0)
        } else {
            manager_icon(package.key.manager, SOURCE_ICON_SIZE)
        };
        let source_cell: View = Grid::new()
            .grid_column(3)
            .columns([GridLength::Auto, GridLength::STAR])
            .column_spacing(8.0)
            .vertical_alignment(VerticalAlignment::Center)
            .children((
                StackPanel::new()
                    .grid_column(0)
                    .vertical_alignment(VerticalAlignment::Center)
                    .children((source_icon,)),
                StackPanel::new()
                    .grid_column(1)
                    .vertical_alignment(VerticalAlignment::Center)
                    .children((source_text,)),
            ));

        // Column 4: Primary CTA + Overflow Menu (`⋯`)
        let row_operation = package.operation;
        let primary_btn: Option<View> = match row_action(package) {
            Some(RowAction::Operation(operation)) => Some({
                // The queue state lives on the package's own row: inline ring + stage/percent
                // while running, clock + "waiting" while queued.
                match operation {
                    RowOperation::Running {
                        kind,
                        progress,
                        cancelling,
                        ..
                    } => {
                        let label = power_store_row_label(t, kind, progress, cancelling);
                        let ring = match progress.and_then(|p| p.percent) {
                            Some(percent) if !cancelling => ProgressRing::new()
                                .width(12.0)
                                .height(12.0)
                                .is_active(true)
                                .is_indeterminate(false)
                                .minimum(0.0)
                                .maximum(100.0)
                                .value(f64::from(percent)),
                            _ => ProgressRing::new()
                                .width(12.0)
                                .height(12.0)
                                .is_active(true)
                                .is_indeterminate(true),
                        };
                        Button::new().is_enabled(false).content(
                            StackPanel::new()
                                .orientation(Orientation::Horizontal)
                                .spacing(6.0)
                                .vertical_alignment(VerticalAlignment::Center)
                                .children((
                                    ring,
                                    TextBlock::new()
                                        .text(label)
                                        .font_size(12.5)
                                        .vertical_alignment(VerticalAlignment::Center),
                                )),
                        )
                    }
                    RowOperation::Pending { .. } => Button::new().is_enabled(false).content(
                        StackPanel::new()
                            .orientation(Orientation::Horizontal)
                            .spacing(6.0)
                            .vertical_alignment(VerticalAlignment::Center)
                            .children((
                                sized_icon(GLYPH_CLOCK, 12.0),
                                TextBlock::new()
                                    .text(t.power_store_waiting)
                                    .font_size(12.5)
                                    .vertical_alignment(VerticalAlignment::Center),
                            )),
                    ),
                }
            }),
            Some(RowAction::Update) => Some(
                Button::new()
                    .is_enabled(context.interactive)
                    .style(ButtonStyle::Accent)
                    .on_click(context.message(Message::PowerStore(Action::Queue(
                        OperationKind::Update,
                        package.key.clone(),
                        package.name.clone(),
                    ))))
                    .content(t.power_store_update),
            ),
            Some(RowAction::Store) => Some(
                Button::new()
                    .is_enabled(context.interactive)
                    .on_click(context.message(Message::PowerStore(Action::OpenStoreUpdates)))
                    .content(t.power_store_update_in_store),
            ),
            None => None,
        };

        // While an operation is queued or running the overflow menu gives way to a cancel
        // (running) or remove-from-queue (waiting) button for this row.
        let more_btn: View = match row_operation {
            Some(RowOperation::Running { cancelling, id, .. }) => Button::new()
                .width(icon_button_width(12.0, 32.0))
                .height(32.0)
                .style(ButtonStyle::Subtle)
                .is_enabled(context.interactive && !cancelling)
                .automation_name(format!(
                    "{} · {}",
                    t.power_store_cancel_running, package.name
                ))
                .on_click(context.message(Message::PowerStore(Action::CancelRunning(id))))
                .content(sized_icon(GLYPH_CANCEL, 12.0))
                .tooltip(t.power_store_cancel_running),
            Some(RowOperation::Pending { id, .. }) => Button::new()
                .automation_name(format!(
                    "{} · {}",
                    t.power_store_remove_pending, package.name
                ))
                .is_enabled(context.interactive)
                .width(icon_button_width(12.0, 32.0))
                .height(32.0)
                .style(ButtonStyle::Subtle)
                .on_click(context.message(Message::PowerStore(Action::RemovePending(id))))
                .content(sized_icon(GLYPH_CANCEL, 12.0))
                .tooltip(t.power_store_remove_pending),
            None => Self::row_overflow_menu(context, package),
        };

        let actions_cell = StackPanel::new()
            .grid_column(4)
            .orientation(Orientation::Horizontal)
            .spacing(6.0)
            .horizontal_alignment(HorizontalAlignment::Right)
            .vertical_alignment(VerticalAlignment::Center)
            .keyed_children(
                primary_btn
                    .into_iter()
                    .map(|button| KeyedView::new("primary", button))
                    .chain([KeyedView::new("more", more_btn)]),
            );

        let check_key = package.key.clone();
        let radius = if is_last {
            CornerRadius::new(0.0, 0.0, 8.0, 8.0)
        } else {
            CornerRadius::uniform(0.0)
        };

        let row_grid = Grid::new()
            .columns(context.layout.columns())
            .column_spacing(12.0)
            .children((
                selection_box(
                    &package.name,
                    package.selected,
                    context.interactive && !package.ambiguous,
                    context.callback(move |selected| {
                        Message::PowerStore(Action::SetSelected(check_key.clone(), selected))
                    }),
                    None,
                ),
                app_cell,
                if context.layout.version {
                    version_cell
                } else {
                    StackPanel::new().grid_column(2).into()
                },
                if context.layout.source {
                    source_cell
                } else {
                    StackPanel::new().grid_column(3).into()
                },
                actions_cell,
            ));

        let mut layers: Vec<KeyedView> = vec![KeyedView::new(
            "row-content",
            Border::new()
                .padding(Thickness::xy(14.0, if context.compact { 2.0 } else { 8.0 }))
                .content(row_grid),
        )];
        if package.selected {
            layers.push(KeyedView::new(
                "selected-bar",
                Border::new()
                    .width(3.0)
                    .height(28.0)
                    .corner_radius(CornerRadius::uniform(2.0))
                    .background(ThemeBrush::Accent)
                    .horizontal_alignment(HorizontalAlignment::Left)
                    .vertical_alignment(VerticalAlignment::Center)
                    .margin(Thickness::new(3.0, 0.0, 0.0, 0.0)),
            ));
        }
        if let Some(RowOperation::Running {
            progress,
            cancelling,
            ..
        }) = row_operation
        {
            let bar = match progress.and_then(|p| p.percent) {
                Some(percent) if !cancelling => ProgressBar::new()
                    .height(2.0)
                    .minimum(0.0)
                    .maximum(100.0)
                    .value(f64::from(percent))
                    .is_indeterminate(false),
                _ => ProgressBar::new().height(2.0).is_indeterminate(true),
            };
            layers.push(KeyedView::new(
                "row-progress",
                bar.vertical_alignment(VerticalAlignment::Bottom),
            ));
        }

        Border::new()
            .background(ThemeBrush::CardBackground)
            .border_brush(ThemeBrush::CardStroke)
            .border_thickness(Thickness::new(1.0, 0.0, 1.0, 1.0))
            .corner_radius(radius)
            .content(Grid::new().keyed_children(layers))
    }

    fn row_overflow_menu(context: &RowScope, package: &PackageRow) -> View {
        let t = context.t;
        let inspect_label = t.power_store_show_details.to_string();
        let skip_label = format!("{} ({})", t.power_store_skip_version, package.available);
        let ignore_label = if package.ignored {
            t.power_store_unignore.to_string()
        } else {
            t.power_store_ignore.to_string()
        };
        let uninstall_label = format!("{}…", t.power_store_uninstall);
        let copy_label = t.power_store_copy_id.to_string();

        let mut items = vec![MenuItem::item("inspect", inspect_label.clone())];
        if package.removable {
            if package.actionable_update && !package.available.is_empty() {
                items.push(MenuItem::item("skip", skip_label.clone()));
            }
            items.push(MenuItem::item("ignore", ignore_label.clone()));
            items.push(MenuItem::separator("sep-uninstall"));
            items.push(MenuItem::item("uninstall", uninstall_label.clone()));
        }
        items.push(MenuItem::separator("sep-copy"));
        items.push(MenuItem::item("copy", copy_label.clone()));

        let key = package.key.clone();
        let name = package.name.clone();
        let available = package.available.clone();
        let was_ignored = package.ignored;

        Button::new()
            .is_enabled(context.interactive)
            .width(icon_button_width(14.0, 32.0))
            .height(32.0)
            .style(ButtonStyle::Subtle)
            .automation_name(format!("{} · {}", t.power_store_more_actions, package.name))
            .content(sized_icon(GLYPH_MORE, 14.0))
            .menu(Menu::new(
                items,
                context.callback(move |picked: String| {
                    let action = if picked == inspect_label {
                        Action::OpenInspector(key.clone())
                    } else if picked == skip_label {
                        Action::SkipVersion(key.clone(), available.clone())
                    } else if picked == ignore_label {
                        if was_ignored {
                            Action::Unignore(key.clone())
                        } else {
                            Action::Ignore(key.clone())
                        }
                    } else if picked == uninstall_label {
                        Action::Queue(OperationKind::Uninstall, key.clone(), name.clone())
                    } else {
                        Action::CopyId(key.id.clone())
                    };
                    Message::PowerStore(action)
                }),
            ))
    }
}
