use super::*;
use powerkit_app::view::ruler::Row;
use windows_reactor::test::{
    Command, EventId, EventPayload, NodeId, PropertyId, PropertyValue, Pump, QueuedEvent,
    RecordingRuntime,
};

thread_local! {
    static ACTIONS: RefCell<Vec<Action>> = const { RefCell::new(Vec::new()) };
}

type Tree = Pump<RecordingRuntime>;

fn mount(model: &Model) -> Tree {
    ACTIONS.with(|a| a.borrow_mut().clear());
    let mut tree = Tree::new(RecordingRuntime::default());
    tree.mount_view(View::component::<Toolbar>(Seed {
        model: model.clone(),
        dispatch: |action| ACTIONS.with(|a| a.borrow_mut().push(action)),
    }))
    .unwrap();
    tree
}

fn find(tree: &Tree, property: PropertyId, value: &str) -> Option<NodeId> {
    let expected = PropertyValue::Str(value.into());
    tree.runtime().commands().iter().flatten().find_map(|cmd| {
        let Command::Create { node, .. } = cmd else {
            return None;
        };
        (tree.runtime().node(*node)?.property(property) == Some(&expected)).then_some(*node)
    })
}

fn event(tree: &mut Tree, node: NodeId, event: EventId, payload: EventPayload) {
    let revision = tree.event_revision(node, event).unwrap();
    tree.queue_event(QueuedEvent::new(node, event, revision, payload));
    tree.dispatch_events().unwrap();
    tree.dispatch_components(16).unwrap();
}

fn update(tree: &mut Tree, model: &Model) {
    assert!(refresh(model.clone()));
    tree.dispatch_components(16).unwrap();
}

#[test]
fn compact_bar_keeps_the_original_centers_icons_and_keyboard_actions() {
    use PropertyId::{AutomationId, AutomationName, FontIconGlyph, GridColumn, GridColumns};
    for language in [UiLanguage::Turkish, UiLanguage::English, UiLanguage::Arabic] {
        let mut model = Model {
            language,
            mode: Mode::Bounds,
            ..Model::default()
        };
        let mut tree = mount(&model);
        let text = labels(language);
        let bar = find(&tree, AutomationId, "ruler-toolbar").unwrap();
        let grid = tree.runtime().node(bar).unwrap();
        assert_eq!(
            grid.property(PropertyId::Height),
            Some(&PropertyValue::F64(50.0))
        );
        let Some(PropertyValue::GridLengths(columns)) = grid.property(GridColumns) else {
            panic!()
        };
        let mut widths: Vec<f64> = columns
            .iter()
            .map(|column| match column {
                GridLength::Pixel(width) => *width,
                _ => panic!(),
            })
            .collect();
        let rtl = language == UiLanguage::Arabic;
        if rtl {
            widths.reverse();
        }
        assert_eq!(widths, [27., 40., 40., 40., 40., 9., 40., 4.]);
        assert_eq!(grid.children().len(), 7);
        for (i, &id) in grid.children().iter().enumerate() {
            let control = tree.runtime().node(id).unwrap();
            let column = if rtl { 7 - i } else { i } as i32;
            assert_eq!(
                control.property(GridColumn),
                Some(&PropertyValue::I32(column))
            );
            if matches!(i, 1..=4 | 6) {
                assert_eq!(
                    control.property(PropertyId::Width),
                    Some(&PropertyValue::F64(32.0))
                );
                let style = if i == 1 {
                    ButtonStyle::Accent
                } else {
                    ButtonStyle::Subtle
                };
                assert_eq!(
                    control.property(PropertyId::ButtonStyle),
                    Some(&PropertyValue::ButtonStyle(style))
                );
            }
        }
        assert!(find(&tree, FontIconGlyph, "\u{EF20}").is_some());
        assert!(find(&tree, FontIconGlyph, "\u{E8BB}").is_some());
        assert!(find(&tree, AutomationName, text.list).is_none());
        assert!(find(&tree, AutomationName, text.grip).is_some());
        assert!(text.grip.contains("Ctrl+L"));
        let bounds = language.strings().ruler_tip_bounds;
        let selected = format!("{bounds} · {}", text.selected);
        let button = find(&tree, AutomationName, &selected).unwrap();
        event(&mut tree, button, EventId::ButtonClick, EventPayload::Unit);
        model.mode = Mode::None;
        model.expanded = true;
        update(&mut tree, &model);
        assert_eq!(find(&tree, AutomationName, bounds), Some(button));
        assert!(find(&tree, PropertyId::TextBlockText, text.empty).is_some());
        let collapse = find(&tree, AutomationName, text.close_list).unwrap();
        assert_eq!(
            tree.runtime()
                .node(collapse)
                .unwrap()
                .property(PropertyId::ButtonIsEnabled),
            Some(&PropertyValue::Bool(true))
        );
        event(
            &mut tree,
            collapse,
            EventId::ButtonClick,
            EventPayload::Unit,
        );
        let close = find(&tree, AutomationName, language.strings().ruler_tip_close).unwrap();
        event(&mut tree, close, EventId::ButtonClick, EventPayload::Unit);
        ACTIONS.with(|a| {
            assert_eq!(
                *a.borrow(),
                [
                    Action::Select(Mode::Bounds),
                    Action::ToggleList,
                    Action::Close
                ]
            )
        });
        tree.shutdown();
    }
}

#[test]
fn only_primary_grip_presses_begin_moving_and_every_capture_exit_stops_it() {
    use EventId::{
        BorderPointerCanceled, BorderPointerCaptureLost, BorderPointerPressed,
        BorderPointerReleased,
    };
    let model = Model {
        language: UiLanguage::Arabic,
        expanded: true,
        above: true,
        ..Model::default()
    };
    let mut tree = mount(&model);
    let grip = find(
        &tree,
        PropertyId::AutomationName,
        labels(model.language).grip,
    )
    .unwrap();
    assert_eq!(
        tree.runtime()
            .node(grip)
            .unwrap()
            .property(PropertyId::BorderCapturePointerOnPress),
        Some(&PropertyValue::Bool(true))
    );
    let press = |primary| {
        EventPayload::PointerEventInfo(PointerEventInfo {
            window_x: 225.5,
            window_y: 113.0,
            is_left_button_pressed: primary,
            is_right_button_pressed: !primary,
            ..Default::default()
        })
    };
    event(&mut tree, grip, BorderPointerPressed, press(false));
    assert!(ACTIONS.take().is_empty());
    assert!(tree.runtime().tooltip(grip).is_some());
    let row = find(&tree, PropertyId::AutomationId, "ruler-row").unwrap();
    event(&mut tree, row, BorderPointerPressed, press(true));
    assert!(ACTIONS.take().is_empty());
    event(&mut tree, row, BorderPointerPressed, press(false));
    assert_eq!(ACTIONS.take(), [Action::ToggleList]);
    for end in [
        BorderPointerReleased,
        BorderPointerCanceled,
        BorderPointerCaptureLost,
    ] {
        event(&mut tree, grip, BorderPointerPressed, press(true));
        assert!(tree.runtime().tooltip(grip).is_none());
        event(&mut tree, grip, EventId::BorderPointerExited, press(true));
        event(&mut tree, grip, EventId::BorderPointerEntered, press(true));
        assert!(tree.runtime().tooltip(grip).is_none());
        assert_eq!(
            find(
                &tree,
                PropertyId::AutomationName,
                labels(model.language).grip
            ),
            Some(grip)
        );
        let payload = if end == BorderPointerReleased {
            EventPayload::PointerEventInfo(PointerEventInfo::default())
        } else {
            EventPayload::Unit
        };
        event(&mut tree, grip, end, payload);
        assert!(tree.runtime().tooltip(grip).is_some());
        assert_eq!(
            ACTIONS.take(),
            [Action::BeginMove { x: 225.5, y: 113.0 }, Action::EndMove]
        );
    }
    // A native cancellation can resume model updates without a XAML release.
    event(&mut tree, grip, BorderPointerPressed, press(true));
    update(&mut tree, &model);
    assert!(tree.runtime().tooltip(grip).is_some());
    tree.shutdown();
}

#[test]
fn feedback_follows_the_anchor_and_replaces_the_toolbar_after_copy() {
    use PropertyId::{AutomationId, AutomationName, ProgressBarValue, TextBlockText};
    let language = UiLanguage::Arabic;
    let mut model = Model {
        language,
        expanded: true,
        notice: Some(Notice::Tolerance(72)),
        ..Model::default()
    };
    let mut tree = mount(&model);
    let text = labels(language);
    let progress = find(
        &tree,
        AutomationName,
        &format!("{}  72", language.strings().ruler_tolerance),
    )
    .unwrap();
    assert_eq!(
        tree.runtime()
            .node(progress)
            .unwrap()
            .property(ProgressBarValue),
        Some(&PropertyValue::F64(72.0))
    );
    let toolbar = find(&tree, AutomationId, "ruler-row").unwrap();
    let root = find(&tree, AutomationId, "ruler-root").unwrap();
    let parts = tree.runtime().node(root).unwrap().children().to_vec();
    assert_eq!(parts[0], toolbar);
    model.above = true;
    update(&mut tree, &model);
    assert_eq!(find(&tree, AutomationId, "ruler-row"), Some(toolbar));
    assert_eq!(
        tree.runtime().node(root).unwrap().children(),
        &[parts[2], parts[1], parts[0]]
    );
    model.notice_only = true;
    model.notice = Some(Notice::Copied("20 × 12\n16 × 9".into()));
    update(&mut tree, &model);
    assert!(find(&tree, TextBlockText, text.copied).is_some());
    assert!(find(&tree, TextBlockText, "20 × 12  +1").is_some());
    assert!(find(&tree, TextBlockText, text.empty).is_none());
    assert!(find(&tree, AutomationId, "ruler-toolbar").is_none());
    close_for_exit();
    assert!(!refresh(model));
    tree.shutdown();
}

#[test]
fn session_rows_keep_their_identity_and_ignore_late_pointer_exits() {
    use PropertyId::{AutomationId, AutomationName};
    let mut model = Model {
        expanded: true,
        language: UiLanguage::English,
        rows: [5, 23]
            .map(|id| Row {
                id,
                text: "12".to_owned(),
                mode: Mode::Horizontal,
            })
            .to_vec(),
        ..Model::default()
    };
    let mut tree = mount(&model);
    assert!(find(&tree, AutomationName, "Copy · 2 · Horizontal · 12").is_some());
    let first = find(&tree, AutomationId, "ruler-row-5").unwrap();
    let second = find(&tree, AutomationId, "ruler-row-23").unwrap();
    let pointer = EventPayload::PointerEventInfo(PointerEventInfo::default());
    for node in [first, second] {
        event(
            &mut tree,
            node,
            EventId::BorderPointerEntered,
            pointer.clone(),
        );
    }
    for node in [first, second] {
        event(
            &mut tree,
            node,
            EventId::BorderPointerExited,
            pointer.clone(),
        );
    }
    model.rows.remove(0);
    update(&mut tree, &model);
    assert_eq!(find(&tree, AutomationId, "ruler-row-23"), Some(second));
    for label in [
        "Copy · 1 · Horizontal · 12",
        "Remove measurement · 1 · Horizontal · 12",
        "Copy all",
        "Clear all",
    ] {
        let node = find(&tree, AutomationName, label).unwrap();
        event(&mut tree, node, EventId::ButtonClick, EventPayload::Unit);
    }
    ACTIONS.with(|a| {
        assert_eq!(
            *a.borrow(),
            [
                Action::Highlight(Some(5)),
                Action::Highlight(Some(23)),
                Action::Highlight(None),
                Action::Copy(23),
                Action::Remove(23),
                Action::CopyAll,
                Action::Clear
            ]
        )
    });
    tree.shutdown();
}
