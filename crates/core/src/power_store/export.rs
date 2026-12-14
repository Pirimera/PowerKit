//! Export and import documents, including WinGet import files.

use super::*;

/// WinGet source details that `winget import` expects for the two WinGet catalogs.
fn winget_source_details(source: &str) -> Option<(&'static str, &'static str, &'static str)> {
    match source {
        "winget" => Some((
            "https://cdn.winget.microsoft.com/cache",
            "Microsoft.Winget.Source_8wekyb3d8bbwe",
            "Microsoft.PreIndexed.Package",
        )),
        "msstore" => Some((
            "https://storeedgefd.dsx.mp.microsoft.com/v9.0",
            "StoreEdgeFD",
            "Microsoft.Rest",
        )),
        _ => None,
    }
}

/// A `winget export`-shaped document; packages with options or from other
/// managers are repeated under a top-level `PowerKit` object.
pub fn export_document(packages: &[ExportPackage], creation_date: &str) -> String {
    let mut sources = String::new();
    for source in ["winget", "msstore"] {
        let Some((argument, identifier, kind)) = winget_source_details(source) else {
            continue;
        };
        let ids: Vec<String> = packages
            .iter()
            .filter(|package| {
                package.key.manager == ManagerKind::WinGet && package.key.source == source
            })
            .map(|package| {
                format!(
                    "        {{ \"PackageIdentifier\": {} }}",
                    json::quote(&package.key.id)
                )
            })
            .collect();
        if ids.is_empty() {
            continue;
        }
        if !sources.is_empty() {
            sources.push_str(",\n");
        }
        sources.push_str(&format!(
            "    {{\n      \"Packages\": [\n{}\n      ],\n      \"SourceDetails\": {{\n        \"Argument\": {},\n        \"Identifier\": {},\n        \"Name\": {},\n        \"Type\": {}\n      }}\n    }}",
            ids.join(",\n"),
            json::quote(argument),
            json::quote(identifier),
            json::quote(source),
            json::quote(kind)
        ));
    }
    let extras = ExportExtras {
        schema_version: ExportExtras::SCHEMA_VERSION,
        packages: packages
            .iter()
            .filter(|package| {
                !package.options.is_empty()
                    || package.key.manager != ManagerKind::WinGet
                    || winget_source_details(&package.key.source).is_none()
            })
            .cloned()
            .collect(),
    };
    format!(
        "{{\n  \"$schema\": \"https://aka.ms/winget-packages.schema.2.0.json\",\n  \"CreationDate\": {},\n  \"Sources\": [\n{sources}\n  ],\n  \"PowerKit\": {}\n}}\n",
        json::quote(creation_date),
        extras.to_json_object().replace('\n', "\n  ")
    )
}

/// A partial document keeps usable records and reports every omitted record.
/// An unsupported extension cannot be ignored: it may constrain WinGet rows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ImportDocument {
    pub packages: Vec<ExportPackage>,
    pub skipped: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImportError {
    Invalid,
    UnsupportedSchema(u32),
}

/// Strict shorthand for callers that cannot display a partial import warning.
pub fn parse_import(text: &str) -> Option<Vec<ExportPackage>> {
    let document = import_document(text).ok()?;
    (document.skipped == 0).then_some(document.packages)
}

pub fn import_document(text: &str) -> Result<ImportDocument, ImportError> {
    let root = json::parse(text).ok_or(ImportError::Invalid)?;
    let sources = root
        .get("Sources")
        .and_then(json::Value::as_array)
        .ok_or(ImportError::Invalid)?;
    let mut result = ImportDocument::default();
    // Keep file order without rescanning the whole list for each ID.
    let mut positions = BTreeMap::<PackageKey, usize>::new();
    let mut invalid = BTreeSet::new();
    for source in sources {
        let name = source
            .get("SourceDetails")
            .and_then(|details| details.str_field("Name"));
        let Some(list) = source.get("Packages").and_then(json::Value::as_array) else {
            result.skipped += 1;
            continue;
        };
        let Some(name) = name else {
            result.skipped += list.len().max(1);
            continue;
        };
        for package in list {
            let Some(id) = package.str_field("PackageIdentifier") else {
                result.skipped += 1;
                continue;
            };
            let key = PackageKey::new(ManagerKind::WinGet, name.to_ascii_lowercase(), id);
            let Some(version) = option_text(package, "Version") else {
                invalid.insert(key);
                result.skipped += 1;
                continue;
            };
            if let Some(&index) = positions.get(&key) {
                if result.packages[index].options.version != version {
                    invalid.insert(key);
                }
                result.skipped += 1;
                continue;
            }
            positions.insert(key.clone(), result.packages.len());
            result.packages.push(ExportPackage {
                key,
                options: InstallOptions {
                    version,
                    ..Default::default()
                },
            });
        }
    }

    if let Some(extras) = root.get("PowerKit") {
        let schema = extras
            .get("SchemaVersion")
            .and_then(json::Value::as_u32)
            .ok_or(ImportError::Invalid)?;
        if schema != ExportExtras::SCHEMA_VERSION {
            return Err(ImportError::UnsupportedSchema(schema));
        }
        let list = extras
            .get("Packages")
            .and_then(json::Value::as_array)
            .ok_or(ImportError::Invalid)?;
        let mut seen = BTreeSet::new();
        for item in list {
            // An unidentified extension could belong to any base package. Never
            // let a malformed option silently turn a pinned install into latest.
            let key = export_key(item).ok_or(ImportError::Invalid)?;
            let Some(mut extra) = parse_export_package(item) else {
                invalid.insert(key);
                result.skipped += 1;
                continue;
            };
            if !seen.insert(key.clone()) {
                invalid.insert(key);
                result.skipped += 1;
                continue;
            }
            if let Some(&index) = positions.get(&key) {
                let base = &mut result.packages[index];
                if let Some(version) = &base.options.version {
                    if extra.options.version.as_ref().is_some_and(|v| v != version) {
                        invalid.insert(key);
                        result.skipped += 1;
                        continue;
                    }
                    extra.options.version = Some(version.clone());
                }
                base.options = extra.options;
            } else {
                result.packages.push(extra);
            }
        }
    }
    result.packages.retain(|row| !invalid.contains(&row.key));
    Ok(result)
}

/// Top-level `PowerKit` object stored beside a WinGet export document.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ExportExtras {
    pub schema_version: u32,
    pub packages: Vec<ExportPackage>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExportPackage {
    pub key: PackageKey,
    pub options: InstallOptions,
}

impl ExportExtras {
    pub const SCHEMA_VERSION: u32 = 1;

    pub fn to_json_object(&self) -> String {
        let mut body = String::from("{\n  \"SchemaVersion\": ");
        body.push_str(&self.schema_version.to_string());
        body.push_str(",\n  \"Packages\": [");
        for (index, package) in self.packages.iter().enumerate() {
            if index > 0 {
                body.push(',');
            }
            body.push_str("\n    ");
            body.push_str(&package_to_json(package));
        }
        if !self.packages.is_empty() {
            body.push_str("\n  ");
        }
        body.push_str("]\n}");
        body
    }

    pub fn parse_json_object(text: &str) -> Option<Self> {
        Self::from_value(&json::parse(text)?)
    }

    fn from_value(value: &json::Value) -> Option<Self> {
        value.entries()?;
        let schema = value.get("SchemaVersion")?.as_u32()?;
        if schema != Self::SCHEMA_VERSION {
            return None;
        }
        let list = value.get("Packages")?;
        let mut packages = Vec::new();
        for object in list.as_array()? {
            packages.push(parse_export_package(object)?);
        }
        Some(Self {
            schema_version: schema,
            packages,
        })
    }
}

fn package_to_json(package: &ExportPackage) -> String {
    let mut body = format!(
        "{{\"Manager\":{},\"Source\":{},\"Id\":{}",
        json::quote(package.key.manager.as_str()),
        json::quote(&package.key.source),
        json::quote(&package.key.id)
    );
    if let Some(scope) = &package.options.scope {
        body.push_str(",\"Scope\":");
        body.push_str(&json::quote(scope));
    }
    if let Some(architecture) = &package.options.architecture {
        body.push_str(",\"Architecture\":");
        body.push_str(&json::quote(architecture));
    }
    if let Some(version) = &package.options.version {
        body.push_str(",\"Version\":");
        body.push_str(&json::quote(version));
    }
    if let Some(extra) = &package.options.extra_args {
        body.push_str(",\"ExtraArgs\":");
        body.push_str(&json::quote(extra));
    }
    body.push('}');
    body
}

/// Missing optional fields differ from present non-strings and empty values.
fn option_text(object: &json::Value, field: &str) -> Option<Option<String>> {
    match object.get(field) {
        None => Some(None),
        Some(value) => {
            let text = value.as_str()?;
            (!text.trim().is_empty() && !text.contains('\0')).then(|| Some(text.to_owned()))
        }
    }
}

fn export_key(object: &json::Value) -> Option<PackageKey> {
    let manager = ManagerKind::parse(&object.str_field("Manager")?)?;
    let source = object.str_field("Source")?;
    let id = object.str_field("Id")?;
    Some(PackageKey::new(manager, source.to_ascii_lowercase(), id))
}

fn parse_export_package(object: &json::Value) -> Option<ExportPackage> {
    Some(ExportPackage {
        key: export_key(object)?,
        options: InstallOptions {
            scope: option_text(object, "Scope")?,
            architecture: option_text(object, "Architecture")?,
            version: option_text(object, "Version")?,
            extra_args: option_text(object, "ExtraArgs")?,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_casing_does_not_detach_options_from_the_package() {
        let doc = import_document(r#"{"Sources":[{"SourceDetails":{"Name":"WinGet"},"Packages":[{"PackageIdentifier":"Example.App"}]}],"PowerKit":{"SchemaVersion":1,"Packages":[{"Manager":"winget","Source":"WINGET","Id":"Example.App","Version":"1.2"}]}}"#).unwrap();
        assert_eq!(doc.packages.len(), 1);
        assert_eq!(
            doc.packages[0].key,
            PackageKey::new(ManagerKind::WinGet, "winget", "Example.App")
        );
        assert_eq!(doc.packages[0].options.version.as_deref(), Some("1.2"));
    }

    #[test]
    fn unknown_schema_does_not_accept_a_bare_package_with_lost_options() {
        let text = r#"{"Sources":[{"SourceDetails":{"Name":"winget"},"Packages":[{"PackageIdentifier":"Test"}]}],"PowerKit":{"SchemaVersion":2,"Packages":[]}}"#;
        assert_eq!(
            import_document(text),
            Err(ImportError::UnsupportedSchema(2))
        );
        assert!(parse_import(text).is_none());
    }

    #[test]
    fn malformed_extra_never_unpins_the_base_package() {
        let text = r#"{
          "Sources":[{"SourceDetails":{"Name":"winget"},"Packages":[
             {"PackageIdentifier":"A"}, {"PackageIdentifier":"B","Version":"1.2.3"},
             {"PackageIdentifier":"C","Version":"1.2.3"}, {"PackageIdentifier":"D"}]}],
          "PowerKit":{"SchemaVersion":1,"Packages":[
             {"Manager":"winget","Source":"winget","Id":"A","Version":5},
             {"Manager":"winget","Source":"winget","Id":"B","Scope":"user"},
             {"Manager":"winget","Source":"winget","Id":"C","Version":"2.0"}
          ]}}"#;
        let document = import_document(text).unwrap();
        assert_eq!(document.skipped, 2);
        assert_eq!(document.packages.len(), 2);
        assert_eq!(document.packages[0].key.id, "B");
        assert_eq!(document.packages[0].options.scope.as_deref(), Some("user"));
        assert_eq!(
            document.packages[0].options.version.as_deref(),
            Some("1.2.3")
        );
        assert_eq!(document.packages[1].key.id, "D");
        assert!(parse_import(text).is_none());
    }

    #[test]
    fn same_key_with_conflicting_versions_is_omitted_but_other_rows_keep_file_order() {
        let text = r#"{"Sources":[{"SourceDetails":{"Name":"winget"},"Packages":[
            {"PackageIdentifier":"Z"}, {"PackageIdentifier":"B","Version":"1"},
            {"PackageIdentifier":"A"}, {"PackageIdentifier":"B","Version":"2"},
            {"PackageIdentifier":"A"}, {"PackageIdentifier":"Bad","Version":false}]}]}"#;
        let document = import_document(text).unwrap();
        assert_eq!(document.skipped, 3);
        let ids: Vec<_> = document
            .packages
            .iter()
            .map(|p| p.key.id.as_str())
            .collect();
        assert_eq!(ids, ["Z", "A"]);
    }
}
