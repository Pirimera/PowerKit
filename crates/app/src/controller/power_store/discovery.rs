//! A shared catalogue card holds the exact rows supplied by each registry.
//! Selection and queued work still use complete, provider-specific keys.
use super::*;

impl Session {
    pub(super) fn clear_discovery_rows(&mut self) {
        self.discover_packages.clear();
        self.js_variants.clear();
    }

    pub(super) fn publish_discovery(&mut self, packages: Vec<PackageSummary>) {
        self.clear_discovery_rows();
        for row in packages {
            if !row.key.manager.is_js() {
                self.discover_packages.push(row);
                continue;
            }
            // A source-filtered search cannot acquire an additional installer.
            let manager = row.key.manager;
            if !row.key.source.eq_ignore_ascii_case(manager.as_str())
                || self
                    .discover_source
                    .as_ref()
                    .is_some_and(|v| !v.eq_ignore_ascii_case(manager.as_str()))
                || !powerkit_core::power_store::valid_js_package_id(&row.key.id)
            {
                continue;
            }
            let variants = self.js_variants.entry(row.key.id.clone()).or_default();
            if variants
                .iter()
                .any(|variant| variant.key.manager == manager)
            {
                continue;
            }
            if variants.is_empty() {
                self.discover_packages.push(row.clone());
            }
            variants.push(row);
        }
        // A package already owned by one manager should not look like a new
        // install with a different one. Preserve the original search rank.
        for row in &mut self.discover_packages {
            if !row.key.manager.is_js() {
                continue;
            }
            if let Some(installed) = self.js_variants[&row.key.id]
                .iter()
                .find(|p| self.installed_index.contains_key(&p.key))
            {
                row.clone_from(installed);
            }
        }
    }

    pub(super) fn populate_installer(&self, row: &mut PackageRow, prefs: &PowerStorePreferences) {
        if let Some(choices) = self.js_variants.get(&row.key.id) {
            row.install_managers = choices
                .iter()
                .filter(|p| self.manager_available(&p.key, prefs))
                .map(|p| p.key.manager)
                .collect();
        } else {
            row.install_managers.push(row.key.manager);
        }
        row.installed |= self.installed_index.contains_key(&row.key);
    }

    pub fn set_install_manager(
        &mut self,
        key: &PackageKey,
        manager: ManagerKind,
        prefs: &PowerStorePreferences,
    ) {
        if !matches!(self.drawer, ActiveDrawer::Discover)
            || !key.manager.is_js()
            || manager == key.manager
            || self.row_operation(key).is_some()
            || self.confirmation.is_some()
        {
            return;
        }
        let Some(choice) = self
            .js_variants
            .get(&key.id)
            .and_then(|variants| variants.iter().find(|p| p.key.manager == manager))
        else {
            return;
        };
        if !self.manager_available(&choice.key, prefs) {
            return;
        }
        let installable = self.eligible(OperationKind::Install, choice, prefs);
        let Some(active) = self
            .discover_packages
            .iter_mut()
            .take(MAX_VISIBLE_PACKAGES)
            .find(|p| &p.key == key)
        else {
            return;
        };
        active.clone_from(choice);
        if self.discover_selected.remove(key) && installable {
            self.discover_selected.insert(choice.key.clone());
        }
    }

    /// A disabled or removed manager must not silently move a pending
    /// selection to another source. Only an explicit switch transfers it.
    pub(crate) fn reconcile_install_managers(&mut self, prefs: &PowerStorePreferences) {
        if self.js_variants.is_empty() {
            return;
        }
        let available = |kind: ManagerKind| {
            prefs.managers.get(&kind).is_none_or(|s| s.enabled)
                && self
                    .managers
                    .iter()
                    .find(|s| s.kind == kind)
                    .is_none_or(|s| s.presence == ManagerPresence::Available)
        };
        for row in &mut self.discover_packages {
            if !row.key.manager.is_js() || available(row.key.manager) {
                continue;
            }
            self.discover_selected.remove(&row.key);
            if let Some(next) = self
                .js_variants
                .get(&row.key.id)
                .and_then(|choices| choices.iter().find(|p| available(p.key.manager)))
            {
                row.clone_from(next);
            }
        }
    }
}
