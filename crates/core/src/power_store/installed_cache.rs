//! The last Installed list, saved so a cold start can show rows before any manager answers.

use super::*;

const HEADER: &str = "powerkit-installed=1";
// Older readers skip this metadata line. Older writers could store database
// URLs indistinguishably from WinGet manifest URLs in the same icon field.
const MANAGER_ICONS: &str = "icons\tmanager";
const CHECKED: &str = "checked";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct InstalledCache {
    /// Local wall-clock text of the list load that produced these rows.
    pub checked_at: String,
    pub packages: Vec<PackageSummary>,
    pub store_managed: BTreeSet<PackageKey>,
}

impl InstalledCache {
    pub fn serialize(&self) -> String {
        let mut text = format!(
            "{HEADER}\n{MANAGER_ICONS}\n{CHECKED}\t{}\n",
            escape_field(&self.checked_at)
        );
        for package in &self.packages {
            let Some(key) = encode_package_key(&package.key) else {
                continue;
            };
            let optional = |value: &Option<String>| value.clone().unwrap_or_default();
            let fields = [
                key,
                package.name.clone(),
                optional(&package.version),
                optional(&package.available_version),
                flag(package.update_available).into(),
                optional(&package.scope),
                optional(&package.install_date),
                optional(&package.updated_at),
                optional(&package.icon),
                flag(self.store_managed.contains(&package.key)).into(),
            ];
            let line: Vec<String> = fields.iter().map(|field| escape_field(field)).collect();
            text.push_str(&line.join("\t"));
            text.push('\n');
        }
        text
    }

    /// `None` for a missing or foreign header; malformed rows are skipped.
    pub fn parse(text: &str) -> Option<Self> {
        let mut lines = text.lines();
        if lines.next() != Some(HEADER) {
            return None;
        }
        let manager_icons = lines.clone().next() == Some(MANAGER_ICONS);
        let mut cache = Self::default();
        for line in lines {
            let fields: Vec<String> = line.split('\t').map(unescape_field).collect();
            match fields.as_slice() {
                [name, checked_at] if name == CHECKED => cache.checked_at = checked_at.clone(),
                [
                    key,
                    name,
                    version,
                    available,
                    update,
                    scope,
                    install_date,
                    updated_at,
                    icon,
                    store_managed,
                ] => {
                    let Some(key) = parse_package_key(key) else {
                        continue;
                    };
                    if store_managed == "1" {
                        cache.store_managed.insert(key.clone());
                    }
                    let optional = |value: &String| (!value.is_empty()).then(|| value.clone());
                    cache.packages.push(PackageSummary {
                        key,
                        name: name.clone(),
                        version: optional(version),
                        available_version: optional(available),
                        update_available: update == "1",
                        scope: optional(scope),
                        install_date: optional(install_date),
                        updated_at: optional(updated_at),
                        // Defer old, unattributed network locations to the next
                        // manager response. Local icons remain usable immediately.
                        icon: optional(icon).filter(|location| {
                            manager_icons
                                || !["https://", "http://"].iter().any(|scheme| {
                                    location
                                        .trim_start()
                                        .get(..scheme.len())
                                        .is_some_and(|prefix| prefix.eq_ignore_ascii_case(scheme))
                                })
                        }),
                    });
                }
                _ => {}
            }
        }
        Some(cache)
    }
}

fn flag(value: bool) -> &'static str {
    if value { "1" } else { "0" }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_inventory_preserves_rows_but_cannot_replay_ambiguous_network_icons() {
        let old = "powerkit-installed=1\nchecked\tnow\n\
            winget|winget|App\tApp\t1\t\t0\t\t\t\thttps://example.invalid/old.png\t0\n\
            winget|winget|Local\tLocal\t1\t\t0\t\t\t\tlocal.ico\t0\n";
        let mut cache = InstalledCache::parse(old).unwrap();
        assert_eq!(cache.packages.len(), 2);
        assert_eq!(cache.packages[0].icon, None);
        assert_eq!(cache.packages[1].icon.as_deref(), Some("local.ico"));
        cache.packages[0].icon = Some("https://example.invalid/manifest.png".into());
        assert_eq!(InstalledCache::parse(&cache.serialize()), Some(cache));
    }
}
