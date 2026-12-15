//! Global npm packages (`npm list/outdated/install -g`).
use super::{Cancel, Cx};
use crate::controller::power_store::CatalogError;
use powerkit_core::power_store::{
    ManagerKind, OperationKind, OperationProgress, PackageKey, PackageSummary, ProgressStage,
    QueuedOperation, parse_npm_list_json, parse_npm_outdated_json,
};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

const SOURCE: &str = "npm";

/// Installed, whether or not the manager is switched on.
pub fn is_available(cx: &Cx) -> bool {
    locate(cx).is_some()
}

/// The npm program, whether or not the manager is switched on.
pub fn locate(cx: &Cx) -> Option<PathBuf> {
    cx.locate_program(ManagerKind::Npm, || cx.find("npm"))
}

/// npm sets code 1 when it finds outdated packages. This exception is
/// local to the outdated query and requires a nonempty, well-formed answer.
fn outdated(cx: &Cx, program: &Path) -> Result<BTreeMap<String, String>, CatalogError> {
    let result = cx.query(program, &["outdated", "-g", "--json"])?;
    let rows = parse_npm_outdated_json(&result.stdout);
    match (result.code, rows) {
        (Some(0), Some(rows)) => Ok(rows.into_iter().collect()),
        (Some(1), Some(rows)) if !rows.is_empty() => Ok(rows.into_iter().collect()),
        (Some(0), None) => Err(CatalogError::Failed(
            "invalid JSON from npm outdated".into(),
        )),
        _ => Err(result.failure(program)),
    }
}

pub fn list_installed(cx: &Cx) -> Result<Option<Vec<PackageSummary>>, CatalogError> {
    let Some(program) = npm_program(cx) else {
        return Ok(None);
    };
    let listed = cx.run_output(&program, &["list", "-g", "--depth=0", "--json"])?;
    let installed = parse_npm_list_json(&listed)
        .ok_or_else(|| CatalogError::Failed("invalid JSON from npm list".into()))?;
    let updates = if cx.checking_target() {
        None
    } else {
        cx.update_output(ManagerKind::Npm, outdated(cx, &program))
    };
    let mut packages = Vec::new();
    for (id, version) in installed {
        let (available_version, update_available) =
            super::global_js::checked_update(updates.as_ref(), &id, &version);
        packages.push(PackageSummary {
            key: PackageKey::new(ManagerKind::Npm, SOURCE, id.clone()),
            name: id,
            version: Some(version),
            available_version,
            update_available,
            scope: Some("user".into()),
            install_date: None,
            updated_at: None,
            icon: None,
        });
    }
    Ok(Some(packages))
}

pub fn run_operation(
    cx: &Cx,
    operation: &QueuedOperation,
    cancel: &Cancel,
    mut on_progress: impl FnMut(OperationProgress),
) -> Result<(), CatalogError> {
    let program =
        npm_program(cx).ok_or_else(|| CatalogError::Unavailable("npm is not installed".into()))?;
    let args: Vec<&str> = match operation.kind {
        OperationKind::Install => vec!["install", "-g", operation.key.id.as_str()],
        OperationKind::Update => vec!["update", "-g", operation.key.id.as_str()],
        OperationKind::Uninstall => vec!["uninstall", "-g", operation.key.id.as_str()],
    };
    on_progress(OperationProgress {
        stage: ProgressStage::Queued,
        percent: None,
    });
    cx.run_collect(&program, &args, Some(cancel), Some(&mut on_progress))?;
    on_progress(OperationProgress {
        stage: ProgressStage::Finishing,
        percent: Some(100),
    });
    Ok(())
}

fn npm_program(cx: &Cx) -> Option<PathBuf> {
    cx.resolve_program(ManagerKind::Npm, || cx.find("npm"))
}
