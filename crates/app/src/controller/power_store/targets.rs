//! The table counts and command handlers share the same eligibility rules.
//! A removal or retry authorizes only the keys and options in its preview.
use super::*;
use powerkit_core::power_store::InstalledTarget;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Confirmation {
    pub id: u64,
    pub kind: OperationKind,
    pub targets: Vec<QueuedOperation>,
    pub retry: bool,
    pub setup: Option<ManagerSetup>,
}

pub(super) struct PendingConfirmation {
    pub(super) preview: Confirmation,
    versions: Vec<(Option<String>, Option<String>)>,
    selected_only: bool,
    retry_entry: Option<HistoryEntry>,
    install_lookup: Option<PackageSummary>,
}

pub(super) struct RetryLookup {
    pub(super) entry: HistoryEntry,
    receiver: Receiver<Result<Option<PackageSummary>, CatalogError>>,
}

/// Shared by row projection and command revalidation. A pending operation
/// replaces the button but keeps the package in its current update group.
pub(super) struct Capabilities {
    pub(super) managed: bool,
    pub(super) operation: Option<RowOperation>,
    pub(super) update: bool,
    pub(super) remove: bool,
    pub(super) install: bool,
}

impl Session {
    pub(super) fn manager_available(
        &self,
        key: &PackageKey,
        prefs: &PowerStorePreferences,
    ) -> bool {
        !self.from_cache
            && self.program_current(key.manager, prefs)
            && prefs
                .managers
                .get(&key.manager)
                .is_none_or(|manager| manager.enabled)
            && self
                .managers
                .iter()
                .find(|manager| manager.kind == key.manager)
                .is_none_or(|manager| manager.presence == ManagerPresence::Available)
    }

    pub(super) fn can_manage(&self, key: &PackageKey, prefs: &PowerStorePreferences) -> bool {
        self.is_removable(key) && self.manager_available(key, prefs)
    }

    // Busy rows stay in the updates group while progress replaces the action.
    pub(super) fn can_update(
        &self,
        package: &PackageSummary,
        prefs: &PowerStorePreferences,
    ) -> bool {
        self.can_manage(&package.key, prefs) && package.has_actionable_update(&prefs.filters)
    }

    pub(super) fn capabilities(
        &self,
        package: &PackageSummary,
        prefs: &PowerStorePreferences,
    ) -> Capabilities {
        let managed = self.can_manage(&package.key, prefs);
        let operation = self.row_operation(&package.key);
        let idle = managed && operation.is_none();
        let installed = package.version.is_some();
        Capabilities {
            managed,
            operation,
            update: managed && installed && package.has_actionable_update(&prefs.filters),
            remove: idle && installed,
            install: idle && !installed && !self.installed_index.contains_key(&package.key),
        }
    }

    pub(super) fn eligible(
        &self,
        kind: OperationKind,
        package: &PackageSummary,
        prefs: &PowerStorePreferences,
    ) -> bool {
        let caps = self.capabilities(package, prefs);
        match kind {
            OperationKind::Install => caps.install,
            OperationKind::Update => caps.update && caps.operation.is_none(),
            OperationKind::Uninstall => caps.remove,
        }
    }

    pub(super) fn ignorable(
        &self,
        package: &PackageSummary,
        prefs: &PowerStorePreferences,
    ) -> bool {
        self.capabilities(package, prefs).remove && !prefs.filters.is_ignored(&package.key)
    }

    pub(super) fn remaining_ignores(prefs: &PowerStorePreferences) -> usize {
        powerkit_core::power_store::MAX_IGNORE_ENTRIES
            .saturating_sub(prefs.filters.ignored().count())
    }

    pub fn ignorable_selection(&self, prefs: &PowerStorePreferences) -> Vec<PackageKey> {
        self.filtered(prefs)
            .into_iter()
            .take(MAX_VISIBLE_PACKAGES)
            .filter(|package| {
                self.selected.contains(&package.key) && self.ignorable(package, prefs)
            })
            .take(Self::remaining_ignores(prefs))
            .map(|package| package.key.clone())
            .collect()
    }

    fn visible_targets(
        &self,
        kind: OperationKind,
        selected_only: bool,
        prefs: &PowerStorePreferences,
    ) -> Vec<&PackageSummary> {
        let (rows, selection) = if kind == OperationKind::Install {
            (
                self.discover_packages
                    .iter()
                    .take(MAX_VISIBLE_PACKAGES)
                    .collect(),
                &self.discover_selected,
            )
        } else {
            (self.filtered(prefs), &self.selected)
        };
        rows.into_iter()
            .take(MAX_VISIBLE_PACKAGES)
            .filter(|row| !selected_only || selection.contains(&row.key))
            .filter(|row| self.eligible(kind, row, prefs))
            .collect()
    }

    fn target(
        &self,
        kind: OperationKind,
        key: &PackageKey,
        prefs: &PowerStorePreferences,
    ) -> Option<&PackageSummary> {
        let rows = match kind {
            OperationKind::Install => &self.discover_packages,
            OperationKind::Update | OperationKind::Uninstall => &self.installed_packages,
        };
        rows.iter()
            .find(|row| &row.key == key && self.eligible(kind, row, prefs))
    }

    /// The tray deliberately covers all actionable updates, even those hidden
    /// by the current filter or beyond the display limit.
    pub fn enqueue_updates(&mut self, prefs: &PowerStorePreferences) {
        let rows = self.updates.as_deref().unwrap_or(&self.installed_packages);
        let targets = rows
            .iter()
            .filter(|pkg| self.eligible(OperationKind::Update, pkg, prefs))
            .map(|pkg| self.operation(OperationKind::Update, pkg, prefs))
            .collect();
        self.commit_targets(targets, prefs);
    }

    pub fn enqueue_visible_updates(&mut self, prefs: &PowerStorePreferences) -> usize {
        self.request_visible(OperationKind::Update, false, prefs)
    }

    pub fn enqueue_selected(
        &mut self,
        kind: OperationKind,
        prefs: &PowerStorePreferences,
    ) -> usize {
        self.request_visible(kind, true, prefs)
    }

    fn request_visible(
        &mut self,
        kind: OperationKind,
        selected_only: bool,
        prefs: &PowerStorePreferences,
    ) -> usize {
        let rows = self.visible_targets(kind, selected_only, prefs);
        let count = rows.len();
        let targets = rows
            .iter()
            .map(|pkg| self.operation(kind, pkg, prefs))
            .collect();
        if kind == OperationKind::Uninstall {
            self.preview(targets, selected_only, None, None);
        } else {
            self.commit_targets(targets, prefs);
        }
        count
    }

    pub fn request_operation(
        &mut self,
        kind: OperationKind,
        key: &PackageKey,
        prefs: &PowerStorePreferences,
    ) {
        let Some(row) = self.target(kind, key, prefs) else {
            self.notice = Some(Notice::OperationUnavailable);
            return;
        };
        let target = self.operation(kind, row, prefs);
        if kind == OperationKind::Uninstall {
            self.preview(vec![target], false, None, None);
        } else {
            self.commit_targets(vec![target], prefs);
        }
    }

    fn retry_allowed(&self, entry: &HistoryEntry) -> bool {
        entry.outcome == HistoryOutcome::Failed
            && self.history.newest_first().any(|item| item == entry)
            && !self.from_cache
            && self.installed_status == Status::Ready
            && self.is_removable(&entry.key)
            && self.row_operation(&entry.key).is_none()
            && (entry.kind != OperationKind::Install
                || !self
                    .installed_packages
                    .iter()
                    .any(|package| package.key == entry.key))
    }

    pub(super) fn reset_retry(&mut self) {
        self.retry_lookup = None;
        if matches!(self.notice, Some(Notice::OperationUnavailable)) {
            self.notice = None;
        }
    }

    pub fn retry(&mut self, entry: HistoryEntry, prefs: &PowerStorePreferences) {
        self.reset_retry();
        if self.retry_setup(&entry, prefs) {
            return;
        }
        if !self.retry_allowed(&entry) || !self.manager_available(&entry.key, prefs) {
            self.notice = Some(Notice::OperationUnavailable);
        } else if entry.kind == OperationKind::Install {
            // Old install records can outlive their search, or the whole session.
            // Verify the exact source and ID without replacing the user's results.
            let catalog = self.catalog.clone();
            let key = entry.key.clone();
            let (sender, receiver) = mpsc::channel();
            self.retry_lookup = Some(RetryLookup { entry, receiver });
            std::thread::spawn(move || {
                let result = catalog
                    .search(&key.id, Some(&key.source))
                    .map(|list| list.packages.into_iter().find(|row| row.key == key));
                let _ = sender.send(result);
            });
        } else if let Some(row) = self.target(entry.kind, &entry.key, prefs) {
            self.preview(
                vec![self.operation(entry.kind, row, prefs)],
                false,
                Some(entry),
                None,
            );
        } else {
            self.notice = Some(Notice::OperationUnavailable);
        }
    }

    pub(super) fn poll_retry(&mut self, prefs: &PowerStorePreferences) -> bool {
        let Some(lookup) = self.retry_lookup.take() else {
            return false;
        };
        match lookup.receiver.try_recv() {
            Err(TryRecvError::Empty) => {
                self.retry_lookup = Some(lookup);
                return false;
            }
            Ok(Ok(Some(row)))
                if self.retry_allowed(&lookup.entry)
                    && self.eligible(OperationKind::Install, &row, prefs) =>
            {
                self.preview(
                    vec![self.operation(OperationKind::Install, &row, prefs)],
                    false,
                    Some(lookup.entry),
                    Some(row),
                );
            }
            Ok(Err(error)) => {
                self.report_list_problem(ListMode::Installed, error.to_string());
                self.notice = Some(Notice::OperationUnavailable);
            }
            _ => self.notice = Some(Notice::OperationUnavailable),
        }
        true
    }

    fn versions_for(&self, targets: &[QueuedOperation]) -> Vec<(Option<String>, Option<String>)> {
        targets
            .iter()
            .map(|target| {
                self.installed_packages
                    .iter()
                    .chain(&self.discover_packages)
                    .find(|row| row.key == target.key)
                    .map(|row| (row.version.clone(), row.available_version.clone()))
                    .unwrap_or_default()
            })
            .collect()
    }

    pub(super) fn preview(
        &mut self,
        targets: Vec<QueuedOperation>,
        selected_only: bool,
        retry_entry: Option<HistoryEntry>,
        install_lookup: Option<PackageSummary>,
    ) {
        let Some(first) = targets.first() else {
            self.confirmation = None;
            self.notice = Some(Notice::OperationUnavailable);
            return;
        };
        self.confirmation_serial += 1;
        self.confirmation = Some(PendingConfirmation {
            versions: self.versions_for(&targets),
            preview: Confirmation {
                id: self.confirmation_serial,
                kind: first.kind,
                setup: first.setup,
                targets,
                retry: retry_entry.is_some(),
            },
            selected_only,
            retry_entry,
            install_lookup,
        });
    }

    pub fn cancel_confirmation(&mut self) {
        self.confirmation = None;
    }

    /// Returns true only for a fresh, approved handoff to the Store.
    pub fn confirm(&mut self, id: u64, prefs: &PowerStorePreferences) -> bool {
        let Some(pending) = self
            .confirmation
            .take_if(|pending| pending.preview.id == id)
        else {
            return false;
        };
        if let Some(setup) = pending.preview.setup {
            return self.confirm_manager_setup(setup, prefs);
        }
        if pending
            .retry_entry
            .as_ref()
            .is_some_and(|entry| !self.retry_allowed(entry))
        {
            self.notice = Some(Notice::OperationUnavailable);
            return false;
        }
        let preview = pending.preview;
        if preview
            .targets
            .iter()
            .any(|op| op.program != self.program_for(op.key.manager, prefs))
        {
            self.notice = Some(Notice::OperationUnavailable);
            return false;
        }
        let selected = pending.selected_only.then(|| {
            self.visible_targets(preview.kind, true, prefs)
                .into_iter()
                .map(|row| &row.key)
                .collect::<BTreeSet<_>>()
        });
        // Intersect in the order the user saw. A refresh can only remove
        // targets, and any changed preview needs a fresh confirmation.
        let current: Vec<_> = preview
            .targets
            .iter()
            .filter(|target| {
                selected
                    .as_ref()
                    .is_none_or(|keys| keys.contains(&target.key))
            })
            .filter_map(|target| {
                if let Some(install) = &pending.install_lookup {
                    self.eligible(OperationKind::Install, install, prefs)
                        .then_some(install)
                } else {
                    self.target(preview.kind, &target.key, prefs)
                }
            })
            .map(|row| self.operation(preview.kind, row, prefs))
            .collect();
        if current != preview.targets || pending.versions != self.versions_for(&current) {
            self.preview(
                current,
                pending.selected_only,
                pending.retry_entry,
                pending.install_lookup,
            );
        } else {
            self.commit_targets(current, prefs);
        }
        false
    }

    pub(super) fn commit_targets(
        &mut self,
        targets: Vec<QueuedOperation>,
        prefs: &PowerStorePreferences,
    ) {
        for target in targets {
            if (target.setup.is_none() && self.from_cache)
                || !self.is_removable(&target.key)
                || self.row_operation(&target.key).is_some()
            {
                continue;
            }
            if target.kind == OperationKind::Install {
                self.discover_selected.remove(&target.key);
            } else {
                self.selected.remove(&target.key);
            }
            self.queue.push(target);
        }
        self.kick_queue(prefs);
    }
    pub(super) fn program_current(&self, kind: ManagerKind, prefs: &PowerStorePreferences) -> bool {
        kind == ManagerKind::WinGet
            || self.programs.as_ref().is_none_or(|programs| {
                programs.get(&kind).is_some_and(|program| {
                    program.configured.as_ref()
                        == prefs
                            .managers
                            .get(&kind)
                            .and_then(|s| s.executable.as_ref())
                })
            })
    }

    pub(super) fn program_for(
        &self,
        kind: ManagerKind,
        prefs: &PowerStorePreferences,
    ) -> Option<Arc<powerkit_core::power_store::ManagerProgram>> {
        if let Some(programs) = &self.programs {
            return programs.get(&kind).cloned();
        }
        // Catalogs that do not supply CLI identities must still invalidate
        // approvals when a configured executable changes.
        let path = prefs.managers.get(&kind)?.executable.as_ref()?;
        Some(Arc::new(powerkit_core::power_store::ManagerProgram {
            executable: path.clone(),
            configured: Some(path.clone()),
            environment: None,
        }))
    }

    fn operation(
        &self,
        kind: OperationKind,
        package: &PackageSummary,
        prefs: &PowerStorePreferences,
    ) -> QueuedOperation {
        // Installer defaults may refer to a different installation, e.g. system
        // scope while this package belongs to the current user.
        let options = if kind == OperationKind::Uninstall {
            InstallOptions {
                scope: package.scope.clone(),
                ..Default::default()
            }
        } else {
            let mut options = prefs.operation_options_for(&package.key);
            if kind == OperationKind::Update
                && package.key.manager == ManagerKind::WinGet
                && prefs
                    .options
                    .get(&package.key)
                    .and_then(|entry| entry.scope.as_ref())
                    .is_none()
            {
                options.scope = package.scope.clone();
            }
            options
        };
        QueuedOperation {
            setup: None,
            program: self.program_for(package.key.manager, prefs),
            kind,
            key: package.key.clone(),
            name: package.name.clone(),
            installed: InstalledTarget::from_row(package),
            options,
        }
    }
}
