//! Package details, installation options and available actions.
use super::*;

impl Shell {
    pub(in super::super) fn inspector_drawer_body(
        &self,
        context: &ViewContext<Self>,
        inspector: &InspectorView,
    ) -> Vec<View> {
        let t = self.t();
        let labels = self.snapshot.ui_language.store_drawer();
        let own = inspector.key.is_own_package();
        let message = |action: Action| context.message(Message::PowerStore(action));
        let mut summary_lines: Vec<View> = Vec::new();
        if let DetailsView::Ready(details) = &inspector.details {
            let publisher = if details.publisher.is_empty() {
                &details.publisher_url
            } else {
                &details.publisher
            };
            if !publisher.is_empty() {
                summary_lines.push(detail_field(
                    t.power_store_publisher,
                    publisher,
                    &details.publisher_url,
                ));
            }
        }

        if inspector.store_unverified {
            summary_lines.push(settings_ui::caption(t.power_store_verification_retry));
        }
        // Compact status pills at the top of the summary card when relevant
        let mut status_pills: Vec<View> = Vec::new();
        if inspector.ignored && !inspector.store_managed {
            status_pills.push(status_pill(
                Some(GLYPH_CLOSE),
                t.power_store_badge_ignored,
                PillTone::Muted,
            ));
        }
        if let Some(version) = &inspector.skipped_version
            && !inspector.store_managed
        {
            status_pills.push(status_pill(
                Some(GLYPH_SKIP),
                &format!("{} ({version})", t.power_store_badge_skipped),
                PillTone::Warning,
            ));
        }
        if !inspector.options.is_empty() && !inspector.store_managed {
            status_pills.push(status_pill(
                Some(GLYPH_SETTINGS),
                t.power_store_configured,
                PillTone::Neutral,
            ));
        }
        if !status_pills.is_empty() {
            summary_lines.push(
                StackPanel::new()
                    .orientation(Orientation::Horizontal)
                    .spacing(6.0)
                    .keyed_children(
                        status_pills
                            .into_iter()
                            .enumerate()
                            .map(|(index, pill)| KeyedView::new(index, pill)),
                    ),
            );
        }

        let mut facts = Vec::new();
        if inspector.installed {
            facts.push(fact_row(
                labels.installed_version,
                version_text(&inspector.version, false),
            ));
        }
        if !inspector.installed || !inspector.available.is_empty() {
            let label = if inspector.installed {
                labels.offered_version
            } else {
                t.power_store_version
            };
            let available = match &inspector.details {
                DetailsView::Ready(details)
                    if !inspector.installed && inspector.available.is_empty() =>
                {
                    details.version.as_str()
                }
                _ => inspector.available.as_str(),
            };
            facts.push(fact_row(
                label,
                version_text(available, inspector.actionable_update),
            ));
        }

        let source = if inspector.store_managed {
            t.power_store_source_store
        } else {
            source_caption(&inspector.key.source)
        };
        facts.push(fact_row(
            t.power_store_source,
            Grid::new()
                .columns([GridLength::Auto, GridLength::STAR])
                .column_spacing(6.0)
                .children((
                    if inspector.store_managed {
                        sized_icon(GLYPH_STORE, 16.0)
                    } else {
                        manager_icon(inspector.key.manager, 16.0)
                    },
                    TextBlock::new()
                        .grid_column(1)
                        .text(source)
                        .font_size(13.0)
                        .text_wrapping(TextWrapping::Wrap)
                        .vertical_alignment(VerticalAlignment::Center),
                )),
        ));
        if !inspector.scope.is_empty() {
            facts.push(fact_row(
                t.power_store_scope,
                TextBlock::new()
                    .text(t.power_store_scope_label(&inspector.scope))
                    .font_size(13.0)
                    .into(),
            ));
        }
        if !inspector.install_date.is_empty() {
            facts.push(fact_row(
                t.power_store_install_date,
                TextBlock::new()
                    .text(inspector.install_date.as_str())
                    .font_size(13.0)
                    .into(),
            ));
        }
        if !inspector.updated_at.is_empty() {
            facts.push(fact_row(
                t.power_store_updated_date,
                TextBlock::new()
                    .text(inspector.updated_at.as_str())
                    .font_size(13.0)
                    .into(),
            ));
        }
        summary_lines.push(settings_ui::stack(facts, 8.0));

        // Inset package ID bar with copy action
        let id_bar = Border::new()
            .background(ThemeBrush::SolidBackground)
            .border_brush(ThemeBrush::CardStroke)
            .border_thickness(Thickness::uniform(1.0))
            .corner_radius(CornerRadius::uniform(6.0))
            .padding(Thickness::new(10.0, 5.0, 6.0, 5.0))
            .content(
                Grid::new()
                    .columns([GridLength::STAR, GridLength::Auto])
                    .column_spacing(8.0)
                    .children((
                        TextBlock::new()
                            .grid_column(0)
                            .text(inspector.key.id.as_str())
                            .font_size(12.0)
                            .opacity(0.84)
                            .is_text_selection_enabled(true)
                            .text_trimming(TextTrimming::CharacterEllipsis)
                            .vertical_alignment(VerticalAlignment::Center),
                        Button::new()
                            .grid_column(1)
                            .style(ButtonStyle::Subtle)
                            .on_click(message(Action::CopyId(inspector.key.id.clone())))
                            .content(icon_label(GLYPH_COPY, t.power_store_manager_copy_hint))
                            .tooltip(t.power_store_copy_id),
                    )),
            );
        summary_lines.push(id_bar);

        let draft = self
            .power_store_options_draft
            .as_ref()
            .unwrap_or(&inspector.options);
        let options = OptionsState::compare(&inspector.options, draft);
        let mut primary_actions = Vec::new();
        let mut secondary_actions = Vec::new();
        if let Some(operation) = inspector.operation {
            let status = match operation {
                RowOperation::Running {
                    kind,
                    progress,
                    cancelling,
                    ..
                } => power_store_row_label(t, kind, progress, cancelling),
                RowOperation::Pending { kind, .. } => format!(
                    "{} · {}",
                    power_store_operation_name(t, kind),
                    t.power_store_stage_queued
                ),
            };
            let activity = self.snapshot.ui_language.store_drawer().activity;
            primary_actions.push(
                Button::new()
                    .horizontal_alignment(HorizontalAlignment::Stretch)
                    .automation_name(format!("{activity} · {status}"))
                    .on_click(message(Action::ShowHistory))
                    .content(icon_label(GLYPH_HISTORY, &status))
                    .tooltip(activity),
            );
        } else if !own {
            if let Some(button) = self.inspector_install_button(context, inspector, options) {
                primary_actions.push(button);
            } else if inspector.store_managed && inspector.installed {
                primary_actions.push(
                    Button::new()
                        .horizontal_alignment(HorizontalAlignment::Stretch)
                        .on_click(message(Action::OpenStoreUpdates))
                        .content(icon_label(GLYPH_UPDATE, t.power_store_update_in_store)),
                );
            }
            if inspector.removable {
                primary_actions.push(
                    Button::new()
                        .horizontal_alignment(HorizontalAlignment::Stretch)
                        .on_click(message(Action::Queue(
                            OperationKind::Uninstall,
                            inspector.key.clone(),
                            inspector.name.clone(),
                        )))
                        .content(icon_label(
                            GLYPH_DELETE,
                            &format!("{}…", t.power_store_uninstall),
                        )),
                );
            }
        }
        if inspector.removable {
            if inspector.actionable_update && !inspector.available.is_empty() {
                secondary_actions.push(
                    Button::new()
                        .style(ButtonStyle::Subtle)
                        .horizontal_alignment(HorizontalAlignment::Stretch)
                        .on_click(message(Action::SkipVersion(
                            inspector.key.clone(),
                            inspector.available.clone(),
                        )))
                        .content(icon_label(GLYPH_SKIP, t.power_store_skip_version)),
                );
            }
            if inspector.ignored {
                secondary_actions.push(
                    Button::new()
                        .style(ButtonStyle::Subtle)
                        .horizontal_alignment(HorizontalAlignment::Stretch)
                        .on_click(message(Action::Unignore(inspector.key.clone())))
                        .content(icon_label(GLYPH_CHECK, t.power_store_unignore)),
                );
            } else {
                secondary_actions.push(
                    Button::new()
                        .style(ButtonStyle::Subtle)
                        .horizontal_alignment(HorizontalAlignment::Stretch)
                        .on_click(message(Action::Ignore(inspector.key.clone())))
                        .content(icon_label(GLYPH_CLOSE, t.power_store_ignore)),
                );
            }
        }
        if !primary_actions.is_empty() {
            summary_lines.push(hairline());
            if options != OptionsState::Saved {
                summary_lines.extend(primary_actions);
            } else {
                summary_lines.push(equal_button_row(primary_actions));
            }
        }
        if !secondary_actions.is_empty() {
            summary_lines.push(equal_button_row(secondary_actions));
        }
        if options == OptionsState::Invalid {
            summary_lines.push(inset_notice(GLYPH_ERROR, t.power_store_options_rejected));
        } else if let Some(notice @ Notice::OperationUnavailable) =
            &self.snapshot.power_store.notice
        {
            summary_lines.push(inset_notice(GLYPH_ERROR, &power_store_notice(t, notice)));
        }

        let mut rows = vec![settings_ui::surface(settings_ui::stack(
            summary_lines,
            10.0,
        ))];

        // Manifest details card
        let detail_card: View = match &inspector.details {
            DetailsView::Hidden | DetailsView::Loading(_) => settings_ui::surface(
                StackPanel::new()
                    .orientation(Orientation::Horizontal)
                    .spacing(10.0)
                    .vertical_alignment(VerticalAlignment::Center)
                    .children((
                        ProgressRing::new()
                            .width(16.0)
                            .height(16.0)
                            .is_active(true)
                            .is_indeterminate(true),
                        TextBlock::new()
                            .text(t.power_store_details_loading)
                            .font_size(12.5)
                            .opacity(0.76),
                    )),
            ),
            DetailsView::Failed(_, error) => Border::new()
                .background(ThemeBrush::SystemCriticalBackground)
                .border_brush(ThemeBrush::SystemCritical)
                .border_thickness(Thickness::uniform(1.0))
                .corner_radius(CornerRadius::uniform(8.0))
                .padding(Thickness::xy(14.0, 12.0))
                .content(settings_ui::stack(
                    vec![
                        StackPanel::new()
                            .orientation(Orientation::Horizontal)
                            .spacing(8.0)
                            .vertical_alignment(VerticalAlignment::Center)
                            .children((
                                sized_icon(GLYPH_ERROR, 14.0),
                                TextBlock::new()
                                    .text(t.power_store_details_failed)
                                    .font_size(13.0)
                                    .font_weight(FontWeight::SEMI_BOLD)
                                    .foreground(ThemeBrush::SystemCritical),
                            )),
                        settings_ui::caption(error),
                    ],
                    6.0,
                )),
            DetailsView::Ready(details) => {
                settings_ui::surface(settings_ui::stack(details_parts(t, details), 10.0))
            }
        };
        rows.push(drawer_section(
            GLYPH_INFO,
            t.power_store_details,
            None,
            false,
        ));
        rows.push(detail_card);

        if !own
            && !inspector.store_managed
            && !inspector.store_unverified
            && inspector.key.manager.supports_install_options()
        {
            rows.push(
                Expander::new()
                    .automation_name(t.power_store_options_title)
                    .horizontal_alignment(HorizontalAlignment::Stretch)
                    .slots([
                        SlotView::new(
                            ExpanderSlot::Header,
                            icon_label(GLYPH_SETTINGS, t.power_store_options_title),
                        ),
                        SlotView::new(
                            ExpanderSlot::Content,
                            self.inspector_options_card(context, inspector, draft, options),
                        ),
                    ]),
            );
        }
        rows
    }

    fn inspector_install_button(
        &self,
        context: &ViewContext<Self>,
        inspector: &InspectorView,
        options: OptionsState,
    ) -> Option<View> {
        if inspector.key.is_own_package()
            || inspector.store_managed
            || inspector.operation.is_some()
        {
            return None;
        }
        let labels = self.snapshot.ui_language.store_drawer();
        let (kind, save_label) = if inspector.installed && inspector.actionable_update {
            (OperationKind::Update, labels.save_update)
        } else if !inspector.installed && inspector.installable {
            (OperationKind::Install, labels.save_install)
        } else {
            return None;
        };
        let (action, label) = if options != OptionsState::Saved {
            (Message::SaveAndQueuePowerStoreOptions(kind), save_label)
        } else {
            (
                Message::PowerStore(Action::Queue(
                    kind,
                    inspector.key.clone(),
                    inspector.name.clone(),
                )),
                power_store_operation_name(self.t(), kind),
            )
        };
        Some(
            Button::new()
                .style(ButtonStyle::Accent)
                .is_enabled(options != OptionsState::Invalid)
                .horizontal_alignment(HorizontalAlignment::Stretch)
                .on_click(context.message(action))
                .content(icon_label(operation_glyph(kind), label)),
        )
    }

    fn inspector_options_card(
        &self,
        context: &ViewContext<Self>,
        inspector: &InspectorView,
        draft: &InstallOptions,
        options: OptionsState,
    ) -> View {
        let t = self.t();
        let text =
            |field: OptionsField, label: &str, value: &Option<String>, placeholder: &str| -> View {
                let current = value.clone().unwrap_or_default();
                TextBox::new()
                    .automation_name(label)
                    .text(current.clone())
                    .placeholder_text(placeholder)
                    .on_text_changed(context.callback(move |text: String| {
                        if current == text {
                            Message::Noop
                        } else {
                            Message::EditPowerStoreOptions(field, text)
                        }
                    }))
                    .into()
            };
        let manager = inspector.key.manager;
        let field_label = |label: &'static str| -> View {
            TextBlock::new()
                .text(label)
                .font_size(12.5)
                .font_weight(FontWeight::SEMI_BOLD)
                .opacity(0.86)
                .into()
        };

        // Only the fields this manager's adapter honors: the others would be ignored.
        let mut rows: Vec<View> = vec![
            TextBlock::new()
                .text(t.power_store_options_lead)
                .font_size(12.0)
                .opacity(0.70)
                .text_wrapping(TextWrapping::Wrap)
                .into(),
            hairline(),
        ];

        if manager.supports_default_scope() {
            let scope_choices = [
                (None, t.power_store_default),
                (Some(INSTALL_SCOPES[0]), t.power_store_scope_user),
                (Some(INSTALL_SCOPES[1]), t.power_store_scope_machine),
            ];
            rows.push(settings_ui::stack(
                vec![
                    field_label(t.power_store_scope),
                    segmented_picker(&scope_choices, draft.scope.as_deref(), false, |value| {
                        context.message(Message::EditPowerStoreOptions(
                            OptionsField::Scope,
                            value.unwrap_or_default().into(),
                        ))
                    }),
                ],
                6.0,
            ));
        }
        if manager.supports_default_architecture() {
            let mut arch_choices: Vec<(Option<&'static str>, &'static str)> =
                vec![(None, t.power_store_default)];
            arch_choices.extend(ARCHITECTURES.iter().map(|&value| (Some(value), value)));
            rows.push(settings_ui::stack(
                vec![
                    field_label(t.power_store_architecture),
                    segmented_picker(
                        &arch_choices,
                        draft.architecture.as_deref(),
                        true,
                        |value| {
                            context.message(Message::EditPowerStoreOptions(
                                OptionsField::Architecture,
                                value.unwrap_or_default().into(),
                            ))
                        },
                    ),
                ],
                6.0,
            ));
        }
        if manager.supports_version() {
            rows.push(settings_ui::stack(
                vec![
                    field_label(t.power_store_install_version),
                    text(
                        OptionsField::Version,
                        t.power_store_install_version,
                        &draft.version,
                        t.power_store_default,
                    ),
                ],
                6.0,
            ));
        }
        if manager.supports_extra_args() {
            rows.push(settings_ui::stack(
                vec![
                    field_label(t.power_store_extra_args),
                    text(
                        OptionsField::ExtraArgs,
                        t.power_store_extra_args,
                        &draft.extra_args,
                        "",
                    ),
                ],
                6.0,
            ));
        }

        rows.push(hairline());
        if options == OptionsState::Invalid {
            rows.push(inset_notice(
                GLYPH_ERROR,
                self.snapshot.ui_language.store_drawer().invalid_options,
            ));
        }
        if options == OptionsState::Edited
            && matches!(
                self.snapshot.power_store.notice,
                Some(Notice::OptionsRejected)
            )
        {
            rows.push(inset_notice(GLYPH_ERROR, t.power_store_options_rejected));
        }
        if options != OptionsState::Saved
            && let Some(action) = self.inspector_install_button(context, inspector, options)
        {
            rows.push(action);
        }
        rows.push(
            Button::new()
                .is_enabled(options == OptionsState::Edited)
                .horizontal_alignment(HorizontalAlignment::Stretch)
                .on_click(context.message(Message::SavePowerStoreOptions))
                .content(icon_label(GLYPH_SAVE, t.power_store_save)),
        );
        settings_ui::stack(rows, 11.0)
    }
}
