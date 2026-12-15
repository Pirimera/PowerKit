use super::*;
use powerkit_core::power_store::OperationKind;

const PNPM_LIST: &str = r#"[{"path":"global","dependencies":{"@scope/tool":{"version":"1.0.0"}}}]"#;
const PNPM_UPDATE: &str =
    r#"{"@scope/tool":{"current":"1.0.0","latest":"2.0.0","wanted":"1.0.0"}}"#;
const BUN_LIST: &str = "global node_modules (1 installed)\n└── @scope/tool@1.0.0\n";
const BUN_UPDATE: &str = "bun outdated v1.4.5 (a7733435c)\n|----------|\n| Package | Current | Update | Latest |\n| @scope/tool | 1.0.0 | 1.0.0 | 2.0.0 |\n|----------|\n";

#[test]
fn js_sources_offer_stable_releases_and_keep_invalid_versions_unchecked() {
    use powerkit_core::power_store::{StatusFilter, UpdateFilters};
    let (catalog, _, _) = managers(
        FakePrograms {
            installed: vec!["npm", "pnpm", "bun"],
            output: vec![
                (
                    ("npm", "list"),
                    r#"{"dependencies":{"cli":{"version":"1.0.0-rc.1"},"bad":{"version":"1.0.0"}}}"#,
                ),
                (
                    ("npm", "outdated"),
                    r#"{"cli":{"latest":"1.0.0"},"bad":{"latest":"unknown"}}"#,
                ),
                (
                    ("pnpm", "list"),
                    r#"[{"dependencies":{"cli":{"version":"1.0.0-rc.1"}}}]"#,
                ),
                (
                    ("pnpm", "outdated"),
                    r#"{"cli":{"current":"1.0.0-rc.1","latest":"1.0.0"}}"#,
                ),
                (
                    ("bun", "pm"),
                    "global node_modules (1 installed)\n└── cli@1.0.0-rc.1\n",
                ),
                (
                    ("bun", "outdated"),
                    "bun outdated v1.4.5\n| Package | Current | Update | Latest |\n| cli | 1.0.0-rc.1 | 1.0.0 | 1.0.0 |\n",
                ),
            ],
            ..Default::default()
        },
        FakeNative::default(),
    );
    let list = catalog.list_installed().unwrap();
    assert_eq!(list.packages.len(), 4);
    let filters = UpdateFilters::default();
    for row in &list.packages {
        if row.key.id == "bad" {
            assert_eq!(row.status(&filters, false), StatusFilter::Unchecked);
        } else {
            assert_eq!(row.status(&filters, false), StatusFilter::UpdatesOnly);
            assert_eq!(row.available_version.as_deref(), Some("1.0.0"));
        }
    }
}

#[test]
fn shared_ids_remain_distinct_global_installations() {
    let (catalog, programs, _) = managers(
        FakePrograms {
            installed: vec!["pnpm", "bun"],
            output: vec![
                (("pnpm", "list"), PNPM_LIST),
                (("pnpm", "outdated"), PNPM_UPDATE),
                (("bun", "pm"), BUN_LIST),
                (("bun", "outdated"), BUN_UPDATE),
            ],
            ..Default::default()
        },
        FakeNative::default(),
    );
    let list = catalog.list_installed().unwrap();
    assert_eq!(list.packages.len(), 2);
    assert!(list.issues.is_empty());
    for kind in [ManagerKind::Pnpm, ManagerKind::Bun] {
        let key = PackageKey::new(kind, kind.as_str(), "@scope/tool");
        let row = list.packages.iter().find(|r| r.key == key).unwrap();
        assert_eq!(row.version.as_deref(), Some("1.0.0"));
        assert_eq!(row.available_version.as_deref(), Some("2.0.0"));
        assert!(row.update_available);
    }
    let calls = programs.ran();
    assert_eq!(calls.len(), 4);
    assert!(
        calls
            .iter()
            .all(|(_, args, mutation)| !mutation && args.iter().any(|arg| arg == "-g"))
    );
}

#[test]
fn unusable_comparison_keeps_the_installed_row_unchecked() {
    for (tool, verb, list, outdated, status, expected) in [
        ("pnpm", "list", PNPM_LIST, PNPM_UPDATE, 1, Some("2.0.0")),
        ("pnpm", "list", PNPM_LIST, PNPM_UPDATE, 2, None),
        ("pnpm", "list", PNPM_LIST, "{}", 1, None),
        ("pnpm", "list", PNPM_LIST, "{}", 0, Some("1.0.0")),
        ("pnpm", "list", PNPM_LIST, "{", 0, None),
        ("bun", "pm", BUN_LIST, BUN_UPDATE, 1, None),
        ("bun", "pm", BUN_LIST, "unknown format", 0, None),
    ] {
        let (catalog, _, _) = managers(
            FakePrograms {
                installed: vec![tool],
                output: vec![((tool, verb), list), ((tool, "outdated"), outdated)],
                exit_codes: BTreeMap::from([("outdated", status)]),
                ..Default::default()
            },
            FakeNative::default(),
        );
        let result = catalog.list_installed().unwrap();
        assert_eq!(result.packages[0].available_version.as_deref(), expected);
        assert_eq!(result.issues.is_empty(), expected.is_some());
    }
}

#[test]
fn cli_operations_target_only_one_scoped_global_name_and_respect_cancellation() {
    for kind in [ManagerKind::Pnpm, ManagerKind::Bun] {
        let tool = kind.as_str();
        let (catalog, programs, _) = managers(
            FakePrograms {
                installed: vec![tool],
                output: vec![
                    ((tool, "list"), PNPM_LIST),
                    ((tool, "pm"), BUN_LIST),
                    ((tool, "add"), ""),
                    ((tool, "update"), ""),
                    ((tool, "remove"), ""),
                ],
                ..Default::default()
            },
            FakeNative::default(),
        );
        let mut operation = QueuedOperation {
            setup: None,
            program: Some(Arc::new(powerkit_core::power_store::ManagerProgram {
                executable: tool.into(),
                configured: None,
                environment: None,
            })),
            key: PackageKey::new(kind, tool, "@scope/tool"),
            kind: OperationKind::Install,
            name: "tool".into(),
            installed: None,
            options: Default::default(),
        };
        for (verb, args) in [
            (OperationKind::Install, vec!["add", "-g", "@scope/tool"]),
            (
                OperationKind::Update,
                vec!["update", "-g", "--latest", "@scope/tool"],
            ),
            (
                OperationKind::Uninstall,
                vec!["remove", "-g", "@scope/tool"],
            ),
        ] {
            operation.kind = verb;
            operation.installed = (verb != OperationKind::Install).then(|| {
                powerkit_core::power_store::InstalledTarget {
                    version: "1.0.0".into(),
                    scope: Some("user".into()),
                }
            });
            catalog
                .run_operation(&operation, &Cancel::default(), |_| {})
                .unwrap()
                .unwrap();
            let (name, actual, mutation) = programs.ran().pop().unwrap();
            assert!(mutation);
            assert_eq!(name, tool);
            assert_eq!(actual, args);
        }
        let cancel = Cancel::default();
        cancel.cancel();
        assert_eq!(
            catalog.run_operation(&operation, &cancel, |_| {}),
            Some(Err(CatalogError::Cancelled))
        );
        operation.key.id = "--all".into();
        assert!(
            catalog
                .run_operation(&operation, &Cancel::default(), |_| {})
                .unwrap()
                .is_err()
        );
        assert_eq!(
            programs
                .ran()
                .iter()
                .filter(|(_, _, mutation)| *mutation)
                .count(),
            3
        );
        assert_eq!(
            programs
                .ran()
                .iter()
                .filter(|(_, _, mutation)| !*mutation)
                .count(),
            2
        );
    }
}
