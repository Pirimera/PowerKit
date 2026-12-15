//! Parsers for the text and JSON that package-manager CLIs print.

use super::*;

/// Parse `scoop export` JSON into package summaries (updates filled by the adapter).
pub fn parse_scoop_export(text: &str) -> Option<Vec<PackageSummary>> {
    let root = json::parse(text)?;
    let apps = root.get("apps").or_else(|| root.get("Apps"))?;
    apps.as_array()?;
    let mut packages = Vec::new();
    for object in apps.objects() {
        let id = object.str_any(&["Name", "name"])?;
        let bucket = object
            .str_any(&["Source", "source", "Bucket", "bucket"])
            .unwrap_or_else(|| "main".into());
        let version = object.str_any(&["Version", "version"]);
        packages.push(PackageSummary {
            key: PackageKey::new(
                ManagerKind::Scoop,
                SCOOP_SOURCE,
                scoop_package_id(&bucket, &id),
            ),
            name: id,
            version,
            available_version: None,
            update_available: false,
            scope: Some("user".into()),
            install_date: None,
            updated_at: None,
            icon: None,
        });
    }
    Some(packages)
}

/// Parse Chocolatey `--limit-output` `id|version` rows (list or search).
pub fn parse_choco_limit_rows(text: &str) -> Vec<(String, String)> {
    text.lines()
        .filter_map(|line| {
            let line = line.trim();
            if line.is_empty() || line.starts_with("Chocolatey") {
                return None;
            }
            let (id, version) = line.split_once('|')?;
            let id = id.trim();
            let version = version.trim();
            if id.is_empty() {
                return None;
            }
            Some((id.to_string(), version.to_string()))
        })
        .collect()
}

/// Parse `choco outdated -r` rows: `id|installed|latest|pinned`.
pub fn parse_choco_outdated_rows(text: &str) -> Vec<(String, String, String)> {
    text.lines()
        .filter_map(|line| {
            let line = line.trim();
            if line.is_empty() || line.starts_with("Chocolatey") {
                return None;
            }
            let mut parts = line.split('|');
            let id = parts.next()?.trim();
            let installed = parts.next()?.trim();
            let latest = parts.next()?.trim();
            if id.is_empty() {
                return None;
            }
            Some((id.to_string(), installed.to_string(), latest.to_string()))
        })
        .collect()
}

/// True when `available` looks newer than `installed` for simple dotted versions.
pub fn version_looks_newer(available: &str, installed: &str) -> bool {
    let parse = |value: &str| -> Option<Vec<u64>> {
        let parts: Vec<u64> = value
            .split(|c: char| !c.is_ascii_digit())
            .filter(|part| !part.is_empty())
            .map(|part| part.parse().ok())
            .collect::<Option<_>>()?;
        (!parts.is_empty()).then_some(parts)
    };
    match (parse(available), parse(installed)) {
        (Some(left), Some(right)) => left > right,
        _ => available != installed && !available.is_empty(),
    }
}

/// The JSON list parsers distinguish an empty answer from an unreadable
/// document. A malformed row invalidates a comparison rather than marking
/// the corresponding installed package as up to date.
fn required_text(value: &json::Value, key: &str) -> Option<String> {
    value.str_field(key).filter(|text| !text.trim().is_empty())
}

/// A registry package name, never a URL, local path, command flag, version
/// specifier or git shorthand. Older published names may use ASCII capitals.
pub fn valid_js_package_id(id: &str) -> bool {
    let part = |value: &str| {
        !value.is_empty()
            && !value.starts_with(['.', '-'])
            && value
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.' | b'~'))
    };
    if id.len() > 214 {
        return false;
    }
    match id.strip_prefix('@') {
        Some(pair) => pair
            .split_once('/')
            .is_some_and(|(scope, name)| part(scope) && part(name)),
        None => part(id),
    }
}

/// `npm list -g --depth=0 --json` may omit dependencies for an empty tree.
pub fn parse_npm_list_json(text: &str) -> Option<Vec<(String, String)>> {
    let root = json::parse(text)?;
    root.entries()?;
    if root.get("error").is_some() {
        return None;
    }
    let Some(deps) = root.get("dependencies") else {
        return Some(Vec::new());
    };
    let mut rows = Vec::new();
    for (name, object) in deps.entries()? {
        if name.trim().is_empty() {
            return None;
        }
        rows.push((name.clone(), required_text(object, "version")?));
    }
    Some(rows)
}

/// `npm outdated -g --json` may group multiple dependents under one name.
/// Accept grouped entries only if they agree on the candidate release.
pub fn parse_npm_outdated_json(text: &str) -> Option<Vec<(String, String)>> {
    let root = json::parse(text)?;
    let mut packages = Vec::new();
    for (name, object) in root.entries()? {
        if name.trim().is_empty() {
            return None;
        }
        let entries = object
            .as_array()
            .unwrap_or_else(|| std::slice::from_ref(object));
        let mut versions = entries
            .iter()
            .map(|entry| required_text(entry, "latest").or_else(|| required_text(entry, "wanted")));
        let latest = versions.next()??;
        if !versions.all(|candidate| candidate.as_ref() == Some(&latest)) {
            return None;
        }
        packages.push((name.clone(), latest));
    }
    Some(packages)
}

/// npm CLI arrays and the public registry's objects[].package envelope.
pub fn parse_npm_search_json(text: &str) -> Option<Vec<(String, String, String)>> {
    let root = json::parse(text)?;
    let mut packages = Vec::new();
    let registry = root.get("objects");
    let rows = registry.unwrap_or(&root).as_array()?;
    for item in rows {
        let object = if registry.is_some() {
            item.get("package")?
        } else {
            item
        };
        let name = required_text(object, "name")?;
        let version = object.str_field("version").unwrap_or_default();
        let description = object.str_field("description").unwrap_or_default();
        packages.push((name, version, description));
    }
    Some(packages)
}

/// `pip list --format=json` → name/version.
pub fn parse_pip_list_json(text: &str) -> Option<Vec<(String, String)>> {
    let root = json::parse(text)?;
    let mut packages = Vec::new();
    for object in root.as_array()? {
        packages.push((
            required_text(object, "name")?,
            required_text(object, "version")?,
        ));
    }
    Some(packages)
}

/// `pip list --outdated --format=json` → name/installed/latest.
pub fn parse_pip_outdated_json(text: &str) -> Option<Vec<(String, String, String)>> {
    let root = json::parse(text)?;
    let mut packages = Vec::new();
    for object in root.as_array()? {
        packages.push((
            required_text(object, "name")?,
            required_text(object, "version")?,
            required_text(object, "latest_version")?,
        ));
    }
    Some(packages)
}

/// `cargo install --list` blocks: `name vX.Y.Z:` then indented binaries.
pub fn parse_cargo_install_list(text: &str) -> Vec<(String, String)> {
    let mut packages = Vec::new();
    for line in text.lines() {
        let line = line.trim_end();
        if line.is_empty() || line.starts_with([' ', '\t']) {
            continue;
        }
        let Some(name_ver) = line.strip_suffix(':') else {
            continue;
        };
        let Some((name, version)) = name_ver.rsplit_once(' ') else {
            continue;
        };
        let version = version.trim().trim_start_matches('v');
        let name = name.trim();
        if !name.is_empty() {
            packages.push((name.to_string(), version.to_string()));
        }
    }
    packages
}

/// `cargo search` lines: `name = "version"    # description`.
pub fn parse_cargo_search(text: &str) -> Vec<(String, String, String)> {
    let mut packages = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with("...") {
            continue;
        }
        let Some((left, rest)) = line.split_once('=') else {
            continue;
        };
        let name = left.trim();
        let rest = rest.trim();
        if !rest.starts_with('"') {
            continue;
        }
        let mut version = String::new();
        let mut chars = rest[1..].chars();
        while let Some(ch) = chars.next() {
            if ch == '"' {
                break;
            }
            if ch == '\\' {
                if let Some(next) = chars.next() {
                    version.push(next);
                }
            } else {
                version.push(ch);
            }
        }
        let description = rest
            .find('#')
            .map(|index| rest[index + 1..].trim().to_string())
            .unwrap_or_default();
        if !name.is_empty() {
            packages.push((name.to_string(), version, description));
        }
    }
    packages
}

/// `dotnet tool list -g` table rows after the separator.
pub fn parse_dotnet_tool_list(text: &str) -> Vec<(String, String)> {
    let mut packages = Vec::new();
    let mut past_header = false;
    for line in text.lines() {
        let line = line.trim_end();
        if line.chars().all(|c| c == '-' || c == ' ') && line.contains('-') {
            past_header = true;
            continue;
        }
        if !past_header || line.trim().is_empty() {
            continue;
        }
        let mut parts = line.split_whitespace();
        let Some(id) = parts.next() else {
            continue;
        };
        let Some(version) = parts.next() else {
            continue;
        };
        packages.push((id.to_string(), version.to_string()));
    }
    packages
}

/// `dotnet tool search` table: PackageId Version Authors Downloads Verified.
pub fn parse_dotnet_tool_search(text: &str) -> Vec<(String, String)> {
    parse_dotnet_tool_list(text)
}

/// PowerShell `ConvertTo-Json` module objects → Name/Version pairs.
pub fn parse_powershell_modules_json(text: &str) -> Vec<(String, String)> {
    let Some(root) = json::parse(text) else {
        return Vec::new();
    };
    // ConvertTo-Json writes one object bare and several as an array.
    let objects: Vec<&json::Value> = match &root {
        json::Value::Object(_) => vec![&root],
        _ => root.objects().collect(),
    };
    let mut packages = Vec::new();
    for object in objects {
        let name = object.str_any(&["Name", "name"]).unwrap_or_default();
        let version = object.str_any(&["Version", "version"]).unwrap_or_default();
        if !name.is_empty() {
            packages.push((name, version));
        }
    }
    packages
}

/// `vcpkg list` lines: `name:triplet  version  description`.
pub fn parse_vcpkg_list(text: &str) -> Vec<(String, String, String)> {
    let mut packages = Vec::new();
    for line in text.lines() {
        let line = line.trim_end();
        if line.is_empty() {
            continue;
        }
        let mut parts = line.split_whitespace();
        let Some(id) = parts.next() else {
            continue;
        };
        if !id.contains(':') {
            continue;
        }
        let version = parts.next().unwrap_or("").to_string();
        let description = parts.collect::<Vec<_>>().join(" ");
        packages.push((id.to_string(), version, description));
    }
    packages
}
