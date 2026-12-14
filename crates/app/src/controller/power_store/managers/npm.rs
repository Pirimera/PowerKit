//! Global npm packages (`npm list/outdated/search/install -g`).
use super::{Cancel, Cx};
use crate::controller::power_store::CatalogError;
use powerkit_core::power_store::{
    ManagerKind, OperationKind, OperationProgress, PackageDetails, PackageKey, PackageSummary,
    ProgressStage, QueuedOperation, parse_npm_list_json, parse_npm_outdated_json,
    parse_npm_search_json, version_looks_newer,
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
    let updates = cx.update_output(ManagerKind::Npm, outdated(cx, &program));
    let mut packages = Vec::new();
    for (id, version) in installed {
        let latest = updates
            .as_ref()
            .and_then(|updates| updates.get(&id))
            .cloned();
        let update_available = latest
            .as_deref()
            .is_some_and(|latest| version_looks_newer(latest, &version));
        packages.push(PackageSummary {
            key: PackageKey::new(ManagerKind::Npm, SOURCE, id.clone()),
            name: id,
            version: Some(version.clone()),
            // A completed check with no newer release confirms the installed version.
            available_version: latest.or_else(|| updates.as_ref().map(|_| version)),
            update_available,
            scope: Some("user".into()),
            install_date: None,
            updated_at: None,
            icon: None,
        });
    }
    Ok(Some(packages))
}

pub fn search(cx: &Cx, query: &str) -> Result<Option<Vec<PackageSummary>>, CatalogError> {
    let Some(program) = npm_program(cx) else {
        return Ok(None);
    };
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return Ok(Some(Vec::new()));
    }
    let text = cx.run_output(
        &program,
        &["search", trimmed, "--json", "--searchlimit", "50"],
    )?;
    let packages = parse_npm_search_json(&text)
        .ok_or_else(|| CatalogError::Failed("invalid JSON from npm search".into()))?
        .into_iter()
        .take(200)
        .map(|(id, version, _)| PackageSummary {
            key: PackageKey::new(ManagerKind::Npm, SOURCE, id.clone()),
            name: id,
            version: None,
            available_version: Some(version).filter(|value| !value.is_empty()),
            update_available: false,
            scope: Some("user".into()),
            install_date: None,
            updated_at: None,
            icon: None,
        })
        .collect();
    Ok(Some(packages))
}

pub fn details(cx: &Cx, key: &PackageKey) -> Result<PackageDetails, CatalogError> {
    let program =
        npm_program(cx).ok_or_else(|| CatalogError::Unavailable("npm is not installed".into()))?;
    let text = cx
        .run_output(&program, &["view", &key.id, "--json"])
        .unwrap_or_default();
    let view = powerkit_core::json::parse(&text).unwrap_or(powerkit_core::json::Value::Null);
    // `author` and an old-style `license` may be objects instead of strings.
    let nested = |field: &str, inner: &str| {
        view.str_field(field)
            .or_else(|| view.get(field)?.str_field(inner))
            .unwrap_or_default()
    };
    Ok(PackageDetails {
        id: key.id.clone(),
        name: view.str_field("name").unwrap_or_else(|| key.id.clone()),
        version: view.str_field("version").unwrap_or_default(),
        publisher: String::new(),
        author: nested("author", "name"),
        description: view.str_field("description").unwrap_or_default(),
        homepage: view.str_field("homepage").unwrap_or_default(),
        publisher_url: String::new(),
        license: nested("license", "type"),
        license_url: String::new(),
    })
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
