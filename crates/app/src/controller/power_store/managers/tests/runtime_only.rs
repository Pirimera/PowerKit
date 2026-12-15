use super::*;
use powerkit_core::power_store::{ManagerSetup, OperationKind};

fn setup(manager: ManagerKind) -> QueuedOperation {
    ManagerSetup {
        manager,
        kind: OperationKind::Install,
    }
    .operation()
}

#[test]
fn hosts_without_an_sdk_or_pip_can_be_offered_and_rechecked_for_setup() {
    for python in ["python", "py"] {
        let fake = FakePrograms {
            installed: vec!["dotnet", python],
            output: vec![
                (("dotnet", "--list-sdks"), ""),
                ((python, "-c"), "True\r\n"),
            ],
            ..Default::default()
        };
        let (catalog, programs, _) = managers(fake, FakeNative::default());
        let list = catalog.list_installed().unwrap();
        assert!(list.issues.is_empty());
        for kind in [ManagerKind::DotnetTool, ManagerKind::Pip] {
            assert_eq!(presence(&list.managers, kind), ManagerPresence::Missing);
            assert!(catalog.validate_setup(&setup(kind)).is_ok());
        }
        assert!(programs.ran().iter().all(|(_, _, operation)| !operation));
    }
}

#[test]
fn installed_components_and_inconclusive_probes_preserve_the_listing_failure() {
    for (sdks, pip_missing, code) in [("10.0.100 [C:\\sdk]", "False", 0), ("", "True", 1)] {
        let fake = FakePrograms {
            installed: vec!["dotnet", "python"],
            output: vec![
                (("dotnet", "--list-sdks"), sdks),
                (("python", "-c"), pip_missing),
            ],
            exit_codes: BTreeMap::from([("--list-sdks", code), ("-c", code)]),
            ..Default::default()
        };
        let (catalog, _, _) = managers(fake, FakeNative::default());
        let list = catalog.list_installed().unwrap();
        assert_eq!(list.issues.len(), 2);
        for kind in [ManagerKind::DotnetTool, ManagerKind::Pip] {
            assert_eq!(presence(&list.managers, kind), ManagerPresence::Available);
            assert!(catalog.validate_setup(&setup(kind)).is_err());
        }
    }
}

#[test]
fn component_queries_skip_disabled_custom_and_standalone_commands() {
    let fake = FakePrograms {
        installed: vec!["dotnet", "python"],
        ..Default::default()
    };
    let (catalog, programs, _) = managers(fake, FakeNative::default());
    for enabled in [false, true] {
        let mut cx = catalog.cx();
        for kind in [ManagerKind::DotnetTool, ManagerKind::Pip] {
            let settings = cx.settings.entry(kind).or_default();
            settings.enabled = enabled;
            settings.executable = enabled.then(|| "custom.exe".into());
        }
        assert!(!dotnet_tool::runtime_only(&cx));
        assert!(!pip::runtime_only(&cx));
    }
    assert!(programs.ran().is_empty());
    let standalone = FakePrograms {
        installed: vec!["pip"],
        ..Default::default()
    };
    let (catalog, programs, _) = managers(standalone, FakeNative::default());
    assert!(!pip::runtime_only(&catalog.cx()));
    assert!(programs.ran().is_empty());
}

#[test]
fn python_without_pip_uses_the_first_working_alternative_for_all_requests() {
    let kind = ManagerKind::Pip;
    for (expected, py_missing) in [("py", "False"), ("pip", "True")] {
        let fake = FakePrograms {
            installed: vec!["python", "py", "pip"],
            output: vec![
                (("python", "-c"), "True"),
                (("py", "-c"), py_missing),
                (("py", "-m"), r#"[{"name":"demo","version":"1"}]"#),
                (("pip", "list"), r#"[{"name":"demo","version":"1"}]"#),
                ((expected, "--outdated"), "[]"),
                (("pip", "--version"), "pip 24.0"),
                (("pip", "show"), "Name: demo"),
                (("pip", "index"), "Available versions: 1"),
                (("pip", "install"), ""),
            ],
            ..Default::default()
        };
        let (catalog, programs, _) = managers(fake, FakeNative::default());
        let _ = catalog.statuses();
        assert!(programs.ran().is_empty());
        let list = catalog.list_installed().unwrap();
        assert!(list.issues.is_empty());
        assert_eq!(presence(&list.managers, kind), ManagerPresence::Available);
        assert_eq!(list.packages[0].key.id, "demo");
        assert_eq!(catalog.probe(kind).path.as_deref(), Some(expected));
        assert!(catalog.validate_setup(&setup(kind)).is_err());

        let cx = catalog.cx();
        let key = PackageKey::new(kind, "pip", "other");
        assert_eq!(pip::search(&cx, "other").unwrap().unwrap()[0].key, key);
        pip::details(&cx, &key).unwrap();
        let operation = QueuedOperation {
            setup: None,
            program: None,
            key,
            name: "other".into(),
            kind: OperationKind::Install,
            installed: None,
            options: Default::default(),
        };
        pip::run_operation(&cx, &operation, &Cancel::default(), |_| {}).unwrap();
        for (name, args, _) in programs.ran() {
            if args[0] != "-c" {
                assert_eq!(name, expected);
                if expected == "py" {
                    assert_eq!(args[..2], ["-m", "pip"]);
                }
            }
        }
    }
}

#[test]
fn an_ambiguous_module_probe_cannot_switch_python_environments() {
    let (catalog, programs, _) = managers(
        FakePrograms {
            installed: vec!["python", "py", "pip"],
            output: vec![(("python", "-c"), "True"), (("pip", "list"), "[]")],
            exit_codes: BTreeMap::from([("-c", 1)]),
            ..Default::default()
        },
        FakeNative::default(),
    );
    let list = catalog.list_installed().unwrap();
    assert_eq!(list.issues.len(), 1);
    assert!(catalog.validate_setup(&setup(ManagerKind::Pip)).is_err());
    assert!(programs.ran().iter().all(|(name, _, _)| name == "python"));
}
