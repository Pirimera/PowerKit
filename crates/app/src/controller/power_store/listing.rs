//! Loading the Installed and Discover lists on worker threads and applying their answers.
//! Each list mode has its own worker channel and generation (see `Session`).

use super::*;
use std::sync::atomic::Ordering;
/// Page, tray and timer share one read and at most one trailing request.
#[derive(Default)]
pub(super) struct InventoryRequests {
    pub(super) checking: bool,
    background: bool,
    repeat: bool,
    notify: bool,
}

pub(super) enum ListOutcome {
    /// The saved list of an earlier run, sent before the managers answer. Not final: the
    /// worker still sends `Done` or `Failed` for the same generation.
    Cached {
        generation: u64,
        cache: InstalledCache,
    },
    Done {
        mode: ListMode,
        generation: u64,
        packages: Vec<PackageSummary>,
        issues: Vec<ManagerIssue>,
        managers: Option<Vec<ManagerStatus>>,
        programs: Option<ProgramMap>,
        store_managed: BTreeSet<PackageKey>,
        store_unverified: BTreeSet<PackageKey>,
    },
    Failed {
        mode: ListMode,
        generation: u64,
        error: String,
        unavailable: bool,
        managers: Option<Vec<ManagerStatus>>,
    },
}

impl Session {
    /// Reloads installed packages. When `prefer_silent` is true and a previous list
    /// exists, keeps those rows on screen (`refreshing`) instead of `Status::Loading`.
    pub fn refresh_installed(&mut self, prefer_silent: bool) {
        self.inventory.background = false;
        if self.installed_receiver.is_some() {
            self.invalidate_inventory();
            return;
        }
        self.start_inventory(prefer_silent);
    }

    /// A scheduled check can use the current read unless it predates a mutation.
    pub fn check_now(&mut self) {
        self.inventory.checking = true;
        if self.installed_receiver.is_none() {
            // A check may be the first read of the session. Let the page join
            // its loading state and display the disk cache immediately.
            self.inventory.background = self.installed_status == Status::Ready;
            self.start_inventory(true);
        }
    }

    pub(super) fn invalidate_inventory(&mut self) {
        if self.installed_receiver.is_some() && !self.inventory.repeat {
            self.installed_generation += 1;
            self.inventory.repeat = true;
        }
    }

    pub(super) fn take_check_notification(
        &mut self,
        prefs: &PowerStorePreferences,
    ) -> Option<usize> {
        if !std::mem::take(&mut self.inventory.notify) {
            return None;
        }
        let count = self.update_count(prefs).unwrap_or_default();
        let increased = count > self.notified;
        self.notified = count;
        increased.then_some(count)
    }

    fn start_inventory(&mut self, prefer_silent: bool) {
        let silent = prefer_silent && !self.installed_packages.is_empty();
        self.installed_generation += 1;
        let generation = self.installed_generation;
        let (sender, receiver) = mpsc::channel();
        self.installed_receiver = Some(receiver);
        let cache_path = if self.inventory.background {
            None
        } else if silent {
            self.refreshing = true;
            None
        } else {
            self.refreshing = false;
            self.installed_status = Status::Loading;
            // Never reintroduce old disk rows after a successful empty list.
            if self.checked_utc.is_none() {
                self.files.cache_path.clone()
            } else {
                None
            }
        };
        let catalog = self.catalog.clone();
        std::thread::spawn(move || {
            if let Some(cache) = cache_path
                .as_deref()
                .and_then(|path| catalog.read_text(path).ok())
                .and_then(|text| InstalledCache::parse(&text))
                .filter(|cache| !cache.packages.is_empty())
            {
                let _ = sender.send(ListOutcome::Cached { generation, cache });
            }
            let outcome = match catalog.inventory() {
                Ok(list) => ListOutcome::Done {
                    mode: ListMode::Installed,
                    generation,
                    packages: list.packages,
                    issues: list.issues,
                    managers: Some(list.managers),
                    programs: list.programs,
                    store_managed: list.store_managed,
                    store_unverified: list.store_unverified,
                },
                Err((error, managers)) => ListOutcome::Failed {
                    mode: ListMode::Installed,
                    generation,
                    unavailable: matches!(error, CatalogError::Unavailable(_)),
                    error: error.to_string(),
                    managers: Some(managers),
                },
            };
            let _ = sender.send(outcome);
        });
    }

    pub(super) fn refresh_discover(&mut self) {
        let trimmed = self.discover_query.trim().to_string();
        if trimmed.is_empty() {
            self.clear_discovery_rows();
            self.discover_status = Status::Ready;
            return;
        }
        self.discover_generation += 1;
        if self.discover_receiver.is_some() {
            // The newest query is already on Session. Only it gets a worker
            // once the previous query has stopped.
            self.discover_cancel.store(true, Ordering::Release);
            return;
        }
        self.start_discover_worker(trimmed);
    }

    fn start_discover_worker(&mut self, trimmed: String) {
        let generation = self.discover_generation;
        self.discover_cancel = Default::default();
        let cancelled = self.discover_cancel.clone();
        let source = self.discover_source.clone();
        let (sender, receiver) = mpsc::channel();
        self.discover_receiver = Some(receiver);
        self.discover_status = Status::Loading;
        let catalog = self.catalog.clone();
        std::thread::spawn(move || {
            let outcome = match catalog.search_current(&trimmed, source.as_deref(), &cancelled) {
                Ok(list) => ListOutcome::Done {
                    mode: ListMode::Discover,
                    generation,
                    packages: list.packages,
                    issues: list.issues,
                    managers: None,
                    programs: None,
                    store_managed: BTreeSet::new(),
                    store_unverified: BTreeSet::new(),
                },
                Err(error) => ListOutcome::Failed {
                    mode: ListMode::Discover,
                    generation,
                    unavailable: matches!(error, CatalogError::Unavailable(_)),
                    error: error.to_string(),
                    managers: None,
                },
            };
            let _ = sender.send(outcome);
        });
    }

    /// Polls both list workers. Each one is checked on every tick, so a Discover search
    /// never hides an Installed load that is still running.
    pub(super) fn poll_list(&mut self) -> bool {
        let installed = self.poll_list_worker(ListMode::Installed);
        if self.installed_receiver.is_none() && std::mem::take(&mut self.inventory.repeat) {
            self.start_inventory(true);
        }
        if installed && self.installed_receiver.is_none() {
            self.finish_setup_checks();
        }
        let discover = self.poll_list_worker(ListMode::Discover);
        if self.discover_receiver.is_none() && self.discover_cancel.load(Ordering::Acquire) {
            self.start_discover_worker(self.discover_query.trim().to_owned());
        }
        installed || discover
    }

    fn list_receiver_mut(&mut self, mode: ListMode) -> &mut Option<Receiver<ListOutcome>> {
        match mode {
            ListMode::Installed => &mut self.installed_receiver,
            ListMode::Discover => &mut self.discover_receiver,
        }
    }

    fn list_generation(&self, mode: ListMode) -> u64 {
        match mode {
            ListMode::Installed => self.installed_generation,
            ListMode::Discover => self.discover_generation,
        }
    }

    /// Drains the worker: a cached list and the final answer can both be waiting.
    fn poll_list_worker(&mut self, mode: ListMode) -> bool {
        let mut changed = false;
        loop {
            let polled = match self.list_receiver_mut(mode).as_ref() {
                Some(receiver) => receiver.try_recv(),
                None => return changed,
            };
            match polled {
                Ok(outcome) => {
                    let last = !matches!(outcome, ListOutcome::Cached { .. });
                    if last {
                        *self.list_receiver_mut(mode) = None;
                    }
                    self.apply_list_outcome(outcome);
                    changed = true;
                }
                Err(TryRecvError::Empty) => return changed,
                Err(TryRecvError::Disconnected) => {
                    *self.list_receiver_mut(mode) = None;
                    if (mode == ListMode::Installed && self.inventory.repeat)
                        || (mode == ListMode::Discover
                            && self.discover_cancel.load(Ordering::Acquire))
                    {
                        return true;
                    }
                    return self.list_worker_stopped(mode) || changed;
                }
            }
        }
    }

    /// Applies a list answer unless a newer load of the same mode has replaced it.
    pub(super) fn apply_list_outcome(&mut self, outcome: ListOutcome) {
        match outcome {
            ListOutcome::Cached { generation, cache } => {
                // An update check may already have put a fresh list on screen.
                if generation == self.installed_generation
                    && self.installed_packages.is_empty()
                    && self.checked_utc.is_none()
                {
                    self.apply_cached(cache);
                }
            }
            ListOutcome::Done {
                mode,
                generation,
                packages,
                issues,
                managers,
                programs,
                store_managed,
                store_unverified,
            } => {
                if generation != self.list_generation(mode) {
                    return;
                }
                if let Some(managers) = managers {
                    self.managers = managers;
                }
                self.set_issues(mode, issues);
                match mode {
                    ListMode::Installed => {
                        self.inventory.notify = self.inventory.checking;
                        self.inventory.checking = false;
                        self.inventory.background = false;
                        self.store_unverified = store_unverified;
                        self.programs = programs;
                        self.apply_installed(packages, store_managed);
                        self.refreshing = false;
                    }
                    ListMode::Discover => {
                        self.publish_discovery(packages);
                        self.discover_status = Status::Ready;
                        self.prune_selection();
                        self.start_icon_load();
                    }
                }
            }
            ListOutcome::Failed {
                mode,
                generation,
                error,
                unavailable,
                managers,
            } => {
                if generation != self.list_generation(mode) {
                    return;
                }
                self.report_list_problem(mode, error.clone());
                if mode == ListMode::Installed {
                    self.inventory.checking = false;
                    if std::mem::take(&mut self.inventory.background) {
                        return;
                    }
                }
                if let Some(managers) = managers {
                    self.managers = managers;
                }
                let status = if unavailable {
                    Status::Unavailable(error.clone())
                } else {
                    Status::Failed(error.clone())
                };
                match mode {
                    ListMode::Installed => {
                        // Keep the previous rows when a silent refresh fails, and say
                        // they are not current.
                        if self.refreshing && !self.installed_packages.is_empty() {
                            self.refreshing = false;
                            self.notice = Some(Notice::RefreshFailed(error));
                        } else {
                            self.installed_packages.clear();
                            self.installed_index.clear();
                            self.installed_status = status;
                            self.refreshing = false;
                            self.selected.clear();
                        }
                    }
                    ListMode::Discover => {
                        self.clear_discovery_rows();
                        self.discover_status = status;
                        self.discover_selected.clear();
                    }
                }
            }
        }
    }

    /// The worker ended without an answer; the load fails in its own mode.
    fn list_worker_stopped(&mut self, mode: ListMode) -> bool {
        let loading = match mode {
            ListMode::Installed => {
                matches!(self.installed_status, Status::Loading)
                    || self.refreshing
                    || self.inventory.checking
            }
            ListMode::Discover => matches!(self.discover_status, Status::Loading),
        };
        if loading {
            self.apply_list_outcome(ListOutcome::Failed {
                mode,
                generation: self.list_generation(mode),
                error: LIST_WORKER_STOPPED.into(),
                unavailable: false,
                managers: None,
            });
        }
        loading
    }

    /// The one path for a finished Installed list, whether a list load or a background
    /// update check produced it: rows, updates, logos and selection stay in step.
    pub(super) fn apply_installed(
        &mut self,
        mut packages: Vec<PackageSummary>,
        store_managed: BTreeSet<PackageKey>,
    ) {
        Self::overlay_history_dates(&self.history, &mut packages);
        let (now, checked_at) = self.catalog.now_local_stamp();
        self.save_installed_cache(&packages, &store_managed, &checked_at);
        self.installed_status = Status::Ready;
        self.last_checked = Some(checked_at).filter(|stamp| !stamp.is_empty());
        self.checked_utc = Some(now);
        self.check_age = Some(CheckAge::JustNow);
        self.from_cache = false;
        // An unchanged answer only confirms the rows already on screen.
        if self.updates.is_some()
            && packages == self.installed_packages
            && store_managed == self.store_managed
        {
            return;
        }
        self.store_updates(&packages);
        self.store_managed = store_managed;
        self.installed_packages = packages;
        self.prune_selection();
        self.start_icon_load();
    }

    /// Shows the saved list while the managers are still answering (`refreshing`).
    fn apply_cached(&mut self, cache: InstalledCache) {
        let mut packages = cache.packages;
        Self::overlay_history_dates(&self.history, &mut packages);
        self.store_updates(&packages);
        self.store_managed = cache.store_managed;
        self.store_unverified = packages
            .iter()
            .filter(|row| {
                row.key.manager == ManagerKind::WinGet
                    && row
                        .key
                        .id
                        .get(..5)
                        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("msix\\"))
                    && !self.store_managed.contains(&row.key)
            })
            .map(|row| row.key.clone())
            .collect();
        self.installed_packages = packages;
        self.installed_status = Status::Ready;
        self.checked_utc = self.catalog.cached_check_utc(&cache.checked_at);
        self.last_checked = self.checked_utc.map(|_| cache.checked_at);
        self.advance_check_clock(self.catalog.now_local_stamp().0);
        self.refreshing = true;
        self.from_cache = true;
        self.programs = None;
        self.prune_selection();
        self.start_icon_load();
    }
}
