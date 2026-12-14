//! Finds installed MSIX packages that Microsoft Store delivers (`PackageSignatureKind::Store`).
//!
//! WinGet's catalog does not list most of these (OEM codecs, Windows App Runtime, system
//! helpers), so their updates never reach PowerStore's update count. The rows are still
//! shown, but PowerStore sends the user to Microsoft Store updates instead of queuing them.
use powerkit_core::power_store::{ManagerKind, PackageKey, PackageSummary};
use std::collections::{BTreeMap, BTreeSet};
use windows::ApplicationModel::PackageSignatureKind;
use windows::Management::Deployment::PackageManager;
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};

/// WinGet reports MSIX packages with the package full name after this prefix.
const MSIX_PREFIX: &str = "msix\\";

/// Store-signed and unverified WinGet MSIX keys. Only a positively identified
/// non-Store signature may authorize an operation on an MSIX row.
pub fn store_managed_keys(
    packages: &[PackageSummary],
) -> (BTreeSet<PackageKey>, BTreeSet<PackageKey>) {
    if !packages
        .iter()
        .any(|package| msix_full_name(&package.key).is_some())
    {
        return Default::default();
    }
    classify(packages, &signatures())
}

/// Pure matching step, separated from the WinRT enumeration so it can be unit tested.
fn classify(
    packages: &[PackageSummary],
    signatures: &BTreeMap<String, PackageSignatureKind>,
) -> (BTreeSet<PackageKey>, BTreeSet<PackageKey>) {
    let mut managed = BTreeSet::new();
    let mut unverified = BTreeSet::new();
    for package in packages {
        if let Some(name) = msix_full_name(&package.key) {
            match signatures.get(&name) {
                Some(&PackageSignatureKind::Store) => {
                    managed.insert(package.key.clone());
                }
                Some(_) => {}
                None => {
                    unverified.insert(package.key.clone());
                }
            }
        }
    }
    (managed, unverified)
}

fn msix_full_name(key: &PackageKey) -> Option<String> {
    if key.manager != ManagerKind::WinGet {
        return None;
    }
    key.id
        .to_ascii_lowercase()
        .strip_prefix(MSIX_PREFIX)
        .map(str::to_string)
}

/// Missing names (including incomplete enumeration) remain unverified.
fn signatures() -> BTreeMap<String, PackageSignatureKind> {
    let mut names = BTreeMap::new();
    // SAFETY: balanced below only when this call succeeded on the same thread.
    let com = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
    if let Ok(manager) = PackageManager::new()
        && let Ok(packages) = manager.FindPackages()
        && let Ok(iterator) = packages.First()
    {
        loop {
            if !iterator.HasCurrent().unwrap_or(false) {
                break;
            }
            if let Ok(package) = iterator.Current()
                && let Ok(signature) = package.SignatureKind()
                && let Ok(id) = package.Id()
                && let Ok(full_name) = id.FullName()
            {
                names.insert(full_name.to_string().to_ascii_lowercase(), signature);
            }
            if !iterator.MoveNext().unwrap_or(false) {
                break;
            }
        }
    }
    if com {
        // SAFETY: paired with the successful CoInitializeEx above on this thread.
        unsafe { CoUninitialize() };
    }
    names
}

#[cfg(test)]
mod tests {
    use super::*;

    fn msix(full_name: &str) -> PackageSummary {
        PackageSummary {
            key: PackageKey::new(ManagerKind::WinGet, "local", format!("MSIX\\{full_name}")),
            name: full_name.into(),
            version: Some("1.0".into()),
            available_version: None,
            update_available: false,
            scope: None,
            install_date: None,
            updated_at: None,
            icon: None,
        }
    }

    #[test]
    fn only_store_signed_msix_full_names_are_marked() {
        let packages = vec![
            msix("Microsoft.XboxIdentityProvider_12.130.16001.0_arm64__8wekyb3d8bbwe"),
            msix("Contoso.SideLoaded_1.0.0.0_arm64__abcdefghijklm"),
        ];
        let signatures = BTreeMap::from([
            (
                "microsoft.xboxidentityprovider_12.130.16001.0_arm64__8wekyb3d8bbwe".into(),
                PackageSignatureKind::Store,
            ),
            (
                "contoso.sideloaded_1.0.0.0_arm64__abcdefghijklm".into(),
                PackageSignatureKind::Developer,
            ),
        ]);
        let (marked, unverified) = classify(&packages, &signatures);
        assert_eq!(marked.len(), 1);
        assert!(marked.contains(&packages[0].key));
        assert!(unverified.is_empty());
    }

    #[test]
    fn failed_scan_and_individual_signature_errors_leave_candidates_unverified() {
        let packages = [msix("known"), msix("missing")];
        let (marked, unverified) = classify(&packages, &BTreeMap::new());
        assert!(marked.is_empty());
        assert_eq!(unverified.len(), 2);
        let signatures = BTreeMap::from([("known".into(), PackageSignatureKind::Store)]);
        let (marked, unverified) = classify(&packages, &signatures);
        assert_eq!(marked, BTreeSet::from([packages[0].key.clone()]));
        assert_eq!(unverified, BTreeSet::from([packages[1].key.clone()]));
    }

    #[test]
    fn non_msix_rows_are_never_marked() {
        let arp = PackageSummary {
            key: PackageKey::new(ManagerKind::WinGet, "local", "ARP\\Machine\\Akis"),
            ..msix("Akis")
        };
        let other = PackageSummary {
            key: PackageKey::new(ManagerKind::Npm, "npm", "MSIX\\unrelated"),
            ..msix("unrelated")
        };
        let signatures = BTreeMap::from([("akis".into(), PackageSignatureKind::Store)]);
        assert_eq!(classify(&[arp, other], &signatures), Default::default());
    }
}
