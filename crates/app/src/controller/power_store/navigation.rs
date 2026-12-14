//! Discover, inspector and drawer navigation. Closing a drawer retains search state.
use super::*;

impl Session {
    pub fn start_discover(&mut self, query: String, source: Option<String>) {
        let trimmed = query.trim().to_string();
        if trimmed.is_empty() {
            return;
        }
        self.open_discover();
        self.discover_query = trimmed;
        self.discover_source = source.filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("all"));
        self.discover_packages.clear();
        self.discover_selected.clear();
        self.discover_descriptions.clear();
        self.discover_issues.clear();
        self.discover_problem = None;
        self.refresh_discover();
    }

    pub(super) fn discover_open(&self) -> bool {
        matches!(
            self.drawer,
            ActiveDrawer::Discover
                | ActiveDrawer::Inspector {
                    from_discover: true,
                    ..
                }
        )
    }

    pub fn open_discover(&mut self) {
        self.reset_retry();
        self.drawer = ActiveDrawer::Discover;
    }

    pub fn exit_discover(&mut self) {
        if self.discover_open() {
            self.close_drawer();
        }
    }

    pub fn set_discover_selected(&mut self, key: PackageKey, selected: bool) {
        if selected {
            if self
                .discover_packages
                .iter()
                .take(MAX_VISIBLE_PACKAGES)
                .any(|package| package.key == key)
            {
                self.discover_selected.insert(key);
            }
        } else {
            self.discover_selected.remove(&key);
        }
    }

    pub fn clear_discover_selection(&mut self) {
        self.discover_selected.clear();
    }

    pub fn open_inspector(&mut self, key: PackageKey) {
        self.reset_retry();
        let fallback_name = self
            .installed_packages
            .iter()
            .chain(self.discover_packages.iter())
            .find(|package| package.key == key)
            .map(|package| package.name.clone())
            .unwrap_or_else(|| key.id.clone());
        self.drawer = ActiveDrawer::Inspector {
            key: key.clone(),
            name: fallback_name,
            from_discover: self.discover_open(),
        };
        if self.details_key.as_ref() != Some(&key)
            || matches!(self.details, DetailsView::Hidden | DetailsView::Failed(..))
        {
            self.details = DetailsView::Loading(key.id.clone());
            self.details_key = Some(key.clone());
            self.spawn_job(move |catalog| {
                JobOutcome::Details(
                    key.clone(),
                    catalog
                        .details(&key)
                        .map(Box::new)
                        .map_err(|e| e.to_string()),
                )
            });
        }
    }

    pub fn show_history(&mut self) {
        self.reset_retry();
        self.focus_problem = None;
        self.drawer = ActiveDrawer::History;
    }

    pub fn toggle_history_drawer(&mut self) {
        self.reset_retry();
        self.focus_problem = None;
        self.drawer = if matches!(self.drawer, ActiveDrawer::History) {
            ActiveDrawer::Hidden
        } else {
            ActiveDrawer::History
        };
    }

    pub fn toggle_settings_drawer(&mut self) {
        self.reset_retry();
        self.drawer = if matches!(self.drawer, ActiveDrawer::Settings) {
            ActiveDrawer::Hidden
        } else {
            ActiveDrawer::Settings
        };
    }

    /// Opens the settings drawer itself (also the way back from a manager's drawer).
    pub fn show_settings_drawer(&mut self) {
        self.reset_retry();
        self.drawer = ActiveDrawer::Settings;
    }

    pub fn open_manager_drawer(&mut self, kind: ManagerKind) {
        self.drawer = ActiveDrawer::Manager(kind);
        self.probe_manager(kind);
    }

    /// Looks up the manager's program path and version off the UI thread. Call it after
    /// the manager settings were published, so the lookup sees the switch and program.
    pub fn probe_manager(&mut self, kind: ManagerKind) {
        self.probe_serial += 1;
        let serial = self.probe_serial;
        self.probes.insert(
            kind,
            ProbeEntry {
                serial,
                view: ProbeView::Checking,
            },
        );
        self.spawn_job(move |catalog| {
            JobOutcome::Probed(kind, serial, catalog.probe_manager(kind))
        });
    }

    pub fn close_drawer(&mut self) {
        self.reset_retry();
        self.focus_problem = None;
        self.drawer = ActiveDrawer::Hidden;
    }
}
