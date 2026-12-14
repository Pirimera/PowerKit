//! The queue and recent operations share one drawer. History filters belong to
//! this window only and never narrow the installed or catalogue package lists.
use super::super::{Command, store_page::list_error_text, view_helpers::fill_item_width};
use super::*;
use powerkit_app::controller::power_store::{OperationLabel, Problem};
use powerkit_core::power_store::{HistoryEntry, HistoryOutcome, MAX_HISTORY_LOG_BYTES};
use std::hash::{DefaultHasher, Hash, Hasher};

const KINDS: [OperationKind; 3] = [
    OperationKind::Install,
    OperationKind::Update,
    OperationKind::Uninstall,
];
const OUTCOMES: [HistoryOutcome; 3] = [
    HistoryOutcome::Succeeded,
    HistoryOutcome::Failed,
    HistoryOutcome::Cancelled,
];

#[derive(Default)]
pub(in super::super) struct HistoryFilter {
    query: String,
    kind: Option<OperationKind>,
    outcome: Option<HistoryOutcome>,
    // A new result may arrive while the user reads a log. Keep the record,
    // never its position in the filtered, newest-first list.
    expanded: Option<HistoryEntry>,
}

#[derive(Clone)]
pub(in super::super) enum HistoryEdit {
    Search(String),
    Kind(Option<OperationKind>),
    Outcome(Option<HistoryOutcome>),
    ToggleOutput(HistoryEntry),
    Reset,
}

impl HistoryFilter {
    pub(in super::super) fn apply(&mut self, edit: HistoryEdit) {
        match edit {
            HistoryEdit::Search(query) => self.query = query,
            HistoryEdit::Kind(kind) => self.kind = kind,
            HistoryEdit::Outcome(outcome) => self.outcome = outcome,
            HistoryEdit::ToggleOutput(entry) => {
                self.expanded = (self.expanded.as_ref() != Some(&entry)).then_some(entry);
            }
            HistoryEdit::Reset => *self = Self::default(),
        }
    }

    fn active(&self) -> bool {
        !self.query.trim().is_empty() || self.kind.is_some() || self.outcome.is_some()
    }

    fn entries<'a>(&self, history: &'a [HistoryEntry]) -> Vec<&'a HistoryEntry> {
        let query = self.query.trim().to_lowercase();
        history
            .iter()
            .filter(|entry| {
                self.kind.is_none_or(|kind| kind == entry.kind)
                    && self.outcome.is_none_or(|outcome| outcome == entry.outcome)
                    && (query.is_empty()
                        || entry.name.to_lowercase().contains(&query)
                        || entry.key.id.to_lowercase().contains(&query))
            })
            .collect()
    }
}

impl Shell {
    pub(super) fn activity_sticky_bar(&self, context: &ViewContext<Self>) -> Option<View> {
        let store = &self.snapshot.power_store;
        let t = self.t();
        let mut rows = Vec::new();
        if store.focus_problem.is_some() {
            rows.push(
                Button::new()
                    .style(ButtonStyle::Subtle)
                    .on_click(context.message(Message::PowerStore(Action::ShowHistory)))
                    .content(icon_label(
                        back_glyph(self.snapshot.ui_language),
                        self.snapshot.ui_language.store_drawer().show_history,
                    )),
            );
        }
        if store.retry_checking {
            rows.push(
                ProgressBar::new()
                    .automation_name(t.power_store_manager_checking)
                    .height(3.0)
                    .is_indeterminate(true)
                    .into(),
            );
        } else if let Some(notice) = &store.notice {
            let feedback = match notice {
                Notice::OperationUnavailable => Some((GLYPH_ERROR, power_store_notice(t, notice))),
                Notice::Copied(id) if id.is_empty() => {
                    Some((GLYPH_CHECK, t.power_store_copied.to_string()))
                }
                _ => None,
            };
            if let Some((glyph, message)) = feedback {
                rows.push(
                    Grid::new()
                        .columns([GridLength::STAR, GridLength::Auto])
                        .column_spacing(8.0)
                        .children((
                            inset_notice(glyph, &message),
                            StackPanel::new()
                                .grid_column(1)
                                .vertical_alignment(VerticalAlignment::Center)
                                .children((icon_button(
                                    GLYPH_CLOSE,
                                    12.0,
                                    32.0,
                                    context.message(Message::PowerStore(Action::DismissNotice)),
                                    t.power_store_close,
                                ),)),
                        )),
                );
            }
        }
        (!rows.is_empty()).then(|| settings_ui::stack(rows, 8.0))
    }

    fn history_controls(&self, context: &ViewContext<Self>) -> View {
        let t = self.t();
        let labels = self.snapshot.ui_language.store_drawer();
        let filter = &self.store_history_filter;
        let current = filter.query.clone();
        let search = TextBox::new()
            .automation_name(labels.search_history)
            .text(current.clone())
            .placeholder_text(labels.search_history)
            .on_text_changed(context.callback(move |value: String| {
                if value == current {
                    Message::Noop
                } else {
                    Message::FilterStoreHistory(HistoryEdit::Search(value))
                }
            }));
        let kind = history_picker(
            context,
            labels.all_kinds,
            &KINDS,
            filter.kind,
            |kind| power_store_operation_name(t, kind),
            HistoryEdit::Kind,
        );
        let outcome = history_picker(
            context,
            labels.all_outcomes,
            &OUTCOMES,
            filter.outcome,
            |outcome| outcome_text(t, outcome),
            HistoryEdit::Outcome,
        );
        settings_ui::stack(
            vec![search.into(), equal_button_row(vec![kind, outcome])],
            8.0,
        )
    }

    pub(super) fn activity_body(&self, context: &ViewContext<Self>) -> Vec<View> {
        let store = &self.snapshot.power_store;
        if let Some(problem) = &store.focus_problem {
            return vec![match &problem.entry {
                Some(entry) => self.history_row(context, entry, true),
                None => self.problem_row(context, problem, true),
            }];
        }

        // Key by section so the history search retains its control and focus
        // when the active operation or the last queued item disappears.
        let op = &store.op;
        let mut sections = Vec::new();
        if let Some(running) = &op.running {
            sections.push(KeyedView::new(
                "running",
                self.running_card(context, running),
            ));
        }
        if !op.pending_items.is_empty() {
            sections.push(KeyedView::new(
                "pending",
                self.pending_expander(context, &op.pending_items),
            ));
        }
        sections.push(KeyedView::new("history", self.history_body(context)));
        vec![StackPanel::new().spacing(12.0).keyed_children(sections)]
    }

    fn history_body(&self, context: &ViewContext<Self>) -> View {
        let store = &self.snapshot.power_store;
        let labels = self.snapshot.ui_language.store_drawer();
        let t = self.t();
        let filter = &self.store_history_filter;
        let filtered = filter.entries(&store.history);
        let mut rows = vec![drawer_section(
            GLYPH_HISTORY,
            t.power_store_history,
            (!store.history.is_empty()).then_some(filtered.len()),
            true,
        )];
        if !store.history.is_empty() || filter.active() {
            rows.push(self.history_controls(context));
        }
        if filtered.is_empty() && filter.active() {
            rows.push(empty_card(GLYPH_HISTORY, labels.no_matches));
            rows.push(
                Button::new()
                    .horizontal_alignment(HorizontalAlignment::Stretch)
                    .on_click(context.message(Message::FilterStoreHistory(HistoryEdit::Reset)))
                    .content(labels.show_history),
            );
        } else if !filtered.is_empty() || !store.diagnostics.is_empty() {
            rows.push(self.history_summary(context, &filtered));
            rows.extend(
                filtered
                    .into_iter()
                    .map(|entry| self.history_row(context, entry, false)),
            );
        }
        if !store.diagnostics.is_empty() && !filter.active() {
            rows.push(drawer_section(
                GLYPH_ERROR,
                labels.diagnostics,
                Some(store.diagnostics.len()),
                false,
            ));
            rows.extend(
                store
                    .diagnostics
                    .iter()
                    .map(|problem| self.problem_row(context, problem, false)),
            );
        }
        if store.history.is_empty() && store.diagnostics.is_empty() && !filter.active() {
            rows.push(compact_empty_row(t.power_store_history_empty));
        }
        settings_ui::stack(rows, 10.0)
    }

    fn running_card(&self, context: &ViewContext<Self>, running: &OperationLabel) -> View {
        let op = &self.snapshot.power_store.op;
        let t = self.t();
        let labels = self.snapshot.ui_language.store_drawer();
        let stage = power_store_row_label(t, running.kind, op.progress, op.cancelling);
        let bar = match op.progress.and_then(|p| p.percent) {
            Some(percent) if !op.cancelling => ProgressBar::new()
                .minimum(0.0)
                .maximum(100.0)
                .value(f64::from(percent))
                .is_indeterminate(false),
            _ => ProgressBar::new().is_indeterminate(true),
        };
        let cancel = Button::new()
            .grid_column(1)
            .automation_name(format!(
                "{} · {}",
                t.power_store_cancel_running, running.name
            ))
            .style(ButtonStyle::Subtle)
            .is_enabled(!op.cancelling)
            .on_click(context.message(Message::PowerStore(Action::CancelRunning(running.id))))
            .content(t.power_store_cancel_running);
        let heading = Grid::new()
            .columns([GridLength::STAR, GridLength::Auto])
            .column_spacing(8.0)
            .children((
                TextBlock::new()
                    .text(labels.running)
                    .font_size(13.0)
                    .font_weight(FontWeight::SEMI_BOLD)
                    .vertical_alignment(VerticalAlignment::Center)
                    .text_wrapping(TextWrapping::Wrap),
                cancel,
            ));
        settings_ui::surface(settings_ui::stack(
            vec![
                heading,
                operation_heading(running, &stage),
                bar.automation_name(format!("{} · {}", running.name, stage))
                    .height(3.0)
                    .into(),
            ],
            6.0,
        ))
    }

    fn pending_expander(
        &self,
        context: &ViewContext<Self>,
        pending_items: &[OperationLabel],
    ) -> View {
        let t = self.t();
        let labels = self.snapshot.ui_language.store_drawer();
        let clear = Button::new()
            .style(ButtonStyle::Subtle)
            .on_click(context.message(Message::Command(Command::PowerStoreCancelPending)))
            .content(icon_label(GLYPH_CLOSE, t.power_store_cancel_pending));
        // Materialize only displayed rows in potentially large batches. The
        // serial IDs keep removal attached to the intended queued operation.
        let keys: Vec<_> = pending_items.iter().map(|op| op.id).collect();
        let mut hasher = DefaultHasher::new();
        keys.hash(&mut hasher);
        let sender = context.sender();
        let items = pending_items.to_vec();
        let source = VirtualSource::new(
            hasher.finish(),
            items.len(),
            move |index| keys[index],
            move |index| {
                let pending = &items[index];
                let name = power_store_operation_name(t, pending.kind);
                let remove = icon_button(
                    GLYPH_CLOSE,
                    13.0,
                    34.0,
                    sender.message(Message::PowerStore(Action::RemovePending(pending.id))),
                    &format!("{} · {}", t.power_store_remove_pending, pending.name),
                );
                fill_item_width(settings_ui::surface(
                    Grid::new()
                        .columns([GridLength::STAR, GridLength::Auto])
                        .column_spacing(10.0)
                        .children((
                            operation_heading(pending, name),
                            StackPanel::new()
                                .grid_column(1)
                                .vertical_alignment(VerticalAlignment::Center)
                                .children((remove,)),
                        )),
                ))
            },
        );
        let list = ScrollViewer::new()
            .horizontal_scroll_bar_visibility(ScrollBarVisibility::Disabled)
            .max_height(220.0)
            .content(ItemsRepeater::new().virtual_source(source));
        Expander::new()
            .horizontal_alignment(HorizontalAlignment::Stretch)
            .slots([
                SlotView::new(
                    ExpanderSlot::Header,
                    TextBlock::new()
                        .text(format!("{} ({})", labels.waiting, pending_items.len()))
                        .font_weight(FontWeight::SEMI_BOLD),
                ),
                SlotView::new(
                    ExpanderSlot::Content,
                    StackPanel::new().spacing(8.0).children((clear, list)),
                ),
            ])
    }

    fn history_summary(&self, context: &ViewContext<Self>, entries: &[&HistoryEntry]) -> View {
        let t = self.t();
        let (succeeded, failed, cancelled) = history_counts(entries);
        let mut pills = Vec::new();
        for (count, glyph, tone) in [
            (succeeded, GLYPH_CHECK, PillTone::Success),
            (failed, GLYPH_ERROR, PillTone::Critical),
            (cancelled, GLYPH_CLOSE, PillTone::Muted),
        ] {
            if count > 0 {
                pills.push(status_pill(Some(glyph), &count.to_string(), tone));
            }
        }
        let summary = StackPanel::new()
            .orientation(Orientation::Horizontal)
            .spacing(6.0)
            .vertical_alignment(VerticalAlignment::Center)
            .keyed_children(
                pills
                    .into_iter()
                    .enumerate()
                    .map(|(i, pill)| KeyedView::new(i, pill)),
            );
        let filter = &self.store_history_filter;
        // A filtered view must never imply that Clear removes only matching rows.
        let action = if filter.active() {
            Button::new()
                .grid_column(1)
                .style(ButtonStyle::Subtle)
                .on_click(context.message(Message::FilterStoreHistory(HistoryEdit::Reset)))
                .content(self.snapshot.ui_language.store_drawer().show_history)
        } else {
            Button::new()
                .grid_column(1)
                .style(ButtonStyle::Subtle)
                .on_click(context.message(Message::PowerStore(Action::ClearHistory)))
                .content(icon_label(GLYPH_DELETE, t.power_store_clear_history))
        };
        Grid::new()
            .columns([GridLength::STAR, GridLength::Auto])
            .column_spacing(10.0)
            .children((summary, action))
    }

    fn history_row(
        &self,
        context: &ViewContext<Self>,
        entry: &HistoryEntry,
        focused: bool,
    ) -> View {
        let t = self.t();
        let labels = self.snapshot.ui_language.store_drawer();
        let (glyph, tone) = match entry.outcome {
            HistoryOutcome::Succeeded => (GLYPH_CHECK, PillTone::Success),
            HistoryOutcome::Cancelled => (GLYPH_CLOSE, PillTone::Muted),
            HistoryOutcome::Failed => (GLYPH_ERROR, PillTone::Critical),
        };
        let outcome_badge = status_pill(Some(glyph), outcome_text(t, entry.outcome), tone);

        let op_badge = Border::new()
            .width(28.0)
            .height(28.0)
            .corner_radius(CornerRadius::uniform(6.0))
            .background(ThemeBrush::SolidBackground)
            .border_brush(ThemeBrush::CardStroke)
            .border_thickness(Thickness::uniform(1.0))
            .vertical_alignment(VerticalAlignment::Center)
            .content(sized_icon(operation_glyph(entry.kind), 13.0));

        let header = Grid::new()
            .columns([GridLength::Auto, GridLength::STAR, GridLength::Auto])
            .column_spacing(10.0)
            .children((
                StackPanel::new()
                    .grid_column(0)
                    .vertical_alignment(VerticalAlignment::Center)
                    .children((op_badge,)),
                StackPanel::new()
                    .grid_column(1)
                    .spacing(1.0)
                    .vertical_alignment(VerticalAlignment::Center)
                    .children((
                        TextBlock::new()
                            .text(entry.name.as_str())
                            .font_size(13.5)
                            .font_weight(FontWeight::SEMI_BOLD)
                            .text_wrapping(TextWrapping::Wrap),
                        TextBlock::new()
                            .text(power_store_operation_name(t, entry.kind))
                            .font_size(11.5)
                            .opacity(0.65),
                    )),
                StackPanel::new()
                    .grid_column(2)
                    .vertical_alignment(VerticalAlignment::Top)
                    .children((outcome_badge,)),
            ));

        // Grid keeps the package label bounded in a STAR column so long IDs ellipsize cleanly
        // rather than overflowing past the right edge of the card.
        let meta = Grid::new()
            .columns([GridLength::Auto, GridLength::STAR, GridLength::Auto])
            .column_spacing(6.0)
            .children((
                StackPanel::new()
                    .grid_column(0)
                    .vertical_alignment(VerticalAlignment::Center)
                    .children((manager_icon(entry.key.manager, 14.0),)),
                TextBlock::new()
                    .grid_column(1)
                    .text(package_label(&entry.key))
                    .font_size(11.5)
                    .opacity(0.68)
                    .text_trimming(TextTrimming::CharacterEllipsis)
                    .max_lines(1)
                    .vertical_alignment(VerticalAlignment::Center),
                TextBlock::new()
                    .grid_column(2)
                    .text(entry.time.as_str())
                    .font_size(11.0)
                    .opacity(0.55)
                    .vertical_alignment(VerticalAlignment::Center),
            ));
        let mut parts = vec![header, meta];
        let mut actions = Vec::new();
        let expanded = focused || self.store_history_filter.expanded.as_ref() == Some(entry);
        let has_output = !entry.log.trim().is_empty();
        if has_output && !focused {
            parts.push(output_summary(&entry.log));
            actions.push(
                Button::new()
                    .automation_name(format!("{} · {}", labels.output, entry.name))
                    .horizontal_alignment(HorizontalAlignment::Stretch)
                    .on_click(context.message(Message::FilterStoreHistory(
                        HistoryEdit::ToggleOutput(entry.clone()),
                    )))
                    .content(icon_label(
                        if expanded { "\u{E70E}" } else { "\u{E70D}" },
                        labels.output,
                    )),
            );
        }
        if entry.outcome == HistoryOutcome::Failed {
            actions.push(
                Button::new()
                    .automation_name(format!("{} · {}", labels.retry, entry.name))
                    .is_enabled(!self.snapshot.power_store.retry_checking)
                    .horizontal_alignment(HorizontalAlignment::Stretch)
                    .on_click(context.message(Message::PowerStore(Action::Retry(entry.clone()))))
                    .content(icon_label(GLYPH_SYNC, labels.retry)),
            );
        }
        if !actions.is_empty() {
            parts.push(equal_button_row(actions));
        }
        if expanded && has_output {
            parts.push(self.output_details(context, &entry.log));
        }
        settings_ui::surface(settings_ui::stack(parts, 8.0))
    }

    fn problem_row(&self, context: &ViewContext<Self>, problem: &Problem, focused: bool) -> View {
        let t = self.t();
        let log = list_error_text(t, &problem.message);
        let details = self.output_details(context, log);
        if focused {
            settings_ui::surface(settings_ui::stack(
                vec![
                    drawer_section(
                        GLYPH_ERROR,
                        self.snapshot.ui_language.store_drawer().diagnostics,
                        None,
                        true,
                    ),
                    details,
                ],
                10.0,
            ))
        } else {
            Expander::new()
                .horizontal_alignment(HorizontalAlignment::Stretch)
                .slots([
                    SlotView::new(ExpanderSlot::Header, output_summary(log)),
                    SlotView::new(ExpanderSlot::Content, details),
                ])
        }
    }

    fn output_details(&self, context: &ViewContext<Self>, log: &str) -> View {
        let labels = self.snapshot.ui_language.store_drawer();
        let mut details = vec![
            Button::new()
                .style(ButtonStyle::Subtle)
                .on_click(context.message(Message::PowerStore(Action::CopyLog(log.to_string()))))
                .content(icon_label(GLYPH_COPY, labels.copy_output)),
        ];
        if log_truncated(log) {
            details.push(settings_ui::caption(labels.truncated));
        }
        details.push(
            TextBlock::new()
                .text(log)
                .font_size(12.0)
                .is_text_selection_enabled(true)
                .text_wrapping(TextWrapping::Wrap)
                .into(),
        );
        inset_box(settings_ui::stack(details, 6.0))
    }
}

fn output_summary(log: &str) -> View {
    let summary = log
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or_default();
    TextBlock::new()
        .text(summary)
        .font_size(12.0)
        .text_wrapping(TextWrapping::Wrap)
        .text_trimming(TextTrimming::CharacterEllipsis)
        .max_lines(2)
        .into()
}

fn log_truncated(log: &str) -> bool {
    // A UTF-8 boundary can leave up to three bytes unused before the marker.
    log.len() >= MAX_HISTORY_LOG_BYTES - 3 && log.ends_with('…')
}

fn operation_heading(operation: &OperationLabel, stage: &str) -> View {
    StackPanel::new().spacing(3.0).children((
        TextBlock::new()
            .text(operation.name.as_str())
            .font_weight(FontWeight::SEMI_BOLD)
            .text_wrapping(TextWrapping::Wrap),
        TextBlock::new()
            .text(stage)
            .foreground(ThemeBrush::AccentText)
            .text_wrapping(TextWrapping::Wrap),
        settings_ui::caption(&package_label(&operation.key)),
    ))
}

fn history_picker<T: 'static + Copy + Eq>(
    context: &ViewContext<Shell>,
    all: &'static str,
    choices: &'static [T],
    selected: Option<T>,
    label: impl Fn(T) -> &'static str,
    edit: fn(Option<T>) -> HistoryEdit,
) -> View {
    let labels: Vec<_> = std::iter::once(all.to_string())
        .chain(choices.iter().map(|&item| label(item).to_string()))
        .collect();
    let current = choices
        .iter()
        .position(|item| Some(*item) == selected)
        .map_or(0, |i| i + 1);
    ComboBox::new()
        .automation_name(all)
        .horizontal_alignment(HorizontalAlignment::Stretch)
        .items_source(labels)
        .selected_index(current)
        .on_selection_changed(context.callback(move |index: Option<usize>| match index {
            Some(i) if i != current && i <= choices.len() => {
                let next = i.checked_sub(1).map(|index| choices[index]);
                Message::FilterStoreHistory(edit(next))
            }
            _ => Message::Noop,
        }))
        .into()
}

fn outcome_text(t: &powerkit_core::locale::Strings, outcome: HistoryOutcome) -> &'static str {
    match outcome {
        HistoryOutcome::Succeeded => t.power_store_succeeded,
        HistoryOutcome::Failed => t.power_store_operation_failed,
        HistoryOutcome::Cancelled => t.power_store_cancelled,
    }
}

fn history_counts(entries: &[&HistoryEntry]) -> (usize, usize, usize) {
    entries
        .iter()
        .fold((0, 0, 0), |(ok, fail, cancel), entry| match entry.outcome {
            HistoryOutcome::Succeeded => (ok + 1, fail, cancel),
            HistoryOutcome::Failed => (ok, fail + 1, cancel),
            HistoryOutcome::Cancelled => (ok, fail, cancel + 1),
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(outcome: HistoryOutcome) -> HistoryEntry {
        HistoryEntry {
            time: "2026-11-20 13:40".into(),
            kind: OperationKind::Update,
            key: PackageKey::new(ManagerKind::WinGet, "winget", "Git.Git"),
            name: "Git".into(),
            outcome,
            log: String::new(),
        }
    }

    #[test]
    fn history_counts_separates_outcomes() {
        let entries = [
            entry(HistoryOutcome::Succeeded),
            entry(HistoryOutcome::Failed),
            entry(HistoryOutcome::Succeeded),
            entry(HistoryOutcome::Cancelled),
        ];
        assert_eq!(
            history_counts(&entries.iter().collect::<Vec<_>>()),
            (2, 1, 1)
        );
    }

    #[test]
    fn filters_match_name_or_id_and_narrow_by_kind_and_outcome() {
        let mut install = entry(HistoryOutcome::Failed);
        install.kind = OperationKind::Install;
        let mut update = entry(HistoryOutcome::Failed);
        update.name = "Portable toolkit".into();
        let entries = [entry(HistoryOutcome::Succeeded), install, update];
        let mut filter = HistoryFilter::default();
        filter.apply(HistoryEdit::Search("  git.gIt ".into()));
        assert_eq!(filter.entries(&entries).len(), 3);
        filter.apply(HistoryEdit::Outcome(Some(HistoryOutcome::Failed)));
        assert_eq!(filter.entries(&entries).len(), 2);
        filter.apply(HistoryEdit::Kind(Some(OperationKind::Update)));
        assert_eq!(filter.entries(&entries), vec![&entries[2]]);
        filter.apply(HistoryEdit::Search("TOOLKIT".into()));
        assert_eq!(filter.entries(&entries), vec![&entries[2]]);
        filter.apply(HistoryEdit::Reset);
        assert!(!filter.active());
        assert_eq!(filter.entries(&entries).len(), 3);
    }

    #[test]
    fn output_expansion_remains_attached_to_the_same_record() {
        let mut first = entry(HistoryOutcome::Failed);
        first.log = "First failure".into();
        let mut other = first.clone();
        other.log = "Second failure".into();
        let mut filter = HistoryFilter::default();
        filter.apply(HistoryEdit::ToggleOutput(first.clone()));
        assert_eq!(filter.expanded.as_ref(), Some(&first));
        filter.apply(HistoryEdit::ToggleOutput(other.clone()));
        assert_eq!(filter.expanded.as_ref(), Some(&other));
        filter.apply(HistoryEdit::ToggleOutput(other));
        assert!(filter.expanded.is_none());
    }

    #[test]
    fn output_limit_marker_requires_a_full_log() {
        assert!(!log_truncated("Waiting…"));
        assert!(!log_truncated(&"x".repeat(MAX_HISTORY_LOG_BYTES)));
        assert!(log_truncated(
            &("x".repeat(MAX_HISTORY_LOG_BYTES - 6) + "…")
        ));
    }
}
