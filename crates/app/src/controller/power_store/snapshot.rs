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
            package
                .icon
                .as_deref()
                .and_then(|location| self.catalog.cached_icon(location)),
        );
        row.operation = self.row_operation(&package.key);
        row.installable = discover && self.eligible(OperationKind::Install, package, prefs);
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
        let visible_updatable_count = filtered
            .iter()
            .filter(|pkg| self.eligible(OperationKind::Update, pkg, prefs))
            .count();
        let selected: Vec<_> = filtered
            .into_iter()
            .filter(|pkg| self.selected.contains(&pkg.key))
            .collect();
        let selected_count = self.selected.len();
        let selected_visible_count = selected.len();
        let selected_updatable_count = selected
            .iter()
            .filter(|pkg| self.eligible(OperationKind::Update, pkg, prefs))
            .count();
        let selected_removable_count = selected
            .iter()
            .filter(|pkg| self.eligible(OperationKind::Uninstall, pkg, prefs))
            .count();
        let selected_ignorable_count = selected
            .iter()
            .filter(|pkg| self.ignorable(pkg, prefs))
            .count()
            .min(Self::remaining_ignores(prefs));
        let all_visible_selected = !packages.is_empty() && selected_visible_count == packages.len();
        let discover_packages: Vec<_> = self
            .discover_packages
            .iter()
            .take(MAX_VISIBLE_PACKAGES)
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
            ActiveDrawer::Queue => DrawerView::Queue,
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
            discover_open: self.discover_open(),
            discover_count: self.discover_packages.len(),
            discover_packages: discover_packages.into(),
            discover_selected_count,
            discover_status: self.discover_status.clone(),
            discover_descriptions: self.discover_descriptions.clone(),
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
                count: self.update_count(&prefs.filters),
                checking: self.checking,
                last_checked: self.last_checked.clone(),
            },
            drawer,
            history,
            history_count: self.history.len(),
            retry_checking: self.retry_lookup.is_some(),
            import: self.import.clone(),
            notice: self.notice.clone(),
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
            .installed_packages
            .iter()
            .find(|package| &package.key == key)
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
