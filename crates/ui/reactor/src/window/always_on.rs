//! AlwaysOn's live session card, mode choices and duration editors.
use super::view_helpers::equal_button_row;
use super::{Command, Intent, MODE_ORDER, Message, Shell, settings_ui};
use powerkit_app::controller::always_on::StopReason;
use powerkit_app::view::AlwaysOnView;
use powerkit_core::always_on::{Choice, MAX_INTERVAL_HOURS, MAX_INTERVAL_MINUTES, Session};
use powerkit_core::locale::Strings;
use powerkit_core::settings::{MAX_ALWAYS_ON_WARN_MINUTES, valid_always_on_presets};
use windows_reactor::*;

#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum MinutesField {
    Preset(usize),
    Warning,
    Extension,
}

impl MinutesField {
    fn maximum(self) -> u32 {
        match self {
            Self::Warning => MAX_ALWAYS_ON_WARN_MINUTES,
            _ => MAX_INTERVAL_MINUTES,
        }
    }

    fn value(self, view: &AlwaysOnView) -> u32 {
        match self {
            Self::Preset(index) => view.presets[index],
            Self::Warning => view.warn_minutes,
            Self::Extension => view.extend_minutes,
        }
    }

    fn label(self, t: &Strings) -> &'static str {
        match self {
            Self::Preset(_) => t.awake.presets,
            Self::Warning => t.awake.warning,
            Self::Extension => t.awake.extension,
        }
    }

    /// NumberBox can send the value we just assigned. Skip those events.
    fn edit(self, view: &AlwaysOnView, raw: Option<f64>) -> Result<Option<Intent>, ()> {
        let minutes = raw
            .filter(|n| n.fract() == 0.0 && (1.0..=f64::from(self.maximum())).contains(n))
            .ok_or(())? as u32;
        if minutes == self.value(view) {
            return Ok(None);
        }
        Ok(Some(match self {
            Self::Preset(index) => {
                let mut presets = view.presets;
                presets[index] = minutes;
                if !valid_always_on_presets(presets) {
                    return Err(());
                }
                Intent::AlwaysOnPreset(index, minutes)
            }
            Self::Warning => Intent::AlwaysOnWarnMinutes(minutes),
            Self::Extension => Intent::AlwaysOnExtendMinutes(minutes),
        }))
    }
}

fn validation_message(text: &str) -> View {
    TextBlock::new()
        .text(text)
        .text_wrapping(TextWrapping::Wrap)
        .foreground(ThemeBrush::SystemCritical)
        .into()
}

fn session_title(view: &AlwaysOnView, t: &Strings) -> String {
    let (label, minutes) = match Choice::of(view.session) {
        Choice::Off | Choice::Process => return view.status(t),
        Choice::Indefinite => (t.mode_forever, None),
        Choice::Preset(minutes) => (t.awake.timed, Some(minutes)),
        Choice::CommandLine(minutes) => (t.always_on_cli, Some(minutes)),
        Choice::CustomInterval => (t.mode_custom, None),
        Choice::Expiry => (t.awake.scheduled, None),
    };
    let title = format!("{} · {label}", t.tray_always_on_on);
    match minutes {
        Some(minutes) => format!("{title} ({})", t.duration(u64::from(minutes))),
        None => title,
    }
}

fn power_status(view: &AlwaysOnView, t: &Strings) -> String {
    let power = if view.source.on_ac {
        t.awake.plugged_in
    } else {
        t.awake.on_battery
    };
    let mut line = match view.source.battery {
        Some(level) => format!("{power} · {}", t.percent(i32::from(level))),
        None => power.to_owned(),
    };
    if view.session.active() {
        let display = if view.locked {
            t.awake.display_locked
        } else if view.display_active {
            t.awake.display_on
        } else {
            t.awake.display_auto
        };
        line.push_str(" · ");
        line.push_str(display);
    }
    line
}

/// Expiry and process modes have their own editors, outside the radio list.
fn mode_card(title: &str, content: View, selected: bool, t: &Strings) -> View {
    let heading = if selected {
        format!("{title} · {}", t.awake.active)
    } else {
        title.to_owned()
    };
    let outline = if selected {
        ThemeBrush::Accent
    } else {
        ThemeBrush::CardStroke
    };
    Border::new()
        .background(ThemeBrush::CardBackground)
        .border_brush(outline)
        .border_thickness(Thickness::uniform(if selected { 2.0 } else { 1.0 }))
        .corner_radius(CornerRadius::uniform(8.0))
        .padding(Thickness::xy(16.0, 14.0))
        .content(settings_ui::stack(
            vec![settings_ui::heading(&heading, 15.0).into(), content],
            8.0,
        ))
}

impl Shell {
    pub(super) fn edit_minutes(&mut self, field: MinutesField, raw: Option<f64>) {
        match field.edit(&self.snapshot.always_on, raw) {
            Ok(None) => {
                if self.invalid_minutes == Some(field) {
                    self.invalid_minutes = None;
                }
            }
            Ok(Some(intent)) => {
                self.invalid_minutes = None;
                self.app.send(intent);
            }
            Err(()) => self.invalid_minutes = Some(field),
        }
    }

    fn minutes_input(&self, context: &ViewContext<Self>, field: MinutesField) -> NumberBox {
        let label = field.label(self.t());
        let name = match field {
            MinutesField::Preset(index) => format!("{label} {}", index + 1),
            _ => label.into(),
        };
        // Validate the submitted value rather than silently clamping a typo.
        NumberBox::new()
            .automation_name(name)
            .width(76.0)
            .value(f64::from(field.value(&self.snapshot.always_on)))
            .on_value_changed(context.callback(move |value| Message::AlwaysOnMinutes(field, value)))
    }

    fn preset_editor(&self, context: &ViewContext<Self>) -> View {
        let t = self.t().awake;
        let fields = StackPanel::new()
            .orientation(Orientation::Horizontal)
            .spacing(8.0)
            .keyed_children((0..3).map(|index| {
                KeyedView::new(
                    index,
                    self.minutes_input(context, MinutesField::Preset(index)),
                )
            }));
        let feedback = if matches!(self.invalid_minutes, Some(MinutesField::Preset(_))) {
            validation_message(t.invalid_presets)
        } else {
            settings_ui::caption(t.presets_hint)
        };
        settings_ui::described_card(t.presets, feedback, fields)
    }

    fn duration_editor(&self, context: &ViewContext<Self>, field: MinutesField) -> View {
        let t = self.t();
        let input = self.minutes_input(context, field);
        let label = field.label(t);
        if self.invalid_minutes == Some(field) {
            let error = t
                .awake
                .invalid_minutes
                .replace("{max}", &field.maximum().to_string());
            settings_ui::described_card(label, validation_message(&error), input)
        } else {
            let range = format!("1–{} {}", field.maximum(), t.unit_minutes);
            let hint = if field == MinutesField::Extension {
                format!("{} ({range})", t.awake.extension_hint)
            } else {
                range
            };
            settings_ui::described_card(label, settings_ui::caption(&hint), input)
        }
    }

    fn session_card(&self, context: &ViewContext<Self>) -> View {
        let t = self.t();
        let view = &self.snapshot.always_on;
        let title = settings_ui::heading(&session_title(view, t), 17.0);
        let heading: View = if view.session.active() {
            Grid::new()
                .columns([GridLength::STAR, GridLength::Auto])
                .column_spacing(12.0)
                .children((
                    title
                        .grid_column(0)
                        .vertical_alignment(VerticalAlignment::Center)
                        .foreground(ThemeBrush::AccentText),
                    Button::new()
                        .grid_column(1)
                        .automation_name(t.awake.stop)
                        .on_click(context.message(Message::Command(Command::AlwaysOnOff)))
                        .content(t.awake.stop),
                ))
        } else {
            title.into()
        };
        let mut lines = vec![heading];
        if view.session.deadline().is_some() {
            let mut timer = format!(
                "{} {}",
                t.duration(view.remaining_minutes),
                t.tray_always_on_left
            );
            if let Some(end) = &view.end_time {
                timer.push_str(&format!(" · {} {end}", t.expiry_until));
            }
            lines.push(settings_ui::heading(&timer, 20.0).into());
        } else if !view.session.active() {
            let message = match view.stop_reason {
                Some(StopReason::Battery) => t.battery_stopped,
                Some(StopReason::Expired) => t.awake.expired,
                Some(StopReason::ProcessExited) => t.awake.process_exited,
                None => &self.snapshot.always_on_hotkey,
            };
            if !message.is_empty() {
                lines.push(settings_ui::caption(message));
            }
        }
        lines.push(settings_ui::caption(&power_status(view, t)));
        if view.session.deadline().is_some() {
            let mut additions = vec![15, 30, 60];
            if !additions.contains(&view.extend_minutes) {
                additions.push(view.extend_minutes);
            }
            lines.push(equal_button_row(
                additions
                    .into_iter()
                    .map(|minutes| {
                        let label = t.extend_label(minutes);
                        Button::new()
                            .horizontal_alignment(HorizontalAlignment::Stretch)
                            .automation_name(label.clone())
                            .on_click(context.message(Message::ExtendAlwaysOn(minutes)))
                            .content(format!("+{minutes} {}", t.unit_minutes))
                            .tooltip(label)
                    })
                    .collect(),
            ));
        }
        settings_ui::surface(settings_ui::stack(lines, 8.0))
    }

    fn session_modes(&self, context: &ViewContext<Self>) -> View {
        let s = &self.snapshot;
        let t = self.t();
        let preset = s
            .always_on
            .presets
            .map(|minutes| t.duration(u64::from(minutes)));
        let custom = format!(
            "{} ({})",
            t.mode_custom,
            t.duration(u64::from(s.interval_minutes))
        );
        let labels = [
            t.mode_off,
            &preset[0],
            &preset[1],
            &preset[2],
            &custom,
            t.mode_forever,
        ];
        // Leave room for the translated custom label, including a 99 h 59 min interval.
        let columns = if self.store_width < 660.0 { 1 } else { 2 };
        let entries = labels.into_iter().enumerate().map(|(index, label)| {
            let selected = s.mode == Some(index);
            let button = settings_ui::choice_button(selected)
                .automation_name(label)
                .on_click(context.message(Message::Choose(&MODE_ORDER, Some(index))))
                .content(settings_ui::choice_content(label, selected));
            KeyedView::new(
                index,
                StackPanel::new()
                    .grid_column((index % columns) as i32)
                    .grid_row((index / columns) as i32)
                    .children((button,)),
            )
        });
        Grid::new()
            .columns(vec![GridLength::STAR; columns])
            .rows(vec![GridLength::Auto; MODE_ORDER.len() / columns])
            .column_spacing(8.0)
            .row_spacing(6.0)
            .keyed_children(entries)
    }

    pub(super) fn always_on(&self, context: &ViewContext<Self>) -> Vec<View> {
        let s = &self.snapshot;
        let t = self.t();
        let view = &s.always_on;
        let number = |value: u32, maximum: u32| {
            NumberBox::new()
                .minimum(0.0)
                .maximum(f64::from(maximum))
                .value(f64::from(value))
                .min_width(88.0)
        };
        let interval = StackPanel::new()
            .orientation(Orientation::Horizontal)
            .spacing(8.0)
            .children((
                number(s.interval_minutes / 60, MAX_INTERVAL_HOURS)
                    .automation_name(format!("{} ({})", t.interval_title, t.unit_hours))
                    .on_value_changed(context.callback(Message::IntervalHours)),
                TextBlock::new()
                    .text(t.unit_hours)
                    .vertical_alignment(VerticalAlignment::Center),
                number(s.interval_minutes % 60, 59)
                    .automation_name(format!("{} ({})", t.interval_title, t.unit_minutes))
                    .on_value_changed(context.callback(Message::IntervalMinutes)),
                TextBlock::new()
                    .text(t.unit_minutes)
                    .vertical_alignment(VerticalAlignment::Center),
            ));
        let expiry = settings_ui::stack(
            vec![
                DatePicker::new()
                    .on_selected_date_changed(context.callback(Message::ExpiryDate))
                    .into(),
                TimePicker::new()
                    .on_selected_time_changed(context.callback(Message::ExpiryTime))
                    .into(),
                Button::new()
                    .is_enabled(self.expiry_time.is_some())
                    .on_click(context.message(Message::StartExpiry))
                    .content(t.expiry_start),
                settings_ui::caption(t.expiry_hint),
            ],
            8.0,
        );
        let bind_status = match &view.bound_app {
            Some(app) => t.process_status.replace("{app}", app),
            None => t.bind_hint.into(),
        };
        let battery_floor = match s.battery_floor {
            0 => t.off.to_string(),
            floor => t.percent(i32::from(floor)),
        };
        vec![
            self.session_card(context),
            settings_ui::section(t.mode),
            self.session_modes(context),
            settings_ui::described_card(
                t.interval_title,
                settings_ui::caption(t.interval_hint),
                interval,
            ),
            mode_card(
                t.expiry_title,
                expiry,
                matches!(view.session, Session::Expiry { .. }),
                t,
            ),
            mode_card(
                t.bind_title,
                settings_ui::stack(
                    vec![
                        settings_ui::caption(&bind_status),
                        Button::new()
                            .on_click(
                                context.message(Message::Command(Command::AlwaysOnBindProcess)),
                            )
                            .content(t.bind_action),
                    ],
                    8.0,
                ),
                matches!(view.session, Session::Process { .. }),
                t,
            ),
            self.toggle_described(
                context,
                Command::ToggleDisplay,
                t.display,
                t.awake.display_hint,
            ),
            settings_ui::section(t.section_controls),
            self.hotkey_card(
                context,
                Command::CaptureAlwaysOnHotkey,
                t.hotkey_always_on,
                &s.always_on_hotkey,
            ),
            self.preset_editor(context),
            self.toggle_described(
                context,
                Command::ToggleAlwaysOnWarn,
                t.warn_toggle,
                if view.notifications_available {
                    t.warn_hint
                } else {
                    t.awake.no_notifications
                },
            ),
            self.duration_editor(context, MinutesField::Warning),
            self.duration_editor(context, MinutesField::Extension),
            settings_ui::section(t.power_title),
            self.toggle_described(context, Command::ToggleAcOnly, t.ac_only, t.ac_only_hint),
            self.stepper_card(
                context,
                t.battery_floor,
                battery_floor,
                Command::BatteryFloorDown,
                Command::BatteryFloorUp,
            ),
            settings_ui::caption(t.battery_floor_hint),
        ]
    }
}
