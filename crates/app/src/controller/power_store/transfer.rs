//! Import preview and commit, plus background transfer jobs.
use super::*;
use powerkit_core::power_store::{
    ImportDocument, ImportError, encode_package_key, import_document,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImportBlock {
    ManagerUnavailable,
    Unavailable,
    Installed,
    Invalid,
    OptionsFull,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportRow {
    pub package: ExportPackage,
    pub selected: bool,
    pub blocked: Option<ImportBlock>,
}

#[derive(Default)]
pub(super) struct ImportState {
    serial: u64,
    rows: Vec<ImportRow>,
}

pub(super) enum Outcome {
    Imported(u64, String, Result<ImportDocument, ImportError>),
    Exported(Notice),
}

impl Session {
    /// Read and merge both sections of the file off the UI thread. A later file
    /// choice or Clear supersedes any outstanding read.
    pub fn import_from(&mut self, path: PathBuf) {
        self.clear_import();
        let serial = self.import.serial;
        self.spawn_job(move |catalog| {
            let result = catalog
                .read_text(&path)
                .map_err(|_| ImportError::Invalid)
                .and_then(|text| import_document(&text));
            JobOutcome::Transfer(Outcome::Imported(
                serial,
                path.display().to_string(),
                result,
            ))
        });
    }

    pub(super) fn finish_transfer(&mut self, outcome: Outcome) {
        match outcome {
            Outcome::Exported(notice) => self.notice = Some(notice),
            Outcome::Imported(serial, path, result) if serial == self.import.serial => match result
            {
                Ok(document) => {
                    self.load_import(document.packages);
                    if document.skipped > 0 {
                        self.notice = Some(Notice::ImportSkipped(document.skipped));
                    }
                }
                Err(ImportError::UnsupportedSchema(schema)) => {
                    self.notice = Some(Notice::ImportSchema(schema))
                }
                Err(ImportError::Invalid) => self.notice = Some(Notice::ImportFailed(path)),
            },
            Outcome::Imported(..) => {}
        }
    }

    pub fn load_import(&mut self, packages: Vec<ExportPackage>) {
        self.import.rows = packages
            .into_iter()
            .map(|package| ImportRow {
                package,
                selected: true,
                blocked: None,
            })
            .collect();
        self.notice = Some(Notice::Imported(self.import.rows.len()));
    }

    pub fn set_import(&mut self, key: &PackageKey, selected: bool) {
        if let Some(row) = self
            .import
            .rows
            .iter_mut()
            .find(|row| &row.package.key == key)
        {
            row.selected = selected;
        }
    }

    pub fn clear_import(&mut self) {
        self.import.serial += 1;
        self.import.rows.clear();
        if matches!(
            self.notice,
            Some(
                Notice::Imported(_)
                    | Notice::ImportSkipped(_)
                    | Notice::ImportSchema(_)
                    | Notice::ImportFailed(_)
            )
        ) {
            self.notice = None;
        }
    }

    pub(super) fn import_preview(&self, prefs: &PowerStorePreferences) -> Vec<ImportRow> {
        if self.import.rows.is_empty() {
            return Vec::new();
        }
        self.review_import(&mut prefs.clone())
    }

    /// Test selections against one candidate settings table in file order.
    /// Only the caller deciding to install can persist that candidate.
    fn review_import(&self, prefs: &mut PowerStorePreferences) -> Vec<ImportRow> {
        let installed: BTreeSet<_> = self.installed_packages.iter().map(|row| &row.key).collect();
        let mut rows = self.import.rows.clone();
        for row in &mut rows {
            let key = &row.package.key;
            row.blocked = if !self.manager_available(key, prefs) {
                Some(ImportBlock::ManagerUnavailable)
            } else if installed.contains(key) {
                Some(ImportBlock::Installed)
            } else if !self.is_removable(key) || self.row_operation(key).is_some() {
                Some(ImportBlock::Unavailable)
            } else {
                apply_options(row, prefs).err()
            };
        }
        rows
    }

    /// Keep selections until the settings write has actually succeeded.
    pub(crate) fn plan_import(&self, candidate: &mut PowerStorePreferences) -> Vec<ExportPackage> {
        self.review_import(candidate)
            .into_iter()
            .filter(|row| row.selected && row.blocked.is_none())
            .map(|row| row.package)
            .collect()
    }

    /// Queue the exact options reviewed, never a fallback reconstructed from
    /// storage after a rejected write. Rows that cannot run stay in the preview.
    pub(crate) fn commit_import(
        &mut self,
        packages: Vec<ExportPackage>,
        prefs: &PowerStorePreferences,
    ) {
        let selected: BTreeSet<_> = self
            .import
            .rows
            .iter()
            .filter(|row| row.selected)
            .map(|row| &row.package.key)
            .collect();
        let installed: BTreeSet<_> = self.installed_packages.iter().map(|row| &row.key).collect();
        let targets: Vec<_> = packages
            .into_iter()
            .filter(|p| {
                selected.contains(&p.key)
                    && self.manager_available(&p.key, prefs)
                    && !installed.contains(&p.key)
                    && self.is_removable(&p.key)
                    && self.row_operation(&p.key).is_none()
                    && prefs.operation_options_for(&p.key) == p.options
            })
            .map(|package| QueuedOperation {
                setup: None,
                program: self.program_for(package.key.manager, prefs),
                kind: OperationKind::Install,
                name: package.key.id.clone(),
                options: package.options,
                key: package.key,
                installed: None,
            })
            .collect();
        if targets.is_empty() {
            return;
        }
        let accepted: BTreeSet<_> = targets.iter().map(|target| &target.key).collect();
        self.import
            .rows
            .retain(|row| !accepted.contains(&row.package.key));
        if matches!(self.notice, Some(Notice::Imported(_))) {
            self.notice = None;
        }
        self.commit_targets(targets, prefs);
    }

    /// Only catalog-backed WinGet rows can be reinstalled from an export.
    pub fn export(&mut self, path: PathBuf, prefs: &PowerStorePreferences) {
        let options = prefs.options.clone();
        self.spawn_job(move |catalog| {
            let result = catalog
                .list_installed()
                .map_err(|error| error.to_string())
                .and_then(|list| {
                    let packages: Vec<ExportPackage> = list
                        .packages
                        .into_iter()
                        .filter(|package| {
                            package.available_version.is_some()
                                || package.key.manager != ManagerKind::WinGet
                        })
                        .map(|package| ExportPackage {
                            options: options.get(&package.key).cloned().unwrap_or_default(),
                            key: package.key,
                        })
                        .collect();
                    catalog
                        .write_text(&path, &export_document(&packages, &catalog.now_iso_utc()))
                        .map_err(|error| error.to_string())?;
                    let path = path.display().to_string();
                    Ok(export_notice(packages.len(), path, list.issues))
                });
            JobOutcome::Transfer(Outcome::Exported(
                result.unwrap_or_else(Notice::ExportFailed),
            ))
        });
    }
}

fn export_notice(count: usize, path: String, issues: Vec<ManagerIssue>) -> Notice {
    if issues.is_empty() {
        Notice::Exported(count, path)
    } else {
        Notice::PartialExport(count, path, issues)
    }
}

fn apply_options(
    row: &mut ImportRow,
    prefs: &mut PowerStorePreferences,
) -> Result<(), ImportBlock> {
    let ExportPackage { key, options } = &mut row.package;
    let manager = key.manager;
    let valid_source = if manager == ManagerKind::WinGet {
        key.source.eq_ignore_ascii_case("winget") || key.source.eq_ignore_ascii_case("msstore")
    } else {
        key.source.eq_ignore_ascii_case(manager.as_str())
    };
    if !valid_source
        || (manager.is_js() && !powerkit_core::power_store::valid_js_package_id(&key.id))
        || encode_package_key(key).is_none()
        || key.id.trim().is_empty()
        || key.id.contains(['\r', '\0'])
        || (options.version.is_some() && !manager.supports_version())
        || (options.scope.is_some() && !manager.supports_default_scope())
        || (options.architecture.is_some() && !manager.supports_default_architecture())
        || (options.extra_args.is_some() && !manager.supports_extra_args())
    {
        return Err(ImportBlock::Invalid);
    }
    let normalized = options.clone().normalized().ok_or(ImportBlock::Invalid)?;
    if !row.selected {
        return Ok(());
    }
    if !normalized.is_empty() && !prefs.set_options(key.clone(), normalized) {
        return Err(ImportBlock::OptionsFull);
    }
    // Include any inherited options in the preview, even on bare WinGet rows.
    *options = prefs.operation_options_for(key);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::FakeCatalog;
    use powerkit_core::power_store::MAX_OPTION_ENTRIES;

    fn session() -> Session {
        Session::new(Arc::new(Arc::new(FakeCatalog::default())))
    }
    fn pinned(id: &str) -> ExportPackage {
        ExportPackage {
            key: PackageKey::new(ManagerKind::WinGet, "winget", id),
            options: InstallOptions {
                version: Some("1.0".into()),
                ..Default::default()
            },
        }
    }

    #[test]
    fn capacity_and_overwrites_are_checked_in_preview_order() {
        let mut session = session();
        let mut prefs = PowerStorePreferences::default();
        for i in 0..MAX_OPTION_ENTRIES - 1 {
            let package = pinned(&format!("P{i}"));
            assert!(prefs.set_options(package.key, package.options));
        }
        let mut overwrite = pinned("P0");
        overwrite.options.version = Some("2.0".into());
        let first = pinned("A");
        let extra = pinned("B");
        session.load_import(vec![first.clone(), extra.clone(), overwrite.clone()]);
        assert_eq!(
            session.import_preview(&prefs)[1].blocked,
            Some(ImportBlock::OptionsFull)
        );
        session.set_import(&first.key, false);
        assert_eq!(session.import_preview(&prefs)[1].blocked, None);
        session.set_import(&first.key, true);

        let plan = session.plan_import(&mut prefs);
        assert_eq!(plan, vec![first.clone(), overwrite.clone()]);
        assert_eq!(prefs.options.len(), MAX_OPTION_ENTRIES);
        session.commit_import(plan, &prefs);
        let op = session.running.as_ref().unwrap();
        assert_eq!(op.options.version.as_deref(), Some("1.0"));
        assert_eq!(
            session.queue.with_ids().next().unwrap().1.options,
            overwrite.options
        );
        let rows = session.import_preview(&prefs);
        assert_eq!(rows.len(), 1);
        assert!(rows[0].selected);
        assert_eq!(rows[0].package, extra);
        assert_eq!(rows[0].blocked, Some(ImportBlock::OptionsFull));
        assert!(session.plan_import(&mut prefs).is_empty());
    }

    #[test]
    fn js_import_keeps_each_manager_and_blocks_non_registry_targets() {
        let mut session = session();
        let mut prefs = PowerStorePreferences::default();
        let valid = ManagerKind::JS.map(|manager| ExportPackage {
            key: PackageKey::new(manager, manager.as_str(), "@demo/cli"),
            options: InstallOptions::default(),
        });
        let mut packages = valid.to_vec();
        for (manager, source, id) in [
            (ManagerKind::Pnpm, "bun", "cli"),
            (ManagerKind::Bun, "bun", "--all"),
            (ManagerKind::Npm, "npm", "../tool"),
            (ManagerKind::Pnpm, "pnpm", "https://example.invalid/cli"),
        ] {
            packages.push(ExportPackage {
                key: PackageKey::new(manager, source, id),
                options: InstallOptions::default(),
            });
        }
        session.load_import(packages);
        assert!(
            session.import_preview(&prefs)[valid.len()..]
                .iter()
                .all(|row| row.blocked == Some(ImportBlock::Invalid))
        );
        assert_eq!(session.plan_import(&mut prefs), valid);
    }

    #[test]
    fn unsupported_options_and_unavailable_managers_do_not_queue_default_installs() {
        let mut session = session();
        let mut prefs = PowerStorePreferences::default();
        prefs
            .managers
            .entry(ManagerKind::WinGet)
            .or_default()
            .enabled = false;
        let mut unsupported = pinned("sample");
        unsupported.key = PackageKey::new(ManagerKind::Npm, "npm", "sample");
        let mut invalid = pinned("sample");
        invalid.key = PackageKey::new(ManagerKind::Pip, "pip", "sample");
        invalid.options.version = Some("bad|version".into());
        session.load_import(vec![pinned("A"), unsupported, invalid]);
        let rows = session.import_preview(&prefs);
        assert_eq!(rows[0].blocked, Some(ImportBlock::ManagerUnavailable));
        assert_eq!(rows[1].blocked, Some(ImportBlock::Invalid));
        assert_eq!(rows[2].blocked, Some(ImportBlock::Invalid));
        assert!(session.plan_import(&mut prefs).is_empty());
        assert!(prefs.options.is_empty());
    }

    #[test]
    fn queue_only_the_reviewed_choices_when_defaults_change_during_save() {
        let mut session = session();
        let mut prefs = PowerStorePreferences::default();
        prefs.managers.entry(ManagerKind::WinGet).or_default().scope = Some("user".into());
        session.load_import(vec![pinned("A")]);
        let plan = session.plan_import(&mut prefs);
        assert_eq!(plan[0].options.scope.as_deref(), Some("user"));
        prefs.managers.clear();
        session.commit_import(plan, &prefs);
        assert!(session.running.is_none());
        assert!(session.import_preview(&prefs)[0].selected);
    }

    #[test]
    fn older_import_cannot_replace_the_newer_preview_and_partial_exports_are_explicit() {
        let mut session = session();
        session.clear_import();
        session.finish_transfer(Outcome::Imported(
            1,
            "new".into(),
            Ok(ImportDocument {
                packages: vec![pinned("New")],
                skipped: 2,
            }),
        ));
        session.finish_transfer(Outcome::Imported(
            0,
            "old".into(),
            Err(ImportError::Invalid),
        ));
        assert_eq!(session.notice, Some(Notice::ImportSkipped(2)));
        assert_eq!(session.import.rows[0].package, pinned("New"));
        assert!(matches!(
            export_notice(1, "file".into(), vec![ManagerIssue::new(ManagerKind::Npm, "unavailable")]),
            Notice::PartialExport(1, _, issues) if issues[0].manager == ManagerKind::Npm
        ));
    }
}
