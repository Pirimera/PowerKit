use super::*;
use powerkit_core::power_store::{InstalledTarget, ManagerProgram, OperationKind};

#[test]
fn powershell_removes_only_the_version_that_was_reviewed() {
    let (catalog, programs, _) = managers(
        FakePrograms {
            installed: vec!["pwsh"],
            output: vec![(
                ("pwsh", "-NoProfile"),
                r#"{"Name":"Example","Version":"1.0.0"}"#,
            )],
            ..Default::default()
        },
        FakeNative::default(),
    );
    let listed = catalog.list_installed().unwrap();
    let package = &listed.packages[0];
    let op = QueuedOperation {
        program: listed.programs.unwrap().remove(&ManagerKind::PowerShell7),
        key: package.key.clone(),
        installed: InstalledTarget::from_row(package),
        ..request()
    };
    catalog
        .run_operation(&op, &Cancel::default(), |_| {})
        .unwrap()
        .unwrap();
    let commands = programs.ran();
    let (_, args, write) = commands.last().unwrap();
    assert!(*write);
    assert_eq!(
        args.last().unwrap(),
        "Uninstall-Module -Name 'Example' -RequiredVersion '1.0.0' -Force -ErrorAction Stop"
    );
}

fn request() -> QueuedOperation {
    QueuedOperation {
        program: Some(Arc::new(ManagerProgram {
            executable: "pnpm".into(),
            configured: None,
            environment: None,
        })),
        setup: None,
        kind: OperationKind::Uninstall,
        key: PackageKey::new(ManagerKind::Pnpm, "pnpm", "tool"),
        name: "tool".into(),
        installed: Some(InstalledTarget {
            version: "1.0.0".into(),
            scope: Some("user".into()),
        }),
        options: Default::default(),
    }
}

#[test]
fn live_check_rejects_changed_missing_ambiguous_or_unreadable_installations() {
    for listed in [
        r#"[{"dependencies":{"tool":{"version":"2.0.0"}}}]"#,
        r#"[{"dependencies":{"other":{"version":"1.0.0"}}}]"#,
        r#"[{"dependencies":{"tool":{"version":"1.0.0"}}},{"dependencies":{"tool":{"version":"1.0.0"}}}]"#,
        "[]",
        "{",
    ] {
        let (catalog, programs, _) = managers(
            FakePrograms {
                installed: vec!["pnpm"],
                output: vec![
                    (("pnpm", "list"), listed),
                    (("pnpm", "remove"), ""),
                    (("pnpm", "update"), ""),
                ],
                ..Default::default()
            },
            FakeNative::default(),
        );
        for kind in [OperationKind::Uninstall, OperationKind::Update] {
            let op = QueuedOperation { kind, ..request() };
            assert!(
                catalog
                    .run_operation(&op, &Cancel::default(), |_| {})
                    .unwrap()
                    .is_err()
            );
        }
        assert!(
            programs
                .ran()
                .iter()
                .all(|(_, args, write)| !write && args[0] == "list")
        );
    }
}

#[test]
fn an_unverified_command_or_a_different_scope_never_receives_a_mutation() {
    let (catalog, programs, _) = managers(
        FakePrograms {
            installed: vec!["pnpm"],
            output: vec![
                (
                    ("pnpm", "list"),
                    r#"[{"dependencies":{"tool":{"version":"1.0.0"}}}]"#,
                ),
                (("pnpm", "remove"), ""),
            ],
            ..Default::default()
        },
        FakeNative::default(),
    );
    let mut wrong_scope = request();
    wrong_scope.installed.as_mut().unwrap().scope = Some("machine".into());
    let mut other_program = request();
    Arc::make_mut(other_program.program.as_mut().unwrap()).executable = "other-pnpm".into();
    let mut other_environment = request();
    Arc::make_mut(other_environment.program.as_mut().unwrap()).environment = Some("other".into());
    for op in [
        other_program,
        other_environment,
        QueuedOperation {
            program: None,
            ..request()
        },
        wrong_scope,
        QueuedOperation {
            installed: None,
            ..request()
        },
    ] {
        assert!(
            catalog
                .run_operation(&op, &Cancel::default(), |_| {})
                .unwrap()
                .is_err()
        );
    }
    assert!(programs.ran().iter().all(|(_, _, write)| !*write));
    assert_eq!(programs.ran().len(), 2);
}
