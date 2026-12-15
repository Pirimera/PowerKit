use super::*;
use powerkit_core::power_store::ManagerProgram;

fn pip_row() -> PackageSummary {
    let mut row = summary("demo", true);
    row.key = PackageKey::new(ManagerKind::Pip, "pip", "demo");
    row
}

#[test]
fn editing_a_program_revokes_only_its_queued_operations_even_if_restored() {
    let first = summary("Other", true);
    let next = summary("Third", true);
    let row = pip_row();
    let mut b = Bench::loaded(vec![first.clone(), row.clone(), next.clone()]);
    b.session.programs = Some(python("python", "A"));
    b.catalog.hold_operations();
    b.session
        .request_operation(OperationKind::Update, &first.key, &b.prefs);
    b.session
        .request_operation(OperationKind::Uninstall, &row.key, &b.prefs);
    let review = b.view().confirmation.unwrap();
    b.session.confirm(review.id, &b.prefs);
    b.session
        .request_operation(OperationKind::Update, &next.key, &b.prefs);
    assert_eq!(b.view().op.pending, 2);
    b.session.manager_changed(ManagerKind::Pip);
    assert_eq!(b.view().op.pending, 1);
    assert!(!b.session.can_manage(&row.key, &b.prefs));
    b.session.programs = Some(python("python", "A"));
    b.catalog.release_operations();
    b.until("other manager finishes", Bench::idle);
    assert_eq!(
        b.catalog.ran(),
        [
            (OperationKind::Update, first.key.id),
            (OperationKind::Update, next.key.id)
        ]
    );
}

fn python(path: &str, environment: &str) -> ProgramMap {
    BTreeMap::from([(
        ManagerKind::Pip,
        Arc::new(ManagerProgram {
            executable: path.to_owned(),
            configured: None,
            environment: Some(environment.to_owned()),
        }),
    )])
}

#[test]
fn disk_cache_is_read_only_until_the_live_inventory_arrives() {
    let row = pip_row();
    let prefs = PowerStorePreferences::default();
    let (mut s, sender) = cold_load_with_cache(vec![row.clone()]);
    assert!(s.poll_list());
    let cached = s.snapshot(&prefs);
    assert!(cached.from_cache && cached.refreshing);
    assert!(!cached.packages[0].removable && !cached.packages[0].actionable_update);
    assert_eq!(cached.visible_updatable_count, 0);
    s.request_operation(OperationKind::Uninstall, &row.key, &prefs);
    s.request_operation(OperationKind::Update, &row.key, &prefs);
    s.enqueue_updates(&prefs);
    assert_eq!(s.enqueue_visible_updates(&prefs), 0);
    assert!(s.running.is_none() && s.queue.is_empty() && s.confirmation.is_none());
    sender
        .send(ListOutcome::Done {
            mode: ListMode::Installed,
            generation: 1,
            packages: vec![row.clone()],
            programs: Some(python("python", "A")),
            managers: None,
            issues: vec![],
            store_managed: BTreeSet::new(),
            store_unverified: BTreeSet::new(),
        })
        .unwrap();
    assert!(s.poll_list());
    assert!(s.snapshot(&prefs).packages[0].removable);
    s.request_operation(OperationKind::Uninstall, &row.key, &prefs);
    assert!(s.confirmation.is_some());
}

#[test]
fn changed_executable_or_python_environment_revokes_a_waiting_removal() {
    for changed in [
        python("python-b", "A"),
        python("python-a", "B"),
        ProgramMap::new(),
    ] {
        let first = summary("Other", true);
        let row = pip_row();
        let mut b = Bench::loaded(vec![first.clone(), row.clone()]);
        b.session.programs = Some(python("python-a", "A"));
        b.catalog.hold_operations();
        b.session
            .request_operation(OperationKind::Update, &first.key, &b.prefs);
        b.session
            .request_operation(OperationKind::Uninstall, &row.key, &b.prefs);
        let review = b.view().confirmation.unwrap();
        assert_eq!(
            review.targets[0]
                .program
                .as_ref()
                .unwrap()
                .environment
                .as_deref(),
            Some("A")
        );
        b.session.confirm(review.id, &b.prefs);
        assert_eq!(b.view().op.pending, 1);
        b.session.programs = Some(changed);
        b.catalog.release_operations();
        b.until("other operation finishes", Bench::idle);
        assert_eq!(b.catalog.ran(), [(OperationKind::Update, first.key.id)]);
    }
}

#[test]
fn custom_program_edit_blocks_old_rows_before_the_replacement_inventory() {
    let row = pip_row();
    let mut b = Bench::loaded(vec![row.clone()]);
    b.session.programs = Some(python("python", "A"));
    b.session
        .request_operation(OperationKind::Uninstall, &row.key, &b.prefs);
    let review = b.view().confirmation.unwrap();
    b.prefs
        .managers
        .entry(ManagerKind::Pip)
        .or_default()
        .executable = Some("custom-python".into());
    assert!(!b.view().packages[0].removable);
    b.session.confirm(review.id, &b.prefs);
    assert!(b.session.running.is_none() && b.catalog.ran().is_empty());
    assert_eq!(b.view().notice, Some(Notice::OperationUnavailable));
}
