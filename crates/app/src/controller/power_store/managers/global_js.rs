//! Global pnpm and Bun tools. Lookup in the shared JavaScript registry is
//! independent of which program owns an installed copy.
use super::{Cancel, Cx};
use crate::controller::power_store::CatalogError;
use powerkit_core::power_store::{
    ManagerKind, OperationKind, OperationProgress, PackageKey, PackageSummary, ProgressStage,
    QueuedOperation, js_update_available, parse_bun_global_list, parse_bun_global_updates,
    parse_pnpm_global_json, parse_pnpm_global_updates,
};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

type Versions = BTreeMap<String, String>;

/// A successful comparison may omit a package when it is current. An
/// unreadable comparison or malformed release must keep it unchecked.
pub(super) fn checked_update(
    updates: Option<&Versions>,
    id: &str,
    installed: &str,
) -> (Option<String>, bool) {
    let Some(updates) = updates else {
        return (None, false);
    };
    let latest = updates.get(id).map_or(installed, String::as_str);
    match js_update_available(latest, installed) {
        Some(newer) => (Some(latest.to_owned()), newer),
        None => (None, false),
    }
}

pub(super) fn locate(cx: &Cx, kind: ManagerKind) -> Option<PathBuf> {
    cx.locate_program(kind, || cx.find(kind.as_str()))
}

fn program(cx: &Cx, kind: ManagerKind) -> Option<PathBuf> {
    cx.resolve_program(kind, || cx.find(kind.as_str()))
}

fn outdated(
    cx: &Cx,
    program: &Path,
    kind: ManagerKind,
    installed: &Versions,
) -> Result<Versions, CatalogError> {
    // Bun reports a missing package.json for a clean global installation.
    if installed.is_empty() {
        return Ok(Versions::new());
    }
    let rows = if kind == ManagerKind::Pnpm {
        let result = cx.query(program, &["outdated", "-g", "--json"])?;
        let rows = parse_pnpm_global_updates(&result.stdout, installed);
        // Like npm, pnpm uses 1 for an actual list of pending updates.
        if result.code != Some(0)
            && !(result.code == Some(1) && rows.as_ref().is_some_and(|rows| !rows.is_empty()))
        {
            return Err(result.failure(program));
        }
        rows
    } else {
        let result = cx.query(program, &["outdated", "-g"])?;
        if result.code != Some(0) || !result.stderr.trim().is_empty() {
            return Err(result.failure(program));
        }
        parse_bun_global_updates(&result.stdout, installed)
    };
    rows.ok_or_else(|| CatalogError::Failed(format!("Invalid {} outdated output", kind.as_str())))
}

pub(super) fn list_installed(
    cx: &Cx,
    kind: ManagerKind,
) -> Result<Option<Vec<PackageSummary>>, CatalogError> {
    let Some(program) = program(cx, kind) else {
        return Ok(None);
    };
    let installed = match kind {
        ManagerKind::Pnpm => parse_pnpm_global_json(
            &cx.run_output(&program, &["list", "-g", "--depth=0", "--json"])?,
        ),
        ManagerKind::Bun => parse_bun_global_list(&cx.run_output(&program, &["pm", "ls", "-g"])?),
        _ => return Ok(None),
    }
    .ok_or_else(|| {
        CatalogError::Failed(format!("Invalid {} global package list", kind.as_str()))
    })?;
    let updates = if cx.checking_target() {
        None
    } else {
        cx.update_output(kind, outdated(cx, &program, kind, &installed))
    };
    let packages = installed
        .into_iter()
        .map(|(id, version)| {
            let (available_version, update_available) =
                checked_update(updates.as_ref(), &id, &version);
            PackageSummary {
                key: PackageKey::new(kind, kind.as_str(), id.clone()),
                name: id,
                version: Some(version),
                update_available,
                available_version,
                scope: Some("user".into()),
                install_date: None,
                updated_at: None,
                icon: None,
            }
        })
        .collect();
    Ok(Some(packages))
}

pub(super) fn run_operation(
    cx: &Cx,
    operation: &QueuedOperation,
    cancel: &Cancel,
    mut progress: impl FnMut(OperationProgress),
) -> Result<(), CatalogError> {
    let key = &operation.key;
    let kind = key.manager;
    let program = program(cx, kind)
        .ok_or_else(|| CatalogError::Unavailable(format!("{} is not installed", kind.as_str())))?;
    let args: &[&str] = match operation.kind {
        OperationKind::Install => &["add", "-g", &key.id],
        OperationKind::Update => &["update", "-g", "--latest", &key.id],
        OperationKind::Uninstall => &["remove", "-g", &key.id],
    };
    progress(OperationProgress::new(ProgressStage::Queued, 0.0));
    cx.run_collect(&program, args, Some(cancel), Some(&mut progress))?;
    progress(OperationProgress::new(ProgressStage::Finishing, 1.0));
    Ok(())
}
