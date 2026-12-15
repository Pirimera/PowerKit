//! PowerStore side panels for package details and options,
//! operation queue and history, PowerStore settings and per-manager settings.
mod inspector;
mod settings;

mod activity;

use super::super::settings_ui;
use super::manager_icon::manager_icon;
use super::store_page::{
    package_logo_tile, power_store_notice, power_store_operation_name, power_store_row_label,
    selection_box, source_caption,
};
use super::view_helpers::{
    DRAWER_ICON_BOX, DrawerChrome, PillTone, accent_bar, compact_empty_row, drawer_icon_badge,
    drawer_section, drawer_shell_rtl, empty_card, equal_button_row, fact_row, grouped_item,
    grouped_setting_row, grouped_surface, hairline, icon_button, icon_label, inset_box,
    inset_notice, sized_icon, status_pill,
};
use super::{Message, OptionsField, Shell};
pub(super) use activity::{HistoryEdit, HistoryFilter};
use powerkit_app::controller::power_store::{
    Action, DetailsView, DrawerView, InspectorView, ManagerPresence, ManagerStatus, Notice,
    ProbeView, RowOperation,
};
use powerkit_app::controller::power_store::{ImportBlock, ImportRow};
use powerkit_core::locale::UiLanguage;
use powerkit_core::power_store::ManagerKind;
use powerkit_core::power_store::{
    ARCHITECTURES, INSTALL_SCOPES, InstallOptions, OperationKind, PackageDetails, PackageKey,
    VCPKG_TRIPLETS,
};
use windows_reactor::*;

const MANAGER_TILE_LIST: f64 = 34.0;
const MANAGER_TILE_HERO: f64 = 42.0;

const GLYPH_CLOSE: &str = "\u{E711}";
const GLYPH_COPY: &str = "\u{E8C8}";
const GLYPH_BROWSE: &str = "\u{E838}";
const GLYPH_RESET: &str = "\u{E7A7}";
const GLYPH_HISTORY: &str = "\u{E81C}";
const GLYPH_SETTINGS: &str = "\u{E713}";
const GLYPH_STORE: &str = "\u{E719}";
const GLYPH_DELETE: &str = "\u{E74D}";
const GLYPH_ERROR: &str = "\u{EA39}";
const GLYPH_CHECK: &str = "\u{E73E}";
const GLYPH_UPDATE: &str = "\u{E777}";
const GLYPH_DOWNLOAD: &str = "\u{E896}";
const GLYPH_UPLOAD: &str = "\u{E898}";
const GLYPH_INFO: &str = "\u{E946}";
const GLYPH_APPS: &str = "\u{E71D}";
const GLYPH_SYNC: &str = "\u{E72C}";
const GLYPH_DISPLAY: &str = "\u{E790}";
const GLYPH_SAVE: &str = "\u{E74E}";
const GLYPH_PACKAGE: &str = "\u{E7B8}";
const GLYPH_SKIP: &str = "\u{E893}";

fn back_glyph(language: UiLanguage) -> &'static str {
    if language == UiLanguage::Arabic {
        "\u{E72A}"
    } else {
        "\u{E72B}"
    }
}

#[derive(Clone, Copy, Eq, PartialEq, Debug)]
enum OptionsState {
    Saved,
    Edited,
    Invalid,
}

impl OptionsState {
    fn compare(saved: &InstallOptions, draft: &InstallOptions) -> Self {
        if draft == saved {
            Self::Saved
        } else if draft.clone().normalized().is_none() {
            Self::Invalid
        } else {
            Self::Edited
        }
    }
}

impl Shell {
    pub(super) fn power_store_drawer_overlay(&self, context: &ViewContext<Self>) -> Option<View> {
        let store = &self.snapshot.power_store;
        if store.discover_open {
            return Some(self.power_store_catalogue(context));
        }
        let t = self.t();

        let (leading, title, title_badge, subtitle, sticky_bar, body): (
            Option<View>,
            String,
            Option<String>,
            String,
            Option<View>,
            Vec<View>,
        ) = match &store.drawer {
            DrawerView::Hidden | DrawerView::Discover => return None,
            DrawerView::Inspector(inspector) => {
                let icon = store
                    .packages
                    .iter()
                    .find(|pkg| pkg.key == inspector.key)
                    .and_then(|pkg| pkg.icon.as_ref());
                (
                    Some(package_logo_tile(&inspector.name, icon, DRAWER_ICON_BOX)),
                    inspector.name.clone(),
                    None,
                    String::new(),
                    None,
                    self.inspector_drawer_body(context, inspector),
                )
            }
            DrawerView::History => (
                Some(drawer_icon_badge(GLYPH_HISTORY)),
                self.snapshot
                    .ui_language
                    .store_drawer()
                    .activity
                    .to_string(),
                None,
                String::new(),
                self.activity_sticky_bar(context),
                self.activity_body(context),
            ),
            DrawerView::Settings => {
                let installed = installed_manager_count(&store.managers);
                let subtitle = if store.managers.is_empty() {
                    String::new()
                } else {
                    format!(
                        "{} · {installed}/{}",
                        t.power_store_manager_installed,
                        store.managers.len()
                    )
                };
                (
                    Some(drawer_icon_badge(GLYPH_SETTINGS)),
                    t.power_store_settings_title.to_string(),
                    None,
                    subtitle,
                    None,
                    self.settings_drawer_body(context),
                )
            }
            DrawerView::Manager(kind) => (
                Some(icon_button(
                    back_glyph(self.snapshot.ui_language),
                    14.0,
                    34.0,
                    context.message(Message::PowerStore(Action::ShowSettingsDrawer)),
                    t.power_store_settings_title,
                )),
                t.power_store_manager_details.to_string(),
                None,
                t.power_store_settings_title.to_string(),
                None,
                self.manager_drawer_body(context, *kind),
            ),
        };

        Some(drawer_shell_rtl(
            DrawerChrome {
                leading,
                title,
                title_badge,
                subtitle,
                sticky_bar,
                body,
                close_tooltip: t.power_store_close,
            },
            || context.message(Message::PowerStore(Action::CloseDrawer)),
            self.snapshot.ui_language == UiLanguage::Arabic,
        ))
    }
}

fn manager_icon_tile(kind: ManagerKind, tile_size: f64, dimmed: bool) -> View {
    let inner = (tile_size - 12.0).max(16.0);
    let icon = manager_icon(kind, inner);
    let content: View = if dimmed {
        StackPanel::new()
            .opacity(0.55)
            .horizontal_alignment(HorizontalAlignment::Center)
            .vertical_alignment(VerticalAlignment::Center)
            .children((icon,))
    } else {
        icon
    };
    Border::new()
        .width(tile_size)
        .height(tile_size)
        .corner_radius(CornerRadius::uniform(8.0))
        .background(ThemeBrush::SolidBackground)
        .border_brush(ThemeBrush::CardStroke)
        .border_thickness(Thickness::uniform(1.0))
        .content(content)
}

/// Segmented pill control matching the main PowerStore toolbar. When `auto_first` is true
/// (e.g. a 5-option architecture row), the first ("Default"/"Auto") label takes its natural
/// width while the remaining short tokens share equal columns so nothing clips.
fn segmented_picker(
    choices: &[(Option<&'static str>, &'static str)],
    current: Option<&str>,
    auto_first: bool,
    on_pick: impl Fn(Option<&'static str>) -> Callback<()>,
) -> View {
    let columns: Vec<GridLength> = choices
        .iter()
        .enumerate()
        .map(|(index, _)| {
            if auto_first && index == 0 {
                GridLength::Auto
            } else {
                GridLength::STAR
            }
        })
        .collect();
    let buttons: Vec<KeyedView> = choices
        .iter()
        .enumerate()
        .map(|(index, &(value, label))| {
            let active = current == value;
            let col = i32::try_from(index).unwrap_or(0);
            let btn = Button::new()
                .grid_column(col)
                .horizontal_alignment(HorizontalAlignment::Stretch)
                .style(if active {
                    ButtonStyle::Accent
                } else {
                    ButtonStyle::Subtle
                })
                .on_click(on_pick(value))
                .content(
                    TextBlock::new()
                        .text(label)
                        .font_size(12.0)
                        .text_wrapping(TextWrapping::Wrap)
                        .font_weight(if active {
                            FontWeight::SEMI_BOLD
                        } else {
                            FontWeight::NORMAL
                        })
                        .horizontal_alignment(HorizontalAlignment::Center),
                );
            KeyedView::new(index, btn)
        })
        .collect();
    Border::new()
        .background(ThemeBrush::SolidBackground)
        .border_brush(ThemeBrush::CardStroke)
        .border_thickness(Thickness::uniform(1.0))
        .corner_radius(CornerRadius::uniform(8.0))
        .padding(Thickness::uniform(3.0))
        .content(
            Grid::new()
                .columns(columns)
                .column_spacing(2.0)
                .keyed_children(buttons),
        )
}

pub(super) fn manager_name(kind: ManagerKind) -> &'static str {
    match kind {
        ManagerKind::WinGet => "WinGet",
        ManagerKind::Scoop => "Scoop",
        ManagerKind::Chocolatey => "Chocolatey",
        ManagerKind::Npm => "npm",
        ManagerKind::Pnpm => "pnpm",
        ManagerKind::Bun => "Bun",
        ManagerKind::Pip => "pip",
        ManagerKind::Cargo => "Cargo",
        ManagerKind::DotnetTool => ".NET Tool",
        ManagerKind::PowerShell => "Windows PowerShell",
        ManagerKind::PowerShell7 => "PowerShell 7",
        ManagerKind::Vcpkg => "vcpkg",
    }
}

/// Small pill that says whether the manager is installed on this PC. It does not show
/// the on/off state; the switch beside it does.
fn install_badge(t: &powerkit_core::locale::Strings, presence: ManagerPresence) -> View {
    match presence {
        ManagerPresence::Available => status_pill(
            Some(GLYPH_CHECK),
            t.power_store_manager_installed,
            PillTone::Success,
        ),
        ManagerPresence::Missing => {
            status_pill(None, t.power_store_manager_missing, PillTone::Muted)
        }
        ManagerPresence::TooOld => {
            status_pill(None, t.power_store_manager_too_old, PillTone::Warning)
        }
    }
}

fn package_label(key: &PackageKey) -> String {
    format!("{} ({})", key.id, source_caption(&key.source))
}

/// Label above a full-width drop-down whose first entry is "automatic" (no stored value)
/// followed by `choices` as `(stored value, label)`.
fn manager_choice_block(
    context: &ViewContext<Shell>,
    kind: ManagerKind,
    title: &str,
    auto_label: &'static str,
    choices: &[(&'static str, &'static str)],
    current: Option<&str>,
    action: fn(ManagerKind, Option<String>) -> Action,
) -> View {
    let selected = current
        .and_then(|current| choices.iter().position(|(value, _)| *value == current))
        .map_or(0, |index| index + 1);
    let values: Vec<&'static str> = choices.iter().map(|(value, _)| *value).collect();
    let labels: Vec<&'static str> = std::iter::once(auto_label)
        .chain(choices.iter().map(|(_, label)| *label))
        .collect();
    settings_ui::stack(
        vec![
            TextBlock::new()
                .text(title)
                .font_size(13.0)
                .font_weight(FontWeight::SEMI_BOLD)
                .text_wrapping(TextWrapping::Wrap)
                .into(),
            ComboBox::new()
                .horizontal_alignment(HorizontalAlignment::Stretch)
                .items_source(labels)
                .selected_index(selected)
                .on_selection_changed(context.callback(move |index: Option<usize>| match index {
                    Some(chosen) if chosen != selected => {
                        let value = chosen.checked_sub(1).map(|index| values[index].to_string());
                        Message::PowerStore(action(kind, value))
                    }
                    _ => Message::Noop,
                }))
                .into(),
        ],
        8.0,
    )
}

fn pinned_package_row(
    key: &PackageKey,
    skipped_version: Option<&str>,
    remove_label: &str,
    on_remove: Callback<()>,
) -> View {
    let mut sub_parts: Vec<View> = vec![
        TextBlock::new()
            .text(source_caption(&key.source))
            .font_size(11.5)
            .opacity(0.65)
            .vertical_alignment(VerticalAlignment::Center)
            .into(),
    ];
    if let Some(version) = skipped_version {
        sub_parts.push(status_pill(None, version, PillTone::Warning));
    }
    let meta = StackPanel::new()
        .orientation(Orientation::Horizontal)
        .spacing(6.0)
        .vertical_alignment(VerticalAlignment::Center)
        .keyed_children(
            sub_parts
                .into_iter()
                .enumerate()
                .map(|(index, view)| KeyedView::new(index, view)),
        );
    Border::new().padding(Thickness::xy(14.0, 10.0)).content(
        Grid::new()
            .columns([GridLength::Auto, GridLength::STAR, GridLength::Auto])
            .column_spacing(10.0)
            .children((
                StackPanel::new()
                    .grid_column(0)
                    .vertical_alignment(VerticalAlignment::Center)
                    .children((manager_icon(key.manager, 18.0),)),
                StackPanel::new()
                    .grid_column(1)
                    .spacing(3.0)
                    .vertical_alignment(VerticalAlignment::Center)
                    .children((
                        TextBlock::new()
                            .text(key.id.as_str())
                            .font_size(13.0)
                            .font_weight(FontWeight::SEMI_BOLD)
                            .text_trimming(TextTrimming::CharacterEllipsis)
                            .max_lines(1),
                        meta,
                    )),
                Button::new()
                    .grid_column(2)
                    .style(ButtonStyle::Subtle)
                    .vertical_alignment(VerticalAlignment::Center)
                    .on_click(on_remove)
                    .content(remove_label),
            )),
    )
}

fn import_row(
    t: &powerkit_core::locale::Strings,
    context: &ViewContext<Shell>,
    row: &ImportRow,
) -> View {
    let key = row.package.key.clone();
    let opts = options_summary(t, &row.package.options);
    let mut label_lines: Vec<View> = vec![
        TextBlock::new()
            .text(key.id.as_str())
            .font_size(13.0)
            .font_weight(FontWeight::SEMI_BOLD)
            .text_trimming(TextTrimming::CharacterEllipsis)
            .max_lines(1)
            .into(),
    ];
    let source = source_caption(&key.source);
    let sub = if opts.is_empty() {
        source.to_owned()
    } else {
        format!("{source} · {opts}")
    };
    label_lines.push(
        TextBlock::new()
            .text(sub)
            .font_size(11.5)
            .opacity(0.68)
            .text_wrapping(TextWrapping::Wrap)
            .into(),
    );
    if let Some(reason) = row.blocked {
        let message = match reason {
            ImportBlock::ManagerUnavailable => t.power_store_unavailable,
            ImportBlock::Installed => t.power_store_manager_installed,
            ImportBlock::Unavailable => t.power_store_operation_unavailable,
            ImportBlock::Invalid => t.power_store_import_invalid,
            ImportBlock::OptionsFull => t.power_store_import_full,
        };
        label_lines.push(
            TextBlock::new()
                .text(message)
                .font_size(12.0)
                .text_wrapping(TextWrapping::Wrap)
                .into(),
        );
    }
    Border::new().padding(Thickness::xy(14.0, 9.0)).content(
        Grid::new()
            .columns([GridLength::Auto, GridLength::Auto, GridLength::STAR])
            .column_spacing(10.0)
            .children((
                selection_box(
                    &package_label(&key),
                    row.selected,
                    true,
                    context.callback(move |selected| {
                        Message::PowerStore(Action::SetImport(key.clone(), selected))
                    }),
                    None,
                ),
                StackPanel::new()
                    .grid_column(1)
                    .vertical_alignment(VerticalAlignment::Center)
                    .children((manager_icon(row.package.key.manager, 16.0),)),
                StackPanel::new()
                    .grid_column(2)
                    .spacing(2.0)
                    .vertical_alignment(VerticalAlignment::Center)
                    .keyed_children(
                        label_lines
                            .into_iter()
                            .enumerate()
                            .map(|(index, line)| KeyedView::new(index, line)),
                    ),
            )),
    )
}

fn options_summary(t: &powerkit_core::locale::Strings, options: &InstallOptions) -> String {
    [
        options
            .scope
            .as_deref()
            .map(|scope| t.power_store_scope_label(scope)),
        options.architecture.as_deref(),
        options.version.as_deref(),
        options.extra_args.as_deref(),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(" · ")
}

fn details_parts(t: &powerkit_core::locale::Strings, details: &PackageDetails) -> Vec<View> {
    let mut parts = Vec::new();
    if !details.description.is_empty() {
        parts.push(
            TextBlock::new()
                .text(details.description.as_str())
                .font_size(13.0)
                .opacity(0.88)
                .text_wrapping(TextWrapping::Wrap)
                .into(),
        );
    }
    let mut meta_items = Vec::new();
    for (label, value, url) in [
        (t.power_store_author, &details.author, &String::new()),
        (
            t.power_store_license,
            &details.license,
            &details.license_url,
        ),
        (t.power_store_homepage, &details.homepage, &details.homepage),
    ] {
        if value.is_empty() && url.is_empty() {
            continue;
        }
        let text = if value.is_empty() { url } else { value };
        meta_items.push(detail_field(label, text, url));
    }
    if !meta_items.is_empty() {
        if !parts.is_empty() {
            parts.push(hairline());
        }
        parts.push(settings_ui::stack(meta_items, 8.0));
    }
    if parts.is_empty() {
        parts.push(settings_ui::caption(t.power_store_none));
    }
    parts
}

/// Manifest URLs open in the browser only when they are plain http(s) links.
fn detail_field(label: &str, text: &str, url: &str) -> View {
    let web = url.starts_with("https://") || url.starts_with("http://");
    let value: View = match HyperlinkButton::new().navigate_uri(url) {
        Ok(link) if web => link.content(
            TextBlock::new()
                .text(text)
                .text_wrapping(TextWrapping::Wrap),
        ),
        _ => TextBlock::new()
            .text(text)
            .font_size(13.0)
            .is_text_selection_enabled(true)
            .text_wrapping(TextWrapping::Wrap)
            .into(),
    };
    StackPanel::new().spacing(2.0).children((
        TextBlock::new()
            .text(label)
            .font_size(11.5)
            .font_weight(FontWeight::SEMI_BOLD)
            .opacity(0.62),
        value,
    ))
}

fn operation_glyph(kind: OperationKind) -> &'static str {
    match kind {
        OperationKind::Install => GLYPH_DOWNLOAD,
        OperationKind::Update => GLYPH_UPDATE,
        OperationKind::Uninstall => GLYPH_DELETE,
    }
}

fn version_text(value: &str, update: bool) -> View {
    let text = TextBlock::new()
        .text(if value.is_empty() { "—" } else { value })
        .font_size(13.0)
        .is_text_selection_enabled(true)
        .text_wrapping(TextWrapping::Wrap);
    if update {
        text.font_weight(FontWeight::SEMI_BOLD)
            .foreground(ThemeBrush::AccentText)
            .into()
    } else {
        text.into()
    }
}

fn installed_manager_count(managers: &[ManagerStatus]) -> usize {
    managers
        .iter()
        .filter(|manager| manager.presence == ManagerPresence::Available)
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inspector_options_keep_invalid_edits_until_the_user_corrects_them() {
        let saved = InstallOptions::default();
        let mut draft = saved.clone();
        assert_eq!(OptionsState::compare(&saved, &draft), OptionsState::Saved);
        draft.version = Some("1|2".into());
        assert_eq!(OptionsState::compare(&saved, &draft), OptionsState::Invalid);
        assert_eq!(draft.version.as_deref(), Some("1|2"));
        draft.version = Some("1.2".into());
        assert_eq!(OptionsState::compare(&saved, &draft), OptionsState::Edited);
        assert_eq!(OptionsState::compare(&draft, &draft), OptionsState::Saved);
    }

    #[test]
    fn installed_manager_count_counts_only_available() {
        let managers = [
            ManagerStatus {
                kind: ManagerKind::WinGet,
                presence: ManagerPresence::Available,
            },
            ManagerStatus {
                kind: ManagerKind::Chocolatey,
                presence: ManagerPresence::Missing,
            },
            ManagerStatus {
                kind: ManagerKind::Scoop,
                presence: ManagerPresence::Available,
            },
            ManagerStatus {
                kind: ManagerKind::Vcpkg,
                presence: ManagerPresence::TooOld,
            },
        ];
        assert_eq!(installed_manager_count(&managers), 2);
    }

    #[test]
    fn options_summary_joins_only_present_fields() {
        let opts = InstallOptions {
            scope: Some("user".into()),
            architecture: None,
            version: Some("2.0".into()),
            extra_args: Some("--silent".into()),
        };
        for language in [UiLanguage::Turkish, UiLanguage::English, UiLanguage::Arabic] {
            let t = language.strings();
            assert_eq!(
                options_summary(t, &opts),
                format!("{} · 2.0 · --silent", t.power_store_scope_user)
            );
            assert_eq!(options_summary(t, &InstallOptions::default()), "");
        }
    }
}
