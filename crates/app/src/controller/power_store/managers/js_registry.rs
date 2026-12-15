//! Share catalogue parsing while retaining the installing manager's own identity.
//! npm keeps its configured CLI registry. pnpm and Bun share one public
//! catalogue request per search, including on machines without Node.js.
use super::{Cx, global_js, npm};
use crate::controller::power_store::CatalogError;
use powerkit_core::power_store::{
    ManagerKind, PackageDetails, PackageKey, PackageSummary, parse_npm_search_json,
    valid_js_package_id,
};
use std::path::PathBuf;
use std::sync::OnceLock;

type Items = Vec<(String, String, String)>;

#[derive(Default)]
pub(super) struct Search(OnceLock<Result<Items, CatalogError>>);

fn locate(cx: &Cx, kind: ManagerKind) -> Option<PathBuf> {
    if !cx.is_enabled(kind) {
        return None;
    }
    match kind {
        ManagerKind::Npm => npm::locate(cx),
        ManagerKind::Pnpm | ManagerKind::Bun => global_js::locate(cx, kind),
        _ => None,
    }
}

impl Search {
    pub(super) fn results(
        &self,
        cx: &Cx,
        kind: ManagerKind,
        query: &str,
    ) -> Result<Option<Vec<PackageSummary>>, CatalogError> {
        let Some(program) = locate(cx, kind) else {
            return Ok(None);
        };
        let query = query.trim();
        if query.is_empty() {
            return Ok(Some(Vec::new()));
        }
        cx.check_search()?;
        let cli;
        let rows = if kind == ManagerKind::Npm {
            let text = cx.run_output(
                &program,
                &["search", "--json", "--searchlimit", "50", "--", query],
            )?;
            cli = parse_npm_search_json(&text)
                .ok_or_else(|| CatalogError::Failed("Invalid npm search results".into()))?;
            &cli
        } else {
            self.0
                .get_or_init(|| {
                    let body = cx.programs.registry_search(query, cx.search_cancel)?;
                    parse_npm_search_json(&body).ok_or_else(|| {
                        CatalogError::Failed("Invalid npm registry search response".into())
                    })
                })
                .as_ref()
                .map_err(Clone::clone)?
        };
        cx.check_search()?;
        Ok(Some(
            rows.iter()
                .filter(|(id, _, _)| valid_js_package_id(id))
                .take(200)
                .map(|(id, version, _)| PackageSummary {
                    key: PackageKey::new(kind, kind.as_str(), id),
                    name: id.clone(),
                    version: None,
                    available_version: (!version.is_empty()).then(|| version.clone()),
                    update_available: false,
                    scope: Some("user".into()),
                    install_date: None,
                    updated_at: None,
                    icon: None,
                })
                .collect(),
        ))
    }
}

pub(super) fn details(cx: &Cx, key: &PackageKey) -> Result<PackageDetails, CatalogError> {
    let kind = key.manager;
    if !valid_js_package_id(&key.id) || !key.source.eq_ignore_ascii_case(kind.as_str()) {
        return Err(CatalogError::Failed(
            "Invalid JavaScript registry package identity".into(),
        ));
    }
    let program = locate(cx, kind)
        .ok_or_else(|| CatalogError::Unavailable(format!("{} is unavailable", kind.as_str())))?;
    let verb = if kind == ManagerKind::Bun {
        "info"
    } else {
        "view"
    };
    let text = cx.run_output(&program, &[verb, &key.id, "--json"])?;
    let view = powerkit_core::json::parse(&text)
        .filter(|v| v.str_field("name").as_ref() == Some(&key.id))
        .ok_or_else(|| {
            CatalogError::Failed(format!(
                "Unexpected package metadata from {}",
                kind.as_str()
            ))
        })?;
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
