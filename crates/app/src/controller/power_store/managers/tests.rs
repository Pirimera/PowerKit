//! The fan-out and the adapters over a fake programs port: no program is
//! started, so these run the same on every platform.
use super::*;
mod global_js;
mod js_registry;
mod runtime_only;
mod verification;
use std::sync::{Arc, Mutex};

/// Programs that exist only as names, with canned output per first argument.
#[derive(Default)]
struct FakePrograms {
    installed: Vec<&'static str>,
    /// (program, first argument) → standard output.
    output: Vec<((&'static str, &'static str), &'static str)>,
    exit_codes: BTreeMap<&'static str, i32>,
    runs: Mutex<Vec<(String, Vec<String>, bool)>>,
}
impl FakePrograms {
    fn ran(&self) -> Vec<(String, Vec<String>, bool)> {
        self.runs.lock().unwrap().clone()
    }
}
impl Programs for Arc<FakePrograms> {
    fn find(&self, name: &str) -> Option<PathBuf> {
        self.installed.contains(&name).then(|| PathBuf::from(name))
    }
    /// No manager has a home here: nothing on this machine is consulted.
    fn var(&self, _: &str) -> Option<std::ffi::OsString> {
        None
    }
    fn registry_search(
        &self,
        query: &str,
        cancelled: Option<&AtomicBool>,
    ) -> Result<String, CatalogError> {
        let path = Path::new("registry.npmjs.org");
        self.run(path, &["search", query], ProgramRun::Query(cancelled))?
            .into_stdout(path)
    }
    fn run(
        &self,
        program: &Path,
        args: &[&str],
        run: ProgramRun<'_>,
    ) -> Result<ProgramOutput, CatalogError> {
        let name = program.display().to_string();
        self.runs.lock().unwrap().push((
            name.clone(),
            args.iter().map(|arg| arg.to_string()).collect(),
            matches!(run, ProgramRun::Operation(_)),
        ));
        if run.is_cancelled() {
            return Err(CatalogError::Cancelled);
        }
        let first = if args.contains(&"--outdated") {
            "--outdated"
        } else {
            args.first().copied().unwrap_or_default()
        };
        self.output
            .iter()
            .find(|((program, arg), _)| *program == name && *arg == first)
            .map(|(_, text)| ProgramOutput {
                code: Some(self.exit_codes.get(first).copied().unwrap_or(0)),
                stdout: text.to_string(),
                stderr: String::new(),
            })
            .ok_or_else(|| CatalogError::Failed(format!("{name} {first} failed")))
    }
}

/// A native service that answers with fixed rows or one error.
#[derive(Default)]
struct FakeNative {
    installed: bool,
    rows: Vec<PackageSummary>,
    unavailable: Option<&'static str>,
    calls: Mutex<Vec<String>>,
}
impl NativePackages for Arc<FakeNative> {
    fn kind(&self) -> ManagerKind {
        ManagerKind::WinGet
    }
    fn sources(&self) -> &'static [&'static str] {
        &["winget", "msstore"]
    }
    fn seems_installed(&self) -> bool {
        self.installed
    }
    fn list_installed(&self) -> Result<Vec<PackageSummary>, CatalogError> {
        self.calls.lock().unwrap().push("list".into());
        match self.unavailable {
            Some(message) => Err(CatalogError::Unavailable(message.into())),
            None => Ok(self.rows.clone()),
        }
    }
    fn search(
        &self,
        query: &str,
        source: Option<&str>,
        _: &AtomicBool,
    ) -> Result<Vec<PackageSummary>, CatalogError> {
        self.calls
            .lock()
            .unwrap()
            .push(format!("search {query} {source:?}"));
        Ok(self.rows.clone())
    }
    fn details(&self, key: &PackageKey) -> Result<PackageDetails, CatalogError> {
        self.calls
            .lock()
            .unwrap()
            .push(format!("details {}", key.id));
        Err(CatalogError::Failed("no details".into()))
    }
    fn presence_when_unavailable(&self, message: &str) -> ManagerPresence {
        if message.contains("old") {
            ManagerPresence::TooOld
        } else {
            ManagerPresence::Missing
        }
    }
    fn after_listing(
        &self,
        packages: &[PackageSummary],
    ) -> (BTreeSet<PackageKey>, BTreeSet<PackageKey>) {
        // The first row plays the part of a store-delivered package.
        let managed = packages
            .first()
            .map(|row| row.key.clone())
            .into_iter()
            .collect();
        (managed, BTreeSet::new())
    }
}

fn row(manager: ManagerKind, source: &str, id: &str) -> PackageSummary {
    PackageSummary {
        key: PackageKey::new(manager, source, id),
        name: id.into(),
        version: Some("1.0".into()),
        available_version: None,
        update_available: false,
        scope: None,
        install_date: None,
        updated_at: None,
        icon: None,
    }
}
fn npm() -> FakePrograms {
    FakePrograms {
        installed: vec!["npm"],
        output: vec![
            (
                ("npm", "list"),
                r#"{"dependencies":{"typescript":{"version":"5.4.0"}}}"#,
            ),
            (
                ("npm", "outdated"),
                r#"{"typescript":{"current":"5.4.0","wanted":"5.4.5","latest":"5.5.0"}}"#,
            ),
            (("npm", "install"), ""),
        ],
        ..FakePrograms::default()
    }
}
fn managers(
    programs: FakePrograms,
    native: FakeNative,
) -> (Managers, Arc<FakePrograms>, Arc<FakeNative>) {
    let (programs, native) = (Arc::new(programs), Arc::new(native));
    let managers = Managers::new(Box::new(programs.clone()), Box::new(native.clone()));
    managers.configure(&PowerStorePreferences::default());
    (managers, programs, native)
}
fn presence(list: &[ManagerStatus], kind: ManagerKind) -> ManagerPresence {
    list.iter()
        .find(|status| status.kind == kind)
        .unwrap()
        .presence
}

#[test]
fn answers_keep_input_order_and_a_panic_stays_with_its_manager() {
    let jobs: Vec<(ManagerKind, Job<'static>)> = vec![
        (ManagerKind::Npm, job(|| Ok(Some(Vec::new())))),
        (ManagerKind::Pip, job(|| panic!("synthetic adapter panic"))),
        (ManagerKind::Cargo, job(|| Ok(None))),
    ];
    let answers = QuerySlots::default().gather(jobs, None);
    let kinds: Vec<ManagerKind> = answers.iter().map(|(kind, _)| *kind).collect();
    assert_eq!(
        kinds,
        [ManagerKind::Npm, ManagerKind::Pip, ManagerKind::Cargo]
    );
    assert!(matches!(&answers[0].1, Ok(Some(rows)) if rows.is_empty()));
    assert!(answers[1].1.is_err());
    assert!(matches!(answers[2].1, Ok(None)));
}

#[test]
fn a_superseded_manager_read_never_starts_or_blocks_other_managers() {
    let slots = QuerySlots::default();
    let busy = slots.acquire(ManagerKind::Npm, None).unwrap();
    let cancelled = AtomicBool::new(false);
    std::thread::scope(|scope| {
        let jobs = vec![
            (
                ManagerKind::Npm,
                job(|| panic!("superseded npm read started")),
            ),
            (
                ManagerKind::Pip,
                job(|| {
                    cancelled.store(true, Ordering::Release);
                    Ok(Some(Vec::new()))
                }),
            ),
        ];
        let (tx, rx) = std::sync::mpsc::channel();
        let slots = &slots;
        let cancelled = &cancelled;
        scope.spawn(move || {
            let _ = tx.send(slots.gather(jobs, Some(cancelled)));
        });
        let answers = rx.recv_timeout(std::time::Duration::from_secs(3));
        drop(busy);
        let answers = answers.unwrap();
        assert!(matches!(answers[0].1, Err(CatalogError::Cancelled)));
        assert!(matches!(answers[1].1, Ok(Some(_))));
        assert!(slots.acquire(ManagerKind::Npm, None).is_ok());
    });
}

#[test]
fn cancelled_discovery_does_not_start_native_or_cli_commands() {
    let (catalog, programs, native) = managers(npm(), FakeNative::default());
    assert_eq!(
        catalog.search_current("query", None, &AtomicBool::new(true)),
        Err(CatalogError::Cancelled)
    );
    assert!(programs.ran().is_empty());
    assert!(native.calls.lock().unwrap().is_empty());
}

#[test]
fn chocolatey_is_located_without_probing_and_version_checked_once_per_listing() {
    let programs = FakePrograms {
        installed: vec!["choco"],
        output: vec![
            (("choco", "--version"), "2.4.0"),
            (("choco", "list"), "sample|1.0"),
            (("choco", "outdated"), ""),
        ],
        ..Default::default()
    };
    let (catalog, programs, _) = managers(programs, FakeNative::default());
    assert_eq!(
        presence(&catalog.statuses(), ManagerKind::Chocolatey),
        ManagerPresence::Available
    );
    assert!(programs.ran().is_empty());
    let list = catalog.list_installed().unwrap();
    assert!(list.issues.is_empty());
    assert_eq!(list.packages.len(), 1);
    assert_eq!(
        programs
            .ran()
            .iter()
            .filter(|(_, args, _)| args[0] == "--version")
            .count(),
        1
    );
}

#[test]
fn a_cancel_is_remembered_and_ends_the_program_attached_later() {
    let stopped = Arc::new(AtomicBool::new(false));
    let cancel = Cancel::default();
    assert!(!cancel.is_cancelled());
    cancel.cancel();
    assert!(cancel.is_cancelled());
    // Attaching after the request stops the program at once.
    let flag = stopped.clone();
    cancel.attach(move || flag.store(true, Ordering::SeqCst));
    assert!(stopped.load(Ordering::SeqCst));

    // The usual order: attach, then cancel; nothing is stopped after detach.
    let count = Arc::new(Mutex::new(0));
    let cancel = Cancel::default();
    let seen = count.clone();
    cancel.attach(move || *seen.lock().unwrap() += 1);
    assert_eq!(*count.lock().unwrap(), 0);
    cancel.clone().cancel();
    assert_eq!(*count.lock().unwrap(), 1);
    cancel.detach();
    cancel.cancel();
    assert_eq!(*count.lock().unwrap(), 1);
}

#[test]
fn a_program_is_resolved_from_the_switch_the_custom_path_and_discovery() {
    let discovered = || Some(PathBuf::from("on-path"));
    let off = ManagerSettings {
        enabled: false,
        ..ManagerSettings::default()
    };
    assert_eq!(resolve(&off, discovered), None);
    assert_eq!(
        resolve(&ManagerSettings::default(), discovered),
        discovered()
    );
    // A missing custom program is not replaced by another install.
    let missing = ManagerSettings {
        executable: Some("no-such-dir/definitely-missing-tool".into()),
        ..ManagerSettings::default()
    };
    assert_eq!(resolve(&missing, discovered), None);
    let exe = std::env::current_exe().unwrap();
    let custom = ManagerSettings {
        executable: Some(exe.to_string_lossy().into_owned()),
        ..ManagerSettings::default()
    };
    assert_eq!(resolve(&custom, discovered), Some(exe));
}

#[test]
fn installed_packages_come_from_every_manager_that_is_present() {
    let native = FakeNative {
        installed: true,
        rows: vec![row(ManagerKind::WinGet, "winget", "Git.Git")],
        ..FakeNative::default()
    };
    let (managers, programs, _) = managers(npm(), native);
    let list = managers.list_installed().unwrap();
    let ids: Vec<&str> = list
        .packages
        .iter()
        .map(|row| row.key.id.as_str())
        .collect();
    // The native service answers first, then the command-line managers in order.
    assert_eq!(ids, ["Git.Git", "typescript"]);
    let typescript = &list.packages[1];
    assert_eq!(typescript.version.as_deref(), Some("5.4.0"));
    assert_eq!(typescript.available_version.as_deref(), Some("5.5.0"));
    assert!(typescript.update_available);
    assert_eq!(
        presence(&list.managers, ManagerKind::WinGet),
        ManagerPresence::Available
    );
    assert_eq!(
        presence(&list.managers, ManagerKind::Npm),
        ManagerPresence::Available
    );
    assert_eq!(
        presence(&list.managers, ManagerKind::Scoop),
        ManagerPresence::Missing
    );
    // What the platform says its own store delivers is passed on.
    assert!(list.store_managed.contains(&list.packages[0].key));
    // Queries are bounded, not cancellable.
    assert!(
        programs
            .ran()
            .iter()
            .all(|(_, _, cancellable)| !cancellable)
    );
}

#[test]
fn a_manager_that_is_switched_off_is_located_but_never_started() {
    let (managers, programs, native) = managers(npm(), FakeNative::default());
    let mut prefs = PowerStorePreferences::default();
    for kind in [ManagerKind::Npm, ManagerKind::WinGet] {
        let settings = ManagerSettings {
            enabled: false,
            ..prefs.manager(kind)
        };
        assert!(prefs.set_manager(kind, settings));
    }
    managers.configure(&prefs);
    assert!(!managers.is_enabled(ManagerKind::Npm));
    // npm is still reported as installed, with its path but no version.
    assert_eq!(
        presence(&managers.statuses(), ManagerKind::Npm),
        ManagerPresence::Available
    );
    let probe = managers.probe(ManagerKind::Npm);
    assert_eq!(probe.path.as_deref(), Some("npm"));
    assert_eq!(probe.version, None);
    // Nothing else is installed, so the listing has no manager to ask.
    assert!(managers.list_installed().is_err());
    assert!(programs.ran().is_empty());
    assert!(native.calls.lock().unwrap().is_empty());
    let key = PackageKey::new(ManagerKind::WinGet, "winget", "Git.Git");
    assert!(matches!(
        managers.details(&key),
        Err(CatalogError::Unavailable(_))
    ));
}

#[test]
fn an_old_native_service_is_reported_as_such_when_nothing_else_answers() {
    let native = FakeNative {
        installed: true,
        unavailable: Some("too old"),
        ..FakeNative::default()
    };
    let (managers, _, _) = managers(FakePrograms::default(), native);
    assert_eq!(
        managers.list_installed().err(),
        Some(CatalogError::Unavailable("too old".into()))
    );
    // With another manager answering, the list succeeds and carries the status.
    let native = FakeNative {
        installed: true,
        unavailable: Some("too old"),
        ..FakeNative::default()
    };
    let (managers, _, _) = self::managers(npm(), native);
    let list = managers.list_installed().unwrap();
    assert_eq!(
        presence(&list.managers, ManagerKind::WinGet),
        ManagerPresence::TooOld
    );
    assert_eq!(list.packages.len(), 1);
}

#[test]
fn a_search_asks_only_the_managers_the_source_names() {
    let programs = FakePrograms {
        output: vec![(("npm", "search"), "[]")],
        ..npm()
    };
    let native = FakeNative {
        rows: vec![row(ManagerKind::WinGet, "winget", "Git.Git")],
        ..FakeNative::default()
    };
    let (managers, programs, native) = managers(programs, native);
    assert!(
        managers
            .search("git", Some("npm"))
            .unwrap()
            .packages
            .is_empty()
    );
    assert_eq!(programs.ran().len(), 1);
    assert!(native.calls.lock().unwrap().is_empty());
    // A native source goes to the native service alone, with its name.
    let found = managers.search("git", Some("msstore")).unwrap().packages;
    assert_eq!(found.len(), 1);
    assert_eq!(programs.ran().len(), 1);
    assert_eq!(
        native.calls.lock().unwrap().as_slice(),
        [r#"search git Some("msstore")"#]
    );
    // An empty query is answered without starting npm.
    assert!(
        managers
            .search("  ", Some("npm"))
            .unwrap()
            .packages
            .is_empty()
    );
    assert_eq!(programs.ran().len(), 1);
}

#[test]
fn an_operation_runs_cancellably_and_the_native_service_keeps_its_own() {
    let (managers, programs, _) = managers(npm(), FakeNative::default());
    let operation = |manager: ManagerKind, source: &str, id: &str| QueuedOperation {
        program: Some(Arc::new(powerkit_core::power_store::ManagerProgram {
            executable: manager.as_str().to_owned(),
            configured: None,
            environment: None,
        })),
        setup: None,
        installed: None,
        kind: powerkit_core::power_store::OperationKind::Install,
        key: PackageKey::new(manager, source, id),
        name: id.into(),
        options: Default::default(),
    };
    let mut stages = Vec::new();
    let result = managers.run_operation(
        &operation(ManagerKind::Npm, "npm", "typescript"),
        &Cancel::default(),
        |progress| stages.push(progress.stage),
    );
    assert_eq!(result, Some(Ok(())));
    assert_eq!(
        programs.ran(),
        [(
            "npm".to_string(),
            vec!["install".to_string(), "-g".into(), "typescript".into()],
            true
        )]
    );
    assert_eq!(stages.first(), Some(&ProgressStage::Queued));
    assert_eq!(stages.last(), Some(&ProgressStage::Finishing));
    // A request made before the program starts cancels it.
    let cancel = Cancel::default();
    cancel.cancel();
    assert_eq!(
        managers.run_operation(
            &operation(ManagerKind::Npm, "npm", "typescript"),
            &cancel,
            |_| {}
        ),
        Some(Err(CatalogError::Cancelled))
    );
    assert_eq!(programs.ran().len(), 1, "cancelled before starting");
    let cancel = Cancel::default();
    assert_eq!(
        managers.run_operation(
            &operation(ManagerKind::Npm, "npm", "typescript"),
            &cancel,
            |_| cancel.cancel()
        ),
        Some(Err(CatalogError::Cancelled))
    );
    assert_eq!(programs.ran().len(), 1, "cancelled during preparation");
    // The native service's operations are not run here.
    assert_eq!(
        managers.run_operation(
            &operation(ManagerKind::WinGet, "winget", "Git.Git"),
            &Cancel::default(),
            |_| {}
        ),
        None
    );
}

#[test]
fn one_failed_source_preserves_successful_installed_and_search_rows() {
    let programs = FakePrograms {
        installed: vec!["npm"],
        ..Default::default()
    };
    let native = FakeNative {
        rows: vec![row(ManagerKind::WinGet, "winget", "Git.Git")],
        ..Default::default()
    };
    let (catalog, _, _) = managers(programs, native);
    let list = catalog.list_installed().unwrap();
    let search = catalog.search("git", None).unwrap();
    for (rows, issues) in [
        (list.packages, list.issues),
        (search.packages, search.issues),
    ] {
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].key.id, "Git.Git");
        assert_eq!(issues.len(), 1);
        assert_eq!(issues[0].manager, ManagerKind::Npm);
    }
}

#[test]
fn failed_update_comparison_retains_installed_packages_as_unchecked() {
    use powerkit_core::power_store::{StatusFilter, UpdateFilters};
    let mut programs = npm();
    programs.output.retain(|((_, verb), _)| *verb != "outdated");
    let (catalog, _, _) = managers(programs, FakeNative::default());
    let list = catalog.list_installed().unwrap();
    assert_eq!(list.packages.len(), 1);
    assert_eq!(list.issues[0].manager, ManagerKind::Npm);
    assert!(list.issues[0].diagnostic.contains("outdated"));
    assert_eq!(
        list.packages[0].status(&UpdateFilters::default(), false),
        StatusFilter::Unchecked
    );
    let mut programs = npm();
    programs.output[1].1 = "{}";
    let (catalog, _, _) = managers(programs, FakeNative::default());
    let list = catalog.list_installed().unwrap();
    assert!(list.issues.is_empty());
    assert_eq!(
        list.packages[0].status(&UpdateFilters::default(), false),
        StatusFilter::UpToDate
    );
}

#[test]
fn only_npm_outdated_accepts_exit_one_with_nonempty_valid_results() {
    for (code, text, valid) in [
        (1, r#"{"typescript":{"latest":"6.0.0"}}"#, true),
        (2, r#"{"typescript":{"latest":"6.0.0"}}"#, false),
        (1, r#"{"error":{"code":"E404"}}"#, false),
        (1, "{}", false),
        (1, "{", false),
        (0, "{", false),
        (0, "[]", false),
        (0, r#"{"typescript":{"latest":4}}"#, false),
    ] {
        let mut programs = npm();
        programs.output[1].1 = text;
        programs.exit_codes.insert("outdated", code);
        let (catalog, _, _) = managers(programs, FakeNative::default());
        let list = catalog.list_installed().unwrap();
        assert_eq!(list.issues.is_empty(), valid, "{code}: {text}");
        assert_eq!(list.packages[0].update_available, valid);
        assert_eq!(
            list.packages[0].available_version.as_deref(),
            valid.then_some("6.0.0")
        );
    }
    let mut programs = npm();
    programs.exit_codes.insert("list", 1);
    let (catalog, _, _) = managers(programs, FakeNative::default());
    let list = catalog.list_installed().unwrap();
    assert!(list.packages.is_empty());
    assert_eq!(list.issues.len(), 1);
}

#[test]
fn pip_outdated_distinguishes_a_valid_empty_result_from_broken_output() {
    for (text, expected) in [
        ("[]", Some("1")),
        (
            r#"[{"name":"T","version":"1","latest_version":"2"}]"#,
            Some("2"),
        ),
        ("[", None),
        ("{}", None),
        (r#"[{"name":"T"}]"#, None),
    ] {
        let programs = FakePrograms {
            installed: vec!["pip"],
            output: vec![
                (("pip", "list"), r#"[{"name":"t","version":"1"}]"#),
                (("pip", "--outdated"), text),
            ],
            ..Default::default()
        };
        let (catalog, _, _) = managers(programs, FakeNative::default());
        let list = catalog.list_installed().unwrap();
        assert_eq!(list.issues.is_empty(), expected.is_some(), "{text}");
        assert_eq!(list.packages[0].available_version.as_deref(), expected);
    }
}

#[test]
fn manager_setup_rejects_changed_payloads_and_installed_or_builtin_programs() {
    use powerkit_core::power_store::{ManagerSetup, OperationKind};
    let (catalog, programs, _) = managers(
        FakePrograms {
            installed: vec!["npm"],
            ..Default::default()
        },
        FakeNative::default(),
    );
    let plan = |manager| {
        ManagerSetup {
            manager,
            kind: OperationKind::Install,
        }
        .operation()
    };
    for kind in [
        ManagerKind::Npm,
        ManagerKind::WinGet,
        ManagerKind::PowerShell,
    ] {
        assert!(catalog.validate_setup(&plan(kind)).is_err());
    }
    let mut operation = plan(ManagerKind::Cargo);
    assert!(catalog.validate_setup(&operation).is_ok());
    operation.options.extra_args = Some("--other".into());
    assert!(catalog.validate_setup(&operation).is_err());
    operation.options = Default::default();
    operation.key.id = "Unreviewed.App".into();
    assert!(catalog.validate_setup(&operation).is_err());
    let mut prefs = PowerStorePreferences::default();
    prefs.set_manager(
        ManagerKind::WinGet,
        ManagerSettings {
            enabled: false,
            ..Default::default()
        },
    );
    catalog.configure(&prefs);
    assert!(catalog.validate_setup(&plan(ManagerKind::Cargo)).is_err());
    assert!(catalog.validate_setup(&plan(ManagerKind::Vcpkg)).is_ok());
    assert!(programs.ran().is_empty());
}

#[test]
fn manager_setup_chocolatey_upgrade_is_only_for_a_confirmed_old_version() {
    use powerkit_core::power_store::{ManagerSetup, OperationKind};
    for (version, old) in [("1.4.0", true), ("2.3.0", false), ("unknown", false)] {
        let (catalog, _, _) = managers(
            FakePrograms {
                installed: vec!["choco"],
                output: vec![(("choco", "--version"), version)],
                ..Default::default()
            },
            FakeNative::default(),
        );
        let setup = ManagerSetup {
            manager: ManagerKind::Chocolatey,
            kind: OperationKind::Update,
        };
        assert_eq!(catalog.validate_setup(&setup.operation()).is_ok(), old);
        assert!(
            catalog
                .validate_setup(
                    &ManagerSetup {
                        kind: OperationKind::Install,
                        ..setup
                    }
                    .operation()
                )
                .is_err()
        );
        let statuses = catalog.inventory().unwrap().managers;
        assert_eq!(
            presence(&statuses, ManagerKind::Chocolatey) == ManagerPresence::TooOld,
            old
        );
    }
}
