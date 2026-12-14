//! PowerStore main workspace: sticky header, unified filter/action bar, sticky column
//! header, scrollable installed table and operation confirmations.
use super::super::settings_ui;
use super::manager_icon::manager_icon;
use super::view_helpers::{button_row, fill_item_width, icon_button_width, icon_label, sized_icon};
use super::{Command, Message, Shell};
use powerkit_app::controller::power_store::{Action, DrawerView, Notice, Status};
use powerkit_app::controller::power_store::{PackageRow, RowOperation};
use powerkit_core::power_store::{
    LIST_WORKER_STOPPED, ManagerKind, NO_MANAGERS_AVAILABLE, NO_SEARCH_ANSWER, OperationKind,
    OperationProgress, ProgressStage, ScopeFilter, SortKey, StatusFilter,
    WINGET_UNAVAILABLE_MISSING, WINGET_UNAVAILABLE_TOO_OLD, sort_choice_from_index,
    sort_choice_index,
};
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::rc::Rc;
use std::sync::Arc;
use windows_reactor::*;

const COL_CHECK_WIDTH: f64 = 34.0;
const COL_VERSION_WIDTH: f64 = 168.0;
const SOURCE_ICON_SIZE: f64 = 18.0;
/// Room for the manager badge, its gap and a name such as `powershell7`.
const COL_SOURCE_WIDTH: f64 = 142.0;
const COL_ACTIONS_WIDTH: f64 = 198.0;

/// Compact filter control widths leaving generous width for the search box at 980 DIP.
const FILTER_SOURCE_MIN_WIDTH: f64 = 144.0;
const FILTER_SCOPE_WIDTH: f64 = 152.0;
const FILTER_SORT_WIDTH: f64 = 192.0;

const GLYPH_SEARCH: &str = "\u{E721}";
const GLYPH_HISTORY: &str = "\u{E81C}";
const GLYPH_SETTINGS: &str = "\u{E713}";
const GLYPH_SYNC: &str = "\u{E72C}";
const GLYPH_DELETE: &str = "\u{E74D}";
const GLYPH_IGNORE: &str = "\u{E7B3}";
const GLYPH_CANCEL: &str = "\u{E711}";
const GLYPH_MORE: &str = "\u{E712}";
const GLYPH_FILTER: &str = "\u{E71C}";
const GLYPH_CHEVRON_DOWN: &str = "\u{E70D}";
const GLYPH_UPDATE: &str = "\u{E777}";
const GLYPH_WARNING: &str = "\u{E7BA}";
const GLYPH_STORE: &str = "\u{E719}";
const GLYPH_APPS: &str = "\u{E71D}";
const GLYPH_CLOCK: &str = "\u{E823}";
const GLYPH_PACKAGE: &str = "\u{E7B8}";

/// Muted Fluent-compatible palette with >5:1 contrast against white monogram text
/// in both Light and Dark themes.
const MONOGRAM_PALETTE: [(u8, u8, u8); 8] = [
    (0x2B, 0x5B, 0x84),
    (0x1E, 0x6F, 0x5C),
    (0x5B, 0x4B, 0x8A),
    (0x8C, 0x4A, 0x32),
    (0x2E, 0x6B, 0x4E),
    (0x7A, 0x49, 0x6E),
    (0x3B, 0x69, 0x78),
    (0x7D, 0x5A, 0x2B),
];

/// What a package row needs from the page. It owns its sender and copies, so the table can
/// build rows later, when the virtualized list realizes them, not only during `view`.
#[derive(Clone)]
struct RowScope {
    sender: LocalSender<Message>,
    t: &'static powerkit_core::locale::Strings,
    layout: TableLayout,
    interactive: bool,
    compact: bool,
    show_ids: bool,
    show_dates: bool,
    total: usize,
    sort_by: SortKey,
}

impl RowScope {
    fn message(&self, message: Message) -> Callback<()> {
        self.sender.message(message)
    }

    fn callback<T>(&self, map: impl Fn(T) -> Message + 'static) -> Callback<T> {
        self.sender.callback(map)
    }
}

/// One item of the package table, in display order. Rows refer to the snapshot by index.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TableEntry {
    /// Group heading above the update or installed block; `count` is the rows it covers.
    Divider {
        updates: bool,
        count: usize,
    },
    Row(usize),
    /// Notice below the rows when the list was cut at `MAX_VISIBLE_PACKAGES`.
    Truncated,
}

/// Lays out dividers and rows. Dividers appear only in the unified installed list and
/// only when some package has an actionable update.
fn table_entries(packages: &[PackageRow], grouped: bool, truncated: bool) -> Vec<TableEntry> {
    let updatable = packages.iter().filter(|row| row.actionable_update).count();
    let regular = packages.len() - updatable;
    let grouped = grouped && updatable > 0;
    let mut entries = Vec::with_capacity(packages.len() + 3);
    let (mut shown_updates, mut shown_installed) = (false, false);
    for (index, package) in packages.iter().enumerate() {
        if grouped {
            if package.actionable_update && !shown_updates {
                shown_updates = true;
                entries.push(TableEntry::Divider {
                    updates: true,
                    count: updatable,
                });
            } else if !package.actionable_update && !shown_installed {
                shown_installed = true;
                entries.push(TableEntry::Divider {
                    updates: false,
                    count: regular,
                });
            }
        }
        entries.push(TableEntry::Row(index));
    }
    if truncated {
        entries.push(TableEntry::Truncated);
    }
    entries
}

/// Stable identity of an item; the virtualized list reuses realized items by this key.
fn entry_key(entry: TableEntry, packages: &[PackageRow]) -> String {
    match entry {
        TableEntry::Divider { updates: true, .. } => "grp-updates".to_string(),
        TableEntry::Divider { updates: false, .. } => "grp-installed".to_string(),
        TableEntry::Row(index) => {
            let key = &packages[index].key;
            format!("{}|{}|{}", key.manager.as_str(), key.source, key.id)
        }
        TableEntry::Truncated => "truncated".to_string(),
    }
}

/// The breakpoints are for the client area remaining after the navigation rail.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct TableLayout {
    badges: bool,
    source: bool,
    version: bool,
}

impl TableLayout {
    fn new(width: f64) -> Self {
        Self {
            badges: width >= 1080.0,
            source: width >= 890.0,
            version: width >= 730.0,
        }
    }

    fn columns(self) -> [GridLength; 5] {
        [
            GridLength::Pixel(COL_CHECK_WIDTH),
            GridLength::STAR,
            GridLength::Pixel(if self.version { COL_VERSION_WIDTH } else { 0.0 }),
            GridLength::Pixel(if self.source { COL_SOURCE_WIDTH } else { 0.0 }),
            GridLength::Pixel(COL_ACTIONS_WIDTH),
        ]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RowAction {
    Operation(RowOperation),
    Store,
    Update,
}

// Package names and the overflow menu already open the inspector.
fn row_action(row: &PackageRow) -> Option<RowAction> {
    if let Some(operation) = row.operation {
        Some(RowAction::Operation(operation))
    } else if row.store_managed {
        Some(RowAction::Store)
    } else if row.actionable_update && !row.key.is_own_package() {
        Some(RowAction::Update)
    } else {
        None
    }
}

fn adaptive_label(glyph: &str, label: &str, compact: bool) -> View {
    if compact {
        sized_icon(glyph, 14.0)
    } else {
        icon_label(glyph, label)
    }
}

/// WinUI can leave a dash in an unchecked box. Cover only the glyph, never
/// the native input, so keyboard focus, pointer states and UI Automation work.
/// The Fluent template puts a 20 DIP box and an 8 DIP gap before the content.
pub(super) fn selection_box(
    name: &str,
    checked: bool,
    enabled: bool,
    on_change: Callback<bool>,
    caption: Option<View>,
) -> View {
    const BOX: f64 = 20.0;
    const GAP: f64 = 8.0;
    const INSET: f64 = 3.0;
    let interior = Border::new()
        .width(BOX - 2.0 * INSET)
        .height(BOX - 2.0 * INSET)
        .margin(Thickness::new(INSET - BOX - GAP, 0.0, 0.0, 0.0))
        .corner_radius(CornerRadius::uniform(2.0))
        .background(ThemeBrush::SolidBackground)
        .horizontal_alignment(HorizontalAlignment::Left)
        .vertical_alignment(VerticalAlignment::Center)
        .opacity(if checked { 0.0 } else { 1.0 });
    CheckBox::new()
        .min_width(32.0)
        .vertical_alignment(VerticalAlignment::Center)
        .automation_name(name)
        .is_checked(checked)
        .is_enabled(enabled)
        .on_is_checked_changed(on_change)
        .content(
            Grid::new()
                .min_height(BOX)
                .children((interior, caption.unwrap_or_else(View::empty))),
        )
}

impl Shell {
    // A scrim stops pointer input. Disable covered controls as well so keyboard
    // traversal cannot invoke a hidden action or change the installed filters.
    fn installed_interactive(&self) -> bool {
        matches!(self.snapshot.power_store.drawer, DrawerView::Hidden)
    }

    pub(super) fn power_store_pane(&self, context: &ViewContext<Self>) -> View {
        let sticky_top = StackPanel::new()
            .grid_row(0)
            .margin(Thickness::new(24.0, 16.0, 24.0, 0.0))
            .spacing(8.0)
            .children((
                self.power_store_header_bar(context),
                self.power_store_toolbar(context),
                self.power_store_table_header(context),
            ));
        let table_scroll = ScrollViewer::new()
            .grid_row(1)
            .horizontal_scroll_bar_visibility(ScrollBarVisibility::Disabled)
            .content(self.power_store_table_body(context));
        let main = Grid::new()
            .rows([GridLength::Auto, GridLength::STAR])
            .children((sticky_top, table_scroll));
        let mut layers = vec![KeyedView::new("main", main)];
        if let Some(drawer) = self.power_store_drawer_overlay(context) {
            layers.push(KeyedView::new("drawer", drawer));
        }
        if let Some(confirm) = &self.snapshot.power_store.confirmation {
            layers.push(KeyedView::new(
                format!("confirmation-{}", confirm.id),
                self.power_store_confirmation(context, confirm),
            ));
        }
        Grid::new().keyed_children(layers)
    }

    fn power_store_header_bar(&self, context: &ViewContext<Self>) -> View {
        let store = &self.snapshot.power_store;
        let t = self.t();
        let labels = self.snapshot.ui_language.store_drawer();
        let compact = self.store_width < 840.0;
        let busy =
            matches!(store.status, Status::Loading) || store.refreshing || store.check.checking;

        let mut queue_summary = labels.activity.to_owned();
        if let Some(op) = &store.op.running {
            let stage = power_store_row_label(t, op.kind, store.op.progress, store.op.cancelling);
            queue_summary = format!("{stage} · {}", op.name);
        }
        if store.op.pending > 0 {
            let pending = t.power_store_queue_pending_count(store.op.pending);
            queue_summary = if store.op.running.is_some() {
                format!("{pending} · {queue_summary}")
            } else {
                pending
            };
        }
        let queue_label = if compact {
            let count = store.op.pending + usize::from(store.op.running.is_some());
            if count == 0 {
                String::new()
            } else {
                count.to_string()
            }
        } else {
            queue_summary.clone()
        };
        let activity = Button::new()
            .is_enabled(self.installed_interactive())
            .grid_column(1)
            .style(ButtonStyle::Subtle)
            .horizontal_alignment(HorizontalAlignment::Right)
            .automation_name(queue_summary.clone())
            .on_click(context.message(Message::PowerStore(Action::ToggleHistoryDrawer)))
            .content(
                Grid::new()
                    .columns([GridLength::Auto, GridLength::STAR])
                    .column_spacing(6.0)
                    .children((
                        StackPanel::new()
                            .vertical_alignment(VerticalAlignment::Center)
                            .children((sized_icon(GLYPH_HISTORY, 14.0),)),
                        TextBlock::new()
                            .grid_column(1)
                            .text(queue_label)
                            .text_trimming(TextTrimming::CharacterEllipsis)
                            .max_lines(1),
                    )),
            )
            .tooltip(queue_summary);
        let header = Grid::new()
            .height(36.0)
            .columns([
                GridLength::Auto,
                GridLength::STAR,
                GridLength::Auto,
                GridLength::Auto,
            ])
            .column_spacing(8.0)
            .children((
                settings_ui::heading(t.power_store_title, 24.0)
                    .vertical_alignment(VerticalAlignment::Center),
                activity,
                Button::new()
                    .is_enabled(self.installed_interactive())
                    .grid_column(2)
                    .element_ref(&self.catalogue.opener)
                    .style(ButtonStyle::Accent)
                    .on_click(context.message(Message::PowerStore(Action::OpenDiscover)))
                    .content(icon_label(GLYPH_SEARCH, t.power_store_discover_button)),
                Button::new()
                    .is_enabled(self.installed_interactive())
                    .grid_column(3)
                    .style(ButtonStyle::Subtle)
                    .automation_name(t.power_store_settings)
                    .on_click(context.message(Message::PowerStore(Action::ToggleSettingsDrawer)))
                    .content(adaptive_label(
                        GLYPH_SETTINGS,
                        t.power_store_settings,
                        compact,
                    ))
                    .tooltip(t.power_store_settings),
            ));
        // Content changes inside these two fixed slots, never above the filter bar.
        let progress = ProgressBar::new()
            .height(2.0)
            .is_indeterminate(busy)
            .value(0.0)
            .opacity(if busy { 1.0 } else { 0.0 });
        StackPanel::new().spacing(2.0).children((
            header,
            self.power_store_status_line(context),
            progress,
        ))
    }

    fn power_store_status_line(&self, context: &ViewContext<Self>) -> View {
        let store = &self.snapshot.power_store;
        let t = self.t();
        let mut exact_time = None;
        let (text, error, dismiss) = if let Some(problem) = &store.problem {
            let label = if let Some(kind) = problem.kind {
                format!(
                    "{} · {} · {}",
                    problem.name,
                    power_store_operation_name(t, kind),
                    t.power_store_operation_failed
                )
            } else if !store.installed_issues.is_empty()
                && problem.message == store.installed_issues.join("\n")
            {
                let sources = super::store_catalogue::issue_sources(&store.installed_issues);
                if sources.is_empty() {
                    t.power_store_partial_failure.to_string()
                } else {
                    format!("{} · {sources}", t.power_store_partial_failure)
                }
            } else {
                format!(
                    "{} · {}",
                    t.power_store_failed,
                    error_summary(list_error_text(t, &problem.message))
                )
            };
            (label, true, Some(Action::DismissProblem))
        } else if let Some(notice) = &store.notice {
            (
                power_store_notice(t, notice),
                notice_is_error(notice),
                Some(Action::DismissNotice),
            )
        } else {
            let description = if store.refreshing && store.from_cache {
                t.power_store_refreshing_cached.to_owned()
            } else if store.refreshing {
                t.power_store_refreshing.to_owned()
            } else if matches!(store.status, Status::Loading) {
                t.power_store_loading.to_owned()
            } else if store.check.checking {
                t.power_store_checking.to_owned()
            } else if let Some(time) = store.check.last_checked_text(self.snapshot.ui_language) {
                exact_time = store.check.last_checked.as_deref();
                format!("{} · {}", t.power_store_last_checked, time)
            } else {
                String::new()
            };
            let mut text = format!(
                "{} ({})",
                t.power_store_group_installed, store.total_installed
            );
            if !description.is_empty() {
                text.push_str("   ·   ");
                text.push_str(&description);
            }
            (text, false, None)
        };
        let label = TextBlock::new()
            .text(text)
            .font_size(12.5)
            .max_lines(1)
            .text_trimming(TextTrimming::CharacterEllipsis)
            .vertical_alignment(VerticalAlignment::Center);
        let label = if error {
            label.foreground(ThemeBrush::SystemCritical)
        } else {
            label.opacity(0.78)
        };
        let label: View = if let Some(stamp) = exact_time {
            label.tooltip(format!("{} · {stamp}", t.power_store_last_checked))
        } else {
            label.into()
        };
        let mut items = vec![KeyedView::new("status", label)];
        if store.problem.is_some() {
            items.push(KeyedView::new(
                "history",
                Button::new()
                    .is_enabled(self.installed_interactive())
                    .grid_column(1)
                    .style(ButtonStyle::Subtle)
                    .on_click(context.message(Message::PowerStore(Action::ShowProblem)))
                    .content(t.power_store_history),
            ));
        }
        if let Some(action) = dismiss {
            items.push(KeyedView::new(
                "close",
                Button::new()
                    .is_enabled(self.installed_interactive())
                    .grid_column(2)
                    .style(ButtonStyle::Subtle)
                    .automation_name(t.power_store_close)
                    .on_click(context.message(Message::PowerStore(action)))
                    .content(sized_icon(GLYPH_CANCEL, 11.0))
                    .tooltip(t.power_store_close),
            ));
        }
        Grid::new()
            .height(32.0)
            .columns([GridLength::STAR, GridLength::Auto, GridLength::Auto])
            .keyed_children(items)
    }

    fn power_store_confirmation(
        &self,
        context: &ViewContext<Self>,
        confirm: &powerkit_app::controller::power_store::Confirmation,
    ) -> View {
        let t = self.t();
        let labels = self.snapshot.ui_language.store_drawer();
        let mut lines = Vec::new();
        for target in &confirm.targets {
            lines.push(
                TextBlock::new()
                    .text(&target.name)
                    .font_weight(FontWeight::SEMI_BOLD)
                    .text_wrapping(TextWrapping::Wrap)
                    .into(),
            );
            lines.push(settings_ui::caption(&format!(
                "{} · {} · {}",
                power_store_operation_name(t, target.kind),
                target.key.source,
                target.key.id
            )));
            if confirm.retry {
                let opt = &target.options;
                let scope = opt
                    .scope
                    .as_deref()
                    .map(|scope| t.power_store_scope_label(scope));
                let manager = target.key.manager;
                let installing = target.kind != OperationKind::Uninstall;
                for (supported, label, value) in [
                    (manager.supports_default_scope(), t.power_store_scope, scope),
                    (
                        installing && manager.supports_default_architecture(),
                        t.power_store_architecture,
                        opt.architecture.as_deref(),
                    ),
                    (
                        installing && manager.supports_version(),
                        t.power_store_version,
                        opt.version.as_deref(),
                    ),
                    (
                        installing && manager.supports_extra_args(),
                        t.power_store_extra_args,
                        opt.extra_args.as_deref(),
                    ),
                ] {
                    if !supported {
                        continue;
                    }
                    lines.push(settings_ui::caption(&format!(
                        "{} · {}",
                        label,
                        value.unwrap_or(t.power_store_default)
                    )));
                }
            }
        }
        let id = confirm.id;
        let title = if confirm.retry {
            t.power_store_confirm_retry
        } else if confirm.targets.len() == 1 {
            t.power_store_confirm_remove_one
        } else {
            t.power_store_confirm_remove
        };
        ContentDialog::new()
            .is_open(true)
            .title(if confirm.targets.len() > 1 {
                format!("{} ({})", title, confirm.targets.len())
            } else {
                title.to_owned()
            })
            .primary_button_text(if confirm.kind == OperationKind::Uninstall {
                t.power_store_uninstall
            } else {
                labels.retry
            })
            .close_button_text(t.power_store_cancel)
            .is_primary_button_enabled(!confirm.targets.is_empty())
            .on_closed(context.callback(move |result| {
                Message::PowerStore(if result == ContentDialogResult::Primary {
                    Action::Confirm(id)
                } else {
                    Action::CancelConfirmation
                })
            }))
            .content(
                ScrollViewer::new()
                    .max_height(230.0)
                    .horizontal_scroll_bar_visibility(ScrollBarVisibility::Disabled)
                    .content(settings_ui::stack(lines, 6.0)),
            )
    }

    fn power_store_error_card(&self, context: &ViewContext<Self>) -> Option<View> {
        let t = self.t();
        let (title, detail, offer_settings) = match &self.snapshot.power_store.status {
            Status::Unavailable(message) => match message.as_str() {
                WINGET_UNAVAILABLE_MISSING => (
                    t.power_store_unavailable_missing,
                    t.power_store_unavailable_missing_detail,
                    false,
                ),
                WINGET_UNAVAILABLE_TOO_OLD => (
                    t.power_store_unavailable_too_old,
                    t.power_store_unavailable_too_old_detail,
                    false,
                ),
                NO_MANAGERS_AVAILABLE => (
                    t.power_store_no_managers,
                    t.power_store_no_managers_detail,
                    true,
                ),
                _ => (t.power_store_unavailable, message.as_str(), false),
            },
            Status::Failed(message) => (t.power_store_failed, list_error_text(t, message), false),
            _ => return None,
        };

        let action: View = if offer_settings {
            Button::new()
                .is_enabled(self.installed_interactive())
                .grid_column(2)
                .style(ButtonStyle::Accent)
                .vertical_alignment(VerticalAlignment::Center)
                .on_click(context.message(Message::PowerStore(Action::ToggleSettingsDrawer)))
                .content(icon_label(GLYPH_SETTINGS, t.power_store_settings))
        } else {
            StackPanel::new().grid_column(2).into()
        };

        Some(
            Border::new()
                .background(ThemeBrush::SystemCriticalBackground)
                .border_brush(ThemeBrush::SystemCritical)
                .border_thickness(Thickness::uniform(1.0))
                .corner_radius(CornerRadius::uniform(8.0))
                .padding(Thickness::xy(14.0, 12.0))
                .content(
                    Grid::new()
                        .columns([GridLength::Auto, GridLength::STAR, GridLength::Auto])
                        .column_spacing(12.0)
                        .children((
                            StackPanel::new()
                                .grid_column(0)
                                .vertical_alignment(VerticalAlignment::Center)
                                .children((sized_icon(GLYPH_WARNING, 18.0),)),
                            StackPanel::new()
                                .grid_column(1)
                                .spacing(2.0)
                                .vertical_alignment(VerticalAlignment::Center)
                                .children((
                                    TextBlock::new()
                                        .text(title)
                                        .font_size(14.5)
                                        .font_weight(FontWeight::SEMI_BOLD)
                                        .foreground(ThemeBrush::SystemCritical)
                                        .text_wrapping(TextWrapping::Wrap),
                                    settings_ui::caption(detail),
                                )),
                            action,
                        )),
                ),
        )
    }

    fn power_store_toolbar(&self, context: &ViewContext<Self>) -> View {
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
                let item_content = StackPanel::new()
                    .orientation(Orientation::Horizontal)
                    .spacing(8.0)
                    .vertical_alignment(VerticalAlignment::Center)
                    .children((
                        source_badge_icon(source, 16.0),
                        TextBlock::new()
                            .text(source.as_str())
                            .vertical_alignment(VerticalAlignment::Center),
                    ));
                selection_box(
                    source,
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

    fn power_store_table_header(&self, context: &ViewContext<Self>) -> View {
        let store = &self.snapshot.power_store;
        let t = self.t();
        let layout = TableLayout::new(self.store_width);
        let header_text = |label: &str, right: bool| {
            TextBlock::new()
                .text(label)
                .font_size(12.0)
                .font_weight(FontWeight::SEMI_BOLD)
                .opacity(0.72)
                .vertical_alignment(VerticalAlignment::Center)
                .horizontal_alignment(if right {
                    HorizontalAlignment::Right
                } else {
                    HorizontalAlignment::Left
                })
        };

        let mut app_header_label = if store.truncated {
            format!(
                "{} ({}/{})",
                t.power_store_col_app,
                store.packages.len(),
                store.visible_count
            )
        } else if store.visible_count > 0 {
            format!("{} ({})", t.power_store_col_app, store.visible_count)
        } else {
            t.power_store_col_app.to_string()
        };
        if store.query.sort_by == SortKey::Name {
            app_header_label.push_str(if store.query.sort_ascending {
                " ↑"
            } else {
                " ↓"
            });
        }

        Border::new()
            .background(ThemeBrush::SolidBackground)
            .border_brush(ThemeBrush::CardStroke)
            .border_thickness(Thickness::uniform(1.0))
            .corner_radius(CornerRadius::new(8.0, 8.0, 0.0, 0.0))
            .padding(Thickness::xy(14.0, 7.0))
            .content(
                Grid::new()
                    .columns(layout.columns())
                    .column_spacing(12.0)
                    .children((
                        if store.selected_visible_count > 0 && !store.all_visible_selected {
                            Button::new()
                                .is_enabled(self.installed_interactive())
                                .grid_column(0)
                                .width(32.0)
                                .height(32.0)
                                .style(ButtonStyle::Subtle)
                                .automation_name(t.power_store_partial)
                                .on_click(context.message(Message::PowerStore(
                                    Action::SetSelectAllVisible(true),
                                )))
                                .content(
                                    TextBlock::new()
                                        .text("−")
                                        .font_size(18.0)
                                        .font_weight(FontWeight::SEMI_BOLD),
                                )
                                .tooltip(t.power_store_partial)
                        } else {
                            selection_box(
                                t.power_store_select_visible,
                                store.all_visible_selected,
                                self.installed_interactive() && !store.packages.is_empty(),
                                context.callback(|checked| {
                                    Message::PowerStore(Action::SetSelectAllVisible(checked))
                                }),
                                None,
                            )
                            .tooltip(t.power_store_select_visible)
                        },
                        Button::new()
                            .is_enabled(self.installed_interactive())
                            .grid_column(1)
                            .style(ButtonStyle::Subtle)
                            .horizontal_alignment(HorizontalAlignment::Left)
                            .on_click(
                                context.message(Message::PowerStore(Action::SetSortKey(
                                    SortKey::Name,
                                ))),
                            )
                            .content(header_text(&app_header_label, false)),
                        header_text(
                            if layout.version {
                                t.power_store_version
                            } else {
                                ""
                            },
                            false,
                        )
                        .grid_column(2),
                        header_text(
                            if layout.source {
                                t.power_store_source
                            } else {
                                ""
                            },
                            false,
                        )
                        .grid_column(3),
                        header_text(t.power_store_col_actions, true).grid_column(4),
                    )),
            )
    }

    fn power_store_table_body(&self, context: &ViewContext<Self>) -> View {
        let store = &self.snapshot.power_store;
        let t = self.t();
        let margin = Thickness::new(24.0, 0.0, 24.0, 20.0);

        if store.packages.is_empty() {
            let empty_content: View = if let Some(error) = self.power_store_error_card(context) {
                error
            } else if matches!(store.status, Status::Loading) {
                StackPanel::new()
                    .spacing(12.0)
                    .horizontal_alignment(HorizontalAlignment::Center)
                    .children((
                        ProgressRing::new()
                            .width(28.0)
                            .height(28.0)
                            .is_active(true)
                            .is_indeterminate(true)
                            .horizontal_alignment(HorizontalAlignment::Center),
                        TextBlock::new()
                            .text(t.power_store_loading)
                            .font_weight(FontWeight::SEMI_BOLD)
                            .horizontal_alignment(HorizontalAlignment::Center),
                        TextBlock::new()
                            .text(t.power_store_lead)
                            .font_size(12.5)
                            .opacity(0.72)
                            .text_wrapping(TextWrapping::Wrap)
                            .horizontal_alignment(HorizontalAlignment::Center),
                    ))
            } else {
                let filtered = !store.query.filter_text.is_empty()
                    || !store.query.sources.is_empty()
                    || store.query.status != StatusFilter::All
                    || store.query.scope != ScopeFilter::All;
                let glyph = if filtered {
                    GLYPH_SEARCH
                } else {
                    GLYPH_PACKAGE
                };
                StackPanel::new()
                    .spacing(10.0)
                    .horizontal_alignment(HorizontalAlignment::Center)
                    .children((
                        StackPanel::new()
                            .opacity(0.45)
                            .horizontal_alignment(HorizontalAlignment::Center)
                            .children((sized_icon(glyph, 32.0),)),
                        TextBlock::new()
                            .text(t.power_store_empty)
                            .font_size(14.5)
                            .font_weight(FontWeight::SEMI_BOLD)
                            .horizontal_alignment(HorizontalAlignment::Center),
                        Button::new()
                            .is_enabled(self.installed_interactive())
                            .horizontal_alignment(HorizontalAlignment::Center)
                            .on_click(context.message(Message::PowerStore(if filtered {
                                Action::ResetFilters
                            } else {
                                Action::ToggleSettingsDrawer
                            })))
                            .content(if filtered {
                                t.power_store_reset_filters
                            } else {
                                t.power_store_settings
                            }),
                    ))
            };
            return Border::new()
                .margin(margin)
                .background(ThemeBrush::CardBackground)
                .border_brush(ThemeBrush::CardStroke)
                .border_thickness(Thickness::new(1.0, 0.0, 1.0, 1.0))
                .corner_radius(CornerRadius::new(0.0, 0.0, 8.0, 8.0))
                .padding(Thickness::xy(24.0, 44.0))
                .content(empty_content);
        }

        let entries = table_entries(
            &store.packages,
            store.query.status == StatusFilter::All,
            store.truncated,
        );
        let keys: Rc<[String]> = entries
            .iter()
            .map(|entry| entry_key(*entry, &store.packages))
            .collect();
        let mut hasher = DefaultHasher::new();
        keys.hash(&mut hasher);
        let key_revision = hasher.finish();

        let scope = RowScope {
            sender: context.sender(),
            t,
            layout: TableLayout::new(self.store_width),
            interactive: self.installed_interactive(),
            compact: store.compact_rows,
            show_dates: store.show_dates,
            show_ids: store.show_ids,
            total: store.visible_count,
            sort_by: store.query.sort_by,
        };
        let packages = Rc::clone(&store.packages);
        let entries: Rc<[TableEntry]> = entries.into();
        let count = entries.len();
        let source = VirtualSource::new(
            key_revision,
            count,
            move |index: usize| keys[index].clone(),
            move |index: usize| {
                Self::table_item(&scope, entries[index], &packages, index + 1 == count)
            },
        );
        ItemsRepeater::new()
            .virtual_source(source)
            .margin(margin)
            .into()
    }

    /// Builds one realized item of the table. Takes no `self`: it runs after `view`, from the
    /// virtualized list, so everything it needs comes from `scope` and the shared rows.
    fn table_item(
        scope: &RowScope,
        entry: TableEntry,
        packages: &[PackageRow],
        is_last: bool,
    ) -> View {
        let t = scope.t;
        let item = match entry {
            TableEntry::Divider { updates, count } => {
                let label = if updates {
                    t.power_store_group_updates
                } else {
                    t.power_store_group_installed
                };
                group_divider(label, count, updates)
            }
            // A row is last only when no truncation notice follows it.
            TableEntry::Row(index) => Self::power_store_table_row(scope, &packages[index], is_last),
            TableEntry::Truncated => Border::new()
                .background(ThemeBrush::CardBackground)
                .border_brush(ThemeBrush::CardStroke)
                .border_thickness(Thickness::new(1.0, 0.0, 1.0, 1.0))
                .corner_radius(CornerRadius::new(0.0, 0.0, 8.0, 8.0))
                .padding(Thickness::xy(14.0, 10.0))
                .content(settings_ui::caption(&truncation_text(
                    t,
                    packages.len(),
                    scope.total,
                ))),
        };
        fill_item_width(item)
    }

    fn power_store_table_row(context: &RowScope, package: &PackageRow, is_last: bool) -> View {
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
        if package.unchecked && !package.store_managed && !own {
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
            package.key.source.as_str()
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
                    context.interactive,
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
        let own = package.key.is_own_package();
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
        if package.installed && !own && !package.store_managed {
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

fn truncation_text(t: &powerkit_core::locale::Strings, shown: usize, total: usize) -> String {
    t.power_store_truncated
        .replace("{shown}", &shown.to_string())
        .replace("{total}", &total.to_string())
}

fn action_line(left: View, buttons: Vec<View>) -> View {
    Grid::new()
        .columns([GridLength::STAR, GridLength::Auto])
        .column_spacing(8.0)
        .children((
            Grid::new()
                .vertical_alignment(VerticalAlignment::Center)
                .children((left,)),
            StackPanel::new()
                .grid_column(1)
                .vertical_alignment(VerticalAlignment::Center)
                .children((button_row(buttons),)),
        ))
}

const LOGO_TILE_SIZE: f64 = 32.0;

#[derive(Clone, Copy)]
enum BadgeTone {
    Muted,
    Warning,
    Subtle,
}

fn row_pill_badge(label: &str, tone: BadgeTone) -> View {
    match tone {
        BadgeTone::Muted => Border::new()
            .corner_radius(CornerRadius::uniform(4.0))
            .padding(Thickness::xy(6.0, 1.0))
            .background(Color::rgb(0x6E, 0x6E, 0x6E))
            .vertical_alignment(VerticalAlignment::Center)
            .content(
                TextBlock::new()
                    .text(label)
                    .font_size(10.5)
                    .font_weight(FontWeight::SEMI_BOLD)
                    .foreground(Color::rgb(0xFF, 0xFF, 0xFF)),
            ),
        BadgeTone::Warning => Border::new()
            .corner_radius(CornerRadius::uniform(4.0))
            .padding(Thickness::xy(6.0, 1.0))
            .background(Color::rgb(0x9A, 0x67, 0x00))
            .vertical_alignment(VerticalAlignment::Center)
            .content(
                TextBlock::new()
                    .text(label)
                    .font_size(10.5)
                    .font_weight(FontWeight::SEMI_BOLD)
                    .foreground(Color::rgb(0xFF, 0xFF, 0xFF)),
            ),
        BadgeTone::Subtle => Border::new()
            .corner_radius(CornerRadius::uniform(4.0))
            .padding(Thickness::xy(6.0, 1.0))
            .background(ThemeBrush::SolidBackground)
            .border_brush(ThemeBrush::CardStroke)
            .border_thickness(Thickness::uniform(1.0))
            .vertical_alignment(VerticalAlignment::Center)
            .content(TextBlock::new().text(label).font_size(10.5).opacity(0.8)),
    }
}

fn accent_bar(height: f64) -> Border {
    Border::new()
        .width(3.0)
        .height(height)
        .corner_radius(CornerRadius::uniform(2.0))
        .background(ThemeBrush::Accent)
        .vertical_alignment(VerticalAlignment::Center)
}

fn monogram_color(name: &str) -> Color {
    let mut hasher = DefaultHasher::new();
    name.to_ascii_lowercase().hash(&mut hasher);
    let (r, g, b) = MONOGRAM_PALETTE[(hasher.finish() as usize) % MONOGRAM_PALETTE.len()];
    Color::rgb(r, g, b)
}

/// Framed square package logo tile, or a deterministic muted-Fluent monogram tile when
/// no local or remote icon has loaded yet.
pub(super) fn package_logo_tile(name: &str, icon: Option<&Arc<[u8]>>, tile_size: f64) -> View {
    let radius = (tile_size * 0.22).round().max(6.0);
    match icon {
        Some(png) => {
            let inner = (tile_size - 8.0).max(16.0);
            Border::new()
                .width(tile_size)
                .height(tile_size)
                .corner_radius(CornerRadius::uniform(radius))
                .background(ThemeBrush::SolidBackground)
                .border_brush(ThemeBrush::CardStroke)
                .border_thickness(Thickness::uniform(1.0))
                .content(
                    Image::new()
                        .width(inner)
                        .height(inner)
                        .stretch(Stretch::Uniform)
                        .horizontal_alignment(HorizontalAlignment::Center)
                        .vertical_alignment(VerticalAlignment::Center)
                        .source_data(EncodedImage::new(Arc::clone(png))),
                )
        }
        None => {
            let initial: String = name
                .chars()
                .find(|c| c.is_alphanumeric())
                .map(|c| c.to_uppercase().collect())
                .unwrap_or_else(|| "?".into());
            Border::new()
                .width(tile_size)
                .height(tile_size)
                .corner_radius(CornerRadius::uniform(radius))
                .background(monogram_color(name))
                .content(
                    TextBlock::new()
                        .text(initial)
                        .font_size((tile_size * 0.42).round().max(12.0))
                        .font_weight(FontWeight::SEMI_BOLD)
                        .foreground(Color::rgb(0xFF, 0xFF, 0xFF))
                        .horizontal_alignment(HorizontalAlignment::Center)
                        .vertical_alignment(VerticalAlignment::Center),
                )
        }
    }
}

/// Maps a source filter string to its package manager logo or a Fluent glyph.
fn source_badge_icon(source: &str, size: f64) -> View {
    match source.to_ascii_lowercase().as_str() {
        "winget" => manager_icon(ManagerKind::WinGet, size),
        "msstore" => sized_icon(GLYPH_STORE, size - 2.0),
        "scoop" => manager_icon(ManagerKind::Scoop, size),
        "chocolatey" => manager_icon(ManagerKind::Chocolatey, size),
        "npm" => manager_icon(ManagerKind::Npm, size),
        "pip" => manager_icon(ManagerKind::Pip, size),
        "cargo" => manager_icon(ManagerKind::Cargo, size),
        "dotnet" => manager_icon(ManagerKind::DotnetTool, size),
        "powershell" => manager_icon(ManagerKind::PowerShell, size),
        "powershell7" => manager_icon(ManagerKind::PowerShell7, size),
        "vcpkg" => manager_icon(ManagerKind::Vcpkg, size),
        _ => sized_icon(GLYPH_APPS, size - 2.0),
    }
}

fn power_store_sort_label(t: &powerkit_core::locale::Strings, key: SortKey) -> &'static str {
    match key {
        SortKey::Name => t.power_store_sort_name,
        SortKey::Id => t.power_store_sort_id,
        SortKey::InstalledDate => t.power_store_sort_installed,
        SortKey::UpdatedDate => t.power_store_sort_updated,
    }
}

fn group_divider(label: &str, count: usize, updates: bool) -> View {
    let count_badge: View = if updates {
        Border::new()
            .corner_radius(CornerRadius::uniform(9.0))
            .padding(Thickness::xy(8.0, 1.0))
            .background(ThemeBrush::CardBackground)
            .border_brush(ThemeBrush::Accent)
            .border_thickness(Thickness::uniform(1.0))
            .vertical_alignment(VerticalAlignment::Center)
            .content(
                TextBlock::new()
                    .text(count.to_string())
                    .font_size(11.0)
                    .font_weight(FontWeight::SEMI_BOLD)
                    .foreground(ThemeBrush::AccentText),
            )
    } else {
        Border::new()
            .corner_radius(CornerRadius::uniform(9.0))
            .padding(Thickness::xy(7.0, 1.0))
            .background(ThemeBrush::CardBackground)
            .border_brush(ThemeBrush::CardStroke)
            .border_thickness(Thickness::uniform(1.0))
            .vertical_alignment(VerticalAlignment::Center)
            .content(
                TextBlock::new()
                    .text(count.to_string())
                    .font_size(11.0)
                    .opacity(0.75),
            )
    };

    let content: View = if updates {
        StackPanel::new()
            .orientation(Orientation::Horizontal)
            .spacing(8.0)
            .vertical_alignment(VerticalAlignment::Center)
            .children((
                accent_bar(14.0),
                sized_icon(GLYPH_UPDATE, 12.0),
                TextBlock::new()
                    .text(label)
                    .font_size(12.0)
                    .font_weight(FontWeight::SEMI_BOLD)
                    .foreground(ThemeBrush::AccentText)
                    .vertical_alignment(VerticalAlignment::Center),
                count_badge,
            ))
    } else {
        StackPanel::new()
            .orientation(Orientation::Horizontal)
            .spacing(8.0)
            .vertical_alignment(VerticalAlignment::Center)
            .children((
                StackPanel::new()
                    .opacity(0.68)
                    .vertical_alignment(VerticalAlignment::Center)
                    .children((sized_icon(GLYPH_APPS, 12.0),)),
                TextBlock::new()
                    .text(label)
                    .font_size(12.0)
                    .font_weight(FontWeight::SEMI_BOLD)
                    .opacity(0.78)
                    .vertical_alignment(VerticalAlignment::Center),
                count_badge,
            ))
    };

    Border::new()
        .background(ThemeBrush::SolidBackground)
        .border_brush(ThemeBrush::CardStroke)
        .border_thickness(Thickness::new(1.0, 0.0, 1.0, 1.0))
        .padding(Thickness::xy(14.0, 7.0))
        .content(content)
}

/// Characters of a failure kept in the notice strip.
const ERROR_SUMMARY_MAX_CHARS: usize = 240;

/// First non-empty line of a failure, capped, for the notice strip. Package managers
/// can report a whole build log; History keeps the bounded log.
fn error_summary(error: &str) -> String {
    let line = error
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or_default();
    let multiline = error.trim().lines().count() > 1;
    let mut summary: String = line.chars().take(ERROR_SUMMARY_MAX_CHARS).collect();
    if multiline || line.chars().count() > ERROR_SUMMARY_MAX_CHARS {
        summary.push('…');
    }
    summary
}

pub(super) fn notice_is_error(notice: &Notice) -> bool {
    matches!(
        notice,
        Notice::ExportFailed(_)
            | Notice::ImportFailed(_)
            | Notice::OperationUnavailable
            | Notice::OptionsRejected
            | Notice::RefreshFailed(_)
    )
}

pub(super) fn power_store_notice(t: &powerkit_core::locale::Strings, notice: &Notice) -> String {
    match notice {
        Notice::Exported(count, path) => format!("{}: {count} · {path}", t.power_store_exported),
        Notice::ExportFailed(error) => format!("{}: {error}", t.power_store_export_failed),
        Notice::Imported(count) => format!("{}: {count}", t.power_store_imported),
        Notice::ImportFailed(path) => format!("{}: {path}", t.power_store_import_failed),
        Notice::OptionsSaved(id) => format!("{}: {id}", t.power_store_options_saved),
        Notice::OperationUnavailable => t.power_store_operation_unavailable.to_string(),
        Notice::OptionsRejected => t.power_store_options_rejected.to_string(),
        Notice::Copied(id) if id.is_empty() => t.power_store_copied.to_string(),
        Notice::Copied(id) => format!("{}: {id}", t.power_store_copied),
        Notice::RefreshFailed(error) => {
            format!(
                "{}: {}",
                t.power_store_refresh_failed,
                list_error_text(t, error)
            )
        }
    }
}

/// Words a list error, translating the sentinels the session reports.
pub(super) fn list_error_text<'a>(
    t: &'a powerkit_core::locale::Strings,
    message: &'a str,
) -> &'a str {
    match message {
        WINGET_UNAVAILABLE_MISSING => t.power_store_unavailable_missing,
        WINGET_UNAVAILABLE_TOO_OLD => t.power_store_unavailable_too_old,
        NO_MANAGERS_AVAILABLE => t.power_store_no_managers,
        NO_SEARCH_ANSWER => t.power_store_no_search_answer,
        LIST_WORKER_STOPPED => t.power_store_worker_stopped,
        _ => message,
    }
}

pub(super) fn power_store_operation_name(
    t: &powerkit_core::locale::Strings,
    kind: OperationKind,
) -> &'static str {
    match kind {
        OperationKind::Install => t.power_store_install,
        OperationKind::Update => t.power_store_update,
        OperationKind::Uninstall => t.power_store_uninstall,
    }
}

/// Row button caption for the running operation, for example "Updating %45".
pub(super) fn power_store_row_label(
    t: &powerkit_core::locale::Strings,
    kind: OperationKind,
    progress: Option<OperationProgress>,
    cancelling: bool,
) -> String {
    if cancelling {
        return t.power_store_cancelling.to_string();
    }
    let stage = match (kind, progress.map(|progress| progress.stage)) {
        // WinGet reports `Installing` for upgrades; call that "updating" for update rows.
        (OperationKind::Update, None | Some(ProgressStage::Installing)) => t.power_store_updating,
        (OperationKind::Install, None) => t.power_store_stage_installing,
        (OperationKind::Uninstall, None) => t.power_store_stage_uninstalling,
        (_, Some(stage)) => power_store_stage(t, stage),
    };
    match progress.and_then(|progress| progress.percent) {
        Some(percent) => format!("{stage} {}", t.percent(i32::from(percent))),
        None => stage.to_string(),
    }
}

fn power_store_stage(t: &powerkit_core::locale::Strings, stage: ProgressStage) -> &'static str {
    match stage {
        ProgressStage::Queued => t.power_store_stage_queued,
        ProgressStage::Downloading => t.power_store_stage_downloading,
        ProgressStage::Installing => t.power_store_stage_installing,
        ProgressStage::Uninstalling => t.power_store_stage_uninstalling,
        ProgressStage::Finishing => t.power_store_stage_finishing,
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use powerkit_core::power_store::{ManagerKind, PackageKey};

    pub(in super::super) fn row(id: &str, update: bool) -> PackageRow {
        PackageRow {
            key: PackageKey::new(ManagerKind::WinGet, "winget", id),
            operation: None,
            name: id.into(),
            version: "1.0".into(),
            available: String::new(),
            actionable_update: update,
            installed: true,
            ignored: false,
            skipped: false,
            selected: false,
            configured: false,
            store_managed: false,
            unchecked: false,
            installable: false,
            scope: String::new(),
            install_date: String::new(),
            updated_at: String::new(),
            icon: None,
        }
    }

    #[test]
    fn ordinary_rows_have_only_the_overflow_menu_until_there_is_an_action() {
        let mut app = row("Contoso.Editor", false);
        assert_eq!(row_action(&app), None);
        app.actionable_update = true;
        assert_eq!(row_action(&app), Some(RowAction::Update));
        app.store_managed = true;
        assert_eq!(row_action(&app), Some(RowAction::Store));
        let pending = RowOperation::Pending {
            id: 42,
            kind: OperationKind::Update,
        };
        app.operation = Some(pending);
        assert_eq!(row_action(&app), Some(RowAction::Operation(pending)));
    }

    #[test]
    fn operation_progress_uses_local_percent_format() {
        use powerkit_core::locale::UiLanguage;
        for language in [UiLanguage::Turkish, UiLanguage::English, UiLanguage::Arabic] {
            let t = language.strings();
            let label = power_store_row_label(
                t,
                OperationKind::Install,
                Some(OperationProgress {
                    stage: ProgressStage::Installing,
                    percent: Some(45),
                }),
                false,
            );
            assert!(label.ends_with(&t.percent(45)));
        }
    }

    #[test]
    fn unified_installed_list_groups_updates_above_the_rest() {
        let packages = [row("A", true), row("B", false), row("C", false)];
        let entries = table_entries(&packages, true, false);
        assert_eq!(
            entries,
            [
                TableEntry::Divider {
                    updates: true,
                    count: 1
                },
                TableEntry::Row(0),
                TableEntry::Divider {
                    updates: false,
                    count: 2
                },
                TableEntry::Row(1),
                TableEntry::Row(2),
            ]
        );
    }

    #[test]
    fn filtered_or_update_free_lists_have_no_dividers_and_keep_the_truncation_notice_last() {
        let packages = [row("A", false), row("B", false)];
        assert_eq!(
            table_entries(&packages, true, false),
            [TableEntry::Row(0), TableEntry::Row(1)]
        );
        let updates = [row("A", true)];
        assert_eq!(
            table_entries(&updates, false, true),
            [TableEntry::Row(0), TableEntry::Truncated]
        );
    }

    #[test]
    fn keys_keep_the_row_identity_and_fixed_divider_names() {
        let packages = [row("Alpha.App", true)];
        assert_eq!(
            entry_key(TableEntry::Row(0), &packages),
            "winget|winget|Alpha.App"
        );
        let divider = TableEntry::Divider {
            updates: false,
            count: 3,
        };
        assert_eq!(entry_key(divider, &packages), "grp-installed");
        assert_eq!(entry_key(TableEntry::Truncated, &packages), "truncated");
    }

    #[test]
    fn installed_table_frees_space_for_names_as_the_window_narrows() {
        let pane = |client: f64| TableLayout::new(client - settings_ui::RAIL_ITEM_WIDTH - 8.0);
        assert_eq!(
            pane(640.0),
            TableLayout {
                source: false,
                version: false,
                badges: false
            }
        );
        assert_eq!(
            pane(850.0),
            TableLayout {
                source: false,
                version: true,
                badges: false
            }
        );
        assert_eq!(
            pane(980.0),
            TableLayout {
                source: true,
                version: true,
                badges: false
            }
        );
        assert_eq!(
            pane(1280.0),
            TableLayout {
                source: true,
                version: true,
                badges: true
            }
        );
    }

    #[test]
    fn table_counts_and_log_copy_feedback_are_localized() {
        use powerkit_core::locale::UiLanguage;
        for language in [UiLanguage::Turkish, UiLanguage::English, UiLanguage::Arabic] {
            let t = language.strings();
            for (shown, total) in [(500, 620), (3, 10)] {
                let label = truncation_text(t, shown, total);
                assert!(label.contains(&shown.to_string()) && label.contains(&total.to_string()));
                assert!(!label.contains('{'));
            }
            assert_eq!(
                power_store_notice(t, &Notice::Copied(String::new())),
                t.power_store_copied
            );
            assert!(notice_is_error(&Notice::OperationUnavailable));
        }
    }

    #[test]
    fn monogram_color_is_case_insensitive_and_deterministic() {
        assert_eq!(monogram_color("PowerToys"), monogram_color("powertoys"));
        assert_eq!(monogram_color("git"), monogram_color("GIT"));
    }

    #[test]
    fn error_summary_keeps_one_capped_line_of_a_long_failure() {
        assert_eq!(error_summary("timeout"), "timeout");
        assert_eq!(
            error_summary("\n  error: subprocess-exited-with-error\n\n  × Building wheel\n"),
            "error: subprocess-exited-with-error…"
        );
        let long = "x".repeat(ERROR_SUMMARY_MAX_CHARS + 50);
        let summary = error_summary(&long);
        assert_eq!(summary.chars().count(), ERROR_SUMMARY_MAX_CHARS + 1);
        assert!(summary.ends_with('…'));
        assert_eq!(error_summary(""), "");
    }

    #[test]
    fn error_notices_are_classified_separately_from_confirmations() {
        assert!(notice_is_error(&Notice::ExportFailed("disk".into())));
        assert!(notice_is_error(&Notice::ImportFailed("bad.json".into())));
        assert!(notice_is_error(&Notice::OptionsRejected));
        assert!(notice_is_error(&Notice::RefreshFailed("timeout".into())));
        assert!(!notice_is_error(&Notice::Copied("Git.Git".into())));
        assert!(!notice_is_error(&Notice::OptionsSaved("Git.Git".into())));
        assert!(!notice_is_error(&Notice::Imported(3)));
        assert!(!notice_is_error(&Notice::Exported(3, "a.json".into())));
    }
}
