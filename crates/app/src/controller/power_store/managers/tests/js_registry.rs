use super::*;

const SHARED: &str = r#"{"objects":[{"package":{"name":"@demo/tool","version":"2.0.0","description":"Global CLI"}}]}"#;

#[test]
fn shared_public_search_runs_once_and_does_not_need_node_or_npm() {
    let (managers, programs, _) = managers(
        FakePrograms {
            installed: vec!["pnpm", "bun"],
            output: vec![(("registry.npmjs.org", "search"), SHARED)],
            ..Default::default()
        },
        FakeNative::default(),
    );
    let result = managers.search("tool", None).unwrap();
    assert!(result.issues.is_empty());
    assert_eq!(
        result
            .packages
            .iter()
            .map(|p| p.key.clone())
            .collect::<Vec<_>>(),
        [
            PackageKey::new(ManagerKind::Pnpm, "pnpm", "@demo/tool"),
            PackageKey::new(ManagerKind::Bun, "bun", "@demo/tool")
        ]
    );
    assert_eq!(programs.ran().len(), 1);
    for manager in [ManagerKind::Pnpm, ManagerKind::Bun] {
        let result = managers.search("tool", Some(manager.as_str())).unwrap();
        assert_eq!(result.packages.len(), 1);
        assert_eq!(result.packages[0].key.manager, manager);
        assert_eq!(
            result.packages[0].available_version.as_deref(),
            Some("2.0.0")
        );
    }
    let mut prefs = PowerStorePreferences::default();
    for kind in [ManagerKind::Pnpm, ManagerKind::Bun] {
        prefs.set_manager(
            kind,
            ManagerSettings {
                enabled: false,
                ..Default::default()
            },
        );
    }
    managers.configure(&prefs);
    assert!(managers.search("tool", Some("pnpm")).is_err());
    let _ = managers.search("tool", None);
    assert_eq!(programs.ran().len(), 3);
}

#[test]
fn registry_failure_keeps_npm_results_and_reports_only_the_affected_managers() {
    let (catalog, programs, _) = managers(
        FakePrograms {
            installed: vec!["npm", "pnpm", "bun"],
            output: vec![
                (
                    ("registry.npmjs.org", "search"),
                    r#"{"error":"not available"}"#,
                ),
                (
                    ("npm", "search"),
                    r#"[{"name":"@demo/tool","version":"1.0.0"}]"#,
                ),
            ],
            ..Default::default()
        },
        FakeNative::default(),
    );
    let result = catalog.search("tool", None).unwrap();
    assert_eq!(result.packages.len(), 1);
    assert_eq!(result.packages[0].key.manager, ManagerKind::Npm);
    assert_eq!(
        result.issues.iter().map(|i| i.manager).collect::<Vec<_>>(),
        [ManagerKind::Pnpm, ManagerKind::Bun]
    );
    assert_eq!(programs.ran().len(), 2);
}

#[test]
fn js_details_use_the_selected_program_and_reject_unrelated_metadata() {
    let metadata = r#"{"name":"@demo/tool","version":"1.0.0","author":{"name":"Example"},"license":{"type":"MIT"}}"#;
    for manager in ManagerKind::JS {
        let verb = if manager == ManagerKind::Bun {
            "info"
        } else {
            "view"
        };
        let bin = manager.as_str();
        let (catalog, programs, _) = managers(
            FakePrograms {
                installed: vec![bin],
                output: vec![((bin, verb), metadata)],
                ..Default::default()
            },
            FakeNative::default(),
        );
        let details = catalog
            .details(&PackageKey::new(manager, bin, "@demo/tool"))
            .unwrap();
        assert_eq!(details.author, "Example");
        assert_eq!(details.license, "MIT");
        assert_eq!(programs.ran()[0].1, [verb, "@demo/tool", "--json"]);
        assert!(
            catalog
                .details(&PackageKey::new(manager, bin, "--help"))
                .is_err()
        );
        assert_eq!(programs.ran().len(), 1);
        assert!(
            catalog
                .details(&PackageKey::new(manager, bin, "other"))
                .is_err()
        );
    }
}
