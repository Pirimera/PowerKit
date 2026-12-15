//! Setup uses the existing serial queue. App Installer is a Store handoff:
//! only a successful service probe can complete it, never the URI launch.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ManagerSetupState {
    Ready(ManagerSetup),
    CustomPath,
    NeedsWinGet,
    Busy,
    WaitingForStore,
}

pub(super) struct StoreWatch {
    next: Instant,
    until: Instant,
    pending: Option<Receiver<bool>>,
}

impl Session {
    fn presence(&self, manager: ManagerKind) -> Option<ManagerPresence> {
        self.managers
            .iter()
            .find(|s| s.kind == manager)
            .map(|s| s.presence)
    }

    pub(super) fn manager_setup_states(
        &self,
        prefs: &PowerStorePreferences,
    ) -> BTreeMap<ManagerKind, ManagerSetupState> {
        self.managers
            .iter()
            .filter_map(|status| {
                self.setup_state(status.kind, prefs)
                    .map(|state| (status.kind, state))
            })
            .collect()
    }

    fn setup_state(
        &self,
        manager: ManagerKind,
        prefs: &PowerStorePreferences,
    ) -> Option<ManagerSetupState> {
        use ManagerSetupState::*;
        if !prefs.manager(manager).enabled {
            return None;
        }
        if self.setup_checks.contains_key(&manager) {
            return None;
        }
        if manager == ManagerKind::WinGet && self.store_watch.is_some() {
            return Some(WaitingForStore);
        }
        let kind = match self.presence(manager)? {
            ManagerPresence::Missing => OperationKind::Install,
            ManagerPresence::TooOld => OperationKind::Update,
            ManagerPresence::Available => return None,
        };
        let setup = ManagerSetup { manager, kind };
        if !setup.supported() {
            return None;
        }
        if prefs.manager(manager).executable.is_some() {
            return Some(CustomPath);
        }
        let key = setup.operation().key;
        if self.row_operation(&key).is_some() {
            return Some(Busy);
        }
        if !self.is_removable(&key) {
            return None;
        }
        if setup.package_id().is_some()
            && (!prefs.manager(ManagerKind::WinGet).enabled
                || self.presence(ManagerKind::WinGet) != Some(ManagerPresence::Available))
        {
            return Some(NeedsWinGet);
        }
        Some(Ready(setup))
    }

    pub fn request_manager_setup(&mut self, manager: ManagerKind, prefs: &PowerStorePreferences) {
        if self.confirmation.is_some() || self.retry_lookup.is_some() {
            return;
        }
        self.reset_retry();
        if let Some(ManagerSetupState::Ready(setup)) = self.setup_state(manager, prefs) {
            self.preview(vec![setup.operation()], false, None, None);
        } else {
            self.notice = Some(Notice::OperationUnavailable);
        }
    }

    pub(super) fn setup_current(&self, setup: ManagerSetup, prefs: &PowerStorePreferences) -> bool {
        self.setup_state(setup.manager, prefs) == Some(ManagerSetupState::Ready(setup))
    }

    pub(super) fn confirm_manager_setup(
        &mut self,
        setup: ManagerSetup,
        prefs: &PowerStorePreferences,
    ) -> bool {
        if !self.setup_current(setup, prefs) {
            self.notice = Some(Notice::OperationUnavailable);
            return false;
        }
        if setup.manager == ManagerKind::WinGet {
            if matches!(self.notice, Some(Notice::AppInstallerOpenFailed)) {
                self.notice = None;
            }
            let now = Instant::now();
            self.store_watch = Some(StoreWatch {
                next: now + Duration::from_secs(5),
                until: now + Duration::from_secs(180),
                pending: None,
            });
            return true;
        }
        self.commit_targets(vec![setup.operation()], prefs);
        false
    }

    /// A history record cannot supply an installer or options. Interpret only
    /// the exact recorded identity and require another complete setup review.
    pub(super) fn retry_setup(
        &mut self,
        entry: &HistoryEntry,
        prefs: &PowerStorePreferences,
    ) -> bool {
        let setup = ManagerSetup {
            manager: entry.key.manager,
            kind: entry.kind,
        };
        if entry.key != setup.history_key() {
            return false;
        }
        if entry.outcome == HistoryOutcome::Failed
            && self.history.newest_first().any(|saved| saved == entry)
            && self.setup_current(setup, prefs)
        {
            self.request_manager_setup(setup.manager, prefs);
        } else {
            self.notice = Some(Notice::OperationUnavailable);
        }
        true
    }

    pub fn app_installer_open_failed(&mut self) {
        self.store_watch = None;
        self.notice = Some(Notice::AppInstallerOpenFailed);
    }

    /// Separate a successful installer exit from actually locating the manager.
    pub(super) fn finish_setup_checks(&mut self) {
        for status in &self.managers {
            if status.presence == ManagerPresence::Available {
                self.undetected_setups.remove(&status.kind);
            }
        }
        for (manager, succeeded) in std::mem::take(&mut self.setup_checks) {
            if succeeded && self.presence(manager) != Some(ManagerPresence::Available) {
                self.undetected_setups.insert(manager);
            }
        }
    }

    /// Errors share the header one at a time. A transient success such as
    /// copying a link must not hide a missing manager.
    pub(super) fn visible_setup_warning(&self) -> Option<ManagerKind> {
        match self.notice {
            None
            | Some(
                Notice::Copied(_)
                | Notice::OptionsSaved(_)
                | Notice::Exported(..)
                | Notice::Imported(_),
            ) => self.undetected_setups.first().copied(),
            _ => None,
        }
    }

    pub fn recheck_manager(&mut self, manager: ManagerKind) {
        if manager == ManagerKind::WinGet
            && let Some(watch) = self.store_watch.as_mut()
        {
            watch.next = Instant::now();
            return;
        }
        self.probe_manager(manager);
        self.refresh_installed(true);
    }

    pub(super) fn poll_store_watch(&mut self, prefs: &PowerStorePreferences, now: Instant) -> bool {
        let Some(watch) = self.store_watch.as_mut() else {
            return false;
        };
        if !prefs.manager(ManagerKind::WinGet).enabled || now >= watch.until {
            self.store_watch = None;
            return true;
        }
        if let Some(receiver) = &watch.pending {
            match receiver.try_recv() {
                Ok(true) => {
                    self.store_watch = None;
                    self.setup_checks.insert(ManagerKind::WinGet, true);
                    self.recheck_manager(ManagerKind::WinGet);
                    return true;
                }
                Err(TryRecvError::Empty) => return false,
                _ => watch.pending = None,
            }
        }
        if now >= watch.next {
            watch.next = now + Duration::from_secs(10);
            let (send, receive) = mpsc::channel();
            watch.pending = Some(receive);
            let catalog = self.catalog.clone();
            std::thread::spawn(move || {
                let _ = send.send(catalog.app_installer_ready());
            });
        }
        false
    }
}
