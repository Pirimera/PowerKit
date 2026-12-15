//! The PowerStore catalogue and its inspector share one overlay. The installed
//! table and the catalogue's results each keep their own mounted scroll viewer.
use super::super::settings_ui;
use super::store_drawer::manager_name;
use super::store_page::{
    list_error_text, package_logo_tile, power_store_row_label, selection_box, source_caption,
};
use super::view_helpers::{drawer_frame, drawer_scrim, fill_item_width, icon_label, sized_icon};
use super::{Message, Page, Shell};
use powerkit_app::controller::power_store::{
    Action, DrawerView, ManagerPresence, PackageRow, RowOperation, Snapshot, Status,
};
use powerkit_core::locale::{Strings, UiLanguage};
use powerkit_core::power_store::{ManagerKind, OperationKind, PackageKey};
use std::cell::Cell;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::rc::Rc;
use windows_reactor::*;

const GLYPH_SEARCH: &str = "\u{E721}";
const GLYPH_CLOSE: &str = "\u{E711}";
const GLYPH_EXPAND: &str = "\u{E740}";
const GLYPH_RESTORE: &str = "\u{E73F}";
const MIN_SPLIT_WIDTH: f64 = 680.0;

#[derive(Clone)]
pub(super) enum CatalogueMessage {
    Edit(String),
    Source(Option<String>),
    Submit,
    ToggleWidth,
    Inspect(PackageKey),
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum PanelPage {
    #[default]
    Closed,
    Search,
    Details,
}

#[derive(Default)]
pub(super) struct CatalogueState {
    pub(super) opener: ElementRef<Button>,
    search: ElementRef<TextBox>,
    back: ElementRef<Button>,
    last_result: ElementRef<Button>,
    last_key: Option<PackageKey>,
    last_page: Rc<Cell<PanelPage>>,
    expanded: bool,
    // The editor can change while the previous query is still in flight.
    query: String,
    source: Option<String>,
}

impl CatalogueState {
    /// A Reactor accelerator would consume Enter on every control in the
    /// window. Recognize a single inserted line break in this editor instead.
    /// Controlled text immediately restores the one-line query. Multiline
    /// pastes edit the query without triggering a network request.
    fn edited(&mut self, input: String) -> bool {
        if let Some((before, after)) = input
            .split_once("\r\n")
            .or_else(|| input.split_once(['\r', '\n']))
        {
            if self.query.strip_prefix(before) == Some(after) {
                return true;
            }
            self.query = input.split_whitespace().collect::<Vec<_>>().join(" ");
        } else {
            self.query = input;
        }
        false
    }

    fn can_submit(&self, store: &Snapshot) -> bool {
        let query = self.query.trim();
        !query.is_empty()
            && (!matches!(store.discover_status, Status::Loading)
                || query != store.discover_query
                || self.source != store.discover_source)
    }
}

/// Bind the ComboBox to source IDs, never to positions in a list that can
/// change while the installed-manager scan completes.
fn sources(store: &Snapshot) -> Vec<&'static str> {
    let enabled = |kind| store.manager_settings.get(&kind).is_none_or(|s| s.enabled);
    let mut ids = Vec::new();
    if store.managers.is_empty() && enabled(ManagerKind::WinGet) {
        ids.extend(["winget", "msstore"]);
    }
    for manager in &store.managers {
        if manager.presence == ManagerPresence::Available && enabled(manager.kind) {
            ids.push(manager.kind.as_str());
            if manager.kind == ManagerKind::WinGet {
                ids.push("msstore");
            }
        }
    }
    ids
}

fn searches_public_registry(store: &Snapshot, source: Option<&str>) -> bool {
    // The user can submit All sources before the initial manager scan finishes.
    [ManagerKind::Pnpm, ManagerKind::Bun]
        .into_iter()
        .any(|kind| {
            source.is_none_or(|id| id == kind.as_str())
                && store.manager_settings.get(&kind).is_none_or(|s| s.enabled)
                && (store.managers.is_empty()
                    || store.managers.iter().any(|status| {
                        status.kind == kind && status.presence == ManagerPresence::Available
                    }))
        })
}

/// The privacy note describes the next submission. The result count and query
/// describe the last one. Keep both in the existing single-line summary.
fn catalogue_summary_text(
    store: &Snapshot,
    draft_source: Option<&str>,
    language: UiLanguage,
) -> String {
    let mut parts = Vec::with_capacity(3);
    if searches_public_registry(store, draft_source) {
        parts.push(language.catalogue().public_registry.to_string());
    }
    if matches!(store.discover_status, Status::Ready) {
        parts.push(language.catalogue_count(store.discover_packages.len(), store.discover_count));
    }
    if !store.discover_query.is_empty() {
        let source = store
            .discover_source
            .as_deref()
            .map(source_caption)
            .unwrap_or(language.strings().power_store_all_sources);
        parts.push(format!("{source} · “{}”", store.discover_query));
    }
    parts.join(" · ")
}

/// Manager identity comes from the job that failed. Do not interpret
/// diagnostic text as a source name.
pub(super) fn issue_sources(managers: impl IntoIterator<Item = ManagerKind>) -> String {
    let mut ids = Vec::new();
    for manager in managers {
        let caption = source_caption(manager.as_str());
        if !ids.contains(&caption) {
            ids.push(caption);
        }
    }
    ids.join(", ")
}

pub(super) fn partial_summary(
    t: &Strings,
    managers: impl IntoIterator<Item = ManagerKind>,
) -> String {
    let sources = issue_sources(managers);
    if sources.is_empty() {
        t.power_store_partial_failure.to_owned()
    } else {
        format!("{} · {sources}", t.power_store_partial_failure)
    }
}

fn panel_columns(width: f64, expanded: bool, rtl: bool) -> [GridLength; 2] {
    let [scrim, panel] = if expanded || width < MIN_SPLIT_WIDTH {
        [GridLength::Pixel(0.0), GridLength::STAR]
    } else {
        [
            GridLength::STAR,
            GridLength::Pixel((width * 0.6).clamp(520.0, 620.0)),
        ]
    };
    if rtl { [panel, scrim] } else { [scrim, panel] }
}

impl Shell {
    pub(super) fn update_catalogue(&mut self, message: CatalogueMessage) {
        let store = &self.snapshot.power_store;
        if !store.discover_open || store.confirmation.is_some() {
            return;
        }
        match message {
            CatalogueMessage::ToggleWidth => self.catalogue.expanded = !self.catalogue.expanded,
            _ if !matches!(store.drawer, DrawerView::Discover) => {}
            CatalogueMessage::Edit(query) => {
                if self.catalogue.edited(query) {
                    self.submit_catalogue();
                }
            }
            CatalogueMessage::Source(source) => self.catalogue.source = source,
            CatalogueMessage::Submit => self.submit_catalogue(),
            CatalogueMessage::Inspect(key) => {
                self.catalogue.last_key = Some(key.clone());
                self.post_power_store(Action::OpenInspector(key));
            }
        }
    }

    fn submit_catalogue(&mut self) {
        if self.catalogue.can_submit(&self.snapshot.power_store) {
            self.catalogue.last_key = None;
            self.post_power_store(Action::StartDiscover {
                query: self.catalogue.query.trim().to_owned(),
                source: self.catalogue.source.clone(),
            });
        }
    }

    /// Run only on page transitions, after Reactor has published the controls.
    /// A new inventory, progress update or icon must never take keyboard focus.
    pub(super) fn catalogue_effects(&self, context: &mut ViewContext<Self>) {
        let store = &self.snapshot.power_store;
        let page = if self.page != Page::PowerStore || !store.discover_open {
            PanelPage::Closed
        } else if matches!(store.drawer, DrawerView::Inspector(_)) {
            PanelPage::Details
        } else {
            PanelPage::Search
        };
        let restore_opener =
            self.page == Page::PowerStore && matches!(store.drawer, DrawerView::Hidden);
        let state = &self.catalogue;
        let previous = Rc::clone(&state.last_page);
        let opener = state.opener.clone();
        let back = state.back.clone();
        let search = state.search.clone();
        let result = state.last_result.clone();
        context.use_effect("catalogue-focus", page, move || {
            match (previous.replace(page), page) {
                (PanelPage::Closed, PanelPage::Closed) => {}
                (_, PanelPage::Closed) => {
                    if restore_opener {
                        let _ = opener.request_focus();
                    }
                }
                (_, PanelPage::Details) => {
                    let _ = back.request_focus();
                }
                (from, PanelPage::Search) => {
                    // A just-installed package may already have left the
                    // results, or the virtualized button may be unbound.
                    let fallback = search.clone();
                    if from != PanelPage::Details
                        || !result.request_focus_result(move |outcome| {
                            if !matches!(outcome, Ok(true)) && previous.get() == PanelPage::Search {
                                let _ = fallback.request_focus();
                            }
                        })
                    {
                        let _ = search.request_focus();
                    }
                }
            }
            None
        });
    }

    pub(super) fn power_store_catalogue(&self, context: &ViewContext<Self>) -> View {
        let t = self.t();
        let language = self.snapshot.ui_language;
        let rtl = language == UiLanguage::Arabic;
        let drawer = &self.snapshot.power_store.drawer;
        let details = matches!(drawer, DrawerView::Inspector(_));
        let expanded = self.catalogue.expanded;
        let scrim = drawer_scrim(
            rtl,
            !expanded && self.store_width >= MIN_SPLIT_WIDTH,
            t.power_store_close,
            context.message(Message::PowerStore(Action::CloseDrawer)),
        );

        // Do not replace the scroll viewer when opening a result. The opaque
        // inspector covers it and we disable all its interactive controls.
        let mut layers = vec![KeyedView::new(
            "results",
            self.catalogue_search(context, !details),
        )];
        if let DrawerView::Inspector(inspector) = drawer {
            let content = self.inspector_drawer_body(context, inspector);
            layers.push(KeyedView::new(
                "inspector",
                Border::new()
                    .background(ThemeBrush::SolidBackground)
                    .content(
                        ScrollViewer::new()
                            .horizontal_scroll_bar_visibility(ScrollBarVisibility::Disabled)
                            .content(
                                StackPanel::new()
                                    .margin(Thickness::xy(20.0, 16.0))
                                    .children((settings_ui::stack(content, 10.0),)),
                            ),
                    ),
            ));
        }
        let panel = drawer_frame(rtl).content(
            Grid::new()
                .rows([GridLength::Auto, GridLength::STAR])
                .children((
                    self.catalogue_header(context, rtl),
                    Grid::new().grid_row(1).keyed_children(layers),
                )),
        );
        Grid::new()
            .columns(panel_columns(self.store_width, expanded, rtl))
            .children((scrim, panel))
    }

    fn catalogue_header(&self, context: &ViewContext<Self>, rtl: bool) -> View {
        let t = self.t();
        let store = &self.snapshot.power_store;
        let strings = self.snapshot.ui_language.catalogue();
        let mut leading = Vec::new();
        let mut labels = Vec::new();
        let title = if let DrawerView::Inspector(inspector) = &store.drawer {
            leading.push(KeyedView::new(
                "back",
                panel_button(strings.back)
                    .element_ref(&self.catalogue.back)
                    .on_click(context.message(Message::PowerStore(Action::OpenDiscover)))
                    .content(sized_icon(if rtl { "\u{E72A}" } else { "\u{E72B}" }, 15.0))
                    .tooltip(strings.back),
            ));
            let icon = store
                .discover_packages
                .iter()
                .find(|row| row.key == inspector.key)
                .and_then(|row| row.icon.as_ref());
            leading.push(KeyedView::new(
                "icon",
                package_logo_tile(&inspector.name, icon, 36.0),
            ));
            labels.push(KeyedView::new(
                "id",
                TextBlock::new()
                    .text(inspector.key.id.clone())
                    .font_size(12.0)
                    .opacity(0.72)
                    .text_trimming(TextTrimming::CharacterEllipsis)
                    .is_text_selection_enabled(true)
                    .tooltip(inspector.key.id.clone()),
            ));
            inspector.name.as_str()
        } else {
            strings.title
        };
        labels.insert(
            0,
            KeyedView::new(
                "title",
                TextBlock::new()
                    .text(title)
                    .font_size(18.0)
                    .font_weight(FontWeight::SEMI_BOLD)
                    .text_trimming(TextTrimming::CharacterEllipsis)
                    .tooltip(title),
            ),
        );
        let mut actions = Vec::new();
        if self.store_width >= MIN_SPLIT_WIDTH {
            let (glyph, hint) = if self.catalogue.expanded {
                (GLYPH_RESTORE, strings.restore)
            } else {
                (GLYPH_EXPAND, strings.expand)
            };
            actions.push(KeyedView::new(
                "width",
                panel_button(hint)
                    .on_click(context.message(Message::Catalogue(CatalogueMessage::ToggleWidth)))
                    .content(sized_icon(glyph, 14.0))
                    .tooltip(hint),
            ));
        }
        actions.push(KeyedView::new(
            "close",
            panel_button(t.power_store_close)
                .on_click(context.message(Message::PowerStore(Action::CloseDrawer)))
                .content(sized_icon(GLYPH_CLOSE, 12.0))
                .tooltip(t.power_store_close),
        ));
        Grid::new()
            .columns([GridLength::Auto, GridLength::STAR, GridLength::Auto])
            .margin(Thickness::new(18.0, 10.0, 12.0, 8.0))
            .children((
                StackPanel::new()
                    .orientation(Orientation::Horizontal)
                    .spacing(8.0)
                    .margin(Thickness::new(
                        0.0,
                        0.0,
                        if leading.is_empty() { 0.0 } else { 12.0 },
                        0.0,
                    ))
                    .vertical_alignment(VerticalAlignment::Center)
                    .keyed_children(leading),
                StackPanel::new()
                    .grid_column(1)
                    .vertical_alignment(VerticalAlignment::Center)
                    .keyed_children(labels),
                StackPanel::new()
                    .grid_column(2)
                    .orientation(Orientation::Horizontal)
                    .vertical_alignment(VerticalAlignment::Center)
                    .keyed_children(actions),
            ))
    }
}

fn panel_button(hint: &str) -> Button {
    Button::new()
        .style(ButtonStyle::Subtle)
        .width(40.0)
        .height(36.0)
        .automation_name(hint)
}

/// The selected package key always belongs to the manager displayed in the
/// picker. Do not derive an action from positions in a later search result.
fn install_manager_picker(
    sender: &LocalSender<Message>,
    row: &PackageRow,
    label: &'static str,
    active: bool,
) -> ComboBox {
    let choices = row.install_managers.clone();
    let key = row.key.clone();
    let enabled = active && row.operation.is_none();
    let selected = choices.iter().position(|&kind| kind == key.manager);
    ComboBox::new()
        .grid_column(1)
        .horizontal_alignment(HorizontalAlignment::Stretch)
        .vertical_alignment(VerticalAlignment::Center)
        .automation_name(format!("{label} · {}", row.name))
        .is_enabled(enabled)
        .items_source(choices.iter().copied().map(manager_name))
        .selected_index(selected)
        .on_selection_changed(sender.callback(move |index: Option<usize>| {
            match index.and_then(|i| choices.get(i).copied()) {
                Some(manager) if enabled && manager != key.manager => {
                    Message::PowerStore(Action::SetInstallManager(key.clone(), manager))
                }
                _ => Message::Noop,
            }
        }))
}

fn catalogue_card(
    language: UiLanguage,
    sender: &LocalSender<Message>,
    row: &PackageRow,
    description: &str,
    focus: Option<&ElementRef<Button>>,
    active: bool,
) -> View {
    let t = language.strings();
    let multiple = row.install_managers.len() > 1;
    let manager = source_caption(&row.key.source);
    let source = if row.available.is_empty() {
        manager.to_owned()
    } else {
        format!("{manager} · {}", row.available)
    };
    let check_key = row.key.clone();
    let check = selection_box(
        &format!("{} · {manager}", row.name),
        row.selected,
        active && row.installable && row.operation.is_none(),
        sender.callback(move |value| {
            Message::PowerStore(Action::SetDiscoverSelected(check_key.clone(), value))
        }),
        None,
    );
    let mut details = Button::new()
        .grid_column(1)
        .style(ButtonStyle::Subtle)
        .horizontal_alignment(HorizontalAlignment::Stretch)
        .horizontal_content_alignment(HorizontalAlignment::Stretch)
        .is_enabled(active)
        .automation_name(format!(
            "{} · {} · {source}",
            t.power_store_details, row.name
        ))
        .on_click(sender.message(Message::Catalogue(CatalogueMessage::Inspect(
            row.key.clone(),
        ))));
    if let Some(reference) = focus {
        details = details.element_ref(reference);
    }
    let details = details
        .content(
            Grid::new()
                .columns([GridLength::Auto, GridLength::STAR])
                .column_spacing(12.0)
                .children((
                    StackPanel::new()
                        .vertical_alignment(VerticalAlignment::Center)
                        .children((package_logo_tile(&row.name, row.icon.as_ref(), 36.0),)),
                    StackPanel::new().grid_column(1).spacing(2.0).children((
                        TextBlock::new()
                            .font_weight(FontWeight::SEMI_BOLD)
                            .text(row.name.clone())
                            .text_trimming(TextTrimming::CharacterEllipsis),
                        TextBlock::new()
                            .text(source)
                            .font_size(12.0)
                            .opacity(0.8)
                            .text_trimming(TextTrimming::CharacterEllipsis),
                        TextBlock::new()
                            .text(description.trim().lines().next().unwrap_or(&row.key.id))
                            .font_size(12.0)
                            .opacity(0.7)
                            .text_trimming(TextTrimming::CharacterEllipsis),
                    )),
                )),
        )
        .tooltip(format!(
            "{} · {} · {}",
            t.power_store_details, row.name, row.key.id
        ));
    let install = if row.installed {
        t.power_store_manager_installed
    } else {
        t.power_store_install
    };
    let action = match row.operation {
        None => Button::new()
            .min_width(82.0)
            .automation_name(format!("{install} · {} · {manager}", row.name))
            .is_enabled(active && row.installable && !row.installed)
            .on_click(sender.message(Message::PowerStore(Action::Queue(
                OperationKind::Install,
                row.key.clone(),
                row.name.clone(),
            ))))
            .content(install),
        Some(operation) => {
            let (caption, hint, command, enabled) = match operation {
                RowOperation::Pending { id, .. } => (
                    t.power_store_waiting.to_string(),
                    t.power_store_remove_pending,
                    Action::RemovePending(id),
                    active,
                ),
                RowOperation::Running {
                    id,
                    kind,
                    progress,
                    cancelling,
                } => (
                    power_store_row_label(t, kind, progress, cancelling),
                    t.power_store_cancel_running,
                    Action::CancelRunning(id),
                    active && !cancelling,
                ),
            };
            StackPanel::new().spacing(2.0).children((
                TextBlock::new()
                    .text(caption)
                    .font_size(12.0)
                    .horizontal_alignment(HorizontalAlignment::Center),
                panel_button(&format!("{hint} · {}", row.name))
                    .horizontal_alignment(HorizontalAlignment::Center)
                    .is_enabled(enabled)
                    .on_click(sender.message(Message::PowerStore(command)))
                    .content(sized_icon(GLYPH_CLOSE, 12.0))
                    .tooltip(hint),
            ))
        }
    };
    // Keep the full package name column on narrow panels. Only a result with
    // multiple providers needs an extra line for choosing the install target.
    let action = StackPanel::new()
        .grid_column(2)
        .vertical_alignment(VerticalAlignment::Center)
        .children((action,));
    let card = if multiple {
        let label = language.catalogue().install_manager;
        let controls = Grid::new()
            .grid_row(1)
            .grid_column(1)
            .columns([GridLength::STAR, GridLength::Pixel(108.0), GridLength::Auto])
            .column_spacing(8.0)
            .children((
                TextBlock::new()
                    .margin(Thickness::new(10.0, 0.0, 0.0, 0.0))
                    .text(label)
                    .font_size(13.0)
                    .text_wrapping(TextWrapping::Wrap)
                    .vertical_alignment(VerticalAlignment::Center),
                install_manager_picker(sender, row, label, active),
                action,
            ));
        Grid::new()
            .columns([GridLength::Pixel(32.0), GridLength::STAR])
            .rows([GridLength::Auto, GridLength::Auto])
            .column_spacing(4.0)
            .row_spacing(4.0)
            .children((check, details, controls))
    } else {
        Grid::new()
            .columns([GridLength::Pixel(32.0), GridLength::STAR, GridLength::Auto])
            .column_spacing(4.0)
            .children((check, details, action))
    };
    fill_item_width(
        Border::new()
            .background(ThemeBrush::CardBackground)
            .border_brush(ThemeBrush::CardStroke)
            .border_thickness(Thickness::uniform(1.0))
            .corner_radius(CornerRadius::uniform(8.0))
            .margin(Thickness::new(0.0, 0.0, 0.0, 6.0))
            .padding(Thickness::new(12.0, 6.0, 14.0, 6.0))
            .content(card),
    )
}

impl Shell {
    fn catalogue_search(&self, context: &ViewContext<Self>, active: bool) -> View {
        let store = &self.snapshot.power_store;
        let t = self.t();
        let draft = &self.catalogue;
        let mut choices: Vec<String> = std::iter::once(t.power_store_all_sources.to_owned())
            .chain(sources(store).into_iter().map(str::to_owned))
            .collect();
        // Preserve a draft if its manager disappeared during a refresh. A user
        // should never inadvertently submit a query against *all* sources.
        let selected = match &draft.source {
            None => 0,
            Some(source) => choices.iter().position(|s| s == source).unwrap_or_else(|| {
                choices.push(source.clone());
                choices.len() - 1
            }),
        };
        let can_submit = active && draft.can_submit(store);
        let controls = Grid::new()
            .columns([GridLength::STAR, GridLength::Pixel(144.0), GridLength::Auto])
            .margin(Thickness::new(18.0, 4.0, 18.0, 10.0))
            .column_spacing(8.0)
            .children((
                TextBox::new()
                    .element_ref(&draft.search)
                    .accepts_return(true)
                    .text_wrapping(TextWrapping::NoWrap)
                    .text(draft.query.clone())
                    .is_enabled(active)
                    .automation_name(t.power_store_search_hint)
                    .placeholder_text(t.power_store_search_hint)
                    .on_text_changed(
                        context.callback(|text| Message::Catalogue(CatalogueMessage::Edit(text))),
                    ),
                ComboBox::new()
                    .grid_column(1)
                    .horizontal_alignment(HorizontalAlignment::Stretch)
                    .automation_name(t.power_store_source)
                    .is_enabled(active)
                    .items_source(choices.iter().map(|id| source_caption(id)))
                    .selected_index(selected)
                    .on_selection_changed(context.callback(move |index| match index {
                        Some(0) => Message::Catalogue(CatalogueMessage::Source(None)),
                        Some(i) if i < choices.len() => {
                            Message::Catalogue(CatalogueMessage::Source(Some(choices[i].clone())))
                        }
                        _ => Message::Noop,
                    })),
                Button::new()
                    .grid_column(2)
                    .style(ButtonStyle::Accent)
                    .automation_name(t.power_store_search)
                    .is_enabled(can_submit)
                    .on_click(context.message(Message::Catalogue(CatalogueMessage::Submit)))
                    .content(icon_label(GLYPH_SEARCH, t.power_store_search)),
            ));
        let count = store.discover_selected_count;
        let footer = Border::new()
            .grid_row(3)
            .background(ThemeBrush::CardBackground)
            .border_brush(ThemeBrush::CardStroke)
            .border_thickness(Thickness::new(0.0, 1.0, 0.0, 0.0))
            .padding(Thickness::xy(18.0, 12.0))
            .content(
                Grid::new()
                    .columns([GridLength::STAR, GridLength::Auto, GridLength::Auto])
                    .column_spacing(8.0)
                    .children((
                        TextBlock::new()
                            .vertical_alignment(VerticalAlignment::Center)
                            .font_weight(FontWeight::SEMI_BOLD)
                            .text(t.power_store_selection_counts(count, 0, false)),
                        Button::new()
                            .grid_column(1)
                            .style(ButtonStyle::Subtle)
                            .is_enabled(active && count > 0)
                            .on_click(
                                context
                                    .message(Message::PowerStore(Action::ClearDiscoverSelection)),
                            )
                            .content(t.power_store_clear_selection),
                        Button::new()
                            .grid_column(2)
                            .style(ButtonStyle::Accent)
                            .is_enabled(active && count > 0)
                            .on_click(context.message(Message::PowerStore(Action::QueueSelected(
                                OperationKind::Install,
                            ))))
                            .content(format!("{} ({count})", t.power_store_install_selected)),
                    )),
            );
        Grid::new()
            .rows([
                GridLength::Auto,
                GridLength::Auto,
                GridLength::STAR,
                GridLength::Auto,
            ])
            .children((
                controls,
                self.catalogue_summary(context, active),
                self.catalogue_results(context, active),
                footer,
            ))
    }

    fn catalogue_summary(&self, context: &ViewContext<Self>, active: bool) -> View {
        let store = &self.snapshot.power_store;
        let t = self.t();
        let language = self.snapshot.ui_language;
        let partial = !store.discover_issues.is_empty();
        let failed = matches!(
            store.discover_status,
            Status::Failed(_) | Status::Unavailable(_)
        );
        let summary = catalogue_summary_text(store, self.catalogue.source.as_deref(), language);
        let mut labels = vec![KeyedView::new(
            "summary",
            TextBlock::new()
                .text(summary.clone())
                .text_trimming(TextTrimming::CharacterEllipsis)
                .font_size(12.0)
                .opacity(0.8)
                .tooltip(summary),
        )];
        if partial {
            let warning =
                partial_summary(t, store.discover_issues.iter().map(|issue| issue.manager));
            labels.push(KeyedView::new(
                "partial",
                TextBlock::new()
                    .font_size(12.0)
                    .font_weight(FontWeight::SEMI_BOLD)
                    .text(warning.clone())
                    .text_trimming(TextTrimming::CharacterEllipsis)
                    .tooltip(warning),
            ));
        }
        let history = if partial || failed {
            Some(KeyedView::new(
                "history",
                Button::new()
                    .style(ButtonStyle::Subtle)
                    .is_enabled(active)
                    .on_click(context.message(Message::PowerStore(Action::ShowDiscoverProblem)))
                    .content(t.power_store_history),
            ))
        } else {
            None
        };
        Grid::new()
            .grid_row(1)
            .columns([GridLength::STAR, GridLength::Auto])
            .margin(Thickness::new(18.0, 0.0, 18.0, 8.0))
            .children((
                StackPanel::new()
                    .vertical_alignment(VerticalAlignment::Center)
                    .keyed_children(labels),
                StackPanel::new().grid_column(1).keyed_children(history),
            ))
    }

    fn catalogue_results(&self, context: &ViewContext<Self>, active: bool) -> View {
        let store = &self.snapshot.power_store;
        let t = self.t();
        let language = self.snapshot.ui_language;
        let strings = language.catalogue();
        let message = match &store.discover_status {
            Status::Idle => strings.lead,
            Status::Loading => strings.searching,
            Status::Failed(error) | Status::Unavailable(error) => {
                let message = list_error_text(t, error);
                if message == error {
                    strings.failed
                } else {
                    message
                }
            }
            Status::Ready if store.discover_packages.is_empty() => strings.empty,
            Status::Ready => {
                let keys: Vec<String> = store
                    .discover_packages
                    .iter()
                    .map(|row| {
                        // A change of installer updates this card in place,
                        // without resetting the entire virtual collection.
                        if !row.install_managers.is_empty() {
                            return format!("js|{}", row.key.id);
                        }
                        format!(
                            "{}|{}|{}",
                            row.key.manager.as_str(),
                            row.key.source,
                            row.key.id
                        )
                    })
                    .collect();
                let mut hasher = DefaultHasher::new();
                keys.hash(&mut hasher);
                for row in store.discover_packages.iter() {
                    if !row.install_managers.is_empty() {
                        row.key.manager.hash(&mut hasher);
                        row.install_managers.hash(&mut hasher);
                    }
                }
                let rows = Rc::clone(&store.discover_packages);
                let descriptions = store.discover_descriptions.clone();
                let last_key = self.catalogue.last_key.clone();
                let result = self.catalogue.last_result.clone();
                let sender = context.sender();
                let source = VirtualSource::new(
                    hasher.finish(),
                    rows.len(),
                    move |index| keys[index].clone(),
                    move |index| {
                        let row = &rows[index];
                        let description = descriptions
                            .get(&row.key)
                            .map(String::as_str)
                            .unwrap_or(&row.key.id);
                        let focus = (last_key.as_ref() == Some(&row.key)).then_some(&result);
                        catalogue_card(language, &sender, row, description, focus, active)
                    },
                );
                return ScrollViewer::new()
                    .grid_row(2)
                    .horizontal_scroll_bar_visibility(ScrollBarVisibility::Disabled)
                    .content(
                        ItemsRepeater::new()
                            .margin(Thickness::new(14.0, 0.0, 14.0, 6.0))
                            .virtual_source(source),
                    );
            }
        };
        let symbol: View = if matches!(store.discover_status, Status::Loading) {
            ProgressRing::new()
                .width(30.0)
                .height(30.0)
                .is_active(true)
                .is_indeterminate(true)
                .into()
        } else {
            let glyph = if matches!(store.discover_status, Status::Ready | Status::Idle) {
                GLYPH_SEARCH
            } else {
                "\u{E7BA}"
            };
            sized_icon(glyph, 30.0)
        };
        StackPanel::new()
            .grid_row(2)
            .vertical_alignment(VerticalAlignment::Center)
            .margin(Thickness::xy(30.0, 14.0))
            .spacing(12.0)
            .children((
                symbol,
                TextBlock::new()
                    .text(message)
                    .text_wrapping(TextWrapping::Wrap)
                    .horizontal_alignment(HorizontalAlignment::Center),
            ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use powerkit_app::controller::power_store::ManagerStatus;
    use powerkit_core::power_store::ManagerSettings;

    #[test]
    fn catalogue_clamps_width_mirrors_and_fills_narrow_windows() {
        let full = [GridLength::Pixel(0.0), GridLength::STAR];
        assert_eq!(panel_columns(560.0, false, false), full);
        assert_eq!(panel_columns(1200.0, true, false), full);
        assert_eq!(
            panel_columns(720.0, false, false),
            [GridLength::STAR, GridLength::Pixel(520.0)]
        );
        assert_eq!(
            panel_columns(1400.0, false, true),
            [GridLength::Pixel(620.0), GridLength::STAR]
        );
        assert_eq!(
            panel_columns(920.0, true, true),
            [GridLength::STAR, GridLength::Pixel(0.0)]
        );
    }

    #[test]
    fn source_picker_uses_available_enabled_managers_and_ignores_installed_filters() {
        let mut store = Snapshot::default();
        store.query.sources.insert("pip".into());
        let available = |kind| ManagerStatus {
            kind,
            presence: ManagerPresence::Available,
        };
        store.managers = vec![
            available(ManagerKind::WinGet),
            available(ManagerKind::Pip),
            available(ManagerKind::Npm),
            available(ManagerKind::Pnpm),
            available(ManagerKind::Bun),
            ManagerStatus {
                kind: ManagerKind::Chocolatey,
                presence: ManagerPresence::TooOld,
            },
            available(ManagerKind::Scoop),
        ];
        store.manager_settings.insert(
            ManagerKind::Scoop,
            ManagerSettings {
                enabled: false,
                ..Default::default()
            },
        );
        assert_eq!(
            sources(&store),
            ["winget", "msstore", "pip", "npm", "pnpm", "bun"]
        );
        assert!(searches_public_registry(&store, None));
        assert!(searches_public_registry(&store, Some("pnpm")));
        assert!(searches_public_registry(&store, Some("bun")));
        assert!(!searches_public_registry(&store, Some("npm")));
        store.managers[0].presence = ManagerPresence::Missing;
        store.manager_settings.insert(
            ManagerKind::Pnpm,
            ManagerSettings {
                enabled: false,
                ..Default::default()
            },
        );
        assert_eq!(sources(&store), ["pip", "npm", "bun"]);
        assert!(!searches_public_registry(&store, Some("pnpm")));
        store.managers.retain(|m| m.kind != ManagerKind::Bun);
        assert!(!searches_public_registry(&store, None));
    }

    #[test]
    fn public_registry_note_tracks_the_draft_even_while_previous_results_are_visible() {
        assert!(searches_public_registry(&Snapshot::default(), None));
        let store = Snapshot {
            managers: ManagerKind::JS
                .into_iter()
                .map(|kind| ManagerStatus {
                    kind,
                    presence: ManagerPresence::Available,
                })
                .collect(),
            discover_source: Some("npm".into()),
            discover_status: Status::Ready,
            discover_query: "previous".into(),
            ..Default::default()
        };
        for language in [UiLanguage::Turkish, UiLanguage::English, UiLanguage::Arabic] {
            let note = language.catalogue().public_registry;
            for source in [Some("pnpm"), Some("bun"), None] {
                let label = catalogue_summary_text(&store, source, language);
                assert!(label.starts_with(note));
                assert!(label.contains("npm · “previous”"));
                assert!(label.contains(&language.catalogue_count(0, 0)));
                assert!(!label.contains(['\n', '\r']));
            }
            assert!(!catalogue_summary_text(&store, Some("npm"), language).contains(note));
        }
    }

    #[test]
    fn partial_result_summary_uses_manager_ids_without_interpreting_diagnostics() {
        use powerkit_app::controller::power_store::ManagerIssue;
        let issues = [
            ManagerIssue::new(ManagerKind::Pip, "npm: detailed error\nmore output"),
            ManagerIssue::new(ManagerKind::WinGet, "unavailable"),
            ManagerIssue::new(ManagerKind::Pip, "second error"),
        ];
        assert_eq!(
            issue_sources(issues.iter().map(|issue| issue.manager)),
            "pip, winget"
        );
    }

    #[test]
    fn only_a_single_enter_in_the_editor_submits_the_current_query() {
        let mut draft = CatalogueState::default();
        assert!(!draft.edited("حزمة".to_owned()));
        for input in ["حزمة\r", "حزمة\r\n", "حز\nمة"] {
            assert!(draft.edited(input.to_owned()));
            assert_eq!(draft.query, "حزمة");
        }
        assert!(!draft.edited("حزمة\n\n".to_owned()));
        assert!(!draft.edited("edit\r\ntool\n".to_owned()));
        assert_eq!(draft.query, "edit tool");
    }

    #[test]
    fn changed_query_or_source_can_supersede_an_in_flight_search() {
        let store = Snapshot {
            discover_query: "editor".into(),
            discover_source: Some("winget".into()),
            discover_status: Status::Loading,
            ..Snapshot::default()
        };
        let mut draft = CatalogueState::default();
        assert!(!draft.can_submit(&store));
        draft.query = " editor ".into();
        draft.source = Some("winget".into());
        assert!(!draft.can_submit(&store));
        draft.source = Some("pip".into());
        assert!(draft.can_submit(&store));
        draft.source = Some("winget".into());
        draft.query = "terminal".into();
        assert!(draft.can_submit(&store));
    }
}
