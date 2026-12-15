//! Read direct global dependencies only. A malformed or mismatched comparison
//! must never turn an unchecked package into a confirmed current package.
use super::{json, valid_js_package_id};
use std::collections::BTreeMap;

type Versions = BTreeMap<String, String>;

fn insert(rows: &mut Versions, id: &str, version: &str) -> Option<()> {
    if !valid_js_package_id(id) || version.trim().is_empty() || rows.contains_key(id) {
        return None;
    }
    rows.insert(id.to_owned(), version.to_owned());
    Some(())
}

/// pnpm lists an array of global roots. Older versions omit dependencies
/// for a root with no packages. Nested dependency trees are never traversed.
pub fn parse_pnpm_global_json(text: &str) -> Option<Versions> {
    let mut rows = Versions::new();
    let tree = json::parse(text)?;
    for root in tree.as_array()? {
        root.entries()?;
        if root.get("error").is_some() {
            return None;
        }
        let Some(deps) = root.get("dependencies") else {
            root.get("path")?.as_str()?;
            continue;
        };
        for (id, record) in deps.entries()? {
            insert(&mut rows, id, record.get("version")?.as_str()?)?;
        }
    }
    Some(rows)
}

/// pnpm outdated -g --json reports both current and latest. "wanted" may
/// be pinned to an old range even when "latest" is newer.
pub fn parse_pnpm_global_updates(text: &str, installed: &Versions) -> Option<Versions> {
    let mut updates = Versions::new();
    for (id, record) in json::parse(text)?.entries()? {
        if installed.get(id)? != record.get("current")?.as_str()? {
            return None;
        }
        insert(&mut updates, id, record.get("latest")?.as_str()?)?;
    }
    Some(updates)
}

/// bun pm ls -g prints the count of all dependencies and a tree of direct
/// ones. The number can be greater than the length of the visible list.
pub fn parse_bun_global_list(text: &str) -> Option<Versions> {
    let mut lines = text.lines().map(str::trim).filter(|line| !line.is_empty());
    let count = lines
        .next()?
        .rsplit_once("node_modules (")?
        .1
        .strip_suffix(" installed)")?
        .parse::<usize>()
        .ok()?;
    let mut rows = Versions::new();
    for line in lines {
        let package = line
            .strip_prefix("├── ")
            .or_else(|| line.strip_prefix("└── "))?;
        let (id, version) = package.rsplit_once('@')?;
        insert(&mut rows, id, version)?;
    }
    (rows.len() <= count && rows.is_empty() == (count == 0)).then_some(rows)
}

/// Bun's current release prints only the version banner when nothing is
/// outdated. Require the exact column headings before reading table data.
pub fn parse_bun_global_updates(text: &str, installed: &Versions) -> Option<Versions> {
    let mut lines = text.lines().map(str::trim).filter(|line| !line.is_empty());
    let banner = lines.next()?.strip_prefix("bun outdated v")?;
    if !banner.as_bytes().first()?.is_ascii_digit() {
        return None;
    }
    let mut header = false;
    let mut table = false;
    let mut updates = Versions::new();
    for line in lines {
        table = true;
        let body = line.strip_prefix('|')?.strip_suffix('|')?;
        if body.bytes().all(|b| b == b'-' || b == b'|') {
            continue;
        }
        let columns = body.split('|').map(str::trim).collect::<Vec<_>>();
        if !header && columns == ["Package", "Current", "Update", "Latest"] {
            header = true;
            continue;
        }
        let [id, current, _, latest] = columns.as_slice() else {
            return None;
        };
        if !header || installed.get(*id)? != current {
            return None;
        }
        insert(&mut updates, id, latest)?;
    }
    (!table || !updates.is_empty()).then_some(updates)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pnpm_only_reports_direct_global_dependencies() {
        let rows = parse_pnpm_global_json(
            r#"[{"path":"global","dependencies":{
            "@tools/cli":{"version":"1.2.3","dependencies":{"nested":{"version":"1"}}}
        }}]"#,
        )
        .unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows["@tools/cli"], "1.2.3");
        let updates = parse_pnpm_global_updates(
            r#"{"@tools/cli":{"current":"1.2.3","wanted":"1.2.3","latest":"2.0.0"}}"#,
            &rows,
        )
        .unwrap();
        assert_eq!(updates["@tools/cli"], "2.0.0");
        assert!(
            parse_pnpm_global_json(r#"[{"path":"global"}]"#)
                .unwrap()
                .is_empty()
        );
        for invalid in [
            "{}",
            "[{}]",
            "[",
            r#"[{"error":"failed"}]"#,
            r#"[{"dependencies":{"cli":{}}}]"#,
        ] {
            assert!(parse_pnpm_global_json(invalid).is_none());
        }
        for invalid in [
            r#"{"error":"timeout"}"#,
            r#"{"@tools/cli":{"current":"9","latest":"10"}}"#,
            r#"{"@tools/cli":{"current":"1.2.3","wanted":"1.2.3"}}"#,
        ] {
            assert!(parse_pnpm_global_updates(invalid, &rows).is_none());
        }
    }

    #[test]
    fn bun_table_honors_scoped_names_and_verifies_the_installed_version() {
        let rows = parse_bun_global_list("C:\\With Space\\global node_modules (8 installed)\r\n├── @scope/cli@1.0.0\r\n└── helper@1.0.0-beta.2\n").unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows["helper"], "1.0.0-beta.2");
        let banner = "bun outdated v1.4.5 (a7733435c)\n";
        let table = "|-----------------------|\n| Package | Current | Update | Latest |\n|------|-----|-----|------|\n| @scope/cli | 1.0.0 | 1.1.0 | 2.0.0 |\n|-----------------------|";
        assert_eq!(
            parse_bun_global_updates(&format!("{banner}{table}"), &rows).unwrap()["@scope/cli"],
            "2.0.0"
        );
        assert!(parse_bun_global_updates(banner, &rows).unwrap().is_empty());
        for invalid in [
            table.to_owned(),
            format!("{banner}error"),
            format!("{banner}{}", table.replace("Current", "Other")),
            format!("{banner}{}", table.replace("1.0.0", "1.0.1")),
        ] {
            assert!(parse_bun_global_updates(&invalid, &rows).is_none());
        }
    }

    #[test]
    fn bun_distinguishes_an_empty_global_directory_from_broken_output() {
        assert!(
            parse_bun_global_list("global node_modules (0 installed)")
                .unwrap()
                .is_empty()
        );
        for invalid in [
            "",
            "global node_modules (2 installed)",
            "global node_modules (1 installed)\n└── --help@1",
            "global node_modules (1 installed)\n└── @scope/cli",
        ] {
            assert!(parse_bun_global_list(invalid).is_none());
        }
    }
}
