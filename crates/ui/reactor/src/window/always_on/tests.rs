//! Synthetic snapshots and events exercise the settings page without a desktop.
use super::super::{AppWindow, BRIDGE, Bridge, Page, Snapshot, publish, show_page};
use super::*;
use powerkit_app::ui::{DeviceImage, Host, HostHandle, MouseImageKind};
use powerkit_core::always_on::{IntervalOrigin, PowerSource};
use powerkit_core::locale::UiLanguage;
use powerkit_core::primitives::UtcTicks;
use std::{cell::RefCell, rc::Rc};
use windows_reactor::test::{
    Command as Operation, EventId, EventPayload, NodeId, PropertyId, PropertyValue, Pump,
    QueuedEvent, RecordingRuntime,
};

#[derive(Clone, Default)]
struct Recorder(Rc<RefCell<Vec<Intent>>>);
impl Host for Recorder {
    fn send(&self, intent: Intent) {
        self.0.borrow_mut().push(intent);
    }
    fn start_resize(&self, _: powerkit_app::controller::image_resizer::Job) {
        unreachable!()
    }
    fn mouse_image(&self, _: &'static str, _: MouseImageKind) -> Option<DeviceImage> {
        None
    }
}

type Tree = Pump<RecordingRuntime>;
fn find(tree: &Tree, property: PropertyId, label: &str) -> Option<NodeId> {
    let value = PropertyValue::Str(label.to_owned());
    tree.runtime().commands().iter().flatten().find_map(|op| {
        let Operation::Create { node, .. } = op else {
            return None;
        };
        (tree.runtime().node(*node)?.property(property) == Some(&value)).then_some(*node)
    })
}

fn send(tree: &mut Tree, name: &str, event: EventId, payload: EventPayload) {
    let node = find(tree, PropertyId::AutomationName, name).unwrap();
    let revision = tree.event_revision(node, event).unwrap();
    tree.queue_event(QueuedEvent::new(node, event, revision, payload));
    tree.dispatch_events().unwrap();
    tree.dispatch_components(16).unwrap();
}

#[test]
fn minute_edits_reject_fractional_or_invalid_input_and_ignore_programmatic_updates() {
    let view = AlwaysOnView::default();
    let field = MinutesField::Warning;
    for input in [None, Some(f64::NAN), Some(0.0), Some(2.5), Some(61.0)] {
        assert!(field.edit(&view, input).is_err());
    }
    assert_eq!(field.edit(&view, Some(5.0)), Ok(None));
    assert_eq!(
        field.edit(&view, Some(8.0)),
        Ok(Some(Intent::AlwaysOnWarnMinutes(8)))
    );
    assert_eq!(
        MinutesField::Extension.edit(&view, Some(75.0)),
        Ok(Some(Intent::AlwaysOnExtendMinutes(75)))
    );
}

#[test]
fn session_card_and_actions_follow_the_live_session_in_each_language() {
    use PropertyId::{AutomationName, TextBlockText};
    for lang in [UiLanguage::Turkish, UiLanguage::English, UiLanguage::Arabic] {
        let t = lang.strings();
        let host = Recorder::default();
        let mut snapshot = Snapshot {
            ui_language: lang,
            interval_minutes: 240,
            always_on_warn: true,
            always_on: AlwaysOnView {
                session: Session::interval(0, 90, IntervalOrigin::CommandLine),
                remaining_minutes: 82,
                end_time: Some("13:45".to_owned()),
                source: PowerSource {
                    on_ac: false,
                    battery: Some(72),
                },
                locked: true,
                extend_minutes: 45,
                ..Default::default()
            },
            ..Default::default()
        };
        BRIDGE.with(|b| {
            *b.borrow_mut() = Bridge {
                page: Page::AlwaysOn,
                latest: snapshot.clone(),
                ..Default::default()
            }
        });
        let mut tree = Tree::new(RecordingRuntime::default());
        tree.mount_view(View::component::<Shell>(AppWindow(HostHandle::new(
            host.clone(),
        ))))
        .unwrap();
        show_page(Page::AlwaysOn);
        tree.dispatch_components(16).unwrap();
        let title = session_title(&snapshot.always_on, t);
        assert!(title.contains(t.always_on_cli) && title.contains(&t.duration(90)));
        assert!(find(&tree, TextBlockText, &title).is_some());
        let time = format!(
            "{} {} · {} 13:45",
            t.duration(82),
            t.tray_always_on_left,
            t.expiry_until
        );
        assert!(find(&tree, TextBlockText, &time).is_some());
        let power = format!(
            "{} · {} · {}",
            t.awake.on_battery,
            t.percent(72),
            t.awake.display_locked
        );
        assert!(find(&tree, TextBlockText, &power).is_some());
        assert!(find(&tree, TextBlockText, t.awake.no_notifications).is_some());
        for minutes in [15, 30, 60, 45] {
            send(
                &mut tree,
                &t.extend_label(minutes),
                EventId::ButtonClick,
                EventPayload::Unit,
            );
            assert_eq!(
                host.0.borrow_mut().pop(),
                Some(Intent::AlwaysOnExtend(minutes))
            );
        }
        send(
            &mut tree,
            t.awake.stop,
            EventId::ButtonClick,
            EventPayload::Unit,
        );
        assert_eq!(
            host.0.borrow_mut().pop(),
            Some(Intent::Command(Command::AlwaysOnOff))
        );
        let first = format!("{} 1", t.awake.presets);
        send(
            &mut tree,
            &first,
            EventId::NumberBoxValueChanged,
            EventPayload::OptionalF64(Some(60.0)),
        );
        assert!(find(&tree, TextBlockText, t.awake.invalid_presets).is_some());
        assert!(host.0.borrow().is_empty());
        send(
            &mut tree,
            &first,
            EventId::NumberBoxValueChanged,
            EventPayload::OptionalF64(Some(20.0)),
        );
        assert_eq!(
            host.0.borrow_mut().pop(),
            Some(Intent::AlwaysOnPreset(0, 20))
        );
        assert!(find(&tree, TextBlockText, t.awake.invalid_presets).is_none());
        snapshot.always_on.session = Session::Expiry {
            end: 12345,
            target: UtcTicks(1),
        };
        snapshot.always_on.notifications_available = true;
        publish(snapshot.clone());
        tree.dispatch_components(16).unwrap();
        let active = |title: &str| format!("{title} · {}", t.awake.active);
        assert!(find(&tree, TextBlockText, &active(t.expiry_title)).is_some());
        assert!(find(&tree, TextBlockText, t.warn_hint).is_some());
        snapshot.always_on.session = Session::Process { pid: 42 };
        snapshot.always_on.bound_app = Some("editor".into());
        publish(snapshot.clone());
        tree.dispatch_components(16).unwrap();
        assert!(find(&tree, TextBlockText, &active(t.bind_title)).is_some());
        assert!(
            find(
                &tree,
                TextBlockText,
                &t.process_status.replace("{app}", "editor")
            )
            .is_some()
        );
        assert!(find(&tree, AutomationName, &t.extend_label(15)).is_none());
        snapshot.always_on.session = Session::Off;
        snapshot.always_on.bound_app = None;
        snapshot.always_on.stop_reason = Some(StopReason::ProcessExited);
        publish(snapshot);
        tree.dispatch_components(16).unwrap();
        assert!(find(&tree, TextBlockText, t.awake.process_exited).is_some());
        assert!(find(&tree, AutomationName, t.awake.stop).is_none());
        assert!(!tree.poisoned());
        tree.shutdown();
        BRIDGE.with(|b| *b.borrow_mut() = Bridge::default());
    }
}
