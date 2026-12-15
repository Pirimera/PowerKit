//! Session behaviour: list loading, selection, filters, queue and check scheduling.

use super::*;
mod approvals;
mod discovery;
use crate::testkit::FakeCatalog;
use powerkit_core::power_store::{ManagerKind, NO_MANAGERS_AVAILABLE};

/// A session over an empty fake catalog.
fn new_session() -> Session {
    Session::new(Arc::new(Arc::new(FakeCatalog::default())))
}

fn summary(id: &str, update: bool) -> PackageSummary {
    PackageSummary {
        key: PackageKey::new(ManagerKind::WinGet, "winget", id),
        name: id.into(),
        version: Some("1.0".into()),
        available_version: Some("2.0".into()),
        update_available: update,
        scope: Some("user".into()),
        install_date: Some("2026-10-01".into()),
        updated_at: Some("2026-11-01".into()),
        icon: None,
    }
}

#[test]
fn silent_refresh_keeps_cached_rows_instead_of_loading() {
    let mut session = Session {
        installed_packages: vec![summary("Alpha.App", false)],
        installed_status: Status::Ready,
        ..new_session()
    };
    session.refresh_installed(true);
    assert!(session.refreshing);
    assert!(matches!(session.installed_status, Status::Ready));
    assert_eq!(session.installed_packages.len(), 1);
    // Drop the in-flight worker so this unit test does not wait on managers.
    session.installed_generation += 1;
    session.installed_receiver = None;
    session.refreshing = false;

    let mut cold = new_session();
    cold.refresh_installed(true);
    assert!(!cold.refreshing);
    assert!(matches!(cold.installed_status, Status::Loading));
    cold.installed_generation += 1;
    cold.installed_receiver = None;
}

#[test]
fn discover_start_keeps_a_running_installed_load() {
    let (sender, receiver) = mpsc::channel();
    let mut session = Session {
        installed_status: Status::Loading,
        installed_generation: 1,
        installed_receiver: Some(receiver),
        discover_query: "git".into(),
        ..new_session()
    };
    session.refresh_discover();
    assert!(session.installed_receiver.is_some());
    assert!(matches!(session.installed_status, Status::Loading));
    assert!(matches!(session.discover_status, Status::Loading));

    sender
        .send(ListOutcome::Done {
            programs: None,
            mode: ListMode::Installed,
            generation: 1,
            packages: vec![summary("Alpha.App", false)],
            managers: None,
            issues: Vec::new(),
            store_unverified: BTreeSet::new(),
            store_managed: BTreeSet::new(),
        })
        .unwrap();
    assert!(session.poll_list());
    assert!(matches!(session.installed_status, Status::Ready));
    assert_eq!(session.installed_packages.len(), 1);

    // Drop the in-flight Discover worker so this unit test does not wait on managers.
    session.discover_generation += 1;
    session.discover_receiver = None;
}

#[test]
fn answers_from_a_superseded_load_are_ignored() {
    let (sender, receiver) = mpsc::channel();
    let mut session = Session {
        installed_status: Status::Loading,
        installed_generation: 2,
        installed_receiver: Some(receiver),
        ..new_session()
    };
    sender
        .send(ListOutcome::Done {
            programs: None,
            mode: ListMode::Installed,
            generation: 1,
            packages: vec![summary("Old.App", false)],
            managers: None,
            issues: Vec::new(),
            store_unverified: BTreeSet::new(),
            store_managed: BTreeSet::new(),
        })
        .unwrap();
    assert!(session.poll_list());
    assert!(matches!(session.installed_status, Status::Loading));
    assert!(session.installed_packages.is_empty());
}

#[test]
fn a_stopped_worker_fails_only_its_own_loading_list() {
    let (installed_sender, installed_receiver) = mpsc::channel::<ListOutcome>();
    let (discover_sender, discover_receiver) = mpsc::channel::<ListOutcome>();
    let mut session = Session {
        installed_status: Status::Loading,
        installed_generation: 1,
        installed_receiver: Some(installed_receiver),
        discover_status: Status::Loading,
        discover_generation: 1,
        discover_receiver: Some(discover_receiver),
        ..new_session()
    };
    drop(discover_sender);
    assert!(session.poll_list());
    assert!(
        matches!(&session.discover_status, Status::Failed(message) if message == LIST_WORKER_STOPPED)
    );
    assert!(matches!(session.installed_status, Status::Loading));
    assert!(session.installed_receiver.is_some());

    drop(installed_sender);
    assert!(session.poll_list());
    assert!(
        matches!(&session.installed_status, Status::Failed(message) if message == LIST_WORKER_STOPPED)
    );
}

fn cold_load_with_cache(packages: Vec<PackageSummary>) -> (Session, mpsc::Sender<ListOutcome>) {
    let (sender, receiver) = mpsc::channel();
    let session = Session {
        installed_status: Status::Loading,
        installed_generation: 1,
        installed_receiver: Some(receiver),
        ..new_session()
    };
    sender
        .send(ListOutcome::Cached {
            generation: 1,
            cache: InstalledCache {
                checked_at: "2026-11-19 09:00".into(),
                packages,
                store_managed: BTreeSet::new(),
            },
        })
        .unwrap();
    (session, sender)
}

#[test]
fn cached_msix_needs_a_live_signature_before_it_can_be_removed() {
    let row = summary("mSiX\\Example_1_arm64__abc", true);
    let prefs = PowerStorePreferences::default();
    let (mut session, sender) = cold_load_with_cache(vec![row.clone()]);
    assert!(session.poll_list());
    let cached = session.snapshot(&prefs);
    assert!(cached.from_cache && cached.packages[0].store_unverified);
    assert!(!cached.packages[0].removable);
    assert_eq!(cached.check.count, Some(0));
    session.request_operation(OperationKind::Uninstall, &row.key, &prefs);
    assert!(session.snapshot(&prefs).confirmation.is_none());
    session.enqueue_updates(&prefs);
    assert!(session.snapshot(&prefs).op.running.is_none());

    // The installed list itself is unchanged. Only the signature evidence differs.
    sender
        .send(ListOutcome::Done {
            programs: None,
            mode: ListMode::Installed,
            generation: 1,
            packages: vec![row.clone()],
            managers: None,
            issues: vec![],
            store_unverified: BTreeSet::new(),
            store_managed: BTreeSet::new(),
        })
        .unwrap();
    assert!(session.poll_list());
    let fresh = session.snapshot(&prefs);
    assert!(!fresh.from_cache && !fresh.packages[0].store_unverified);
    assert!(fresh.packages[0].removable);
    session.request_operation(OperationKind::Uninstall, &row.key, &prefs);
    assert!(session.snapshot(&prefs).confirmation.is_some());
}

#[test]
fn a_cold_load_shows_the_saved_list_until_the_managers_answer() {
    let (mut session, sender) = cold_load_with_cache(vec![summary("Saved.App", true)]);
    assert!(session.poll_list());
    assert!(matches!(session.installed_status, Status::Ready));
    assert!(session.refreshing && session.from_cache);
    assert!(session.installed_receiver.is_some());
    assert_eq!(session.last_checked.as_deref(), Some("2026-11-19 09:00"));
    assert_eq!(session.check_age, Some(CheckAge::Days(4)));
    assert_eq!(
        session.update_count(&PowerStorePreferences::default()),
        Some(0)
    );

    sender
        .send(ListOutcome::Done {
            programs: None,
            mode: ListMode::Installed,
            generation: 1,
            packages: vec![summary("Fresh.App", false)],
            managers: None,
            issues: Vec::new(),
            store_unverified: BTreeSet::new(),
            store_managed: BTreeSet::new(),
        })
        .unwrap();
    assert!(session.poll_list());
    assert!(!session.refreshing && !session.from_cache);
    assert!(session.installed_receiver.is_none());
    assert_eq!(session.check_age, Some(CheckAge::JustNow));
    assert_eq!(session.installed_packages[0].key.id, "Fresh.App");
    assert_eq!(
        session.update_count(&PowerStorePreferences::default()),
        Some(0)
    );
}

#[test]
fn last_check_age_advances_without_new_work_and_resets_even_for_unchanged_rows() {
    let mut session = new_session();
    let prefs = PowerStorePreferences::default();
    let label = |session: &Session| {
        session
            .snapshot(&prefs)
            .check
            .last_checked_text(UiLanguage::Turkish)
    };
    let now = session.catalog.now_local_stamp().0;
    assert!(!session.advance_check_clock(now));
    assert_eq!(label(&session), None);
    session.apply_installed(Vec::new(), BTreeSet::new());
    assert_eq!(label(&session).as_deref(), Some("az önce"));
    assert!(!session.advance_check_clock(now.plus_ms(59_999)));
    assert!(session.advance_check_clock(now.plus_ms(5 * 60_000)));
    assert_eq!(label(&session).as_deref(), Some("5 dakika önce"));
    assert!(session.advance_check_clock(now.plus_ms(3_600_000)));
    assert!(!session.advance_check_clock(now.plus_ms(3_660_000)));
    assert_eq!(label(&session).as_deref(), Some("1 saat önce"));
    assert!(!session.checking() && session.jobs.is_empty());
    assert!(session.advance_check_clock(UtcTicks::from_unix_ms(now.unix_ms() - 60_000)));
    assert_eq!(label(&session).as_deref(), Some("2026-11-23 10:00"));
    session.apply_installed(Vec::new(), BTreeSet::new());
    assert_eq!(label(&session).as_deref(), Some("az önce"));
}

#[test]
fn a_saved_list_and_the_final_answer_arriving_together_end_on_the_answer() {
    let (mut session, sender) = cold_load_with_cache(vec![summary("Saved.App", false)]);
    sender
        .send(ListOutcome::Done {
            programs: None,
            mode: ListMode::Installed,
            generation: 1,
            packages: vec![summary("Fresh.App", false)],
            managers: None,
            issues: Vec::new(),
            store_unverified: BTreeSet::new(),
            store_managed: BTreeSet::new(),
        })
        .unwrap();
    assert!(session.poll_list());
    assert_eq!(session.installed_packages[0].key.id, "Fresh.App");
    assert!(!session.refreshing && !session.from_cache);
}

#[test]
fn a_failed_refresh_keeps_the_saved_rows_and_says_so() {
    let (mut session, sender) = cold_load_with_cache(vec![summary("Saved.App", false)]);
    assert!(session.poll_list());
    sender
        .send(ListOutcome::Failed {
            mode: ListMode::Installed,
            generation: 1,
            error: NO_MANAGERS_AVAILABLE.into(),
            unavailable: true,
            managers: None,
        })
        .unwrap();
    assert!(session.poll_list());
    assert!(matches!(session.installed_status, Status::Ready));
    assert_eq!(session.installed_packages[0].key.id, "Saved.App");
    assert!(!session.refreshing);
    assert_eq!(
        session.notice,
        Some(Notice::RefreshFailed(NO_MANAGERS_AVAILABLE.into()))
    );
}

#[test]
fn a_saved_list_never_replaces_rows_a_check_already_loaded() {
    let (mut session, _sender) = cold_load_with_cache(vec![summary("Saved.App", false)]);
    session.apply_installed(vec![summary("Checked.App", false)], BTreeSet::new());
    assert!(session.poll_list());
    assert_eq!(session.installed_packages[0].key.id, "Checked.App");
    assert!(!session.from_cache);
}

#[test]
fn ensure_loaded_silently_refreshes_a_ready_cache() {
    let mut session = Session {
        installed_packages: vec![summary("Alpha.App", false)],
        installed_status: Status::Ready,
        ..new_session()
    };
    session.ensure_loaded();
    assert!(session.refreshing);
    assert!(matches!(session.installed_status, Status::Ready));
    session.installed_generation += 1;
    session.installed_receiver = None;
    session.refreshing = false;
}

#[test]
fn update_count_applies_current_filters() {
    let mut session = new_session();
    assert_eq!(
        session.update_count(&PowerStorePreferences::default()),
        None
    );
    session.store_updates(&[summary("A", true), summary("B", true), summary("C", false)]);
    let mut prefs = PowerStorePreferences::default();
    assert_eq!(session.update_count(&prefs), Some(2));
    prefs
        .filters
        .ignore(PackageKey::new(ManagerKind::WinGet, "winget", "A"));
    assert_eq!(session.update_count(&prefs), Some(1));
}

#[test]
fn first_periodic_check_waits_for_the_startup_delay() {
    let mut session = new_session();
    let start = Instant::now();
    session.tick(start, 60);
    assert!(!session.checking());
    assert_eq!(session.next_check, Some(start + FIRST_CHECK_DELAY));
}

#[test]
fn selection_accepts_only_listed_rows_and_select_all_respects_filters() {
    let mut session = new_session();
    let prefs = PowerStorePreferences::default();
    let a = summary("Alpha.App", true);
    let b = summary("Beta.App", false);
    session.installed_packages = vec![a.clone(), b.clone()];
    session.set_filter_text("alpha".into());
    session.set_select_all_visible(true, &prefs);
    assert_eq!(session.selected.len(), 1);
    assert!(session.selected.contains(&a.key));
    session.set_select_all_visible(false, &prefs);
    assert!(session.selected.is_empty());
}

#[test]
fn bulk_actions_skip_powerkit_and_non_updatable_rows() {
    let mut session = new_session();
    let own = summary(powerkit_core::power_store::OWN_PACKAGE_ID, true);
    let up = summary("Up.App", true);
    let cur = summary("Cur.App", false);
    session.installed_packages = vec![own.clone(), up.clone(), cur.clone()];
    for package in session.installed_packages.clone() {
        session.set_selected(package.key, true);
    }
    let prefs = PowerStorePreferences::default();
    session.running = Some(QueuedOperation {
        setup: None,
        program: None,
        installed: None,
        kind: OperationKind::Install,
        key: own.key,
        name: String::new(),
        options: InstallOptions::default(),
    });
    assert_eq!(session.enqueue_selected(OperationKind::Update, &prefs), 1);
    assert_eq!(session.queue.iter().next().unwrap().key, up.key);
}

#[test]
fn rows_report_their_own_running_and_waiting_operation() {
    let mut session = new_session();
    let prefs = PowerStorePreferences::default();
    let running = summary("Running.App", true);
    let waiting = summary("Waiting.App", true);
    let idle = summary("Idle.App", true);
    session.installed_packages = vec![running.clone(), waiting.clone(), idle.clone()];
    session.running = Some(QueuedOperation {
        setup: None,
        program: None,
        installed: None,
        kind: OperationKind::Update,
        key: running.key.clone(),
        name: running.name.clone(),
        options: InstallOptions::default(),
    });
    session.progress = Some(OperationProgress::new(
        powerkit_core::power_store::ProgressStage::Downloading,
        0.45,
    ));
    session.queue.push(QueuedOperation {
        setup: None,
        program: None,
        installed: None,
        kind: OperationKind::Update,
        key: waiting.key.clone(),
        name: waiting.name.clone(),
        options: InstallOptions::default(),
    });

    let snapshot = session.snapshot(&prefs);
    let operation = |id: &str| {
        snapshot
            .packages
            .iter()
            .find(|row| row.key.id == id)
            .and_then(|row| row.operation)
    };
    assert!(matches!(
        operation("Running.App"),
        Some(RowOperation::Running {
            kind: OperationKind::Update,
            id: 0,
            cancelling: false,
            progress: Some(OperationProgress {
                percent: Some(45),
                ..
            }),
        })
    ));
    assert_eq!(
        operation("Waiting.App"),
        Some(RowOperation::Pending {
            kind: OperationKind::Update,
            id: 1,
        })
    );
    assert_eq!(operation("Idle.App"), None);
}

#[test]
fn store_delivered_rows_are_never_bulk_uninstalled() {
    let mut session = new_session();
    let store = summary("Store.Delivered", false);
    session.installed_packages = vec![store.clone()];
    session.store_managed.insert(store.key.clone());
    session.set_selected(store.key.clone(), true);
    let prefs = PowerStorePreferences::default();
    assert_eq!(
        session.enqueue_selected(OperationKind::Uninstall, &prefs),
        0
    );
    assert!(session.queue.is_empty());
}

#[test]
fn update_all_on_page_respects_list_filters() {
    let mut session = new_session();
    let prefs = PowerStorePreferences::default();
    let winget = summary("Winget.Up", true);
    let mut local = summary("Local.Up", true);
    local.key = PackageKey::new(ManagerKind::WinGet, "local", "Local.Up");
    let local_current = {
        let mut package = summary("Local.Cur", false);
        package.key = PackageKey::new(ManagerKind::WinGet, "local", "Local.Cur");
        package
    };
    session.installed_packages = vec![winget.clone(), local.clone(), local_current];
    session.updates = Some(vec![winget.clone(), local.clone()]);
    session.set_source_checked("local", true);

    let snap = session.snapshot(&prefs);
    assert_eq!(snap.visible_count, 2);
    assert_eq!(snap.visible_updatable_count, 1);
    assert_eq!(snap.check.count, Some(2));

    // Keep an in-flight op so kick_queue leaves queued items in place.
    session.running = Some(QueuedOperation {
        setup: None,
        program: None,
        installed: None,
        kind: OperationKind::Install,
        key: summary("Busy.App", false).key,
        name: String::new(),
        options: InstallOptions::default(),
    });
    assert_eq!(session.enqueue_visible_updates(&prefs), 1);
    assert_eq!(session.queue.len(), 1);
    assert_eq!(session.queue.iter().next().unwrap().key, local.key);

    session.queue.clear();
    session.enqueue_updates(&prefs);
    assert_eq!(session.queue.len(), 2);
}

// ---- The session over a scripted catalog, end to end -----------------------

const SETTLE: Duration = Duration::from_secs(20);

struct Bench {
    catalog: Arc<FakeCatalog>,
    session: Session,
    prefs: PowerStorePreferences,
}
impl Bench {
    fn new(installed: Vec<PackageSummary>) -> Self {
        let catalog = Arc::new(FakeCatalog::default());
        catalog.set_installed(installed);
        Self {
            session: Session::new(Arc::new(catalog.clone())),
            catalog,
            prefs: PowerStorePreferences::default(),
        }
    }
    fn view(&self) -> Snapshot {
        self.session.snapshot(&self.prefs)
    }
    /// Polls like the main thread's timer until `done` holds.
    fn until(&mut self, what: &str, done: impl Fn(&Snapshot) -> bool) -> Snapshot {
        let start = Instant::now();
        loop {
            self.session.poll(&self.prefs);
            let view = self.view();
            if done(&view) {
                return view;
            }
            assert!(start.elapsed() < SETTLE, "timed out waiting for {what}");
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    fn loaded(installed: Vec<PackageSummary>) -> Self {
        let mut bench = Self::new(installed);
        bench.session.ensure_loaded();
        bench.until("the first list", |view| view.status == Status::Ready);
        bench
    }
    fn idle(view: &Snapshot) -> bool {
        view.op.running.is_none() && view.op.pending == 0 && !view.check.checking
    }
}
#[test]
fn a_cold_load_lists_installed_packages_and_counts_their_updates() {
    let mut bench = Bench::new(vec![summary("Alpha.App", true), summary("Beta.App", false)]);
    assert_eq!(bench.view().status, Status::Idle);
    bench.session.ensure_loaded();
    assert_eq!(bench.view().status, Status::Loading);
    let view = bench.until("the list", |view| view.status == Status::Ready);
    assert_eq!(view.total_installed, 2);
    assert_eq!(view.visible_updatable_count, 1);
    assert_eq!(view.check.count, Some(1));
    assert_eq!(view.check.last_checked.as_deref(), Some("2026-11-23 10:00"));
    assert!(!view.refreshing && !view.from_cache);
    assert!(!view.managers.is_empty());
    // Coming back to the page refreshes without blanking the rows.
    let before = bench.catalog.list_calls();
    bench.session.ensure_loaded();
    assert_eq!(bench.view().status, Status::Ready);
    assert!(bench.view().refreshing);
    bench.until("the silent refresh", |view| !view.refreshing);
    assert!(bench.catalog.list_calls() > before);
}

#[test]
fn queued_operations_run_one_at_a_time_in_order_and_are_recorded() {
    let (a, b) = (summary("Alpha.App", true), summary("Beta.App", true));
    let mut bench = Bench::loaded(vec![a.clone(), b.clone()]);
    let history_path = PathBuf::from("fake-store-history.txt");
    bench.session.load_history(history_path.clone());
    bench.catalog.hold_operations();
    bench
        .session
        .request_operation(OperationKind::Update, &a.key, &bench.prefs);
    bench
        .session
        .request_operation(OperationKind::Update, &b.key, &bench.prefs);
    let view = bench.view();
    assert_eq!(
        view.op.running.as_ref().map(|op| op.name.as_str()),
        Some("Alpha.App")
    );
    assert_eq!(view.op.pending, 1);
    let row = |view: &Snapshot, id: &str| {
        view.packages
            .iter()
            .find(|row| row.key.id == id)
            .and_then(|row| row.operation)
    };
    assert!(matches!(
        row(&view, "Alpha.App"),
        Some(RowOperation::Running { .. })
    ));
    assert_eq!(
        row(&view, "Beta.App"),
        Some(RowOperation::Pending {
            kind: OperationKind::Update,
            id: 2
        })
    );
    // Nothing ran while the first operation was still in flight.
    assert!(bench.catalog.ran().is_empty());

    let lists = bench.catalog.list_calls();
    bench.catalog.release_operations();
    let view = bench.until("the queue to drain", Bench::idle);
    assert_eq!(
        bench.catalog.ran(),
        [
            (OperationKind::Update, "Alpha.App".to_string()),
            (OperationKind::Update, "Beta.App".to_string()),
        ]
    );
    assert!(matches!(view.op.last, Some((_, OpResult::Succeeded))));
    // The finished batch started a check, which found nothing left to update.
    assert!(bench.catalog.list_calls() > lists);
    assert_eq!(view.check.count, Some(0));
    assert_eq!(view.visible_updatable_count, 0);

    bench.session.toggle_history_drawer();
    let history = bench.view().history;
    assert_eq!(history.len(), 2);
    assert_eq!(history[0].key.id, "Beta.App", "newest first");
    assert!(
        history
            .iter()
            .all(|entry| entry.outcome == HistoryOutcome::Succeeded)
    );
    bench.session.files.flush(Instant::now() + SETTLE);
    let saved = bench.catalog.written(&history_path).unwrap();
    assert!(saved.contains("Alpha.App") && saved.contains("Beta.App"));
}

#[test]
fn activity_keeps_history_open_while_live_work_changes() {
    let (a, b) = (summary("Alpha", true), summary("Beta", true));
    let mut bench = Bench::loaded(vec![a.clone(), b.clone()]);
    let previous = failed_entry(&a, OperationKind::Update);
    bench.session.history.push(previous.clone());
    bench.session.toggle_history_drawer();
    assert_eq!(
        bench.view().history.as_ref(),
        std::slice::from_ref(&previous)
    );

    bench.catalog.hold_operations();
    bench.session.enqueue_updates(&bench.prefs);
    let active = bench.view();
    assert_eq!(active.drawer, DrawerView::History);
    assert_eq!(active.op.running.unwrap().key, a.key);
    assert_eq!(active.op.pending_items[0].key, b.key);
    assert_eq!(active.history.as_ref(), std::slice::from_ref(&previous));
    assert!(bench.session.remove_pending(active.op.pending_items[0].id));
    assert!(bench.view().op.pending_items.is_empty());
    bench.catalog.release_operations();

    let idle = bench.until("activity to become idle", Bench::idle);
    assert_eq!(idle.drawer, DrawerView::History);
    assert_eq!(idle.history.len(), 2);
    assert_eq!(idle.history[0].outcome, HistoryOutcome::Succeeded);
    assert_eq!(idle.history[1], previous);
    bench.session.toggle_history_drawer();
    assert_eq!(bench.view().drawer, DrawerView::Hidden);
}

#[test]
fn cancelling_stops_the_running_operation_and_records_it_as_cancelled() {
    let a = summary("Alpha.App", true);
    let mut bench = Bench::loaded(vec![a.clone()]);
    bench.catalog.hold_operations();
    bench
        .session
        .request_operation(OperationKind::Update, &a.key, &bench.prefs);
    bench.session.cancel_running();
    assert!(bench.view().op.cancelling);
    let view = bench.until("the cancel", Bench::idle);
    assert!(matches!(view.op.last, Some((_, OpResult::Cancelled))));
    assert!(!view.op.cancelling);
    assert_eq!(bench.catalog.cancel_requests(), 1);
    assert!(bench.catalog.ran().is_empty());
    // The package still has its update.
    assert_eq!(view.visible_updatable_count, 1);
    bench.session.toggle_history_drawer();
    assert_eq!(bench.view().history[0].outcome, HistoryOutcome::Cancelled);
}

#[test]
fn a_failed_operation_is_reported_and_the_queue_continues() {
    let (a, b) = (summary("Alpha.App", true), summary("Beta.App", true));
    let mut bench = Bench::loaded(vec![a.clone(), b.clone()]);
    bench.catalog.fail_operations_on("Alpha.App");
    bench.catalog.hold_operations();
    bench
        .session
        .request_operation(OperationKind::Update, &a.key, &bench.prefs);
    bench
        .session
        .request_operation(OperationKind::Update, &b.key, &bench.prefs);
    bench.catalog.release_operations();
    let view = bench.until("the queue to drain", Bench::idle);
    assert_eq!(
        bench.catalog.ran(),
        [(OperationKind::Update, "Beta.App".to_string())]
    );
    assert!(matches!(view.op.last, Some((ref op, OpResult::Succeeded)) if op.name == "Beta.App"));
    bench.session.toggle_history_drawer();
    let history = bench.view().history;
    let failed = history
        .iter()
        .find(|entry| entry.key.id == "Alpha.App")
        .unwrap();
    assert_eq!(failed.outcome, HistoryOutcome::Failed);
    assert!(failed.log.contains("could not be changed"));
    let problem = view.problem.unwrap();
    assert_eq!(problem, Problem::Operation(failed.clone()));
    bench.session.copied("Beta.App".into());
    bench.session.show_problem();
    assert_eq!(bench.view().focus_problem, Some(problem.clone()));
    bench.session.show_history();
    assert_eq!(bench.view().history.len(), 2);
    assert!(bench.view().focus_problem.is_none());
    // Dismissing the banner clears the last result.
    bench.session.dismiss_notice();
    assert_eq!(bench.view().op.last, None);
    assert_eq!(bench.view().problem, Some(problem));
    bench.session.dismiss_problem();
    assert!(bench.view().problem.is_none());
}

#[test]
fn removal_reviews_only_visible_keys_and_preserves_hidden_selection() {
    let (a, b) = (summary("Alpha.App", true), summary("Beta.App", true));
    let mut bench = Bench::loaded(vec![a.clone(), b.clone()]);
    bench.session.set_select_all_visible(true, &bench.prefs);
    bench.session.set_filter_text("Beta".into());
    let view = bench.view();
    assert_eq!(view.selected_count, 2);
    assert_eq!(view.selected_hidden_count, 1);
    assert_eq!(view.selected_visible_count, 1);
    assert_eq!(view.selected_removable_count, 1);
    assert_eq!(view.selected_updatable_count, 1);
    assert_eq!(view.selected_ignorable_count, 1);
    assert_eq!(
        bench.session.ignorable_selection(&bench.prefs),
        std::slice::from_ref(&b.key)
    );
    bench
        .session
        .enqueue_selected(OperationKind::Uninstall, &bench.prefs);
    let first = bench.view().confirmation.unwrap();
    assert_eq!(first.targets.len(), 1);
    assert_eq!(first.targets[0].key, b.key);
    bench.session.cancel_confirmation();
    bench.session.confirm(first.id, &bench.prefs);
    assert_eq!(bench.view().selected_count, 2);
    assert!(Bench::idle(&bench.view()));
    bench
        .session
        .enqueue_selected(OperationKind::Uninstall, &bench.prefs);
    let review = bench.view().confirmation.unwrap();
    bench.session.reset_filters();
    // Expanding the filter after preview cannot expand the approved target set.
    bench.session.confirm(first.id, &bench.prefs);
    assert_eq!(bench.view().confirmation, Some(review.clone()));
    bench.session.confirm(review.id, &bench.prefs);
    let view = bench.until("the removal", Bench::idle);
    assert_eq!(bench.catalog.ran(), [(OperationKind::Uninstall, b.key.id)]);
    assert_eq!(view.selected_count, 1);
    assert!(
        view.packages
            .iter()
            .any(|row| row.key == a.key && row.selected)
    );
}

#[test]
fn switching_off_database_icons_keeps_manager_logos_and_never_replays_the_old_url() {
    const DB: &str = "https://example.invalid/database.png";
    const MANIFEST: &str = "https://example.invalid/manifest.png";
    let mut fallback = summary("A", false);
    let mut manifest = summary("B", false);
    manifest.icon = Some(MANIFEST.into());
    let mut bench = Bench::new(vec![fallback.clone(), manifest.clone()]);
    bench.catalog.set_database_icon(DB);
    bench.session.set_remote_icons(true);
    bench.session.ensure_loaded();
    bench.until("both logos", |view| {
        view.packages.len() == 2 && view.packages.iter().all(|row| row.icon.is_some())
    });
    assert_eq!(bench.catalog.icon_requests(), [MANIFEST, DB]);
    assert!(bench.session.installed_packages[0].icon.is_none());

    bench.session.set_remote_icons(false);
    assert!(bench.session.package_icon(&fallback).is_none());
    assert!(bench.session.package_icon(&manifest).is_some());
    fallback.version = Some("2.0".into());
    manifest.icon = Some("https://example.invalid/new.png".into());
    bench
        .catalog
        .set_installed(vec![fallback.clone(), manifest.clone()]);
    bench.session.refresh_installed(true);
    bench.until("new manifest logo", |view| {
        !view.refreshing
            && view.packages.iter().any(|row| {
                row.icon.as_deref() == Some(b"https://example.invalid/new.png".as_slice())
            })
    });
    assert!(bench.session.package_icon(&fallback).is_none());
    assert_eq!(
        bench
            .catalog
            .icon_requests()
            .iter()
            .filter(|url| *url == DB)
            .count(),
        1
    );
    bench.session.set_remote_icons(true);
    bench.until("database logo after re-enabling", |view| {
        view.packages.iter().all(|row| row.icon.is_some())
    });
    assert_eq!(bench.catalog.list_calls(), 2);
}

#[test]
fn queued_removal_requires_review_if_the_installed_version_or_scope_changes() {
    for change_scope in [false, true] {
        let (a, mut b) = (summary("A", true), summary("B", false));
        let mut bench = Bench::loaded(vec![a.clone(), b.clone()]);
        bench.catalog.hold_operations();
        bench
            .session
            .request_operation(OperationKind::Update, &a.key, &bench.prefs);
        bench
            .session
            .request_operation(OperationKind::Uninstall, &b.key, &bench.prefs);
        let first = bench.view().confirmation.unwrap();
        bench.session.confirm(first.id, &bench.prefs);
        assert_eq!(bench.view().op.pending, 1);
        if change_scope {
            b.scope = Some("machine".into());
        } else {
            b.version = Some("1.1".into());
        }
        bench.catalog.set_installed(vec![a.clone(), b.clone()]);
        bench.session.refresh_installed(true);
        bench.until("the changed installation", |view| !view.refreshing);
        bench.catalog.release_operations();
        bench.until("the first operation", Bench::idle);
        assert_eq!(bench.catalog.ran(), [(OperationKind::Update, a.key.id)]);
        let second = bench.view().confirmation.unwrap();
        assert_ne!(first.id, second.id);
        assert!(second.targets[0].installed.as_ref().unwrap().matches(&b));
        bench.session.confirm(first.id, &bench.prefs);
        assert_eq!(bench.view().confirmation, Some(second.clone()));
        bench.session.confirm(second.id, &bench.prefs);
        bench.until("the reviewed removal", Bench::idle);
        assert_eq!(bench.catalog.ran()[1], (OperationKind::Uninstall, b.key.id));
    }
}

#[test]
fn changed_queued_removal_leaves_another_review_intact() {
    let a = summary("A", true);
    let mut b = summary("B", false);
    let c = summary("C", false);
    let mut bench = Bench::loaded(vec![a.clone(), b.clone(), c.clone()]);
    bench.catalog.hold_operations();
    bench
        .session
        .request_operation(OperationKind::Update, &a.key, &bench.prefs);
    bench
        .session
        .request_operation(OperationKind::Uninstall, &b.key, &bench.prefs);
    let approval = bench.view().confirmation.unwrap();
    bench.session.confirm(approval.id, &bench.prefs);
    assert_eq!(bench.view().op.pending, 1);
    bench
        .session
        .request_operation(OperationKind::Uninstall, &c.key, &bench.prefs);
    let open = bench.view().confirmation.unwrap();
    assert_eq!(open.targets[0].key, c.key);

    b.version = Some("1.1".into());
    bench.catalog.set_installed(vec![a.clone(), b, c.clone()]);
    bench.session.refresh_installed(true);
    bench.until("new version of B", |view| !view.refreshing);
    bench.catalog.release_operations();
    bench.until("A completes and B is rejected", Bench::idle);
    let result = bench.view();
    assert_eq!(result.confirmation.as_ref(), Some(&open));
    assert_eq!(result.notice, Some(Notice::OperationUnavailable));
    assert_eq!(bench.catalog.ran(), [(OperationKind::Update, a.key.id)]);
    bench.session.confirm(open.id, &bench.prefs);
    bench.until("only C is removed", Bench::idle);
    assert_eq!(bench.catalog.ran()[1], (OperationKind::Uninstall, c.key.id));
}

#[test]
fn removal_uses_only_the_scope_of_the_installed_instance() {
    for scope in [Some("user".to_string()), None] {
        let mut row = summary("UserApp", false);
        row.scope = scope.clone();
        let mut bench = Bench::loaded(vec![row.clone()]);
        bench
            .prefs
            .managers
            .entry(ManagerKind::WinGet)
            .or_default()
            .scope = Some("machine".into());
        bench.prefs.set_options(
            row.key.clone(),
            InstallOptions {
                version: Some("2.0".into()),
                ..Default::default()
            },
        );
        bench
            .session
            .request_operation(OperationKind::Uninstall, &row.key, &bench.prefs);
        let review = bench.view().confirmation.unwrap();
        assert_eq!(review.targets[0].options.scope, scope);
        assert!(review.targets[0].options.version.is_none());
        assert_eq!(review.targets[0].installed.as_ref().unwrap().scope, scope);
    }
}

#[test]
fn changed_eligibility_or_version_requires_another_removal_review() {
    let (a, mut b) = (summary("Alpha.App", false), summary("Beta.App", false));
    let mut bench = Bench::loaded(vec![a.clone(), b.clone()]);
    bench.session.set_select_all_visible(true, &bench.prefs);
    bench
        .session
        .enqueue_selected(OperationKind::Uninstall, &bench.prefs);
    let first = bench.view().confirmation.unwrap();
    assert_eq!(first.targets.len(), 2);
    bench
        .session
        .apply_installed(vec![a.clone(), b.clone()], BTreeSet::from([a.key.clone()]));
    bench.session.confirm(first.id, &bench.prefs);
    let second = bench.view().confirmation.unwrap();
    assert_ne!(first.id, second.id);
    assert_eq!(second.targets.len(), 1);
    assert_eq!(second.targets[0].key, b.key);
    b.version = Some("1.1".into());
    bench
        .session
        .apply_installed(vec![b.clone()], BTreeSet::new());
    bench.session.confirm(second.id, &bench.prefs);
    let third = bench.view().confirmation.unwrap();
    assert_ne!(second.id, third.id);
    bench.session.set_filter_text("no match".into());
    bench.session.confirm(third.id, &bench.prefs);
    assert!(bench.view().confirmation.is_none());
    assert!(Bench::idle(&bench.view()));
    bench
        .session
        .request_operation(OperationKind::Uninstall, &b.key, &bench.prefs);
    let single = bench.view().confirmation.unwrap();
    assert_eq!(single.targets[0].key, b.key);
    assert!(!single.retry);
    bench.session.cancel_confirmation();
    assert!(bench.catalog.ran().is_empty());
}

#[test]
fn store_and_powerkit_are_guarded_on_direct_bulk_tray_and_retry_paths() {
    let own = summary(powerkit_core::power_store::OWN_PACKAGE_ID, true);
    let store = summary("Store.App", true);
    let mut bench = Bench::loaded(vec![own.clone(), store.clone()]);
    bench.session.store_managed.insert(store.key.clone());
    bench.session.set_select_all_visible(true, &bench.prefs);
    let view = bench.view();
    assert_eq!(view.check.count, Some(0));
    assert_eq!(view.selected_removable_count, 0);
    assert_eq!(view.selected_updatable_count, 0);
    assert_eq!(view.selected_ignorable_count, 0);
    assert!(view.packages.iter().all(|row| !row.actionable_update));
    for kind in [OperationKind::Uninstall, OperationKind::Update] {
        for row in [&own, &store] {
            bench
                .session
                .request_operation(kind, &row.key, &bench.prefs);
            let entry = failed_entry(row, kind);
            bench.session.history.push(entry.clone());
            bench.session.retry(entry, &bench.prefs);
            assert!(bench.view().confirmation.is_none());
        }
        assert_eq!(bench.session.enqueue_selected(kind, &bench.prefs), 0);
    }
    bench.session.enqueue_updates(&bench.prefs);
    assert!(Bench::idle(&bench.view()));
}

#[test]
fn page_commands_and_counts_have_the_same_limit_but_the_tray_is_global() {
    let mut session = new_session();
    session.installed_packages = (0..620)
        .map(|i| summary(&format!("App.{i:03}"), true))
        .collect();
    let prefs = PowerStorePreferences::default();
    let hidden = session.installed_packages.last().unwrap().key.clone();
    session.set_selected(hidden.clone(), true);
    session.set_select_all_visible(true, &prefs);
    let view = session.snapshot(&prefs);
    assert!(view.truncated && view.all_visible_selected);
    assert_eq!(view.visible_count, 620);
    assert_eq!(view.packages.len(), MAX_VISIBLE_PACKAGES);
    assert_eq!(view.visible_updatable_count, MAX_VISIBLE_PACKAGES);
    assert_eq!(view.selected_count, MAX_VISIBLE_PACKAGES + 1);
    assert_eq!(view.selected_hidden_count, 1);
    assert_eq!(view.selected_updatable_count, MAX_VISIBLE_PACKAGES);
    assert_eq!(view.selected_removable_count, MAX_VISIBLE_PACKAGES);
    assert_eq!(
        session.ignorable_selection(&prefs).len(),
        MAX_VISIBLE_PACKAGES
    );
    // Keep the queue stopped so every pending target can be inspected.
    session.running = Some(QueuedOperation {
        setup: None,
        program: None,
        installed: None,
        key: summary("Busy.App", false).key,
        kind: OperationKind::Install,
        name: String::new(),
        options: InstallOptions::default(),
    });
    assert_eq!(
        session.enqueue_visible_updates(&prefs),
        MAX_VISIBLE_PACKAGES
    );
    assert!(session.queue.iter().all(|op| op.key != hidden));
    assert_eq!(session.selected, BTreeSet::from([hidden]));
    session.enqueue_updates(&prefs);
    assert_eq!(session.queue.len(), 620);
}

#[test]
fn stale_queue_clicks_never_act_on_the_next_item_or_a_new_copy() {
    let (a, b, c) = (
        summary("Alpha", true),
        summary("Beta", true),
        summary("Charlie", true),
    );
    let mut bench = Bench::loaded(vec![a.clone(), b.clone(), c.clone()]);
    bench.catalog.hold_operations();
    bench.session.enqueue_updates(&bench.prefs);
    bench.session.enqueue_updates(&bench.prefs);
    bench
        .session
        .request_operation(OperationKind::Update, &a.key, &bench.prefs);
    let op = bench.view().op;
    let running = op.running.unwrap().id;
    assert_eq!(op.pending, 2);
    let waiting = op.pending_items[0].id;
    assert!(bench.session.remove_pending(waiting));
    bench
        .session
        .request_operation(OperationKind::Update, &b.key, &bench.prefs);
    assert!(!bench.session.remove_pending(waiting));
    let items = bench.view().op.pending_items;
    assert_eq!(items[0].key, c.key);
    assert_eq!(items[1].key, b.key);
    assert_ne!(items[1].id, waiting);
    bench.session.cancel_running_id(running);
    let view = bench.until("the next operation", |view| {
        view.op.running.as_ref().is_some_and(|op| op.key == c.key)
    });
    assert_eq!(view.op.running.unwrap().id, items[0].id);
    bench.session.cancel_running_id(running);
    assert!(!bench.view().op.cancelling);
    assert!(!bench.session.remove_pending(items[0].id));
    bench.catalog.release_operations();
    bench.until("the queue", Bench::idle);
    assert_eq!(
        bench.catalog.ran(),
        [
            (OperationKind::Update, c.key.id),
            (OperationKind::Update, b.key.id),
        ]
    );
}

fn failed_entry(row: &PackageSummary, kind: OperationKind) -> HistoryEntry {
    HistoryEntry {
        time: "2026-11-23 10:00".into(),
        kind,
        key: row.key.clone(),
        name: row.name.clone(),
        outcome: HistoryOutcome::Failed,
        log: "Failed".into(),
    }
}

#[test]
fn retry_uses_current_settings_and_checks_manager_availability_and_updates() {
    let row = summary("Alpha", true);
    let mut bench = Bench::loaded(vec![row.clone()]);
    let failed = failed_entry(&row, OperationKind::Update);
    bench.session.history.push(failed.clone());
    bench.prefs.set_options(
        row.key.clone(),
        InstallOptions {
            scope: Some("user".into()),
            ..Default::default()
        },
    );
    bench.session.retry(failed.clone(), &bench.prefs);
    let confirm = bench.view().confirmation.unwrap();
    assert!(confirm.retry);
    assert_eq!(confirm.targets[0].options.scope.as_deref(), Some("user"));
    bench.prefs.filters.ignore(row.key.clone());
    bench.session.confirm(confirm.id, &bench.prefs);
    assert!(bench.view().confirmation.is_none());
    assert!(Bench::idle(&bench.view()));
    let remove = failed_entry(&row, OperationKind::Uninstall);
    bench.session.history.push(remove.clone());
    bench.session.managers[0].presence = ManagerPresence::Missing;
    bench.session.retry(remove.clone(), &bench.prefs);
    assert!(bench.view().confirmation.is_none());
    bench.session.managers[0].presence = ManagerPresence::Available;
    bench.session.retry(remove.clone(), &bench.prefs);
    let confirm = bench.view().confirmation.unwrap();
    assert_eq!(confirm.kind, OperationKind::Uninstall);
    assert!(confirm.retry);
    bench.session.confirm(confirm.id, &bench.prefs);
    bench.until("the retry", Bench::idle);
    assert_eq!(
        bench.catalog.ran(),
        [(OperationKind::Uninstall, row.key.id)]
    );
    bench.session.retry(remove, &bench.prefs);
    assert!(bench.view().confirmation.is_none());
}

#[test]
fn a_newly_installed_key_blocks_both_reviewed_and_waiting_installations() {
    let busy = summary("Busy.App", true);
    let installed = summary("Git.Git", false);
    let mut available = installed.clone();
    available.version = None;
    let mut bench = Bench::loaded(vec![busy.clone()]);
    bench.catalog.set_found(vec![available.clone()]);
    let failed = failed_entry(&available, OperationKind::Install);
    bench.session.history.push(failed.clone());
    bench.session.retry(failed, &bench.prefs);
    let review = bench
        .until("the install check", |view| !view.retry_checking)
        .confirmation
        .unwrap();
    bench
        .session
        .apply_installed(vec![busy.clone(), installed.clone()], BTreeSet::new());
    bench.session.confirm(review.id, &bench.prefs);
    assert!(bench.view().confirmation.is_none());
    assert!(Bench::idle(&bench.view()));

    bench
        .session
        .apply_installed(vec![busy.clone()], BTreeSet::new());
    bench.session.discover_packages = vec![available.clone()];
    bench.catalog.hold_operations();
    bench.session.enqueue_updates(&bench.prefs);
    bench
        .session
        .request_operation(OperationKind::Install, &available.key, &bench.prefs);
    assert_eq!(bench.view().op.pending, 1);
    bench
        .session
        .apply_installed(vec![busy.clone(), installed], BTreeSet::new());
    bench.catalog.release_operations();
    bench.until("the queue to finish", Bench::idle);
    assert_eq!(bench.catalog.ran(), [(OperationKind::Update, busy.key.id)]);
}

#[test]
fn install_retry_rechecks_source_without_disturbing_the_current_search() {
    let mut row = summary("Git.Git", false);
    row.version = None;
    let mut bench = Bench::loaded(Vec::new());
    let failed = failed_entry(&row, OperationKind::Install);
    bench.session.history.push(failed.clone());
    let mut wrong = row.clone();
    wrong.key.source = "other".into();
    bench.catalog.set_found(vec![wrong]);
    bench.session.discover_query = "current".into();
    bench.session.retry(failed.clone(), &bench.prefs);
    assert!(bench.view().retry_checking);
    let view = bench.until("the source check", |view| !view.retry_checking);
    assert_eq!(view.notice, Some(Notice::OperationUnavailable));
    assert!(view.confirmation.is_none());
    bench.catalog.set_found(vec![row.clone()]);
    bench.session.retry(failed, &bench.prefs);
    let view = bench.until("the fresh match", |view| !view.retry_checking);
    assert_eq!(view.discover_query, "current");
    let confirm = view.confirmation.unwrap();
    assert!(confirm.retry);
    assert_eq!(confirm.targets[0].key, row.key);
    bench.session.confirm(confirm.id, &bench.prefs);
    bench.until("the install", Bench::idle);
    assert_eq!(bench.catalog.ran(), [(OperationKind::Install, row.key.id)]);
}

#[test]
fn a_failed_first_load_says_why_and_a_failed_refresh_keeps_the_rows() {
    let mut cold = Bench::new(Vec::new());
    cold.catalog
        .fail_listing(CatalogError::Unavailable("no managers".into()));
    cold.session.ensure_loaded();
    let view = cold.until("the failure", |view| view.status != Status::Loading);
    assert_eq!(view.status, Status::Unavailable("no managers".into()));

    let mut warm = Bench::loaded(vec![summary("Alpha.App", false)]);
    warm.catalog
        .fail_listing(CatalogError::Failed("manager crashed".into()));
    warm.session.ensure_loaded();
    let view = warm.until("the refresh to fail", |view| view.notice.is_some());
    assert_eq!(view.status, Status::Ready);
    assert_eq!(view.total_installed, 1);
    assert_eq!(
        view.notice,
        Some(Notice::RefreshFailed("manager crashed".into()))
    );
    assert!(!view.refreshing);
}

#[test]
fn discover_lists_packages_that_are_not_installed_and_installs_one() {
    let installed = summary("Alpha.App", false);
    let mut found = summary("Git.Git", false);
    found.version = None;
    let mut bench = Bench::loaded(vec![installed.clone()]);
    bench
        .catalog
        .set_found(vec![installed.clone(), found.clone()]);
    bench
        .session
        .start_discover("  a  ".into(), Some("all".into()));
    let view = bench.until("the search", |view| {
        view.discover_open && view.discover_status == Status::Ready
    });
    assert_eq!(view.discover_query, "a");
    assert_eq!(view.discover_source, None);
    // "Alpha.App" also matches the query but is already installed.
    assert_eq!(view.discover_packages.len(), 0);
    assert_eq!(view.packages[0].key, installed.key);
    bench.session.start_discover("git".into(), None);
    let view = bench.until("the second search", |view| {
        view.discover_packages.len() == 1
    });
    assert!(view.discover_packages[0].installable);

    bench
        .session
        .request_operation(OperationKind::Install, &found.key, &bench.prefs);
    bench.until("the install", Bench::idle);
    assert_eq!(
        bench.catalog.ran(),
        [(OperationKind::Install, "Git.Git".to_string())]
    );
    // The installed package leaves the Discover list and joins the Installed one.
    assert!(bench.view().discover_packages.is_empty());
    bench.session.exit_discover();
    let view = bench.until("the installed list", |view| {
        !view.discover_open && view.total_installed == 2
    });
    assert!(view.packages.iter().any(|row| row.key.id == "Git.Git"));
    // An empty query does not start a search.
    bench.session.start_discover("   ".into(), None);
    assert!(!bench.view().discover_open);
}

#[test]
fn discover_back_and_close_preserve_both_lists_and_a_new_query_resets_only_its_selection() {
    let mut installed = summary("Alpha", true);
    installed.key = PackageKey::new(ManagerKind::Pip, "pip", "Alpha");
    let mut bench = Bench::loaded(vec![installed.clone()]);
    bench.session.set_source_checked("pip", true);
    bench.session.set_filter_text("Alpha".into());
    bench.session.set_sort(SortKey::Name, false);
    bench.session.set_selected(installed.key.clone(), true);
    let original = bench.view();
    let mut found = vec![summary("App.One", false), summary("App.Two", false)];
    for row in &mut found {
        row.version = None;
    }
    bench.catalog.set_found(found.clone());
    bench
        .session
        .start_discover("App".into(), Some("winget".into()));
    let view = bench.until("the search", |view| view.discover_status == Status::Ready);
    assert_eq!(view.packages, original.packages);
    assert_eq!(view.discover_count, 2);
    for row in &found {
        bench.session.set_discover_selected(row.key.clone(), true);
    }
    bench.session.open_inspector(found[0].key.clone());
    let inspected = bench.view();
    assert!(inspected.discover_open);
    assert!(matches!(inspected.drawer, DrawerView::Inspector(info) if info.installable));
    bench.session.open_discover();
    let view = bench.view();
    assert_eq!(view.discover_selected_count, 2);
    assert_eq!(view.discover_query, "App");
    assert_eq!(view.discover_source.as_deref(), Some("winget"));
    assert!(view.discover_packages.iter().all(|row| row.selected));
    bench.session.close_drawer();
    assert!(bench.view().discover_packages.is_empty());
    assert!(bench.view().discover_descriptions.is_empty());
    assert_eq!(bench.view().discover_count, 2);
    bench.session.open_discover();
    assert_eq!(bench.view().discover_selected_count, 2);
    bench.session.close_drawer();
    assert_eq!(bench.view().query, original.query);
    assert_eq!(bench.view().packages, original.packages);
    bench.session.start_discover("One".into(), None);
    let view = bench.until("the next search", |view| {
        view.discover_status == Status::Ready
    });
    assert_eq!(view.discover_selected_count, 0);
    assert_eq!(view.selected_count, 1);
    assert_eq!(view.discover_count, 1);
    let key = found[0].key.clone();
    bench.session.set_discover_selected(key.clone(), true);
    found[0].version = Some("1.0".into());
    bench
        .session
        .apply_installed(vec![installed, found[0].clone()], BTreeSet::new());
    assert_eq!(bench.view().discover_count, 0);
    assert_eq!(bench.view().discover_selected_count, 0);
    bench
        .session
        .request_operation(OperationKind::Install, &key, &bench.prefs);
    assert!(Bench::idle(&bench.view()));
}

#[test]
fn partial_lists_keep_rows_and_route_the_catalogue_link_to_its_own_problem() {
    let mut session = new_session();
    let prefs = PowerStorePreferences::default();
    session.apply_list_outcome(ListOutcome::Done {
        programs: None,
        mode: ListMode::Installed,
        generation: 0,
        packages: vec![summary("Installed", false)],
        managers: None,
        store_unverified: BTreeSet::new(),
        store_managed: BTreeSet::new(),
        issues: vec![ManagerIssue::new(ManagerKind::Npm, "Installed issue")],
    });
    session.discover_generation = 2;
    let mut found = summary("Found", false);
    found.version = None;
    session.apply_list_outcome(ListOutcome::Done {
        programs: None,
        mode: ListMode::Discover,
        generation: 2,
        packages: vec![found],
        managers: None,
        store_unverified: BTreeSet::new(),
        store_managed: BTreeSet::new(),
        issues: vec![ManagerIssue::new(ManagerKind::Pip, "Search issue")],
    });
    session.apply_list_outcome(ListOutcome::Failed {
        mode: ListMode::Discover,
        generation: 1,
        error: "Outdated failure".into(),
        unavailable: false,
        managers: None,
    });
    let snapshot = session.snapshot(&prefs);
    assert_eq!(snapshot.installed_issues[0].manager, ManagerKind::Npm);
    assert_eq!(snapshot.discover_issues[0].manager, ManagerKind::Pip);
    assert_eq!(snapshot.discover_count, 1);
    assert_eq!(snapshot.total_installed, 1);
    assert_eq!(snapshot.problem.unwrap().message(), "npm: Installed issue");
    session.show_discover_problem();
    let snapshot = session.snapshot(&prefs);
    assert_eq!(snapshot.drawer, DrawerView::History);
    assert_eq!(
        snapshot.focus_problem.unwrap().message(),
        "pip: Search issue"
    );
    assert_eq!(snapshot.diagnostics.len(), 2);
    session.dismiss_problem();
    assert_eq!(
        session.snapshot(&prefs).problem.unwrap().message(),
        "pip: Search issue"
    );
    session.clear_history();
    assert!(session.snapshot(&prefs).diagnostics.is_empty());
}

#[test]
fn history_keeps_the_full_bounded_utf8_log_and_marks_truncation() {
    use powerkit_core::power_store::MAX_HISTORY_LOG_BYTES;
    let mut session = new_session();
    let mut failed = failed_entry(&summary("Alpha", false), OperationKind::Install);
    failed.log = "🚀".repeat(MAX_HISTORY_LOG_BYTES);
    session.history.push(failed);
    session.show_history();
    let snapshot = session.snapshot(&PowerStorePreferences::default());
    let log = &snapshot.history[0].log;
    assert!(log.ends_with('…'));
    assert!(log.len() <= MAX_HISTORY_LOG_BYTES);
    assert!(log.len() > MAX_HISTORY_LOG_BYTES - 4);
    assert_eq!(
        History::parse(&session.history.serialize()),
        session.history
    );
}

#[test]
fn export_writes_the_installed_packages_through_the_catalog() {
    let mut bench = Bench::loaded(vec![summary("Alpha.App", false), summary("Beta.App", true)]);
    let path = PathBuf::from("fake-export.json");
    bench.session.export(path.clone(), &bench.prefs.clone());
    let view = bench.until("the export", |view| view.notice.is_some());
    assert_eq!(
        view.notice,
        Some(Notice::Exported(2, path.display().to_string()))
    );
    let document = bench.catalog.written(&path).unwrap();
    assert!(document.contains("Alpha.App") && document.contains("Beta.App"));
    assert!(document.contains("2026-11-23T07:00:00.000-00:00"));
}

#[test]
fn shutdown_cancels_the_running_operation_and_drops_the_queue() {
    let (a, b) = (summary("Alpha.App", true), summary("Beta.App", true));
    let mut bench = Bench::loaded(vec![a.clone(), b.clone()]);
    bench.catalog.hold_operations();
    bench
        .session
        .request_operation(OperationKind::Update, &a.key, &bench.prefs);
    bench
        .session
        .request_operation(OperationKind::Update, &b.key, &bench.prefs);
    bench.session.shutdown();
    let view = bench.view();
    assert!(view.op.running.is_none());
    assert_eq!(view.op.pending, 0);
    assert_eq!(bench.catalog.cancel_requests(), 1);
    assert!(bench.catalog.ran().is_empty());
}

#[test]
fn an_empty_successful_check_is_known_zero() {
    let mut bench = Bench::new(Vec::new());
    assert_eq!(bench.view().check.count, None);
    bench.session.check_now();
    let v = bench.until("empty check", |v| !v.check.checking);
    assert_eq!(v.status, Status::Ready);
    assert_eq!(v.check.count, Some(0));
}

fn delayed_inventory(session: &mut Session) -> mpsc::Sender<ListOutcome> {
    let (tx, rx) = mpsc::channel();
    session.installed_receiver = Some(rx);
    session.check_now();
    tx
}

fn old_inventory(generation: u64, package: PackageSummary) -> ListOutcome {
    ListOutcome::Done {
        programs: None,
        mode: ListMode::Installed,
        generation,
        packages: vec![package],
        managers: Some(Vec::new()),
        issues: vec![ManagerIssue::new(ManagerKind::Pip, "stale error")],
        store_managed: Default::default(),
        store_unverified: Default::default(),
    }
}

#[test]
fn manual_refresh_supersedes_a_check_and_coalesces_followups() {
    let mut bench = Bench::new(vec![summary("Fresh", false)]);
    let tx = delayed_inventory(&mut bench.session);
    for _ in 0..5 {
        bench.session.refresh_installed(true);
    }
    tx.send(old_inventory(0, summary("Old", true))).unwrap();
    assert_eq!(bench.session.poll(&bench.prefs).1, None);
    let pending = bench.view();
    assert!(pending.check.checking && pending.check.last_checked.is_none());
    assert!(pending.problem.is_none() && pending.packages.is_empty());
    let v = bench.until("trailing read", |v| !v.check.checking);
    assert_eq!(v.packages[0].name, "Fresh");
    assert_eq!(bench.catalog.list_calls(), 1);
}

#[test]
fn post_operation_check_cannot_be_lost_or_overwritten_by_an_earlier_read() {
    let package = summary("Changed", true);
    let mut bench = Bench::loaded(vec![package.clone()]);
    let tx = delayed_inventory(&mut bench.session);
    let revision = bench.session.installed_generation;
    bench
        .session
        .request_operation(OperationKind::Update, &package.key, &bench.prefs);
    bench.until("successful update", |v| v.op.last.is_some());
    tx.send(old_inventory(revision, package)).unwrap();
    assert_eq!(bench.session.poll(&bench.prefs).1, None);
    assert_eq!(bench.view().packages[0].version, "2.0");
    let v = bench.until("follow-up check", Bench::idle);
    assert!(v.problem.is_none());
    assert_eq!(v.packages[0].version, "2.0");
    assert_eq!(v.check.count, Some(0));
    assert_eq!(bench.catalog.list_calls(), 2);
}

#[test]
fn unverified_store_rows_are_protected_until_a_fresh_scan() {
    let pkg = summary("MSIX\\Unverified", true);
    let mut session = new_session();
    let prefs = PowerStorePreferences::default();
    session.apply_list_outcome(ListOutcome::Done {
        programs: None,
        mode: ListMode::Installed,
        generation: 0,
        packages: vec![pkg.clone()],
        managers: None,
        issues: vec![],
        store_managed: Default::default(),
        store_unverified: BTreeSet::from([pkg.key.clone()]),
    });
    session.request_operation(OperationKind::Uninstall, &pkg.key, &prefs);
    session.enqueue_updates(&prefs);
    let v = session.snapshot(&prefs);
    assert!(v.confirmation.is_none() && v.op.running.is_none());
    assert_eq!(v.visible_updatable_count, 0);
    assert_eq!(v.check.count, Some(0));
    session.apply_list_outcome(ListOutcome::Done {
        programs: None,
        mode: ListMode::Installed,
        generation: 0,
        packages: vec![pkg.clone()],
        managers: None,
        issues: vec![],
        store_managed: Default::default(),
        store_unverified: Default::default(),
    });
    assert_eq!(session.snapshot(&prefs).visible_updatable_count, 1);
}

#[test]
fn retained_rows_from_disabled_managers_offer_no_actions() {
    let mut bench = Bench::loaded(vec![summary("Unavailable", true)]);
    bench
        .prefs
        .managers
        .entry(ManagerKind::WinGet)
        .or_default()
        .enabled = false;
    let v = bench.view();
    assert!(!v.packages[0].actionable_update && !v.packages[0].removable);
    assert_eq!(v.visible_updatable_count, 0);
    assert_eq!(v.check.count, Some(0));
    bench.session.query.status = StatusFilter::UpdatesOnly;
    assert!(bench.view().packages.is_empty());
    bench.session.query.status = StatusFilter::Unchecked;
    assert_eq!(bench.view().visible_count, 1);
}

#[test]
fn search_burst_supersedes_old_work_with_only_the_last_request() {
    let mut bench = Bench::new(Vec::new());
    let mut found = summary("needle10", false);
    found.version = None;
    bench.catalog.set_found(vec![found]);
    let (tx, rx) = mpsc::channel();
    bench.session.discover_receiver = Some(rx);
    bench.session.discover_status = Status::Loading;
    let first_cancel = bench.session.discover_cancel.clone();
    for i in 1..=10 {
        bench.session.start_discover(format!("needle{i}"), None);
    }
    assert!(first_cancel.load(std::sync::atomic::Ordering::Acquire));
    assert!(Arc::ptr_eq(&bench.session.discover_cancel, &first_cancel));
    tx.send(ListOutcome::Failed {
        mode: ListMode::Discover,
        generation: 0,
        error: "late".into(),
        unavailable: false,
        managers: None,
    })
    .unwrap();
    let view = bench.until("newest discovery", |v| v.discover_status == Status::Ready);
    assert_eq!(view.discover_query, "needle10");
    assert_eq!(view.discover_packages.len(), 1);
    assert!(bench.session.discover_problem.is_none());
}

#[test]
fn shutdown_discards_deferred_reads_before_reenable() {
    let mut session = new_session();
    let _held = delayed_inventory(&mut session);
    session.refresh_installed(true);
    session.start_discover("stale".into(), None);
    session.start_discover("new".into(), None);
    session.shutdown();
    session.poll(&PowerStorePreferences::default());
    assert!(!session.checking());
    assert!(session.installed_receiver.is_none());
    assert!(session.discover_receiver.is_none());
}

#[test]
fn opening_the_page_joins_a_cold_background_read() {
    let mut bench = Bench::new(vec![summary("Cold", true)]);
    bench.session.check_now();
    assert_eq!(bench.view().status, Status::Loading);
    let generation = bench.session.installed_generation;
    bench.session.ensure_loaded();
    bench.session.show_installed();
    assert_eq!(bench.session.installed_generation, generation);
    bench.until("one shared list", |v| v.status == Status::Ready);
    assert_eq!(bench.catalog.list_calls(), 1);
}

#[test]
fn ambiguous_installations_cannot_count_twice_or_hide_other_selections() {
    let installed = summary("Duplicate", true);
    let hidden = summary("Hidden", false);
    let mut bench = Bench::loaded(vec![installed.clone(), installed.clone(), hidden.clone()]);
    bench.session.set_selected(hidden.key, true);
    bench.session.set_filter_text("duplicate".into());
    bench.session.set_selected(installed.key, true);
    bench.session.set_select_all_visible(true, &bench.prefs);
    let view = bench.view();
    assert_eq!(view.selected_hidden_count, 1);
    assert_eq!(view.selected_visible_count, 0);
    assert!(!view.all_visible_selected);
    assert!(
        view.packages
            .iter()
            .all(|row| row.ambiguous && !row.removable && !row.selected)
    );
}

#[test]
fn update_does_not_inherit_an_unrelated_installation_scope() {
    let row = summary("User.App", true);
    let mut bench = Bench::loaded(vec![row.clone()]);
    bench
        .prefs
        .managers
        .entry(ManagerKind::WinGet)
        .or_default()
        .scope = Some("machine".into());
    bench.catalog.hold_operations();
    bench
        .session
        .request_operation(OperationKind::Update, &row.key, &bench.prefs);
    assert_eq!(
        bench
            .session
            .running
            .as_ref()
            .unwrap()
            .options
            .scope
            .as_deref(),
        Some("user")
    );
    bench.session.shutdown();
}

fn setup_bench(manager: ManagerKind, presence: ManagerPresence) -> Bench {
    let mut b = Bench::new(vec![]);
    let mut states = vec![ManagerStatus {
        kind: manager,
        presence,
    }];
    if manager != ManagerKind::WinGet {
        states.push(ManagerStatus {
            kind: ManagerKind::WinGet,
            presence: ManagerPresence::Available,
        });
    }
    b.catalog.set_managers(states);
    b.session.ensure_loaded();
    b.until("initial presence", |v| v.status == Status::Ready);
    b
}

#[test]
fn manager_setup_requires_a_current_review_and_checks_the_program_after_install() {
    let mut b = setup_bench(ManagerKind::Npm, ManagerPresence::Missing);
    let npm = ManagerKind::Npm;
    b.session.request_manager_setup(npm, &b.prefs);
    let review = b.view().confirmation.unwrap();
    assert_eq!(
        review.targets[0].key,
        PackageKey::new(ManagerKind::WinGet, "winget", "OpenJS.NodeJS.LTS")
    );
    assert!(review.targets[0].options.is_empty());
    assert!(b.catalog.ran().is_empty());
    b.session.cancel_confirmation();
    assert!(!b.session.confirm(review.id, &b.prefs));
    assert!(b.session.running.is_none());
    b.session.request_manager_setup(npm, &b.prefs);
    let id = b.view().confirmation.unwrap().id;
    assert!(!b.session.confirm(review.id, &b.prefs));
    assert_eq!(b.view().confirmation.unwrap().id, id);
    b.catalog.hold_operations();
    assert!(!b.session.confirm(id, &b.prefs));
    assert_eq!(b.view().manager_setups[&npm], ManagerSetupState::Busy);
    b.session.request_manager_setup(npm, &b.prefs);
    assert!(b.view().confirmation.is_none());
    b.catalog.release_operations();
    b.session.show_history();
    let done = b.until("manager detection", |v| {
        Bench::idle(v) && matches!(v.manager_probes.get(&npm), Some(ProbeView::Done(_)))
    });
    assert_eq!(done.managers[0].presence, ManagerPresence::Available);
    assert!(!done.manager_setups.contains_key(&npm));
    assert_eq!(done.history[0].outcome, HistoryOutcome::Succeeded);
    assert_eq!(
        b.catalog.ran(),
        vec![(OperationKind::Install, "OpenJS.NodeJS.LTS".into())]
    );
    assert_eq!(b.catalog.list_calls(), 2);
}

#[test]
fn manager_setup_respects_provider_custom_path_and_disabled_or_stale_targets() {
    let pip = ManagerKind::Pip;
    let mut b = setup_bench(pip, ManagerPresence::Missing);
    b.session.request_manager_setup(pip, &b.prefs);
    let id = b.view().confirmation.unwrap().id;
    b.prefs.set_manager(
        ManagerKind::WinGet,
        ManagerSettings {
            enabled: false,
            ..Default::default()
        },
    );
    assert_eq!(
        b.view().manager_setups[&pip],
        ManagerSetupState::NeedsWinGet
    );
    assert!(!b.session.confirm(id, &b.prefs));
    assert!(b.session.running.is_none());
    b.prefs.set_manager(
        pip,
        ManagerSettings {
            executable: Some(r"C:\tools\broken.exe".into()),
            ..Default::default()
        },
    );
    assert_eq!(b.view().manager_setups[&pip], ManagerSetupState::CustomPath);
    b.prefs.set_manager(
        pip,
        ManagerSettings {
            enabled: false,
            ..Default::default()
        },
    );
    assert!(!b.view().manager_setups.contains_key(&pip));
    b.prefs = Default::default();
    b.session.request_manager_setup(pip, &b.prefs);
    let id = b.view().confirmation.unwrap().id;
    b.session.managers[0].presence = ManagerPresence::Available;
    assert!(!b.session.confirm(id, &b.prefs));
    assert!(b.session.running.is_none());
    assert!(b.catalog.ran().is_empty());
}

#[test]
fn manager_setup_skips_a_pending_install_if_it_was_installed_elsewhere() {
    let mut b = setup_bench(ManagerKind::Scoop, ManagerPresence::Missing);
    b.session.managers.push(ManagerStatus {
        kind: ManagerKind::Cargo,
        presence: ManagerPresence::Missing,
    });
    b.catalog.hold_operations();
    for kind in [ManagerKind::Scoop, ManagerKind::Cargo] {
        b.session.request_manager_setup(kind, &b.prefs);
        let id = b.view().confirmation.unwrap().id;
        b.session.confirm(id, &b.prefs);
    }
    assert_eq!(b.view().op.pending, 1);
    b.session.managers.last_mut().unwrap().presence = ManagerPresence::Available;
    b.catalog.release_operations();
    b.until("batch", Bench::idle);
    assert_eq!(
        b.catalog.ran(),
        vec![(OperationKind::Install, "scoop".into())]
    );
}

#[test]
fn manager_setup_failure_retries_require_a_fresh_review() {
    let mut b = setup_bench(ManagerKind::Chocolatey, ManagerPresence::TooOld);
    b.catalog.fail_operations_on("chocolatey");
    b.session
        .request_manager_setup(ManagerKind::Chocolatey, &b.prefs);
    let review = b.view().confirmation.unwrap();
    assert_eq!(review.kind, OperationKind::Update);
    b.session.confirm(review.id, &b.prefs);
    b.session.show_history();
    let done = b.until("failure", Bench::idle);
    assert_eq!(done.history[0].outcome, HistoryOutcome::Failed);
    b.session.retry(done.history[0].clone(), &b.prefs);
    let retry = b.view().confirmation.unwrap();
    assert_ne!(review.id, retry.id);
    assert_eq!(review.setup, retry.setup);
    assert_eq!(review.targets, retry.targets);
    assert!(b.session.running.is_none());
}

#[test]
fn manager_setup_store_handoff_rechecks_and_never_claims_an_installation() {
    for presence in [ManagerPresence::Missing, ManagerPresence::TooOld] {
        let winget = ManagerKind::WinGet;
        let mut b = setup_bench(winget, presence);
        b.session.request_manager_setup(winget, &b.prefs);
        let review = b.view().confirmation.unwrap();
        assert_eq!(
            review.kind == OperationKind::Update,
            presence == ManagerPresence::TooOld
        );
        assert!(b.session.confirm(review.id, &b.prefs));
        assert_eq!(
            b.view().manager_setups[&winget],
            ManagerSetupState::WaitingForStore
        );
        assert!(!b.session.confirm(review.id, &b.prefs));
        b.catalog.set_managers(vec![ManagerStatus {
            kind: winget,
            presence: ManagerPresence::Available,
        }]);
        b.session.recheck_manager(winget);
        b.session.show_history();
        let done = b.until("Store detection", |v| {
            v.managers[0].presence == ManagerPresence::Available
        });
        assert!(done.history.is_empty() && b.catalog.ran().is_empty());
        assert!(!done.manager_setups.contains_key(&winget));
    }
}

#[test]
fn cancelled_manager_setup_is_recorded_and_can_be_requested_again() {
    let manager = ManagerKind::Vcpkg;
    let mut b = setup_bench(manager, ManagerPresence::Missing);
    b.catalog.hold_operations();
    b.session.request_manager_setup(manager, &b.prefs);
    let id = b.view().confirmation.unwrap().id;
    b.session.confirm(id, &b.prefs);
    b.session.cancel_running();
    b.session.show_history();
    let done = b.until("cancelled setup", Bench::idle);
    assert_eq!(done.history[0].outcome, HistoryOutcome::Cancelled);
    assert!(b.catalog.ran().is_empty());
    assert!(matches!(
        done.manager_setups.get(&manager),
        Some(ManagerSetupState::Ready(_))
    ));
    assert!(done.notice.is_none());
}

#[test]
fn store_launch_failure_and_timeout_allow_another_attempt() {
    let manager = ManagerKind::WinGet;
    let mut b = setup_bench(manager, ManagerPresence::Missing);
    for launch_fails in [true, false] {
        b.session.request_manager_setup(manager, &b.prefs);
        let id = b.view().confirmation.unwrap().id;
        assert!(b.session.confirm(id, &b.prefs));
        if launch_fails {
            b.session.app_installer_open_failed();
            assert_eq!(b.view().notice, Some(Notice::AppInstallerOpenFailed));
        } else {
            assert!(
                b.session
                    .poll_store_watch(&b.prefs, Instant::now() + Duration::from_secs(181))
            );
            assert!(b.view().notice.is_none());
        }
        assert!(matches!(
            b.view().manager_setups.get(&manager),
            Some(ManagerSetupState::Ready(_))
        ));
    }
    assert!(b.catalog.ran().is_empty());
}

#[test]
fn setup_warnings_survive_copying_multiple_missing_managers_and_dismissal() {
    let mut b = setup_bench(ManagerKind::Pnpm, ManagerPresence::Missing);
    b.session.managers.push(ManagerStatus {
        kind: ManagerKind::Bun,
        presence: ManagerPresence::Missing,
    });
    b.session.copied("setup link".into());
    b.session.setup_checks.insert(ManagerKind::Pnpm, true);
    b.session.setup_checks.insert(ManagerKind::Bun, true);
    b.session.setup_checks.insert(ManagerKind::Cargo, false);
    b.session.finish_setup_checks();
    let warnings = b.view().undetected_setups;
    assert_eq!(
        warnings,
        BTreeSet::from([ManagerKind::Pnpm, ManagerKind::Bun])
    );
    let Some(Notice::ManagerNotDetected(first)) = b.view().notice else {
        panic!("the copy confirmation hid the detection warning");
    };
    b.session.dismiss_notice();
    b.session.copied("another link".into());
    let Some(Notice::ManagerNotDetected(second)) = b.view().notice else {
        panic!("dismissing one warning hid both");
    };
    assert_ne!(first, second);
    assert_eq!(b.view().undetected_setups, BTreeSet::from([second]));
    b.session.dismiss_notice();
    b.session.finish_setup_checks();
    assert!(b.view().undetected_setups.is_empty());
    assert_eq!(b.view().notice, Some(Notice::Copied("another link".into())));
}

#[test]
fn detection_warning_waits_for_other_errors_then_clears_on_redetection() {
    let manager = ManagerKind::Bun;
    let mut b = setup_bench(manager, ManagerPresence::Missing);
    b.session.notice = Some(Notice::HistoryWriteFailed);
    b.session.setup_checks.insert(manager, true);
    b.session.finish_setup_checks();
    assert_eq!(b.view().notice, Some(Notice::HistoryWriteFailed));
    assert!(b.view().undetected_setups.contains(&manager));
    b.session.dismiss_notice();
    assert_eq!(b.view().notice, Some(Notice::ManagerNotDetected(manager)));
    b.session.managers[0].presence = ManagerPresence::Available;
    b.session.finish_setup_checks();
    assert!(b.view().undetected_setups.is_empty());
    assert!(b.view().notice.is_none());
}

#[test]
fn successful_setup_and_missing_program_have_separate_feedback() {
    let manager = ManagerKind::Npm;
    let mut b = setup_bench(manager, ManagerPresence::Missing);
    b.session.setup_checks.insert(manager, true);
    b.session.finish_setup_checks();
    assert_eq!(b.view().notice, Some(Notice::ManagerNotDetected(manager)));
    b.session.managers[0].presence = ManagerPresence::Available;
    b.session.finish_setup_checks();
    assert!(b.view().notice.is_none());
}
