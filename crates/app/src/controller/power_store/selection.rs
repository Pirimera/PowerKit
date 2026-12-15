//! Installed identity, filtering, and the two independent selection sets.
use super::*;

/// Record ambiguities separately so the common availability check only
/// needs to inspect an empty set. Operations never choose an arbitrary match.
#[derive(Default)]
pub(super) struct InstalledIndex {
    positions: BTreeMap<PackageKey, usize>,
    duplicates: BTreeSet<PackageKey>,
}

impl InstalledIndex {
    pub(super) fn clear(&mut self) {
        self.positions.clear();
        self.duplicates.clear();
    }

    fn rebuild(&mut self, rows: &[PackageSummary]) {
        self.clear();
        for (index, row) in rows.iter().enumerate() {
            if self.positions.insert(row.key.clone(), index).is_some() {
                self.duplicates.insert(row.key.clone());
            }
        }
    }

    pub(super) fn ambiguous(&self, key: &PackageKey) -> bool {
        self.duplicates.contains(key)
    }

    pub(super) fn contains_key(&self, key: &PackageKey) -> bool {
        self.positions.contains_key(key)
    }

    pub(super) fn get(&self, key: &PackageKey) -> Option<usize> {
        self.positions
            .get(key)
            .copied()
            .filter(|_| !self.ambiguous(key))
    }
}

impl Session {
    pub fn reset_filters(&mut self) {
        self.query = ListViewQuery {
            sort_by: self.query.sort_by,
            sort_ascending: self.query.sort_ascending,
            ..ListViewQuery::default()
        };
    }

    pub(super) fn filtered(&self, prefs: &PowerStorePreferences) -> Vec<&PackageSummary> {
        query_packages_with_availability(
            &self.installed_packages,
            ListMode::Installed,
            &self.query,
            prefs,
            |key| self.can_manage(key, prefs),
        )
    }

    pub fn set_filter_text(&mut self, text: String) {
        self.query.filter_text = text;
    }

    pub fn set_source_checked(&mut self, source: &str, checked: bool) {
        let source = source.trim().to_ascii_lowercase();
        if source.is_empty() {
            return;
        }
        if checked {
            self.query.sources.insert(source);
        } else {
            self.query.sources.remove(&source);
        }
    }

    pub fn clear_source_filter(&mut self) {
        self.query.sources.clear();
    }

    pub fn set_status_filter(&mut self, status: StatusFilter) {
        self.query.status = status;
    }

    pub fn set_scope_filter(&mut self, scope: ScopeFilter) {
        self.query.scope = scope;
    }

    pub fn set_sort_key(&mut self, key: SortKey) {
        if self.query.sort_by == key {
            self.query.sort_ascending = !self.query.sort_ascending;
        } else {
            self.query.sort_by = key;
            self.query.sort_ascending = key.default_ascending();
        }
    }

    pub fn set_sort(&mut self, key: SortKey, ascending: bool) {
        self.query.sort_by = key;
        self.query.sort_ascending = ascending;
    }

    pub fn set_selected(&mut self, key: PackageKey, selected: bool) {
        if selected {
            if !self.installed_index.ambiguous(&key)
                && self
                    .installed_packages
                    .iter()
                    .any(|package| package.key == key)
            {
                self.selected.insert(key);
            }
        } else {
            self.selected.remove(&key);
        }
    }

    pub fn set_select_all_visible(&mut self, select: bool, prefs: &PowerStorePreferences) {
        let visible_keys: Vec<PackageKey> = self
            .filtered(prefs)
            .into_iter()
            .take(MAX_VISIBLE_PACKAGES)
            .filter(|package| !self.installed_index.ambiguous(&package.key))
            .map(|package| package.key.clone())
            .collect();
        if select {
            self.selected.extend(visible_keys);
        } else {
            for key in visible_keys {
                self.selected.remove(&key);
            }
        }
    }

    pub fn clear_selection(&mut self) {
        self.selected.clear();
    }

    pub(super) fn prune_selection(&mut self) {
        let keys = &mut self.installed_index;
        keys.rebuild(&self.installed_packages);
        self.selected.retain(|key| keys.get(key).is_some());
        self.discover_packages.retain(|package| {
            !keys.contains_key(&package.key)
                || (package.key.manager.is_js()
                    && self
                        .js_variants
                        .get(&package.key.id)
                        .is_some_and(|rows| rows.len() > 1))
        });
        let available: BTreeSet<_> = self
            .discover_packages
            .iter()
            .map(|package| &package.key)
            .collect();
        self.discover_selected
            .retain(|key| available.contains(key) && !keys.contains_key(key));
        self.discover_descriptions
            .retain(|key, _| available.contains(key));
    }
}
