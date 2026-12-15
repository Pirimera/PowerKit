//! User/global pip packages via `python -m pip` / `py -m pip` / `pip`.
use super::{Cancel, Cx};
use crate::controller::power_store::CatalogError;
use powerkit_core::power_store::{
    ManagerKind, OperationKind, OperationProgress, PackageDetails, PackageKey, PackageSummary,
    ProgressStage, QueuedOperation, parse_pip_list_json, parse_pip_outdated_json,
};
use std::collections::BTreeMap;
use std::path::PathBuf;

const SOURCE: &str = "pip";

/// Installed, whether or not the manager is switched on.
pub fn is_available(cx: &Cx) -> bool {
    locate_pip(cx).is_some()
}

/// Only offer Python setup when all detected interpreters explicitly lack
/// pip and there is no standalone command. Never override a selected path.
pub(super) fn runtime_only(cx: &Cx) -> bool {
    cx.is_enabled(ManagerKind::Pip)
        && cx.custom_executable(ManagerKind::Pip).is_none()
        && locate_pip(cx).is_some()
        && pip_invocation(cx).is_none()
}

pub fn list_installed(cx: &Cx) -> Result<Option<Vec<PackageSummary>>, CatalogError> {
    let Some((program, prefix)) = pip_invocation(cx) else {
        return Ok(None);
    };
    let listed = match pip_output(cx, &program, &prefix, &["list", "--format=json"]) {
        Err(CatalogError::Failed(_)) if !cx.checking_target() && runtime_only(cx) => {
            return Ok(None);
        }
        other => other?,
    };
    let installed = parse_pip_list_json(&listed)
        .ok_or_else(|| CatalogError::Failed("invalid JSON from pip list".into()))?;
    let updates = if cx.checking_target() {
        None
    } else {
        cx.update_output(
            ManagerKind::Pip,
            pip_output(
                cx,
                &program,
                &prefix,
                &["list", "--outdated", "--format=json"],
            )
            .and_then(|text| {
                parse_pip_outdated_json(&text).ok_or_else(|| {
                    CatalogError::Failed("invalid JSON from pip list --outdated".into())
                })
            }),
        )
    };
    let updates = updates.map(|rows| {
        rows.into_iter()
            .map(|(name, _, latest)| (name.to_ascii_lowercase(), latest))
            .collect::<BTreeMap<_, _>>()
    });
    let mut packages = Vec::new();
    for (id, version) in installed {
        let latest = updates
            .as_ref()
            .and_then(|updates| updates.get(&id.to_ascii_lowercase()))
            .cloned();
        packages.push(PackageSummary {
            key: PackageKey::new(ManagerKind::Pip, SOURCE, id.clone()),
            name: id,
            version: Some(version.clone()),
            // A completed check with no newer release confirms the installed version.
            available_version: latest.clone().or_else(|| updates.as_ref().map(|_| version)),
            update_available: latest.is_some(),
            scope: Some("user".into()),
            install_date: None,
            updated_at: None,
            icon: None,
        });
    }
    Ok(Some(packages))
}

pub fn search(cx: &Cx, query: &str) -> Result<Option<Vec<PackageSummary>>, CatalogError> {
    let Some((program, prefix)) = pip_invocation(cx) else {
        return Ok(None);
    };
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return Ok(Some(Vec::new()));
    }
    // Broad search is unavailable; treat the query as an exact package id.
    let text = match pip_output(cx, &program, &prefix, &["index", "versions", trimmed]) {
        Ok(text) => text,
        Err(_) => return Ok(Some(Vec::new())),
    };
    let latest = text
        .lines()
        .find_map(|line| {
            let line = line.trim();
            line.strip_prefix("Available versions:")
                .or_else(|| line.strip_prefix("LATEST:"))
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .and_then(|value| value.split(',').next().map(str::trim))
                .map(str::to_string)
        })
        .or_else(|| {
            text.lines()
                .find_map(|line| line.split_whitespace().nth(1).map(str::to_string))
        });
    Ok(Some(vec![PackageSummary {
        key: PackageKey::new(ManagerKind::Pip, SOURCE, trimmed),
        name: trimmed.to_string(),
        version: None,
        available_version: latest,
        update_available: false,
        scope: Some("user".into()),
        install_date: None,
        updated_at: None,
        icon: None,
    }]))
}

pub fn details(cx: &Cx, key: &PackageKey) -> Result<PackageDetails, CatalogError> {
    let (program, prefix) = pip_invocation(cx)
        .ok_or_else(|| CatalogError::Unavailable("pip is not installed".into()))?;
    let text = pip_output(cx, &program, &prefix, &["show", &key.id]).unwrap_or_default();
    let mut details = PackageDetails {
        id: key.id.clone(),
        name: key.id.clone(),
        ..PackageDetails::default()
    };
    for line in text.lines() {
        if let Some(value) = line.strip_prefix("Name: ") {
            details.name = value.trim().to_string();
        } else if let Some(value) = line.strip_prefix("Version: ") {
            details.version = value.trim().to_string();
        } else if let Some(value) = line.strip_prefix("Summary: ") {
            details.description = value.trim().to_string();
        } else if let Some(value) = line.strip_prefix("Home-page: ") {
            details.homepage = value.trim().to_string();
        } else if let Some(value) = line.strip_prefix("Author: ") {
            details.author = value.trim().to_string();
        } else if let Some(value) = line.strip_prefix("License: ") {
            details.license = value.trim().to_string();
        }
    }
    Ok(details)
}

pub fn run_operation(
    cx: &Cx,
    operation: &QueuedOperation,
    cancel: &Cancel,
    mut on_progress: impl FnMut(OperationProgress),
) -> Result<(), CatalogError> {
    let (program, prefix) = pip_invocation(cx)
        .ok_or_else(|| CatalogError::Unavailable("pip is not installed".into()))?;
    let mut args = prefix.clone();
    match operation.kind {
        OperationKind::Install => {
            args.extend(["install".into(), operation.key.id.clone()]);
        }
        OperationKind::Update => {
            args.extend(["install".into(), "-U".into(), operation.key.id.clone()]);
        }
        OperationKind::Uninstall => {
            args.extend(["uninstall".into(), "-y".into(), operation.key.id.clone()]);
        }
    }
    if let Some(version) = operation
        .options
        .version
        .as_deref()
        .filter(|value| !value.is_empty())
        && matches!(
            operation.kind,
            OperationKind::Install | OperationKind::Update
        )
        && let Some(last) = args.last_mut()
    {
        *last = format!("{}=={version}", operation.key.id);
    }
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    on_progress(OperationProgress {
        stage: ProgressStage::Queued,
        percent: None,
    });
    cx.run_collect(&program, &refs, Some(cancel), Some(&mut on_progress))?;
    on_progress(OperationProgress {
        stage: ProgressStage::Finishing,
        percent: Some(100),
    });
    Ok(())
}

/// Worker-only resolution shared by inventory, probes, discovery and operations.
/// An inconclusive probe keeps the first interpreter so that a transient
/// failure cannot silently redirect a package operation to another environment.
pub(super) fn pip_invocation(cx: &Cx) -> Option<(PathBuf, Vec<String>)> {
    if !cx.is_enabled(ManagerKind::Pip) {
        return None;
    }
    if let Some(pinned) = cx.pinned_program(ManagerKind::Pip) {
        return Some(pinned);
    }
    if cx.custom_executable(ManagerKind::Pip).is_some() {
        return locate_pip(cx);
    }
    path_invocation(cx, true)
}

/// Program plus leading arguments, whatever the on/off switch says. A custom program is
/// either `pip` itself or the Python interpreter that should run `-m pip`; it never falls
/// back to PATH when it is missing.
pub(super) fn locate_pip(cx: &Cx) -> Option<(PathBuf, Vec<String>)> {
    if let Some(custom) = cx.custom_executable(ManagerKind::Pip) {
        return custom.is_file().then(|| {
            let is_pip = custom
                .file_stem()
                .and_then(|stem| stem.to_str())
                .is_some_and(|stem| stem.to_ascii_lowercase().starts_with("pip"));
            let prefix = if is_pip {
                Vec::new()
            } else {
                vec!["-m".into(), "pip".into()]
            };
            (custom, prefix)
        });
    }
    path_invocation(cx, false)
}

fn path_invocation(cx: &Cx, check_module: bool) -> Option<(PathBuf, Vec<String>)> {
    const CHECK: &str = "import importlib.util; print(importlib.util.find_spec('pip') is None)";
    for name in ["python", "py"] {
        let Some(program) = cx.find(name) else {
            continue;
        };
        if check_module
            && cx.query(&program, &["-c", CHECK]).is_ok_and(|output| {
                output.code == Some(0)
                    && output.stdout.trim() == "True"
                    && output.stderr.trim().is_empty()
            })
        {
            continue;
        }
        return Some((program, vec!["-m".into(), "pip".into()]));
    }
    cx.find("pip").map(|pip| (pip, Vec::new()))
}

fn pip_output(
    cx: &Cx,
    program: &std::path::Path,
    prefix: &[String],
    args: &[&str],
) -> Result<String, CatalogError> {
    let mut full = prefix.iter().map(String::as_str).collect::<Vec<_>>();
    full.extend(args);
    cx.run_output(program, &full)
}
