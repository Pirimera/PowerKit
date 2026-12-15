use super::*;

fn variant(kind: ManagerKind, id: &str) -> PackageSummary {
    let mut row = summary(id, false);
    row.key = PackageKey::new(kind, kind.as_str(), id);
    row.version = None;
    row.available_version = Some(
        if kind == ManagerKind::Bun {
            "3.0"
        } else {
            "2.0"
        }
        .into(),
    );
    row
}

fn js_session(installed: Vec<PackageSummary>) -> Bench {
    let mut b = Bench::new(installed);
    b.catalog.set_managers(
        ManagerKind::JS
            .iter()
            .map(|&kind| ManagerStatus {
                kind,
                presence: ManagerPresence::Available,
            })
            .collect(),
    );
    b.session.ensure_loaded();
    b.until("load", |v| v.status == Status::Ready);
    b.catalog.set_found(
        ManagerKind::JS
            .iter()
            .map(|&kind| variant(kind, "@demo/tool"))
            .collect(),
    );
    b.session.start_discover("tool".into(), None);
    b.until("search", |v| v.discover_status == Status::Ready);
    b
}

#[test]
fn one_catalogue_row_preserves_the_explicit_installer_through_navigation_and_batch_install() {
    let mut b = js_session(vec![]);
    let view = b.view();
    assert_eq!(view.discover_count, 1);
    let row = &view.discover_packages[0];
    assert_eq!(row.key.manager, ManagerKind::Npm);
    assert_eq!(row.install_managers, ManagerKind::JS);
    b.session.set_discover_selected(row.key.clone(), true);
    b.session
        .set_install_manager(&row.key, ManagerKind::Bun, &b.prefs);
    let bun = PackageKey::new(ManagerKind::Bun, "bun", "@demo/tool");
    // The old rendered row cannot act on a replacement.
    b.session
        .set_install_manager(&row.key, ManagerKind::Pnpm, &b.prefs);
    b.session.open_inspector(bun.clone());
    assert!(
        matches!(b.view().drawer,DrawerView::Inspector(info) if info.installable && info.key==bun)
    );
    b.session.open_discover();
    b.session.close_drawer();
    b.session.open_discover();
    let view = b.view();
    assert_eq!(view.discover_selected_count, 1);
    assert_eq!(view.discover_packages[0].key, bun);
    assert_eq!(view.discover_packages[0].available, "3.0");
    b.catalog.hold_operations();
    assert_eq!(
        b.session.enqueue_selected(OperationKind::Install, &b.prefs),
        1
    );
    assert_eq!(b.session.running.as_ref().unwrap().key, bun);
    b.session
        .set_install_manager(&bun, ManagerKind::Pnpm, &b.prefs);
    assert_eq!(b.view().discover_packages[0].key, bun);
    b.catalog.release_operations();
    let done = b.until("install", Bench::idle);
    assert_eq!(done.packages.len(), 1);
    assert_eq!(done.packages[0].key, bun);
    assert_eq!(b.catalog.ran().len(), 1);
}

#[test]
fn installed_copies_remain_separate_and_do_not_get_reinstalled() {
    let mut installed = vec![];
    for kind in [ManagerKind::Pnpm, ManagerKind::Bun] {
        let mut row = variant(kind, "@demo/tool");
        row.version = Some("1.0".into());
        installed.push(row);
    }
    let mut b = js_session(installed);
    let view = b.view();
    assert_eq!(view.packages.len(), 2);
    assert_ne!(view.packages[0].key, view.packages[1].key);
    assert!(view.packages.iter().all(|p| p.install_managers.is_empty()));
    let row = &view.discover_packages[0];
    assert!(row.installed && !row.installable);
    assert_eq!(row.key.manager, ManagerKind::Pnpm);
    b.session
        .set_install_manager(&row.key, ManagerKind::Npm, &b.prefs);
    let npm = b.view().discover_packages[0].clone();
    assert!(!npm.installed && npm.installable);
    b.session.set_discover_selected(npm.key.clone(), true);
    b.session
        .set_install_manager(&npm.key, ManagerKind::Bun, &b.prefs);
    assert_eq!(b.view().discover_selected_count, 0);
    assert_eq!(
        b.session.enqueue_selected(OperationKind::Install, &b.prefs),
        0
    );
    assert!(b.catalog.ran().is_empty());
}

#[test]
fn disabling_an_installer_or_narrowing_the_search_never_redirects_a_selection() {
    let mut b = js_session(vec![]);
    let key = b.view().discover_packages[0].key.clone();
    b.session.set_discover_selected(key, true);
    b.prefs.set_manager(
        ManagerKind::Npm,
        ManagerSettings {
            enabled: false,
            ..Default::default()
        },
    );
    b.session.reconcile_install_managers(&b.prefs);
    let view = b.view();
    assert_eq!(view.discover_packages[0].key.manager, ManagerKind::Pnpm);
    assert_eq!(view.discover_selected_count, 0);
    assert_eq!(
        view.discover_packages[0].install_managers,
        [ManagerKind::Pnpm, ManagerKind::Bun]
    );
    b.session.start_discover("tool".into(), Some("bun".into()));
    let view = b.until("narrow search", |v| v.discover_status == Status::Ready);
    let row = &view.discover_packages[0];
    assert_eq!(row.install_managers, [ManagerKind::Bun]);
    b.session
        .set_install_manager(&row.key, ManagerKind::Pnpm, &b.prefs);
    assert_eq!(b.view().discover_packages[0].key, row.key);
}

#[test]
fn only_matching_registry_ids_share_a_row_and_search_position() {
    let mut b = js_session(vec![]);
    let npm = variant(ManagerKind::Npm, "@one/cli");
    let pip = variant(ManagerKind::Pip, "@one/cli");
    b.session.publish_discovery(vec![
        npm.clone(),
        pip.clone(),
        npm.clone(),
        variant(ManagerKind::Bun, "@one/cli"),
        variant(ManagerKind::Pnpm, "@two/cli"),
    ]);
    let view = b.view();
    assert_eq!(view.discover_count, 3);
    assert_eq!(
        view.discover_packages[0].install_managers,
        [ManagerKind::Npm, ManagerKind::Bun]
    );
    assert_eq!(view.discover_packages[1].key, pip.key);
    assert_eq!(view.discover_packages[2].key.id, "@two/cli");
}
