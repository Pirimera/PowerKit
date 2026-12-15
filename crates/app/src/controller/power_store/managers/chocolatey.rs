//! Chocolatey CLI adapter using `--limit-output` / `-r` machine-readable rows.
use super::{Cancel, Cx};
use crate::controller::power_store::CatalogError;
use powerkit_core::power_store::{
    ManagerKind, OperationKind, OperationProgress, PackageDetails, PackageKey, PackageSummary,
    ProgressStage, QueuedOperation, parse_choco_limit_rows, parse_choco_outdated_rows,
};
use std::path::{Path, PathBuf};

const SOURCE: &str = "chocolatey";
const MIN_MAJOR: u64 = 2;

/// Presence checks never execute a program. The adapter validates its version
/// when the enabled manager answers a real request.
pub fn is_available(cx: &Cx) -> bool {
    locate(cx).is_some()
}

/// The choco program, whether or not the manager is switched on.
pub fn locate(cx: &Cx) -> Option<PathBuf> {
    cx.locate_program(ManagerKind::Chocolatey, || cx.find("choco"))
}

pub fn list_installed(cx: &Cx) -> Result<Option<Vec<PackageSummary>>, CatalogError> {
    let Some(program) = choco_program(cx) else {
        return Ok(None);
    };
    if !version_ok(cx, &program)? {
        return Ok(None);
    }
    let listed = cx.run_output(
        &program,
        &["list", "--limit-output", "--no-progress", "--no-color"],
    )?;
    let outdated = if cx.checking_target() {
        None
    } else {
        cx.update_output(
            ManagerKind::Chocolatey,
            cx.run_output(
                &program,
                &["outdated", "--limit-output", "--no-progress", "--no-color"],
            ),
        )
    };
    let updates = parse_choco_outdated_rows(outdated.as_deref().unwrap_or_default());
    let mut packages = Vec::new();
    for (id, version) in parse_choco_limit_rows(&listed) {
        let update = updates.iter().find(|(update_id, _, _)| update_id == &id);
        let (available, update_available) = match update {
            Some((_, _, latest)) => (Some(latest.clone()), true),
            None => (None, false),
        };
        packages.push(PackageSummary {
            key: PackageKey::new(ManagerKind::Chocolatey, SOURCE, id.clone()),
            name: id,
            version: Some(version.clone()),
            // A completed check with no newer release confirms the installed version.
            available_version: available.or_else(|| outdated.as_ref().map(|_| version)),
            update_available,
            scope: Some("machine".into()),
            install_date: None,
            updated_at: None,
            icon: None,
        });
    }
    Ok(Some(packages))
}

pub fn search(cx: &Cx, query: &str) -> Result<Option<Vec<PackageSummary>>, CatalogError> {
    let Some(program) = choco_program(cx) else {
        return Ok(None);
    };
    if !version_ok(cx, &program)? {
        return Ok(None);
    }
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return Ok(Some(Vec::new()));
    }
    let text = cx.run_output(
        &program,
        &[
            "search",
            trimmed,
            "--limit-output",
            "--no-progress",
            "--no-color",
        ],
    )?;
    let packages = parse_choco_limit_rows(&text)
        .into_iter()
        .take(200)
        .map(|(id, version)| PackageSummary {
            key: PackageKey::new(ManagerKind::Chocolatey, SOURCE, id.clone()),
            name: id,
            version: None,
            available_version: Some(version),
            update_available: false,
            scope: Some("machine".into()),
            install_date: None,
            updated_at: None,
            icon: None,
        })
        .collect();
    Ok(Some(packages))
}

pub fn details(cx: &Cx, key: &PackageKey) -> Result<PackageDetails, CatalogError> {
    let program = choco_program(cx)
        .ok_or_else(|| CatalogError::Unavailable("Chocolatey is not installed".into()))?;
    let text = cx
        .run_output(
            &program,
            &[
                "search",
                &key.id,
                "--exact",
                "--limit-output",
                "--no-progress",
                "--no-color",
            ],
        )
        .unwrap_or_default();
    let version = parse_choco_limit_rows(&text)
        .into_iter()
        .find(|(id, _)| id.eq_ignore_ascii_case(&key.id))
        .map(|(_, version)| version)
        .unwrap_or_default();
    Ok(PackageDetails {
        id: key.id.clone(),
        name: key.id.clone(),
        version,
        publisher: String::new(),
        author: String::new(),
        description: String::new(),
        homepage: String::new(),
        publisher_url: String::new(),
        license: String::new(),
        license_url: String::new(),
    })
}

pub fn run_operation(
    cx: &Cx,
    operation: &QueuedOperation,
    cancel: &Cancel,
    mut on_progress: impl FnMut(OperationProgress),
) -> Result<(), CatalogError> {
    let program = choco_program(cx)
        .ok_or_else(|| CatalogError::Unavailable("Chocolatey is not installed".into()))?;
    let verb = match operation.kind {
        OperationKind::Install => "install",
        OperationKind::Update => "upgrade",
        OperationKind::Uninstall => "uninstall",
    };
    let mut args = vec![
        verb.to_string(),
        operation.key.id.clone(),
        "--yes".into(),
        "--no-progress".into(),
        "--no-color".into(),
        "--limit-output".into(),
    ];
    if let Some(version) = operation
        .options
        .version
        .as_deref()
        .filter(|value| !value.is_empty())
        && matches!(
            operation.kind,
            OperationKind::Install | OperationKind::Update
        )
    {
        args.push(format!("--version={version}"));
    }
    if let Some(extra) = operation
        .options
        .extra_args
        .as_deref()
        .filter(|value| !value.is_empty())
    {
        for part in extra.split_whitespace() {
            args.push(part.to_string());
        }
    }
    let arg_refs: Vec<&str> = args.iter().map(String::as_str).collect();
    on_progress(OperationProgress {
        stage: ProgressStage::Queued,
        percent: None,
    });
    cx.run_collect(&program, &arg_refs, Some(cancel), Some(&mut on_progress))?;
    on_progress(OperationProgress {
        stage: ProgressStage::Finishing,
        percent: Some(100),
    });
    Ok(())
}

fn choco_program(cx: &Cx) -> Option<PathBuf> {
    cx.resolve_program(ManagerKind::Chocolatey, || cx.find("choco"))
}

pub(super) fn version_ok(cx: &Cx, program: &Path) -> Result<bool, CatalogError> {
    let text = cx
        .run_output(program, &["--version"])
        .or_else(|_| cx.run_output(program, &["-v"]))?;
    parse_choco_major(&text)
        .map(|major| major >= MIN_MAJOR)
        .ok_or_else(|| CatalogError::Failed("Cannot verify the Chocolatey CLI version".into()))
}

fn parse_choco_major(text: &str) -> Option<u64> {
    let line = text.lines().next()?.trim();
    let digits = line
        .trim_start_matches("Chocolatey")
        .trim_start()
        .trim_start_matches('v')
        .trim();
    let major = digits.split(['.', ' ', '-']).next()?;
    major.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_chocolatey_major_versions() {
        assert_eq!(parse_choco_major("2.2.2\n"), Some(2));
        assert_eq!(parse_choco_major("Chocolatey v1.4.0"), Some(1));
        assert_eq!(parse_choco_major("0.10.15"), Some(0));
    }
}
