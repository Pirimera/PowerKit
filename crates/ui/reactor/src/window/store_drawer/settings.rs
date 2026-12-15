//! PowerStore settings and per-manager configuration.
use super::*;
use powerkit_app::controller::power_store::{ManagerSetup, ManagerSetupState};

impl Shell {
    fn manager_switch(&self, context: &ViewContext<Self>, kind: ManagerKind, on: bool) -> View {
        // No minimum width: the stock 154 px leaves a gap before the `>` button.
        settings_ui::toggle_switch(
            ToggleSwitch::new()
                .automation_name(manager_name(kind))
                .is_on(on)
                .min_width(0.0)
                .on_toggled(
                    context.callback(move |on| {
                        Message::PowerStore(Action::SetManagerEnabled(kind, on))
                    }),
                ),
        )
    }

    fn setup_label(&self, setup: ManagerSetup) -> &'static str {
        if setup.kind == OperationKind::Update {
            self.t().power_store_update
        } else {
            self.snapshot.ui_language.store_setup().install
        }
    }

    /// A manager setup may install an entire toolchain. Name it explicitly before
    /// confirmation, even on retry, instead of displaying generic package options.
    pub(in crate::window) fn manager_setup_review(
        &self,
        setup: ManagerSetup,
    ) -> (String, &'static str, Vec<View>) {
        let labels = self.snapshot.ui_language.store_setup();
        let verb = self.setup_label(setup);
        let mut lines = vec![settings_ui::caption(
            labels.description(setup.manager, setup.kind),
        )];
        if let Some(id) = setup.package_id() {
            lines.push(settings_ui::caption(&format!("WinGet · {id}")));
        }
        if setup.manager == ManagerKind::Vcpkg {
            lines.push(settings_ui::caption(r"%LOCALAPPDATA%\PowerKit\Tools\vcpkg"));
        }
        if setup.package_id().is_some() || setup.manager == ManagerKind::Chocolatey {
            lines.push(inset_notice(GLYPH_INFO, labels.admin));
        }
        let primary = if setup.manager == ManagerKind::WinGet {
            labels.open_store
        } else {
            verb
        };
        (
            format!("{verb} · {}", manager_name(setup.manager)),
            primary,
            lines,
        )
    }

    fn manager_setup_button(
        &self,
        context: &ViewContext<Self>,
        kind: ManagerKind,
        state: ManagerSetupState,
        compact: bool,
    ) -> Option<View> {
        let labels = self.snapshot.ui_language.store_setup();
        let (label, action) = match state {
            ManagerSetupState::Ready(setup) => {
                (self.setup_label(setup), Action::RequestManagerSetup(kind))
            }
            ManagerSetupState::Busy => (
                self.snapshot.ui_language.store_drawer().activity,
                Action::ShowHistory,
            ),
            ManagerSetupState::WaitingForStore => (labels.recheck, Action::RecheckManager(kind)),
            ManagerSetupState::NeedsWinGet if !compact => {
                ("WinGet", Action::OpenManagerDrawer(ManagerKind::WinGet))
            }
            ManagerSetupState::NeedsWinGet | ManagerSetupState::CustomPath => return None,
        };
        let click = context.message(Message::PowerStore(action));
        let name = format!("{label} · {}", manager_name(kind));
        if compact
            && matches!(
                state,
                ManagerSetupState::Busy | ManagerSetupState::WaitingForStore
            )
        {
            let glyph = if matches!(state, ManagerSetupState::Busy) {
                GLYPH_HISTORY
            } else {
                GLYPH_SYNC
            };
            return Some(icon_button(glyph, 13.0, 32.0, click, &name));
        }
        let mut button = Button::new().automation_name(name).on_click(click);
        if !compact {
            button = button.horizontal_alignment(HorizontalAlignment::Stretch);
            if matches!(state, ManagerSetupState::Ready(_)) {
                button = button.style(ButtonStyle::Accent);
            }
        }
        Some(button.content(label))
    }

    /// One manager's detail drawer: identity hero card with switch and detected binary,
    /// install command hint when missing, and per-manager defaults. Reached from the
    /// chevron in the settings drawer.
    pub(super) fn manager_drawer_body(
        &self,
        context: &ViewContext<Self>,
        kind: ManagerKind,
    ) -> Vec<View> {
        let store = &self.snapshot.power_store;
        let t = self.t();
        let message = |action: Action| context.message(Message::PowerStore(action));
        let settings = store
            .manager_settings
            .get(&kind)
            .cloned()
            .unwrap_or_default();
        let presence = store
            .managers
            .iter()
            .find(|manager| manager.kind == kind)
            .map_or(ManagerPresence::Missing, |manager| manager.presence);
        let available = presence == ManagerPresence::Available;
        let setup = store.manager_setups.get(&kind).copied();
        let labels = self.snapshot.ui_language.store_setup();

        let (found, version, checking) = match store.manager_probes.get(&kind) {
            None | Some(ProbeView::Checking) => {
                (t.power_store_manager_checking.to_string(), None, true)
            }
            Some(ProbeView::Done(probe)) => (
                probe
                    .path
                    .clone()
                    .unwrap_or_else(|| t.power_store_manager_not_found.to_string()),
                probe.version.clone(),
                false,
            ),
        };

        // Top hero card: framed icon, manager name + install badge under it, switch on the right,
        // plus integrated detected program path and version readout below an inner divider.
        let hero_header = Grid::new()
            .columns([GridLength::Auto, GridLength::STAR, GridLength::Auto])
            .column_spacing(12.0)
            .children((
                StackPanel::new()
                    .grid_column(0)
                    .vertical_alignment(VerticalAlignment::Center)
                    .children((manager_icon_tile(kind, MANAGER_TILE_HERO, !available),)),
                StackPanel::new()
                    .grid_column(1)
                    .spacing(4.0)
                    .vertical_alignment(VerticalAlignment::Center)
                    .children((
                        TextBlock::new()
                            .text(manager_name(kind))
                            .font_size(16.0)
                            .font_weight(FontWeight::SEMI_BOLD),
                        install_badge(t, presence),
                    )),
                StackPanel::new()
                    .grid_column(2)
                    .vertical_alignment(VerticalAlignment::Center)
                    .children((self.manager_switch(context, kind, settings.enabled),)),
            ));

        let detected_status: View = if checking {
            StackPanel::new()
                .orientation(Orientation::Horizontal)
                .spacing(6.0)
                .vertical_alignment(VerticalAlignment::Center)
                .children((
                    ProgressRing::new()
                        .width(14.0)
                        .height(14.0)
                        .is_active(true)
                        .is_indeterminate(true),
                    TextBlock::new()
                        .text(t.power_store_manager_checking)
                        .font_size(11.5)
                        .opacity(0.72),
                ))
        } else if let Some(version) = version {
            status_pill(
                None,
                &format!("{} {version}", t.power_store_manager_version),
                PillTone::Neutral,
            )
        } else {
            StackPanel::new().into()
        };

        let mut detected_controls = vec![detected_status];
        if !checking
            && !matches!(
                setup,
                Some(ManagerSetupState::Busy | ManagerSetupState::WaitingForStore)
            )
        {
            detected_controls.push(icon_button(
                GLYPH_SYNC,
                13.0,
                32.0,
                message(Action::RecheckManager(kind)),
                labels.recheck,
            ));
        }
        let detected_header = Grid::new()
            .columns([GridLength::STAR, GridLength::Auto])
            .column_spacing(8.0)
            .children((
                TextBlock::new()
                    .grid_column(0)
                    .text(t.power_store_manager_detected)
                    .text_wrapping(TextWrapping::Wrap)
                    .font_size(12.0)
                    .font_weight(FontWeight::SEMI_BOLD)
                    .opacity(0.72)
                    .vertical_alignment(VerticalAlignment::Center),
                StackPanel::new()
                    .grid_column(1)
                    .vertical_alignment(VerticalAlignment::Center)
                    .orientation(Orientation::Horizontal)
                    .spacing(4.0)
                    .keyed_children(
                        detected_controls
                            .into_iter()
                            .enumerate()
                            .map(|(i, view)| KeyedView::new(i, view)),
                    ),
            ));

        let detected_path = inset_box(
            TextBlock::new()
                .text(found)
                .font_size(12.0)
                .opacity(if available && !checking { 0.86 } else { 0.65 })
                .is_text_selection_enabled(true)
                .text_wrapping(TextWrapping::Wrap)
                .into(),
        );

        let mut rows: Vec<View> = vec![settings_ui::surface(settings_ui::stack(
            vec![
                hero_header,
                hairline(),
                settings_ui::stack(vec![detected_header, detected_path], 6.0),
            ],
            12.0,
        ))];

        if store.undetected_setups.contains(&kind) {
            rows.push(inset_notice(
                GLYPH_ERROR,
                t.power_store_manager_not_detected,
            ));
        }
        if let Some(state) = setup {
            let text = match state {
                ManagerSetupState::Ready(plan) => labels.description(plan.manager, plan.kind),
                ManagerSetupState::Busy => labels.busy,
                ManagerSetupState::WaitingForStore => labels.waiting_for_store,
                ManagerSetupState::NeedsWinGet => labels.needs_winget,
                ManagerSetupState::CustomPath => labels.custom_path,
            };
            let mut content = vec![settings_ui::caption(text)];
            content.extend(self.manager_setup_button(context, kind, state, false));
            rows.push(settings_ui::surface(settings_ui::stack(content, 10.0)));
        }

        if !available
            && !matches!(
                setup,
                Some(
                    ManagerSetupState::Busy
                        | ManagerSetupState::WaitingForStore
                        | ManagerSetupState::CustomPath
                )
            )
            && let Some(hint) = kind.install_hint()
        {
            let hint_header = Grid::new()
                .columns([GridLength::Auto, GridLength::STAR, GridLength::Auto])
                .column_spacing(8.0)
                .children((
                    accent_bar(16.0, ThemeBrush::Accent.into()).grid_column(0),
                    TextBlock::new()
                        .grid_column(1)
                        .text(t.power_store_manager_install_hint)
                        .font_size(13.0)
                        .font_weight(FontWeight::SEMI_BOLD)
                        .vertical_alignment(VerticalAlignment::Center),
                    Button::new()
                        .grid_column(2)
                        .style(ButtonStyle::Subtle)
                        .on_click(message(Action::CopyId(hint.to_string())))
                        .content(icon_label(GLYPH_COPY, t.power_store_manager_copy_hint)),
                ));
            let hint_box = inset_box(
                TextBlock::new()
                    .text(hint)
                    .font_size(12.0)
                    .opacity(0.88)
                    .is_text_selection_enabled(true)
                    .text_wrapping(TextWrapping::Wrap)
                    .into(),
            );
            rows.push(settings_ui::surface(settings_ui::stack(
                vec![hint_header, hint_box],
                8.0,
            )));
        }

        if !settings.enabled {
            rows.push(inset_notice(GLYPH_INFO, t.power_store_managers_lead));
            return rows;
        }

        let mut config_rows: Vec<View> = Vec::new();
        if kind.supports_executable() {
            let custom = settings.executable.is_some();
            let location = settings
                .executable
                .as_deref()
                .unwrap_or(t.power_store_manager_auto_path);
            let mut buttons: Vec<View> = vec![icon_button(
                GLYPH_BROWSE,
                14.0,
                32.0,
                message(Action::PickManagerExecutable(kind)),
                t.power_store_manager_browse,
            )];
            if custom {
                buttons.push(icon_button(
                    GLYPH_RESET,
                    14.0,
                    32.0,
                    message(Action::ResetManagerExecutable(kind)),
                    t.power_store_manager_reset,
                ));
            }
            let program_header = Grid::new()
                .columns([GridLength::STAR, GridLength::Auto])
                .column_spacing(8.0)
                .children((
                    TextBlock::new()
                        .grid_column(0)
                        .text(t.power_store_manager_program)
                        .font_size(13.0)
                        .font_weight(FontWeight::SEMI_BOLD)
                        .vertical_alignment(VerticalAlignment::Center),
                    StackPanel::new()
                        .grid_column(1)
                        .orientation(Orientation::Horizontal)
                        .spacing(4.0)
                        .keyed_children(
                            buttons
                                .into_iter()
                                .enumerate()
                                .map(|(index, btn)| KeyedView::new(index, btn)),
                        ),
                ));
            let path_box = inset_box(
                TextBlock::new()
                    .text(location)
                    .font_size(12.0)
                    .opacity(if custom { 0.88 } else { 0.62 })
                    .is_text_selection_enabled(true)
                    .text_wrapping(TextWrapping::Wrap)
                    .into(),
            );
            config_rows.push(grouped_item(settings_ui::stack(
                vec![program_header, path_box],
                8.0,
            )));
        }

        if kind.supports_default_scope() {
            let choices = [
                (None, t.power_store_manager_scope_auto),
                (Some(INSTALL_SCOPES[0]), t.power_store_scope_user),
                (Some(INSTALL_SCOPES[1]), t.power_store_scope_machine),
            ];
            config_rows.push(grouped_item(settings_ui::stack(
                vec![
                    TextBlock::new()
                        .text(t.power_store_manager_scope)
                        .font_size(13.0)
                        .font_weight(FontWeight::SEMI_BOLD)
                        .text_wrapping(TextWrapping::Wrap)
                        .into(),
                    segmented_picker(&choices, settings.scope.as_deref(), false, |value| {
                        message(Action::SetManagerScope(kind, value.map(str::to_string)))
                    }),
                ],
                8.0,
            )));
        }

        if kind.supports_default_architecture() {
            let mut choices: Vec<(Option<&'static str>, &'static str)> =
                vec![(None, t.power_store_manager_scope_auto)];
            choices.extend(ARCHITECTURES.iter().map(|&value| (Some(value), value)));
            config_rows.push(grouped_item(settings_ui::stack(
                vec![
                    TextBlock::new()
                        .text(t.power_store_manager_architecture)
                        .font_size(13.0)
                        .font_weight(FontWeight::SEMI_BOLD)
                        .text_wrapping(TextWrapping::Wrap)
                        .into(),
                    segmented_picker(&choices, settings.architecture.as_deref(), true, |value| {
                        message(Action::SetManagerArchitecture(
                            kind,
                            value.map(str::to_string),
                        ))
                    }),
                    TextBlock::new()
                        .text(t.power_store_manager_architecture_note)
                        .font_size(11.5)
                        .opacity(0.68)
                        .text_wrapping(TextWrapping::Wrap)
                        .into(),
                ],
                8.0,
            )));
        }

        if kind.supports_default_triplet() {
            let choices: Vec<(&'static str, &'static str)> = VCPKG_TRIPLETS
                .iter()
                .map(|value| (*value, *value))
                .collect();
            config_rows.push(grouped_item(manager_choice_block(
                context,
                kind,
                t.power_store_manager_triplet,
                t.power_store_manager_scope_auto,
                &choices,
                settings.triplet.as_deref(),
                Action::SetManagerTriplet,
            )));
        }

        if !config_rows.is_empty() {
            rows.push(drawer_section(
                GLYPH_SETTINGS,
                t.power_store_options,
                None,
                false,
            ));
            rows.push(grouped_surface(config_rows));
        }
        rows
    }

    pub(super) fn settings_drawer_body(&self, context: &ViewContext<Self>) -> Vec<View> {
        let store = &self.snapshot.power_store;
        let t = self.t();
        let message = |action: Action| context.message(Message::PowerStore(action));

        let mut rows: Vec<View> = vec![
            drawer_section(
                GLYPH_APPS,
                t.power_store_managers,
                Some(store.managers.len()),
                true,
            ),
            TextBlock::new()
                .text(t.power_store_managers_lead)
                .font_size(12.0)
                .opacity(0.70)
                .text_wrapping(TextWrapping::Wrap)
                .into(),
        ];

        // Grouped Windows 11 Settings-style list for all package managers
        let manager_rows: Vec<View> = store
            .managers
            .iter()
            .map(|manager| {
                let kind = manager.kind;
                let settings = store
                    .manager_settings
                    .get(&kind)
                    .cloned()
                    .unwrap_or_default();
                let available = manager.presence == ManagerPresence::Available;
                let details = icon_button(
                    if self.snapshot.ui_language == UiLanguage::Arabic {
                        "\u{E76B}"
                    } else {
                        "\u{E76C}"
                    },
                    12.0,
                    30.0,
                    message(Action::OpenManagerDrawer(kind)),
                    t.power_store_manager_details,
                );
                let mut actions = Vec::new();
                if let Some(state) = store.manager_setups.get(&kind).copied()
                    && let Some(button) = self.manager_setup_button(context, kind, state, true)
                {
                    actions.push(KeyedView::new("setup", button));
                }
                actions.push(KeyedView::new(
                    "enabled",
                    self.manager_switch(context, kind, settings.enabled),
                ));
                actions.push(KeyedView::new("details", details));
                let controls = StackPanel::new()
                    .orientation(Orientation::Horizontal)
                    .spacing(6.0)
                    .vertical_alignment(VerticalAlignment::Center)
                    .keyed_children(actions);
                Border::new().padding(Thickness::xy(14.0, 10.0)).content(
                    Grid::new()
                        .columns([GridLength::Auto, GridLength::STAR, GridLength::Auto])
                        .column_spacing(12.0)
                        .children((
                            StackPanel::new()
                                .grid_column(0)
                                .vertical_alignment(VerticalAlignment::Center)
                                .children(
                                    (manager_icon_tile(kind, MANAGER_TILE_LIST, !available),),
                                ),
                            StackPanel::new()
                                .grid_column(1)
                                .spacing(3.0)
                                .vertical_alignment(VerticalAlignment::Center)
                                .children((
                                    TextBlock::new()
                                        .text(manager_name(kind))
                                        .text_wrapping(TextWrapping::Wrap)
                                        .font_size(13.5)
                                        .font_weight(FontWeight::SEMI_BOLD)
                                        .opacity(if available { 1.0 } else { 0.72 }),
                                    install_badge(t, manager.presence),
                                )),
                            StackPanel::new()
                                .grid_column(2)
                                .vertical_alignment(VerticalAlignment::Center)
                                .children((controls,)),
                        )),
                )
            })
            .collect();
        if !manager_rows.is_empty() {
            rows.push(grouped_surface(manager_rows));
        }

        // Update checks group (interval stepper + notifications toggle)
        let stepper_control = StackPanel::new()
            .orientation(Orientation::Horizontal)
            .spacing(6.0)
            .vertical_alignment(VerticalAlignment::Center)
            .children((
                Button::new()
                    .width(30.0)
                    .height(30.0)
                    .on_click(message(Action::StepCheckMinutes(false)))
                    .content(settings_ui::STEPPER_DOWN),
                Border::new()
                    .min_width(68.0)
                    .background(ThemeBrush::SolidBackground)
                    .border_brush(ThemeBrush::CardStroke)
                    .border_thickness(Thickness::uniform(1.0))
                    .corner_radius(CornerRadius::uniform(6.0))
                    .padding(Thickness::xy(10.0, 4.0))
                    .vertical_alignment(VerticalAlignment::Center)
                    .content(
                        TextBlock::new()
                            .text(t.duration(u64::from(store.check_minutes)))
                            .font_size(12.5)
                            .font_weight(FontWeight::SEMI_BOLD)
                            .horizontal_alignment(HorizontalAlignment::Center)
                            .vertical_alignment(VerticalAlignment::Center),
                    ),
                Button::new()
                    .width(30.0)
                    .height(30.0)
                    .on_click(message(Action::StepCheckMinutes(true)))
                    .content(settings_ui::STEPPER_UP),
            ));

        let notify_toggle = settings_ui::toggle_switch(
            ToggleSwitch::new()
                .is_on(store.notify)
                .min_width(0.0)
                .on_toggled(context.callback(|on| Message::PowerStore(Action::SetNotify(on)))),
        );

        rows.push(drawer_section(
            GLYPH_SYNC,
            t.power_store_updates_section,
            None,
            false,
        ));
        rows.push(grouped_surface(vec![
            grouped_setting_row(t.power_store_check_interval, None, stepper_control),
            grouped_setting_row(t.power_store_notify, None, notify_toggle),
        ]));

        // Display group
        let labels = self.snapshot.ui_language.store_drawer();
        let display_row = |label: &'static str,
                           description: Option<&'static str>,
                           value: bool,
                           set: fn(bool) -> Action| {
            let toggle = settings_ui::toggle_switch(
                ToggleSwitch::new()
                    .automation_name(label)
                    .is_on(value)
                    .min_width(0.0)
                    .on_toggled(context.callback(move |on| {
                        if on == value {
                            Message::Noop
                        } else {
                            Message::PowerStore(set(on))
                        }
                    })),
            );
            grouped_setting_row(label, description, toggle)
        };
        rows.push(drawer_section(
            GLYPH_DISPLAY,
            t.power_store_display_section,
            None,
            false,
        ));
        rows.push(grouped_surface(vec![
            display_row(
                labels.compact_rows,
                None,
                store.compact_rows,
                Action::SetCompactRows,
            ),
            display_row(labels.show_ids, None, store.show_ids, Action::SetShowIds),
            display_row(
                labels.show_dates,
                None,
                store.show_dates,
                Action::SetShowDates,
            ),
            display_row(
                t.power_store_remote_icons,
                Some(t.power_store_remote_icons_lead),
                store.remote_icons,
                Action::SetRemoteIcons,
            ),
        ]));

        // Backup / Transfer group
        rows.push(drawer_section(
            GLYPH_PACKAGE,
            t.power_store_backup_section,
            None,
            false,
        ));
        rows.push(settings_ui::surface(settings_ui::stack(
            vec![
                TextBlock::new()
                    .text(t.power_store_transfer_lead)
                    .font_size(12.0)
                    .opacity(0.72)
                    .text_wrapping(TextWrapping::Wrap)
                    .into(),
                equal_button_row(vec![
                    Button::new()
                        .horizontal_alignment(HorizontalAlignment::Stretch)
                        .on_click(message(Action::Export))
                        .content(icon_label(GLYPH_UPLOAD, t.power_store_export)),
                    Button::new()
                        .horizontal_alignment(HorizontalAlignment::Stretch)
                        .on_click(message(Action::Import))
                        .content(icon_label(GLYPH_DOWNLOAD, t.power_store_import)),
                ]),
            ],
            10.0,
        )));

        if let Some(
            notice @ (Notice::ImportFailed(_)
            | Notice::ImportSchema(_)
            | Notice::ImportSkipped(_)
            | Notice::PartialExport(..)
            | Notice::ExportFailed(_)),
        ) = &store.notice
        {
            rows.push(inset_notice(GLYPH_ERROR, &power_store_notice(t, notice)));
        }
        if !store.import.is_empty() {
            let selected = store.import.iter().filter(|row| row.selected).count();
            let ready = store
                .import
                .iter()
                .filter(|row| row.selected && row.blocked.is_none())
                .count();
            if ready < selected {
                rows.push(inset_notice(
                    GLYPH_INFO,
                    &format!("{} ({})", t.power_store_import_blocked, selected - ready),
                ));
            }
            rows.push(drawer_section(
                GLYPH_DOWNLOAD,
                t.power_store_imported,
                Some(store.import.len()),
                false,
            ));
            let import_items: Vec<View> = store
                .import
                .iter()
                .map(|row| import_row(t, context, row))
                .collect();
            rows.push(grouped_surface(import_items));
            rows.push(equal_button_row(vec![
                Button::new()
                    .style(ButtonStyle::Accent)
                    .horizontal_alignment(HorizontalAlignment::Stretch)
                    .is_enabled(ready > 0)
                    .on_click(message(Action::InstallImport))
                    .content(icon_label(
                        GLYPH_DOWNLOAD,
                        &format!("{} ({ready})", t.power_store_install_selected),
                    )),
                Button::new()
                    .horizontal_alignment(HorizontalAlignment::Stretch)
                    .on_click(message(Action::ClearImport))
                    .content(icon_label(GLYPH_CLOSE, t.power_store_clear_list)),
            ]));
        }

        // Ignored packages
        rows.push(drawer_section(
            GLYPH_CLOSE,
            t.power_store_ignored,
            (!store.ignored.is_empty()).then_some(store.ignored.len()),
            false,
        ));
        if store.ignored.is_empty() {
            rows.push(compact_empty_row(t.power_store_none));
        } else {
            let ignored_rows: Vec<View> = store
                .ignored
                .iter()
                .map(|key| {
                    pinned_package_row(
                        key,
                        None,
                        t.power_store_remove,
                        message(Action::Unignore(key.clone())),
                    )
                })
                .collect();
            rows.push(grouped_surface(ignored_rows));
        }

        // Skipped versions
        rows.push(drawer_section(
            GLYPH_SKIP,
            t.power_store_skipped,
            (!store.skipped.is_empty()).then_some(store.skipped.len()),
            false,
        ));
        if store.skipped.is_empty() {
            rows.push(compact_empty_row(t.power_store_none));
        } else {
            let skipped_rows: Vec<View> = store
                .skipped
                .iter()
                .map(|(key, version)| {
                    pinned_package_row(
                        key,
                        Some(version.as_str()),
                        t.power_store_remove,
                        message(Action::Unskip(key.clone())),
                    )
                })
                .collect();
            rows.push(grouped_surface(skipped_rows));
        }
        rows
    }
}
