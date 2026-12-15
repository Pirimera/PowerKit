//! Serial execution and recording of reviewed operations.
use super::*;

impl Session {
    /// Disabling a provider or editing its executable revokes old approvals,
    /// even if the setting is restored before this batch finishes.
    pub(crate) fn manager_changed(&mut self, kind: ManagerKind) {
        let affected = |op: &QueuedOperation| {
            op.key.manager == kind || op.setup.is_some_and(|s| s.manager == kind)
        };
        let ids: Vec<_> = self
            .queue
            .with_ids()
            .filter_map(|(id, op)| affected(op).then_some(id))
            .collect();
        let review = self
            .confirmation
            .as_ref()
            .is_some_and(|pending| pending.preview.targets.iter().any(affected));
        let lookup = self
            .retry_lookup
            .as_ref()
            .is_some_and(|p| p.entry.key.manager == kind);
        if review {
            self.cancel_confirmation();
        }
        if lookup {
            self.reset_retry();
        }
        if review || lookup || !ids.is_empty() {
            self.notice = Some(Notice::OperationUnavailable);
        }
        for id in ids {
            self.queue.remove_id(id);
        }
        if let Some(programs) = self.programs.as_mut() {
            programs.remove(&kind);
        }
        self.selected.retain(|key| key.manager != kind);
        self.discover_selected.retain(|key| key.manager != kind);
    }

    pub(super) fn poll_ops(&mut self, prefs: &PowerStorePreferences) -> bool {
        let mut changed = false;
        loop {
            let Some(receiver) = &self.op_receiver else {
                return changed;
            };
            match receiver.try_recv() {
                Ok(OpOutcome::Progress(progress)) => {
                    changed |= self.progress.replace(progress) != Some(progress);
                }
                Ok(OpOutcome::Finished(result)) => {
                    self.finish_operation(result, prefs);
                    return true;
                }
                Err(TryRecvError::Empty) => return changed,
                Err(TryRecvError::Disconnected) => {
                    self.finish_operation(
                        OpResult::Failed("PowerStore operation worker stopped".into()),
                        prefs,
                    );
                    return true;
                }
            }
        }
    }

    pub(super) fn record(&mut self, result: OpResult) -> bool {
        let Some(operation) = self.running.take() else {
            return false;
        };
        let (outcome, log) = match &result {
            OpResult::Succeeded => (HistoryOutcome::Succeeded, String::new()),
            OpResult::Cancelled => (HistoryOutcome::Cancelled, String::new()),
            OpResult::Failed(error) => (HistoryOutcome::Failed, error.clone()),
        };
        let succeeded = result == OpResult::Succeeded;
        // The sequence survives clearing. Merging older saved entries or
        // evicting the oldest record never changes a visible attempt's ID.
        self.history_head += 1;
        self.history.push(HistoryEntry {
            time: self.catalog.now_local_stamp().1,
            kind: operation.kind,
            key: operation
                .setup
                .map(ManagerSetup::history_key)
                .unwrap_or_else(|| operation.key.clone()),
            name: operation.name.clone(),
            outcome,
            log,
        });
        if outcome == HistoryOutcome::Failed {
            let entry = self.history.newest_first().next().cloned();
            if let Some(entry) = entry {
                self.report_operation_failure(entry);
            }
        }
        self.save_history();
        if succeeded {
            self.invalidate_inventory();
            match operation.kind {
                OperationKind::Update => {
                    if let Some(updates) = &mut self.updates {
                        updates.retain(|package| package.key != operation.key);
                    }
                    if let Some(pkg) = self
                        .installed_packages
                        .iter_mut()
                        .find(|pkg| pkg.key == operation.key)
                    {
                        pkg.update_available = false;
                        if let Some(avail) = pkg.available_version.clone() {
                            pkg.version = Some(avail);
                        }
                    }
                }
                OperationKind::Uninstall => {
                    if let Some(updates) = &mut self.updates {
                        updates.retain(|package| package.key != operation.key);
                    }
                    self.installed_packages
                        .retain(|package| package.key != operation.key);
                }
                OperationKind::Install => {
                    self.discover_packages
                        .retain(|package| package.key != operation.key);
                }
            }
            self.prune_selection();
        }
        self.last = Some((OperationLabel::new(self.running_id, &operation), result));
        succeeded
    }

    fn finish_operation(&mut self, result: OpResult, prefs: &PowerStorePreferences) {
        self.op_receiver = None;
        if let Some(handle) = self.op_worker.take() {
            let _ = handle.join();
        }
        let setup = self.running.as_ref().and_then(|op| op.setup);
        // A rejected live check can mean the displayed installation changed
        // outside PowerStore. A cancelled CLI may also have made partial changes.
        let cli = self.running.as_ref().is_some_and(|op| op.program.is_some());
        let succeeded = self.record(result);
        if cli && !succeeded {
            self.invalidate_inventory();
        }
        self.refresh_after_batch |= succeeded || cli;
        if let Some(setup) = setup {
            // Even a failed/cancelled installer may have left a working executable.
            self.setup_checks.insert(setup.manager, succeeded);
            self.probe_manager(setup.manager);
            self.invalidate_inventory();
            self.refresh_after_batch = true;
        }
        self.progress = None;
        self.cancel = None;
        self.cancelling = false;
        self.kick_queue(prefs);
        // Refresh installed packages in the background once a batch completes.
        if self.refresh_after_batch && self.running.is_none() && self.queue.is_empty() {
            self.refresh_after_batch = false;
            self.check_now();
        }
    }

    pub(super) fn kick_queue(&mut self, prefs: &PowerStorePreferences) {
        if self.op_receiver.is_some() || self.running.is_some() {
            return;
        }
        let operation = loop {
            let Some((id, operation)) = self.queue.pop_with_id() else {
                return;
            };
            if let Some(setup) = operation.setup {
                if setup.manager != ManagerKind::WinGet
                    && self.setup_current(setup, prefs)
                    && operation == setup.operation()
                {
                    self.running_id = id;
                    break operation;
                }
                self.notice = Some(Notice::OperationUnavailable);
                continue;
            }
            if operation.program != self.program_for(operation.key.manager, prefs) {
                self.notice = Some(Notice::OperationUnavailable);
                continue;
            }
            // A refresh can transfer a row to Store management or remove it
            // while an earlier operation runs.
            // An ambiguous key is rejected by is_removable on every path.
            let installed = self
                .installed_index
                .get(&operation.key)
                .and_then(|index| self.installed_packages.get(index));
            let eligible = match operation.kind {
                OperationKind::Install => {
                    installed.is_none()
                        && self.is_removable(&operation.key)
                        && self.manager_available(&operation.key, prefs)
                }
                kind => installed.is_some_and(|row| self.eligible(kind, row, prefs)),
            };
            if eligible {
                if let Some(row) = installed
                    && !operation
                        .installed
                        .as_ref()
                        .is_some_and(|target| target.matches(row))
                {
                    // The approval belongs to the previous installation. Offer a
                    // fresh removal review without replacing another open dialog.
                    if operation.kind == OperationKind::Uninstall
                        && self.confirmation.is_none()
                        && self.retry_lookup.is_none()
                    {
                        self.request_operation(operation.kind, &operation.key, prefs);
                    } else {
                        self.notice = Some(Notice::OperationUnavailable);
                    }
                    continue;
                }
                self.running_id = id;
                break operation;
            }
            self.notice = Some(Notice::OperationUnavailable);
        };
        self.running = Some(operation.clone());
        let Prepared { run, cancel } = self.catalog.prepare(operation);
        self.cancel = Some(cancel);
        let (sender, receiver) = mpsc::channel();
        self.op_receiver = Some(receiver);
        self.op_worker = Some(std::thread::spawn(move || {
            let progress_sender = sender.clone();
            let result = run(&mut |progress| {
                let _ = progress_sender.send(OpOutcome::Progress(progress));
            });
            let _ = sender.send(OpOutcome::Finished(match result {
                Ok(()) => OpResult::Succeeded,
                Err(CatalogError::Cancelled) => OpResult::Cancelled,
                Err(error) => OpResult::Failed(error.to_string()),
            }));
        }));
    }
}
