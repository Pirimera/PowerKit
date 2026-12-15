//! Live pins on the Always Top page. Commands carry a pin's lifetime ID,
//! so a delayed click cannot affect the next occupant of a row.
use super::view_helpers::{fill_item_width, grouped_item, grouped_surface, sized_icon};
use super::{Message, Page, PageGlyph, PinAction, Shell, settings_ui};
use powerkit_app::view::PinnedWindow;
use powerkit_core::always_top::{MAX_OPACITY, MIN_OPACITY};
use powerkit_core::locale::Strings;
use std::hash::{DefaultHasher, Hash, Hasher};
use windows_reactor::*;

const SHOW: &str = "\u{E890}";
const UNPIN: &str = "\u{E77A}";

impl Shell {
    pub(super) fn pinned_windows(&self, context: &ViewContext<Self>) -> View {
        let t = self.t();
        let pins = &self.snapshot.pinned_windows;
        if pins.is_empty() {
            return settings_ui::surface(settings_ui::stack(
                vec![
                    settings_ui::heading(t.pinned_windows, 14.0).into(),
                    settings_ui::caption(t.pin_empty),
                ],
                3.0,
            ));
        }

        let title = format!("{} ({})", t.pinned_windows, pins.len());
        let header = Grid::new()
            .columns([GridLength::STAR, GridLength::Auto])
            .column_spacing(10.0)
            .children((
                settings_ui::heading(&title, 14.0).vertical_alignment(VerticalAlignment::Center),
                Button::new()
                    .grid_column(1)
                    .automation_name(t.pin_remove_all)
                    .on_click(context.message(Message::PinAction(PinAction::UnpinAll)))
                    .content(t.pin_remove_all),
            ));

        // Reuse the page's viewport. Changing opacity or title preserves the
        // collection revision and the focused button in an already realized row.
        let keys: Vec<u64> = pins.iter().map(|pin| pin.id.0).collect();
        let mut hash = DefaultHasher::new();
        keys.hash(&mut hash);
        let pins = pins.clone();
        let sender = context.sender();
        let compact = self.store_width < 680.0;
        let source = VirtualSource::new(
            hash.finish(),
            keys.len(),
            move |i| keys[i],
            move |i| {
                let row = pin_row(&sender, t, &pins[i], compact);
                let divider = if i + 1 == pins.len() { 0.0 } else { 1.0 };
                fill_item_width(
                    Border::new()
                        .border_brush(ThemeBrush::CardStroke)
                        .border_thickness(Thickness::new(0.0, 0.0, 0.0, divider))
                        .padding(Thickness::xy(14.0, 9.0))
                        .content(row),
                )
            },
        );
        grouped_surface(vec![
            grouped_item(header),
            ItemsRepeater::new().virtual_source(source).into(),
        ])
    }
}

fn pin_row(sender: &LocalSender<Message>, t: &Strings, pin: &PinnedWindow, compact: bool) -> View {
    let title = match pin.title.trim() {
        "" => t.always_top_untitled,
        title => title,
    };
    let icon = match &pin.icon {
        Some(bytes) => Image::new()
            .source_data(EncodedImage::new(bytes.clone()))
            .width(24.0)
            .height(24.0)
            .stretch(Stretch::Uniform)
            .into(),
        None => sized_icon(Page::AlwaysTop.glyph(), 16.0),
    };
    let step = |label: &str, symbol: &str, enabled: bool, action| {
        Button::new()
            .width(38.0)
            .style(ButtonStyle::Subtle)
            .is_enabled(enabled)
            .automation_name(format!("{label} · {title}"))
            .on_click(sender.message(Message::PinAction(action)))
            .content(symbol)
            .tooltip(label)
    };
    let value = TextBlock::new()
        .horizontal_alignment(HorizontalAlignment::Center)
        .vertical_alignment(VerticalAlignment::Center);
    let percent = match pin.opacity {
        Some(p) => value.text(t.percent(p)).into(),
        None => value
            .text("—")
            .automation_name(t.pin_opacity_unavailable)
            .tooltip(t.pin_opacity_unavailable),
    };
    let opacity = StackPanel::new()
        .grid_column(2)
        .orientation(Orientation::Horizontal)
        .vertical_alignment(VerticalAlignment::Center)
        .children((
            step(
                t.hotkey_op_down,
                settings_ui::STEPPER_DOWN,
                pin.opacity.is_some_and(|p| p > MIN_OPACITY),
                PinAction::DecreaseOpacity(pin.id),
            ),
            Border::new().min_width(46.0).content(percent),
            step(
                t.hotkey_op_up,
                settings_ui::STEPPER_UP,
                pin.opacity.is_some_and(|p| p < MAX_OPACITY),
                PinAction::IncreaseOpacity(pin.id),
            ),
        ));
    let button = |label: &str, glyph: &str, action| {
        let content: View = if compact {
            sized_icon(glyph, 14.0)
        } else {
            TextBlock::new().text(label).into()
        };
        Button::new()
            .automation_name(format!("{label} · {title}"))
            .on_click(sender.message(Message::PinAction(action)))
            .content(content)
            .tooltip(label)
    };
    Grid::new()
        .columns([
            GridLength::Auto,
            GridLength::STAR,
            GridLength::Auto,
            GridLength::Auto,
        ])
        .column_spacing(10.0)
        .children((
            Border::new()
                .width(24.0)
                .vertical_alignment(VerticalAlignment::Center)
                .content(icon),
            TextBlock::new()
                .grid_column(1)
                .text(title)
                .max_lines(1)
                .text_trimming(TextTrimming::CharacterEllipsis)
                .vertical_alignment(VerticalAlignment::Center)
                .tooltip(title),
            opacity,
            StackPanel::new()
                .grid_column(3)
                .orientation(Orientation::Horizontal)
                .spacing(6.0)
                .vertical_alignment(VerticalAlignment::Center)
                .children((
                    button(t.pin_show, SHOW, PinAction::Show(pin.id)),
                    button(t.pin_remove, UNPIN, PinAction::Unpin(pin.id)),
                )),
        ))
}

#[cfg(test)]
mod tests {
    use super::super::{
        AppWindow, BRIDGE, Bridge, DeviceImage, HostHandle, Intent, MouseImageKind, Snapshot,
        publish, show_page,
    };
    use super::*;
    use powerkit_app::controller::always_top::PinId;
    use powerkit_core::locale::UiLanguage;
    use std::{cell::RefCell, rc::Rc};
    use windows_reactor::test::{
        Command, EventId, EventPayload, NodeId, PropertyId, PropertyValue, Pump, QueuedEvent,
        RealizedContainer, RecordingRuntime,
    };

    #[derive(Default, Clone)]
    struct Host(Rc<RefCell<Vec<PinAction>>>);
    impl powerkit_app::ui::Host for Host {
        fn send(&self, intent: Intent) {
            if let Intent::PinAction(action) = intent {
                self.0.borrow_mut().push(action);
            }
        }
        fn start_resize(&self, _: powerkit_app::controller::image_resizer::Job) {
            unreachable!()
        }
        fn mouse_image(&self, _: &'static str, _: MouseImageKind) -> Option<DeviceImage> {
            None
        }
    }
    type Tree = Pump<RecordingRuntime>;
    fn nodes(tree: &Tree) -> impl Iterator<Item = NodeId> + '_ {
        tree.runtime()
            .commands()
            .iter()
            .flatten()
            .filter_map(move |cmd| match cmd {
                Command::Create { node, .. } | Command::CreateVirtualCollection { node, .. }
                    if tree.runtime().node(*node).is_some() =>
                {
                    Some(*node)
                }
                _ => None,
            })
    }
    fn find(tree: &Tree, property: PropertyId, value: &str) -> Option<NodeId> {
        let expected = PropertyValue::Str(value.into());
        nodes(tree)
            .find(|&id| tree.runtime().node(id).unwrap().property(property) == Some(&expected))
    }

    #[test]
    fn pin_actions_follow_the_realized_window_across_live_refreshes() {
        use PropertyId::{AutomationName, ButtonIsEnabled, TextBlockText};
        for lang in [UiLanguage::Turkish, UiLanguage::English, UiLanguage::Arabic] {
            let t = lang.strings();
            let host = Host::default();
            let mut snapshot = Snapshot {
                ui_language: lang,
                frame_enabled: true,
                pinned_windows: vec![
                    PinnedWindow {
                        id: PinId(81),
                        title: String::new(),
                        opacity: None,
                        icon: None,
                    },
                    PinnedWindow {
                        id: PinId(35),
                        title: "Editor".into(),
                        opacity: Some(MAX_OPACITY),
                        icon: None,
                    },
                ],
                ..Snapshot::default()
            };
            BRIDGE.with(|b| {
                *b.borrow_mut() = Bridge {
                    page: Page::AlwaysTop,
                    latest: snapshot.clone(),
                    ..Bridge::default()
                }
            });
            let mut tree = Tree::new(RecordingRuntime::default());
            tree.mount_view(View::component::<Shell>(AppWindow(HostHandle::new(
                host.clone(),
            ))))
            .unwrap();
            show_page(Page::AlwaysTop);
            tree.dispatch_components(16).unwrap();
            let list = nodes(&tree)
                .find(|&id| tree.runtime().source_revision(id).is_some())
                .unwrap();
            tree.runtime_mut()
                .queue_realize(list, RealizedContainer(1), 0);
            tree.runtime_mut()
                .queue_realize(list, RealizedContainer(2), 1);
            tree.process_realizations().unwrap();
            let disabled = |tree: &Tree, label: &str, title: &str| {
                let id = find(tree, AutomationName, &format!("{label} · {title}")).unwrap();
                assert_eq!(
                    tree.runtime().node(id).unwrap().property(ButtonIsEnabled),
                    Some(&PropertyValue::Bool(false))
                );
            };
            disabled(&tree, t.hotkey_op_up, "Editor");
            disabled(&tree, t.hotkey_op_up, t.always_top_untitled);
            disabled(&tree, t.hotkey_op_down, t.always_top_untitled);
            assert!(find(&tree, TextBlockText, t.frame_rounded).is_some());
            let revision = tree.runtime().source_revision(list);
            // Narrow windows replace action captions with icons. The command
            // targets and accessibility labels must survive that transition.
            BRIDGE.with(|b| {
                b.borrow()
                    .sender
                    .as_ref()
                    .unwrap()
                    .send(Message::WindowSizeChanged(WindowSize {
                        width: 640.0,
                        height: 480.0,
                    }));
            });
            snapshot.pinned_windows[1].opacity = Some(MIN_OPACITY);
            snapshot.frame_enabled = false;
            publish(snapshot.clone());
            tree.dispatch_components(16).unwrap();
            assert_eq!(tree.runtime().source_revision(list), revision);
            disabled(&tree, t.hotkey_op_down, "Editor");
            assert!(find(&tree, TextBlockText, &t.percent(MIN_OPACITY)).is_some());
            assert!(find(&tree, TextBlockText, t.frame_rounded).is_none());
            for (name, action) in [
                (
                    format!("{} · Editor", t.hotkey_op_up),
                    PinAction::IncreaseOpacity(PinId(35)),
                ),
                (
                    format!("{} · Editor", t.pin_show),
                    PinAction::Show(PinId(35)),
                ),
                (
                    format!("{} · {}", t.pin_remove, t.always_top_untitled),
                    PinAction::Unpin(PinId(81)),
                ),
                (t.pin_remove_all.into(), PinAction::UnpinAll),
            ] {
                let button = find(&tree, AutomationName, &name).unwrap();
                let event = EventId::ButtonClick;
                let revision = tree.event_revision(button, event).unwrap();
                tree.queue_event(QueuedEvent::new(
                    button,
                    event,
                    revision,
                    EventPayload::Unit,
                ));
                tree.dispatch_events().unwrap();
                tree.dispatch_components(16).unwrap();
                assert_eq!(host.0.borrow_mut().pop(), Some(action));
            }
            snapshot.pinned_windows.clear();
            publish(snapshot);
            tree.dispatch_components(16).unwrap();
            assert!(find(&tree, TextBlockText, t.pin_empty).is_some());
            assert!(find(&tree, AutomationName, t.pin_remove_all).is_none());
            tree.shutdown();
            BRIDGE.with(|b| *b.borrow_mut() = Bridge::default());
        }
    }
}
