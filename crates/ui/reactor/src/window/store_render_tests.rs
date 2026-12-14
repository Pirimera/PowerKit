//! Exercise the real shell component against Reactor's in-memory control tree.
//! No package manager, native window or settings file is involved.
use super::{
    AppWindow, BRIDGE, Bridge, DeviceImage, HostHandle, Intent, Message, MouseImageKind, Page,
    Shell, Snapshot,
};
use powerkit_app::controller::power_store::{DrawerView, OperationLabel, Status};
use powerkit_core::locale::UiLanguage;
use powerkit_core::power_store::{CheckAge, HistoryEntry, HistoryOutcome, OperationKind};
use powerkit_core::settings::AppTheme;
use windows_reactor::test::{
    Command, EventId, EventPayload, NodeId, PropertyId, PropertyValue, Pump, QueuedEvent,
    RealizedContainer, RecordingRuntime,
};
use windows_reactor::{View, WindowSize};

struct TestHost;
impl powerkit_app::ui::Host for TestHost {
    fn send(&self, _: Intent) {}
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
        .filter_map(move |command| match command {
            Command::Create { node, .. } | Command::CreateVirtualCollection { node, .. }
                if tree.runtime().node(*node).is_some() =>
            {
                Some(*node)
            }
            _ => None,
        })
}

fn find(tree: &Tree, property: PropertyId, label: &str) -> Option<NodeId> {
    let expected = PropertyValue::Str(label.to_owned());
    nodes(tree).find(|&id| tree.runtime().node(id).unwrap().property(property) == Some(&expected))
}

fn set_size(tree: &mut Tree, width: f64, height: f64) {
    BRIDGE.with(|bridge| {
        bridge
            .borrow()
            .sender
            .as_ref()
            .unwrap()
            .send(Message::WindowSizeChanged(WindowSize { width, height }))
    });
    tree.dispatch_components(16).unwrap();
}

fn refresh(tree: &mut Tree, snapshot: &Snapshot) {
    super::publish(snapshot.clone());
    tree.dispatch_components(16).unwrap();
    assert!(!tree.poisoned());
}

fn mount_store(snapshot: &Snapshot) -> Tree {
    BRIDGE.with(|b| {
        *b.borrow_mut() = Bridge {
            page: Page::PowerStore,
            latest: snapshot.clone(),
            ..Default::default()
        }
    });
    let mut tree = Tree::new(RecordingRuntime::default());
    tree.mount_view(View::component::<Shell>(AppWindow(HostHandle::new(
        TestHost,
    ))))
    .unwrap();
    super::show_page(Page::PowerStore);
    tree.dispatch_components(16).unwrap();
    tree
}

#[test]
fn power_store_keeps_installed_controls_during_refresh_and_drawer_navigation() {
    use PropertyId::{AutomationName, TextBlockText, TextBoxPlaceholderText};
    for lang in [UiLanguage::Turkish, UiLanguage::English, UiLanguage::Arabic] {
        let t = lang.strings();
        let mut snapshot = Snapshot {
            ui_language: lang,
            ..Snapshot::default()
        };
        let row =
            super::store_page::tests::row(&"Long package name العربية İstanbul ".repeat(6), false);
        let store = &mut snapshot.power_store;
        store.history = vec![HistoryEntry {
            time: "2026-11-22 11:00".into(),
            kind: OperationKind::Install,
            key: row.key.clone(),
            name: "Test".into(),
            outcome: HistoryOutcome::Succeeded,
            log: String::new(),
        }]
        .into();
        store.status = Status::Ready;
        store.visible_count = 1;
        store.total_installed = 1;
        store.packages = vec![row.clone()].into();
        store.check.last_checked = Some("2026-11-22 12:20".into());
        store.check.age = Some(CheckAge::Minutes(5));
        let mut tree = mount_store(&snapshot);
        let filter = find(&tree, TextBoxPlaceholderText, t.power_store_filter_hint).unwrap();
        let relative = CheckAge::Minutes(5).label(lang);
        let status=nodes(&tree).find(|&id| {
            let value=tree.runtime().node(id).unwrap().property(TextBlockText);
            matches!(value,Some(PropertyValue::Str(text)) if text.contains(&relative) && text.contains(t.power_store_last_checked))
        }).expect("last check appears as relative time");
        assert!(tree.runtime().tooltip(status).is_some());
        let list = nodes(&tree)
            .find(|&id| tree.runtime().source_revision(id).is_some())
            .unwrap();
        tree.runtime_mut()
            .queue_realize(list, RealizedContainer(1), 0);
        tree.process_realizations().unwrap();
        let app = find(&tree, TextBlockText, &row.name).unwrap();
        assert!(find(&tree, TextBlockText, t.power_store_details).is_none());
        assert!(find(&tree, TextBlockText, t.power_store_uninstall).is_none());
        assert!(
            find(
                &tree,
                AutomationName,
                &format!("{} · {}", t.power_store_more_actions, row.name)
            )
            .is_some()
        );
        let pending_label = format!("{} (1)", lang.store_drawer().waiting);
        for (width, height, theme) in [
            (640., 480., AppTheme::Dark),
            (980., 720., AppTheme::Light),
            (1440., 900., AppTheme::System),
        ] {
            set_size(&mut tree, width, height);
            snapshot.theme = theme;
            snapshot.power_store.refreshing = true;
            refresh(&mut tree, &snapshot);
            assert_eq!(
                find(&tree, TextBoxPlaceholderText, t.power_store_filter_hint),
                Some(filter)
            );
            snapshot.power_store.refreshing = false;
            snapshot.power_store.selected_count = 2;
            snapshot.power_store.selected_hidden_count = 1;
            snapshot.power_store.selected_visible_count = 1;
            refresh(&mut tree, &snapshot);
            let counts = t.power_store_selection_counts(2, 1, width == 640.);
            assert!(find(&tree, TextBlockText, &counts).is_some());
            assert!(find(&tree, AutomationName, t.power_store_partial).is_some());
            snapshot.power_store.selected_count = 0;
            snapshot.power_store.selected_hidden_count = 0;
            snapshot.power_store.selected_visible_count = 0;
            snapshot.power_store.drawer = DrawerView::Discover;
            snapshot.power_store.discover_open = true;
            refresh(&mut tree, &snapshot);
            assert!(find(&tree, TextBoxPlaceholderText, t.power_store_search_hint).is_some());
            assert!(find(&tree, AutomationName, t.power_store_partial).is_none());
            assert_eq!(find(&tree, TextBlockText, &row.name), Some(app));
            snapshot.power_store.discover_open = false;
            snapshot.power_store.drawer = DrawerView::History;
            refresh(&mut tree, &snapshot);
            let search = find(
                &tree,
                TextBoxPlaceholderText,
                lang.store_drawer().search_history,
            )
            .unwrap();
            let op = OperationLabel {
                id: 7,
                kind: OperationKind::Update,
                name: row.name.clone(),
                key: row.key.clone(),
            };
            assert!(find(&tree, TextBlockText, lang.store_drawer().running).is_none());
            snapshot.power_store.op.pending_items = vec![OperationLabel {
                id: 8,
                key: super::store_page::tests::row("Waiting", false).key,
                name: "Waiting".into(),
                kind: OperationKind::Install,
            }];
            snapshot.power_store.op.pending = 1;
            snapshot.power_store.op.running = Some(op);
            refresh(&mut tree, &snapshot);
            assert_eq!(
                find(
                    &tree,
                    TextBoxPlaceholderText,
                    lang.store_drawer().search_history
                ),
                Some(search)
            );
            assert!(find(&tree, TextBlockText, lang.store_drawer().running).is_some());
            assert!(find(&tree, TextBlockText, &pending_label).is_some());
            snapshot.power_store.op.pending_items.clear();
            snapshot.power_store.op.pending = 0;
            snapshot.power_store.op.running = None;
            refresh(&mut tree, &snapshot);
            assert_eq!(
                find(
                    &tree,
                    TextBoxPlaceholderText,
                    lang.store_drawer().search_history
                ),
                Some(search)
            );
            assert!(find(&tree, TextBlockText, lang.store_drawer().running).is_none());
            assert!(find(&tree, TextBlockText, &pending_label).is_none());
            snapshot.power_store.drawer = DrawerView::Hidden;
            refresh(&mut tree, &snapshot);
            assert_eq!(
                find(&tree, TextBoxPlaceholderText, t.power_store_filter_hint),
                Some(filter)
            );
        }
        tree.shutdown();
        BRIDGE.with(|bridge| *bridge.borrow_mut() = Bridge::default());
    }
}

#[test]
fn full_history_defers_long_logs_until_realized() {
    use powerkit_core::power_store::{MAX_HISTORY_LOG_BYTES, MAX_HISTORY_OPERATIONS};
    let mut snapshot = Snapshot::default();
    snapshot.power_store.status = Status::Ready;
    let mut tree = mount_store(&snapshot);
    let row = super::store_page::tests::row("history", false);
    snapshot.power_store.history = (0..MAX_HISTORY_OPERATIONS)
        .map(|index| HistoryEntry {
            name: format!("history-{index}"),
            key: row.key.clone(),
            kind: OperationKind::Update,
            time: "2026-12-15 09:04".into(),
            outcome: HistoryOutcome::Failed,
            log: "x".repeat(MAX_HISTORY_LOG_BYTES),
        })
        .collect();
    snapshot.power_store.drawer = DrawerView::History;
    refresh(&mut tree, &snapshot);
    let list = nodes(&tree)
        .find(|&id| tree.runtime().source_revision(id).is_some())
        .unwrap();
    assert!(find(&tree, PropertyId::TextBlockText, "history-0").is_none());
    tree.runtime_mut()
        .queue_realize(list, RealizedContainer(1), 0);
    tree.process_realizations().unwrap();
    assert!(find(&tree, PropertyId::TextBlockText, "history-0").is_some());
    assert!(
        find(
            &tree,
            PropertyId::TextBlockText,
            &format!("history-{}", MAX_HISTORY_OPERATIONS - 1)
        )
        .is_none()
    );
    let label = format!("{} · history-0", snapshot.ui_language.store_drawer().output);
    let button = find(&tree, PropertyId::AutomationName, &label).unwrap();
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
    let log = &snapshot.power_store.history[0].log;
    assert!(find(&tree, PropertyId::TextBlockText, log).is_some());
    assert!(!tree.poisoned());
}

#[test]
fn clearing_and_reusing_a_checkbox_hides_only_the_glyph() {
    use super::store_page::selection_box;
    use PropertyId::{
        AutomationName, CheckBoxIsChecked, CheckBoxIsEnabled, Opacity, TextBlockText,
    };
    use std::cell::RefCell;
    use std::rc::Rc;
    use windows_reactor::test::ThemeStyle;
    use windows_reactor::{Callback, TextBlock};

    for with_caption in [false, true] {
        let callbacks = Rc::new(RefCell::new(Vec::new()));
        let render = |name: &str, checked, enabled| {
            let calls = callbacks.clone();
            let label = name.to_owned();
            selection_box(
                name,
                checked,
                enabled,
                Callback::new(move |value| calls.borrow_mut().push((label.clone(), value))),
                with_caption.then(|| TextBlock::new().text(name).into()),
            )
        };
        let mut tree = Tree::new(RecordingRuntime::default());
        tree.mount_view(render("winget", false, true)).unwrap();
        let input = find(&tree, AutomationName, "winget").unwrap();
        for (label, checked, enabled) in [
            ("winget", false, true),
            ("winget", true, true),
            ("winget", false, true),
            ("winget", true, false),
            ("scoop", false, false),
            ("scoop", false, true),
            ("حزمة عربية", true, true),
            ("حزمة عربية", false, false),
            ("حزمة عربية", false, true),
        ] {
            tree.update_view(render(label, checked, enabled)).unwrap();
            assert_eq!(find(&tree, AutomationName, label), Some(input));
            let control = tree.runtime().node(input).unwrap();
            assert_eq!(
                control.property(CheckBoxIsChecked),
                Some(&PropertyValue::Bool(checked))
            );
            assert_eq!(
                control.property(CheckBoxIsEnabled),
                Some(&PropertyValue::Bool(enabled))
            );
            assert_eq!(
                control.property(Opacity),
                None,
                "keep native keyboard focus visible"
            );
            assert_eq!(find(&tree, TextBlockText, label).is_some(), with_caption);
            let layers: Vec<_> = nodes(&tree)
                .filter_map(|id| tree.runtime().node(id))
                .filter(|node| node.property(Opacity).is_some())
                .collect();
            let [mask] = layers.as_slice() else {
                panic!("expected one glyph mask")
            };
            assert_eq!(
                mask.property(Opacity),
                Some(&PropertyValue::F64(if checked { 0.0 } else { 1.0 }))
            );
            assert_ne!(
                mask.theme_style(),
                ThemeStyle::default(),
                "use a native theme resource"
            );
            let Some(PropertyValue::F64(size)) = mask.property(PropertyId::Width) else {
                panic!("missing mask size")
            };
            assert_eq!(
                mask.property(PropertyId::Width),
                mask.property(PropertyId::Height)
            );
            let Some(PropertyValue::Thickness(margin)) = mask.property(PropertyId::Margin) else {
                panic!("missing mask offset")
            };
            // Native Fluent box and gap are 20 + 8 DIPs. The mask must sit
            // inside the outline at each scale, never over the caption.
            for scale in [1.0_f64, 1.5, 2.0] {
                let start = (28.0 + margin.left()) * scale;
                let end = start + size * scale;
                assert!(start >= scale && end <= 19.0 * scale);
                assert!((start + end - 20.0 * scale).abs() < 0.001);
            }
            if enabled {
                let event = EventId::CheckBoxIsCheckedChanged;
                let revision = tree.event_revision(input, event).unwrap();
                // Native input changes the property before raising the event.
                tree.runtime_mut()
                    .record_property_observation(
                        input,
                        CheckBoxIsChecked,
                        PropertyValue::Bool(!checked),
                    )
                    .unwrap();
                tree.queue_event(QueuedEvent::new(
                    input,
                    event,
                    revision,
                    EventPayload::Bool(!checked),
                ));
                tree.dispatch_events().unwrap();
                assert_eq!(callbacks.take(), vec![(label.to_string(), !checked)]);
            }
        }
        tree.shutdown();
    }
}

fn assert_binary_control(tree: &Tree, name: &str, checked: bool, enabled: bool) -> NodeId {
    use PropertyId::{AutomationName, CheckBoxIsChecked, CheckBoxIsEnabled};
    let node = find(tree, AutomationName, name).unwrap_or_else(|| panic!("missing {name}"));
    let control = tree.runtime().node(node).unwrap();
    assert_eq!(
        control.property(CheckBoxIsChecked),
        Some(&PropertyValue::Bool(checked)),
        "{name}"
    );
    assert_eq!(
        control.property(CheckBoxIsEnabled),
        Some(&PropertyValue::Bool(enabled)),
        "{name}"
    );
    assert!(
        tree.event_revision(node, EventId::CheckBoxIsCheckedChanged)
            .is_some()
    );
    node
}

#[test]
fn only_partial_visible_selection_shows_a_dash_across_recycling_and_drawers() {
    use super::store_page::tests::row;
    use PropertyId::{AutomationName, TextBlockText};
    for lang in [UiLanguage::Turkish, UiLanguage::Arabic] {
        let t = lang.strings();
        let mut snapshot = Snapshot {
            ui_language: lang,
            ..Default::default()
        };
        let mut first = row("Birinci", false);
        first.selected = true;
        let mut second = row("حزمة عربية", false);
        let store = &mut snapshot.power_store;
        store.status = Status::Ready;
        store.total_installed = 2;
        store.visible_count = 2;
        store.selected_count = 1;
        store.selected_visible_count = 1;
        store.packages = vec![first.clone(), second.clone()].into();
        store.sources = vec!["winget".into(), "scoop".into()];
        store.query.sources.insert("winget".into());

        let mut tree = mount_store(&snapshot);
        set_size(&mut tree, 1440., 900.);
        let list = nodes(&tree)
            .find(|&id| tree.runtime().source_revision(id).is_some())
            .unwrap();
        let container = RealizedContainer(1);
        tree.runtime_mut().queue_realize(list, container, 0);
        tree.process_realizations().unwrap();
        assert_binary_control(&tree, &first.name, true, true);
        let mixed = find(&tree, AutomationName, t.power_store_partial).unwrap();
        assert!(tree.event_revision(mixed, EventId::ButtonClick).is_some());
        assert!(find(&tree, AutomationName, t.power_store_select_visible).is_none());
        assert!(find(&tree, TextBlockText, "−").is_some());
        assert_binary_control(&tree, "winget", true, true);
        assert_binary_control(&tree, "scoop", false, true);

        // Virtualization reuses native containers for unrelated packages.
        tree.runtime_mut().queue_recycle(list, container);
        tree.process_realizations().unwrap();
        tree.runtime_mut().queue_realize(list, container, 1);
        tree.process_realizations().unwrap();
        assert_binary_control(&tree, &second.name, false, true);
        second.selected = true;
        snapshot.power_store.packages = vec![first.clone(), second.clone()].into();
        snapshot.power_store.selected_count = 2;
        snapshot.power_store.selected_visible_count = 2;
        snapshot.power_store.all_visible_selected = true;
        snapshot.power_store.query.sources.clear();
        refresh(&mut tree, &snapshot);
        let header = assert_binary_control(&tree, t.power_store_select_visible, true, true);
        assert!(find(&tree, AutomationName, t.power_store_partial).is_none());
        assert!(find(&tree, TextBlockText, "−").is_none());
        assert_binary_control(&tree, &second.name, true, true);
        assert_binary_control(&tree, "winget", false, true);

        first.selected = false;
        second.selected = false;
        snapshot.power_store.packages = vec![first, second.clone()].into();
        snapshot.power_store.selected_count = 1;
        snapshot.power_store.selected_visible_count = 0;
        snapshot.power_store.selected_hidden_count = 1;
        snapshot.power_store.all_visible_selected = false;
        snapshot.power_store.drawer = DrawerView::Discover;
        snapshot.power_store.discover_open = true;
        refresh(&mut tree, &snapshot);
        assert_eq!(
            assert_binary_control(&tree, t.power_store_select_visible, false, false),
            header
        );
        assert_binary_control(&tree, &second.name, false, false);
        assert!(find(&tree, TextBlockText, "−").is_none());
        snapshot.power_store.drawer = DrawerView::Hidden;
        snapshot.power_store.discover_open = false;
        refresh(&mut tree, &snapshot);
        assert_eq!(
            assert_binary_control(&tree, t.power_store_select_visible, false, true),
            header
        );
        assert_binary_control(&tree, &second.name, false, true);
        tree.shutdown();
        BRIDGE.with(|bridge| *bridge.borrow_mut() = Bridge::default());
    }
}
