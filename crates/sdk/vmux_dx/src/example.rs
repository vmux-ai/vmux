use std::collections::BTreeMap;
use std::error::Error;
use std::ffi::OsString;
use std::fmt;
use std::path::Path;

use serde::Deserialize;
use vmux_path::BoundedFile;

use crate::Result;

#[derive(Deserialize)]
struct Manifest {
    #[serde(default, rename = "example")]
    examples: Vec<ManifestExample>,
}

#[derive(Deserialize)]
struct ManifestExample {
    name: String,
    #[serde(default)]
    path: Option<String>,
    #[serde(default, rename = "required-features")]
    required_features: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Category {
    Apps,
    Features,
    Primitives,
    Other,
}

impl From<Option<&str>> for Category {
    fn from(path: Option<&str>) -> Self {
        match path {
            Some(path) if path.starts_with("apps/") => Self::Apps,
            Some(path) if path.starts_with("features/") => Self::Features,
            Some(path) if path.starts_with("primitives/") => Self::Primitives,
            _ => Self::Other,
        }
    }
}

impl AsRef<str> for Category {
    fn as_ref(&self) -> &str {
        match self {
            Self::Apps => "apps",
            Self::Features => "features",
            Self::Primitives => "primitives",
            Self::Other => "other",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExampleEntry {
    pub name: String,
    pub path: Option<String>,
    pub category: Category,
    pub required_features: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Catalog {
    examples: Vec<ExampleEntry>,
}

impl TryFrom<&Path> for Catalog {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(root: &Path) -> Result<Self> {
        let path = root.join("examples/Cargo.toml");
        let source = BoundedFile::read_following_symlinks_to_string(&path, 16 * 1024 * 1024)
            .map_err(|error| format!("Cannot read {}: {error}", path.display()))?;
        Self::try_from(source.as_str())
    }
}

impl TryFrom<&str> for Catalog {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(source: &str) -> Result<Self> {
        let manifest: Manifest = toml::from_str(source)
            .map_err(|error| format!("Invalid examples/Cargo.toml: {error}"))?;
        let mut examples = Vec::with_capacity(manifest.examples.len());
        for entry in manifest.examples {
            let category = Category::from(entry.path.as_deref());
            examples.push(ExampleEntry {
                name: entry.name,
                path: entry.path,
                category,
                required_features: entry.required_features,
            });
        }
        Ok(Self { examples })
    }
}

impl<'a> From<&'a Catalog> for BTreeMap<Category, Vec<&'a ExampleEntry>> {
    fn from(catalog: &'a Catalog) -> Self {
        let mut groups: Self = Self::new();
        for entry in &catalog.examples {
            groups.entry(entry.category).or_default().push(entry);
        }
        groups
    }
}

impl<'a> TryFrom<(&'a Catalog, &str)> for &'a ExampleEntry {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((catalog, query): (&'a Catalog, &str)) -> Result<Self> {
        let trimmed = query.trim();
        if trimmed.is_empty() {
            return Err(
                "Example name must not be empty. Run 'vmux example --list' to see all examples."
                    .into(),
            );
        }
        if let Some(entry) = catalog.examples.iter().find(|entry| entry.name == trimmed) {
            return Ok(entry);
        }
        let normalized = trimmed.replace('-', "_");
        if let Some(entry) = catalog
            .examples
            .iter()
            .find(|entry| entry.name == normalized)
        {
            return Ok(entry);
        }
        let matches: Vec<&ExampleEntry> = catalog
            .examples
            .iter()
            .filter(|entry| {
                entry
                    .name
                    .strip_suffix(&normalized)
                    .is_some_and(|prefix| prefix.ends_with('_'))
            })
            .collect();
        match matches.as_slice() {
            [entry] => Ok(entry),
            [] => Err(UnknownExampleError {
                examples: &catalog.examples,
                query: trimmed,
                normalized: &normalized,
            }
            .to_string()
            .into()),
            multiple => {
                let names: Vec<&str> = multiple.iter().map(|entry| entry.name.as_str()).collect();
                Err(format!(
                    "Ambiguous example '{trimmed}'; matches: {}. Specify the full example name.",
                    names.join(", ")
                )
                .into())
            }
        }
    }
}

#[derive(Clone, Copy)]
struct UnknownExampleError<'a> {
    examples: &'a [ExampleEntry],
    query: &'a str,
    normalized: &'a str,
}

impl fmt::Display for UnknownExampleError<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let needle = self.normalized.to_ascii_lowercase();
        let mut suggestions = Vec::new();
        for entry in self.examples {
            let candidate = entry.name.to_ascii_lowercase();
            if candidate.contains(&needle) || needle.contains(&candidate) {
                suggestions.push(entry.name.as_str());
            }
        }
        if !suggestions.is_empty() {
            return write!(
                formatter,
                "Unknown example '{}'. Did you mean: {}? Run 'vmux example --list' to see all examples.",
                self.query,
                suggestions.join(", ")
            );
        }
        let available: Vec<&str> = self
            .examples
            .iter()
            .map(|entry| entry.name.as_str())
            .collect();
        write!(
            formatter,
            "Unknown example '{}'. Available examples: {} (run 'vmux example --list' for grouped details)",
            self.query,
            available.join(", ")
        )
    }
}

impl fmt::Display for Catalog {
    fn fmt<'a>(&'a self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let short_alias = |entry: &'a ExampleEntry| -> Option<&'a str> {
            let stem = entry
                .path
                .as_deref()?
                .rsplit('/')
                .next()?
                .strip_suffix(".rs")
                .filter(|stem| !stem.is_empty())?;
            if stem == entry.name {
                return None;
            }
            <&ExampleEntry>::try_from((self, stem))
                .ok()
                .filter(|resolved| resolved.name == entry.name)
                .map(|_| stem)
        };
        let groups = BTreeMap::<Category, Vec<&ExampleEntry>>::from(self);
        let mut max_label = 0usize;
        for entries in groups.values() {
            for entry in entries {
                let width = match short_alias(entry) {
                    Some(alias) => entry.name.len() + alias.len() + 3,
                    None => entry.name.len(),
                };
                if width > max_label {
                    max_label = width;
                }
            }
        }
        for (index, (category, entries)) in groups.iter().enumerate() {
            if index > 0 {
                writeln!(formatter)?;
            }
            writeln!(formatter, "{}:", category.as_ref())?;
            for entry in entries {
                let label = match short_alias(entry) {
                    Some(alias) => format!("{} ({alias})", entry.name),
                    None => entry.name.clone(),
                };
                if entry.required_features.is_empty() {
                    writeln!(formatter, "  {label}")?;
                } else {
                    let padding = max_label.saturating_sub(label.len()) + 2;
                    writeln!(
                        formatter,
                        "  {label}{:padding$}[{}]",
                        "",
                        entry.required_features.join(", ")
                    )?;
                }
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LaunchPlan {
    pub example: String,
    pub args: Vec<OsString>,
    pub headless: bool,
}

impl From<(&ExampleEntry, bool, &[OsString])> for LaunchPlan {
    fn from((entry, headless, forward): (&ExampleEntry, bool, &[OsString])) -> Self {
        let mut args = vec![
            OsString::from("run"),
            OsString::from("-p"),
            OsString::from("vmux_examples"),
            OsString::from("--example"),
            OsString::from(&entry.name),
        ];
        if !entry.required_features.is_empty() {
            args.push(OsString::from("--features"));
            args.push(OsString::from(entry.required_features.join(",")));
        }
        if !forward.is_empty() {
            args.push(OsString::from("--"));
            args.extend(forward.iter().cloned());
        }
        Self {
            example: entry.name.clone(),
            args,
            headless,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    const SAMPLE_MANIFEST: &str = r#"
[package]
name = "vmux_examples"
version = "0.1.0"

[[example]]
name = "desktop_counter"
path = "apps/desktop/counter.rs"
required-features = ["window"]

[[example]]
name = "desktop_notes"
path = "apps/desktop/notes.rs"
required-features = ["window"]

[[example]]
name = "desktop_web_host"
path = "apps/desktop/web_host.rs"
required-features = ["window"]

[[example]]
name = "tui"
path = "apps/tui.rs"

[[example]]
name = "service"
path = "apps/service.rs"
required-features = ["service"]

[[example]]
name = "feature_project"
path = "features/project.rs"
required-features = ["feature-project"]

[[example]]
name = "feature_service"
path = "features/service.rs"
required-features = ["feature-service"]

[[example]]
name = "async_task"
path = "primitives/async_task.rs"

[[example]]
name = "io_task"
path = "primitives/io_task.rs"

[[example]]
name = "manifest_web_host"
path = "primitives/manifest_web_host.rs"

[[example]]
name = "multi_feature"
path = "primitives/multi_feature.rs"
required-features = ["window", "web"]
"#;

    #[test]
    fn parses_examples_and_groups_by_directory_category() {
        let catalog = Catalog::try_from(SAMPLE_MANIFEST).unwrap();
        let grouped = BTreeMap::<Category, Vec<&ExampleEntry>>::from(&catalog);
        let total: usize = grouped.values().map(Vec::len).sum();
        assert_eq!(total, 11);
        let apps: Vec<&str> = grouped[&Category::Apps]
            .iter()
            .map(|entry| entry.name.as_str())
            .collect();
        let features: Vec<&str> = grouped[&Category::Features]
            .iter()
            .map(|entry| entry.name.as_str())
            .collect();
        let primitives: Vec<&str> = grouped[&Category::Primitives]
            .iter()
            .map(|entry| entry.name.as_str())
            .collect();
        assert_eq!(
            apps,
            vec![
                "desktop_counter",
                "desktop_notes",
                "desktop_web_host",
                "tui",
                "service"
            ]
        );
        assert_eq!(features, vec!["feature_project", "feature_service"]);
        assert_eq!(
            primitives,
            vec![
                "async_task",
                "io_task",
                "manifest_web_host",
                "multi_feature"
            ]
        );
        let rendered = catalog.to_string();
        assert!(rendered.contains("apps:\n"));
        assert!(rendered.contains("desktop_counter (counter)"));
        assert!(rendered.contains("[window]"));
        assert!(rendered.contains("features:\n"));
        assert!(rendered.contains("feature_project (project)"));
        assert!(rendered.contains("[feature-project]"));
        assert!(rendered.contains("primitives:\n"));
        assert!(!rendered.contains("feature_service (service)"));
        assert!(!rendered.contains("desktop_web_host (web_host)"));
    }

    #[test]
    fn resolves_exact_and_unambiguous_suffix_matches() {
        let catalog = Catalog::try_from(SAMPLE_MANIFEST).unwrap();
        assert_eq!(
            <&ExampleEntry>::try_from((&catalog, "desktop_counter"))
                .unwrap()
                .name,
            "desktop_counter"
        );
        assert_eq!(
            <&ExampleEntry>::try_from((&catalog, "counter"))
                .unwrap()
                .name,
            "desktop_counter"
        );
        assert_eq!(
            <&ExampleEntry>::try_from((&catalog, "notes")).unwrap().name,
            "desktop_notes"
        );
        assert_eq!(
            <&ExampleEntry>::try_from((&catalog, "project"))
                .unwrap()
                .name,
            "feature_project"
        );
        assert_eq!(
            <&ExampleEntry>::try_from((&catalog, "desktop-counter"))
                .unwrap()
                .name,
            "desktop_counter"
        );
        assert_eq!(
            <&ExampleEntry>::try_from((&catalog, "service"))
                .unwrap()
                .name,
            "service"
        );
        assert_eq!(
            <&ExampleEntry>::try_from((&catalog, "feature_service"))
                .unwrap()
                .name,
            "feature_service"
        );
        assert_eq!(
            <&ExampleEntry>::try_from((&catalog, "tui")).unwrap().name,
            "tui"
        );
    }

    #[test]
    fn reports_ambiguous_suffix_with_all_matching_candidates() {
        let catalog = Catalog::try_from(SAMPLE_MANIFEST).unwrap();
        let task_error = <&ExampleEntry>::try_from((&catalog, "task"))
            .unwrap_err()
            .to_string();
        assert!(
            task_error.contains("Ambiguous example 'task'"),
            "{task_error}"
        );
        assert!(task_error.contains("async_task"), "{task_error}");
        assert!(task_error.contains("io_task"), "{task_error}");

        let host_error = <&ExampleEntry>::try_from((&catalog, "web_host"))
            .unwrap_err()
            .to_string();
        assert!(
            host_error.contains("Ambiguous example 'web_host'"),
            "{host_error}"
        );
        assert!(host_error.contains("desktop_web_host"), "{host_error}");
        assert!(host_error.contains("manifest_web_host"), "{host_error}");
    }

    #[test]
    fn reports_unknown_example_with_suggestions_or_available_names() {
        let catalog = Catalog::try_from(SAMPLE_MANIFEST).unwrap();
        let suggestion_error = <&ExampleEntry>::try_from((&catalog, "count"))
            .unwrap_err()
            .to_string();
        assert!(
            suggestion_error.contains("Unknown example 'count'"),
            "{suggestion_error}"
        );
        assert!(
            suggestion_error.contains("desktop_counter"),
            "{suggestion_error}"
        );

        let unknown_error = <&ExampleEntry>::try_from((&catalog, "nonexistent"))
            .unwrap_err()
            .to_string();
        assert!(
            unknown_error.contains("Unknown example 'nonexistent'"),
            "{unknown_error}"
        );
        assert!(
            unknown_error.contains("Available examples:"),
            "{unknown_error}"
        );
        assert!(unknown_error.contains("desktop_counter"), "{unknown_error}");
    }

    #[test]
    fn builds_cargo_args_and_headless_environment() {
        let catalog = Catalog::try_from(SAMPLE_MANIFEST).unwrap();

        let plain = LaunchPlan::from((
            <&ExampleEntry>::try_from((&catalog, "tui")).unwrap(),
            false,
            [].as_slice(),
        ));
        assert_eq!(
            plain.args,
            vec![
                OsString::from("run"),
                "-p".into(),
                "vmux_examples".into(),
                "--example".into(),
                "tui".into(),
            ]
        );
        assert!(!plain.headless);

        let featured = LaunchPlan::from((
            <&ExampleEntry>::try_from((&catalog, "multi_feature")).unwrap(),
            true,
            [OsString::from("--port"), OsString::from("9000")].as_slice(),
        ));
        assert_eq!(
            featured.args,
            vec![
                OsString::from("run"),
                "-p".into(),
                "vmux_examples".into(),
                "--example".into(),
                "multi_feature".into(),
                "--features".into(),
                "window,web".into(),
                "--".into(),
                "--port".into(),
                "9000".into(),
            ]
        );
        assert!(featured.headless);
    }

    #[test]
    fn workspace_catalog_resolves_js_todo_with_js_sdk_feature() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../..")
            .canonicalize()
            .unwrap();
        let catalog = Catalog::try_from(root.as_path()).unwrap();
        let entry = <&ExampleEntry>::try_from((&catalog, "js_todo")).unwrap();
        assert_eq!(entry.required_features, vec!["js-sdk".to_string()]);
        let plan = LaunchPlan::from((entry, false, [].as_slice()));
        assert_eq!(
            plan.args,
            vec![
                OsString::from("run"),
                "-p".into(),
                "vmux_examples".into(),
                "--example".into(),
                "js_todo".into(),
                "--features".into(),
                "js-sdk".into(),
            ]
        );
    }
}
