mod cargo;

use crate::config::{Configuration, models::ConfigModel};
use anyhow::{Context, bail};
use std::{
    collections::BTreeSet,
    fs::File,
    io::BufReader,
    path::{Path, PathBuf},
};

/// A configuration source
pub enum Source {
    /// A configuration file (maybe TOML or YAML)
    File(PathBuf),
    /// A cargo manifest
    Manifest { file: PathBuf },
}

const CANDIDATES: &[&str] = &[
    // Trunk.toml goes first, as it was the default for a long time
    "Trunk.toml",
    ".trunk.toml",
    "Trunk.yaml",
    ".trunk.yaml",
    "Trunk.json",
    ".trunk.json",
];

impl Source {
    /// Find a first config source candidate in a directory
    pub fn find(path: &Path) -> anyhow::Result<Source> {
        for name in CANDIDATES {
            if let Some(file) = check_path(path, name) {
                return Ok(Source::File(file));
            }
        }

        if let Some(file) = check_path(path, "Cargo.toml") {
            Ok(Source::Manifest { file })
        } else {
            bail!("Unable to find any Trunk configuration");
        }
    }

    /// Load the configuration from the source.
    ///
    /// This will validate and migrate anything that's required. It does not store any migrations.
    pub async fn load(self) -> anyhow::Result<Configuration> {
        match self {
            Self::File(file) => load_from(&file),
            Self::Manifest { file } => cargo::from_manifest(file).await,
        }
        .and_then(|mut cfg| {
            cfg.migrate()?;
            Ok(cfg)
        })
    }
}

/// Load configuration from a file
///
/// Currently supported formats are:
///
/// * TOML
/// * YAML
/// * JSON
///
/// Fields which are not part of the configuration are reported as a warning, as a typo in a
/// section or field name would otherwise silently drop the whole setting.
fn load_from(file: &Path) -> anyhow::Result<Configuration> {
    let value: serde_json::Value = match file.extension().map(|s| s.to_string_lossy()).as_deref() {
        Some("toml") => serde_json::to_value(toml::from_str::<toml::Value>(&String::from_utf8(
            std::fs::read(file)?,
        )?)?)?,
        Some("yaml") => serde_json::to_value(serde_yaml::from_reader::<_, serde_yaml::Value>(
            BufReader::new(File::open(file)?),
        )?)?,
        Some("json") => serde_json::from_reader(BufReader::new(File::open(file)?))?,

        Some(n) => {
            bail!("Unsupported configuration file type: {n}");
        }
        None => {
            bail!("Missing configuration file extension");
        }
    };

    for path in unknown_fields(&value)? {
        tracing::log::warn!(
            "ignoring unknown configuration field `{path}` in `{}`, this is probably a typo",
            file.display()
        );
    }

    Ok(serde_json::from_value(value)?)
}

/// Collect the paths of all fields in the given configuration value which are not known to the
/// [`Configuration`] model.
///
/// This walks the JSON schema generated from the model, as the model flattens fields (`core` is
/// `#[serde(flatten)]`ed into the configuration), which makes `serde_ignored` unable to report
/// unknown keys.
fn unknown_fields(value: &serde_json::Value) -> anyhow::Result<BTreeSet<String>> {
    let schema = serde_json::to_value(schemars::schema_for!(Configuration))
        .context("failed to serialize the configuration schema")?;

    let mut unknown = BTreeSet::new();
    walk(value, &schema, &schema, "", &mut unknown);
    Ok(unknown)
}

/// Walk a value along its schema, collecting the paths which the schema doesn't allow.
fn walk(
    value: &serde_json::Value,
    schema: &serde_json::Value,
    root: &serde_json::Value,
    path: &str,
    unknown: &mut BTreeSet<String>,
) {
    let schema = resolve(schema, root);

    match value {
        serde_json::Value::Object(map) => {
            let properties = schema.get("properties").and_then(|p| p.as_object());
            let pattern_properties = schema.get("patternProperties").and_then(|p| p.as_object());
            // Only a schema accepting arbitrary values (like a map of headers) makes a key known.
            let additional = schema
                .get("additionalProperties")
                .filter(|additional| additional.is_object());

            for (key, value) in map {
                let child_path = if path.is_empty() {
                    key.clone()
                } else {
                    format!("{path}.{key}")
                };

                if let Some(child) = properties.and_then(|p| p.get(key)) {
                    walk(value, child, root, &child_path, unknown);
                } else if let Some(child) = pattern_properties
                    .and_then(|patterns| {
                        patterns
                            .iter()
                            .find(|(pattern, _)| matches_key(pattern, key))
                    })
                    .map(|(_, child)| child)
                {
                    walk(value, child, root, &child_path, unknown);
                } else if let Some(additional) = additional {
                    walk(value, additional, root, &child_path, unknown);
                } else if let Some(child) = alias(key).and_then(|canonical| {
                    properties.and_then(|properties| properties.get(canonical))
                }) {
                    walk(value, child, root, &child_path, unknown);
                } else {
                    unknown.insert(child_path);
                }
            }
        }
        serde_json::Value::Array(items) => {
            if let Some(items_schema) = schema.get("items") {
                for (index, item) in items.iter().enumerate() {
                    walk(
                        item,
                        items_schema,
                        root,
                        &format!("{path}[{index}]"),
                        unknown,
                    );
                }
            }
        }
        _ => {}
    }
}

/// The canonical name of an alias accepted by the configuration model.
///
/// The JSON schema only contains the field names, not the `#[serde(alias = ...)]`
/// values, which are kept for backwards compatibility.
fn alias(key: &str) -> Option<&'static str> {
    match key {
        "trunk-version" => Some("trunk_version"),
        "proxy" => Some("proxies"),
        // only accepted inside a proxy
        "no-system-proxy" => Some("no_system_proxy"),
        _ => None,
    }
}

/// Resolve a `$ref` pointer against the root schema.
fn resolve<'a>(
    schema: &'a serde_json::Value,
    root: &'a serde_json::Value,
) -> &'a serde_json::Value {
    match schema.get("$ref").and_then(|r| r.as_str()) {
        Some(reference) => root
            .pointer(reference.strip_prefix('#').unwrap_or(reference))
            .unwrap_or(schema),
        None => schema,
    }
}

/// Check if a key matches a JSON schema regular expression pattern.
fn matches_key(pattern: &str, key: &str) -> bool {
    regex::Regex::new(pattern)
        .map(|regex| regex.is_match(key))
        .unwrap_or(false)
}

/// Check if a file can be found in a directory.
fn check_path(path: &Path, name: &str) -> Option<PathBuf> {
    let path = path.join(name);
    if path.is_file() { Some(path) } else { None }
}

#[cfg(test)]
mod test {
    use super::unknown_fields;
    use serde_json::json;

    fn unknown(value: serde_json::Value) -> Vec<String> {
        unknown_fields(&value)
            .expect("the schema must be generated")
            .into_iter()
            .collect()
    }

    #[test]
    fn known_fields_are_not_reported() {
        assert_eq!(
            unknown(json!({
                "trunk-version": "*",
                "build": { "target": "index.html", "minify": "always" },
                "serve": { "port": 8080 },
                "watch": { "ignore": ["dist"] },
                "proxy": [{ "backend": "http://localhost:9000/", "no-system-proxy": false }],
            })),
            Vec::<String>::new()
        );
    }

    #[test]
    fn unknown_section_is_reported() {
        // the section name from trunk-rs/trunk#822
        assert_eq!(unknown(json!({ "server": { "port": 8080 } })), ["server"]);
    }

    #[test]
    fn unknown_field_is_reported_with_its_path() {
        assert_eq!(
            unknown(json!({ "build": { "targt": "index.html" } })),
            ["build.targt"]
        );
    }

    #[test]
    fn unknown_nested_field_is_reported_with_its_path() {
        assert_eq!(
            unknown(json!({ "proxy": [{ "backend": "http://localhost:9000/", "insure": true }] })),
            ["proxy[0].insure"]
        );
    }
}
