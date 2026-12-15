//! Projection of both lists and the current drawer.
use super::*;

impl Session {
    fn package_row(
        &self,
        package: &PackageSummary,
        prefs: &PowerStorePreferences,
        discover: bool,
    ) -> PackageRow {
        let selected = if discover {
            &self.discover_selected
        } else {
            &self.selected
        };
        let mut row = PackageRow::new(
            package,
            prefs,
            selected.contains(&package.key),
            self.store_managed.contains(&package.key),
            self.package_icon(package),
        );
        let caps = self.capabilities(package, prefs);
        row.operation = caps.operation;
        row.ambiguous = self.installed_index.ambiguous(&package.key);
        row.store_unverified = self.store_unverified.contains(&package.key);
        row.actionable_update = caps.update;
        row.removable = caps.remove;
        row.unchecked |= !caps.managed;
        row.installable = discover && caps.install;
        if discover && package.key.manager.is_js() {
            self.populate_installer(&mut row, prefs);
        }
        row
    }

    pub fn snapshot(&self, prefs: &PowerStorePreferences) -> Snapshot {
        let mut filtered = self.filtered(prefs);
        let visible_count = filtered.len();
        filtered.truncate(MAX_VISIBLE_PACKAGES);
        let packages: Vec<_> = filtered
            .iter()
            .map(|pkg| self.package_row(pkg, prefs, false))
            .collect();
        let visible_updatable_count = packages
            .iter()
            .filter(|row| row.actionable_update && row.operation.is_none())
            .count();
        let selected_count = self.selected.len();
        let selected = packages.iter().filter(|row| row.selected);
        let selected_visible_count = selected.clone().count();
        let selected_updatable_count = selected
            .clone()
            .filter(|row| row.actionable_update && row.operation.is_none())
            .count();
        let selected_removable_count = selected.clone().filter(|row| row.removable).count();
        let selected_ignorable_count = selected
            .filter(|row| row.removable && !row.ignored)
            .count()
            .min(Self::remaining_ignores(prefs));
        let all_visible_selected =
            selected_visible_count > 0 && packages.iter().all(|row| row.selected || row.ambiguous);
        // Keep the search model when hidden, but materialize only visible rows.
        let discover_open = self.discover_open();
        let discover_packages: Vec<_> = self
            .discover_packages
            .iter()
            .take(if discover_open {
                MAX_VISIBLE_PACKAGES
            } else {
                0
            })
            .map(|pkg| self.package_row(pkg, prefs, true))
            .collect();
        let discover_selected_count = discover_packages
            .iter()
            .filter(|pkg| pkg.selected && pkg.installable)
            .count();
        let pinned_count = self
            .installed_packages
            .iter()
            .filter(|package| package.is_pinned(&prefs.filters))
            .count();

        let drawer = match &self.drawer {
            ActiveDrawer::Hidden => DrawerView::Hidden,
            ActiveDrawer::Discover => DrawerView::Discover,
            ActiveDrawer::History => DrawerView::History,
            ActiveDrawer::Settings => DrawerView::Settings,
            ActiveDrawer::Manager(kind) => DrawerView::Manager(*kind),
            ActiveDrawer::Inspector {
                key,
                name: fallback_name,
                ..
            } => DrawerView::Inspector(Box::new(self.build_inspector(key, fallback_name, prefs))),
        };

        let history = if matches!(self.drawer, ActiveDrawer::History) {
            self.history.newest_first().cloned().collect()
        } else {
            Vec::new()
        };

        Snapshot {
            status: self.installed_status.clone(),
            installed_issues: self.installed_issues.clone(),
            discover_open,
            discover_count: self.discover_packages.len(),
            discover_packages: discover_packages.into(),
            discover_selected_count,
            discover_status: self.discover_status.clone(),
            discover_descriptions: if discover_open {
                self.discover_descriptions.clone()
            } else {
                BTreeMap::new()
            },
            discover_issues: self.discover_issues.clone(),
            discover_query: self.discover_query.clone(),
            discover_source: self.discover_source.clone(),
            query: self.query.clone(),
            sources: available_sources(&self.installed_packages),
            packages: packages.into(),
            total_installed: self.installed_packages.len(),
            pinned_count,
            visible_count,
            visible_updatable_count,
            truncated: visible_count > MAX_VISIBLE_PACKAGES,
            selected_count,
            selected_visible_count,
            selected_hidden_count: selected_count.saturating_sub(selected_visible_count),
            selected_ignorable_count,
            selected_updatable_count,
            selected_removable_count,
            all_visible_selected,
            refreshing: self.refreshing && !matches!(self.installed_status, Status::Loading),
            from_cache: self.from_cache,
            op: OpStatus {
                running: self
                    .running
                    .as_ref()
                    .map(|op| OperationLabel::new(self.running_id, op)),
                progress: self.progress,
                cancelling: self.cancelling,
                pending: self.queue.len(),
                pending_items: self
                    .queue
                    .with_ids()
                    .map(|(id, op)| OperationLabel::new(id, op))
                    .collect(),
                last: self.last.clone(),
            },
            check: UpdateCheck {
                count: self.update_count(prefs),
                checking: self.checking(),
                last_checked: self.last_checked.clone(),
                age: self.check_age,
            },
            drawer,
            history: history.into(),
            history_head: self.history_head,
            retry_checking: self.retry_lookup.is_some(),
            import: self.import_preview(prefs),
            notice: self
                .visible_setup_warning()
                .map(Notice::ManagerNotDetected)
                .or_else(|| self.notice.clone()),
            problem: self.problems.front().cloned(),
            focus_problem: self.focus_problem.clone(),
            diagnostics: self.diagnostics.iter().cloned().collect(),
            confirmation: self
                .confirmation
                .as_ref()
                .map(|pending| pending.preview.clone()),
            ignored: prefs.filters.ignored().cloned().collect(),
            skipped: prefs
                .filters
                .skipped()
                .map(|(key, version)| (key.clone(), version.clone()))
                .collect(),
            check_minutes: prefs.check_minutes,
            notify: prefs.notify,
            remote_icons: prefs.remote_icons,
            compact_rows: prefs.compact_rows,
            show_ids: prefs.show_ids,
            show_dates: prefs.show_dates,
            managers: self.managers.clone(),
            manager_setups: self.manager_setup_states(prefs),
            undetected_setups: self.undetected_setups.clone(),
            manager_settings: prefs.managers.clone(),
            manager_probes: self
                .probes
                .iter()
                .map(|(kind, entry)| (*kind, entry.view.clone()))
                .collect(),
        }
    }

    fn build_inspector(
        &self,
        key: &PackageKey,
        fallback_name: &str,
        prefs: &PowerStorePreferences,
    ) -> InspectorView {
        let found = self
            .installed_index
            .get(key)
            .and_then(|index| self.installed_packages.get(index))
            .or_else(|| {
                self.discover_packages
                    .iter()
                    .find(|package| &package.key == key)
            });
        let details_name = match &self.details {
            DetailsView::Ready(details) if details.id == key.id && !details.name.is_empty() => {
                Some(details.name.as_str())
            }
            _ => None,
        };
        let name = found
            .map(|package| package.name.as_str())
            .or(details_name)
            .unwrap_or(fallback_name)
            .to_string();
        let installed = found.is_some_and(|package| package.version.is_some());
        let version = found
            .and_then(|package| package.version.clone())
            .unwrap_or_default();
        let available = match found {
            Some(package) if installed && !package.update_available => String::new(),
            Some(package) => package.available_version.clone().unwrap_or_default(),
            None => match &self.details {
                DetailsView::Ready(details) if details.id == key.id => details.version.clone(),
                _ => String::new(),
            },
        };
        let actionable_update =
            found.is_some_and(|package| self.eligible(OperationKind::Update, package, prefs));
        let scope = found
            .and_then(|package| package.scope.clone())
            .or_else(|| {
                prefs
                    .options
                    .get(key)
                    .and_then(|options| options.scope.clone())
            })
            .unwrap_or_default();
        InspectorView {
            key: key.clone(),
            name,
            version,
            available,
            actionable_update,
            installed,
            installable: found
                .is_some_and(|package| self.eligible(OperationKind::Install, package, prefs)),
            removable: found
                .is_some_and(|package| self.eligible(OperationKind::Uninstall, package, prefs)),
            store_unverified: self.store_unverified.contains(key),
            store_managed: self.store_managed.contains(key),
            operation: self.row_operation(key),
            ignored: prefs.filters.is_ignored(key),
            skipped_version: prefs.filters.skipped_version(key).map(str::to_string),
            scope,
            install_date: found
                .and_then(|package| package.install_date.clone())
                .unwrap_or_default(),
            updated_at: found
                .and_then(|package| package.updated_at.clone())
                .unwrap_or_default(),
            options: prefs.options_for(key),
            details: self.details.clone(),
        }
    }
}
