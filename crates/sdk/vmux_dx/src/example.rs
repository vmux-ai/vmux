use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::fmt;
use std::path::Path;

use serde::Deserialize;

use crate::Result;
use crate::environment::Environment;
use crate::native::tailwind::NativeTailwind;
use crate::native::{Native, NativeCargo};
use crate::repository::Checkout;
use crate::tailwind::TailwindPlan;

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

impl Category {
    pub fn from_path(path: Option<&str>) -> Self {
        match path {
            Some(path) if path.starts_with("apps/") => Self::Apps,
            Some(path) if path.starts_with("features/") => Self::Features,
            Some(path) if path.starts_with("primitives/") => Self::Primitives,
            _ => Self::Other,
        }
    }

    pub fn label(self) -> &'static str {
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

impl ExampleEntry {
    fn stem(&self) -> Option<&str> {
        let path = self.path.as_deref()?;
        let file = path.rsplit('/').next()?;
        file.strip_suffix(".rs").filter(|stem| !stem.is_empty())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Catalog {
    examples: Vec<ExampleEntry>,
}

impl Catalog {
    pub fn load(root: &Path) -> Result<Self> {
        let path = root.join("examples/Cargo.toml");
        let source =
            vmux_path::BoundedFile::read_following_symlinks_to_string(&path, 16 * 1024 * 1024)
                .map_err(|error| format!("Cannot read {}: {error}", path.display()))?;
        Self::parse(&source)
    }

    pub fn parse(source: &str) -> Result<Self> {
        let manifest: Manifest = toml::from_str(source)
            .map_err(|error| format!("Invalid examples/Cargo.toml: {error}"))?;
        let mut examples = Vec::with_capacity(manifest.examples.len());
        for entry in manifest.examples {
            let category = Category::from_path(entry.path.as_deref());
            examples.push(ExampleEntry {
                name: entry.name,
                path: entry.path,
                category,
                required_features: entry.required_features,
            });
        }
        Ok(Self { examples })
    }

    pub fn grouped(&self) -> BTreeMap<Category, Vec<&ExampleEntry>> {
        let mut groups: BTreeMap<Category, Vec<&ExampleEntry>> = BTreeMap::new();
        for entry in &self.examples {
            groups.entry(entry.category).or_default().push(entry);
        }
        groups
    }

    pub fn short_alias<'a>(&self, entry: &'a ExampleEntry) -> Option<&'a str> {
        let stem = entry.stem()?;
        if stem == entry.name {
            return None;
        }
        self.resolve(stem)
            .ok()
            .filter(|resolved| resolved.name == entry.name)
            .map(|_| stem)
    }

    pub fn resolve(&self, query: &str) -> Result<&ExampleEntry> {
        let trimmed = query.trim();
        if trimmed.is_empty() {
            return Err(
                "Example name must not be empty. Run 'vmux example --list' to see all examples."
                    .into(),
            );
        }
        if let Some(entry) = self.examples.iter().find(|entry| entry.name == trimmed) {
            return Ok(entry);
        }
        let normalized = trimmed.replace('-', "_");
        if let Some(entry) = self.examples.iter().find(|entry| entry.name == normalized) {
            return Ok(entry);
        }
        let matches: Vec<&ExampleEntry> = self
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
                examples: &self.examples,
                query: trimmed,
                normalized: &normalized,
            }
            .format()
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

impl UnknownExampleError<'_> {
    fn format(self) -> String {
        let needle = self.normalized.to_ascii_lowercase();
        let mut suggestions = Vec::new();
        for entry in self.examples {
            let candidate = entry.name.to_ascii_lowercase();
            if candidate.contains(&needle) || needle.contains(&candidate) {
                suggestions.push(entry.name.as_str());
            }
        }
        if !suggestions.is_empty() {
            return format!(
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
        format!(
            "Unknown example '{}'. Available examples: {} (run 'vmux example --list' for grouped details)",
            self.query,
            available.join(", ")
        )
    }
}

impl fmt::Display for Catalog {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let groups = self.grouped();
        let mut max_label = 0usize;
        for entries in groups.values() {
            for entry in entries {
                let width = match self.short_alias(entry) {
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
            writeln!(formatter, "{}:", category.label())?;
            for entry in entries {
                let label = match self.short_alias(entry) {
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

impl LaunchPlan {
    pub fn from_entry(entry: &ExampleEntry, headless: bool, forward: &[OsString]) -> Self {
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

    pub fn apply_environment(&self, environment: &mut Environment) {
        if self.headless {
            environment.set("VMUX_EXAMPLE_HEADLESS", "1");
        }
    }

    pub fn execute(&self, checkout: &Checkout, mut environment: Environment) -> Result<()> {
        self.apply_environment(&mut environment);
        let native = Native::new(checkout, environment);
        if let Some(tailwind) = TailwindPlan::detect(&checkout.root.join("examples"), false) {
            NativeTailwind(native.clone()).compile(&tailwind)?;
        }
        NativeCargo(native).tool(OsStr::new("cargo"), &self.args)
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
        let catalog = Catalog::parse(SAMPLE_MANIFEST).unwrap();
        let grouped = catalog.grouped();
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
        let catalog = Catalog::parse(SAMPLE_MANIFEST).unwrap();
        assert_eq!(
            catalog.resolve("desktop_counter").unwrap().name,
            "desktop_counter"
        );
        assert_eq!(catalog.resolve("counter").unwrap().name, "desktop_counter");
        assert_eq!(catalog.resolve("notes").unwrap().name, "desktop_notes");
        assert_eq!(catalog.resolve("project").unwrap().name, "feature_project");
        assert_eq!(
            catalog.resolve("desktop-counter").unwrap().name,
            "desktop_counter"
        );
        assert_eq!(catalog.resolve("service").unwrap().name, "service");
        assert_eq!(
            catalog.resolve("feature_service").unwrap().name,
            "feature_service"
        );
        assert_eq!(catalog.resolve("tui").unwrap().name, "tui");
    }

    #[test]
    fn reports_ambiguous_suffix_with_all_matching_candidates() {
        let catalog = Catalog::parse(SAMPLE_MANIFEST).unwrap();
        let task_error = catalog.resolve("task").unwrap_err().to_string();
        assert!(
            task_error.contains("Ambiguous example 'task'"),
            "{task_error}"
        );
        assert!(task_error.contains("async_task"), "{task_error}");
        assert!(task_error.contains("io_task"), "{task_error}");

        let host_error = catalog.resolve("web_host").unwrap_err().to_string();
        assert!(
            host_error.contains("Ambiguous example 'web_host'"),
            "{host_error}"
        );
        assert!(host_error.contains("desktop_web_host"), "{host_error}");
        assert!(host_error.contains("manifest_web_host"), "{host_error}");
    }

    #[test]
    fn reports_unknown_example_with_suggestions_or_available_names() {
        let catalog = Catalog::parse(SAMPLE_MANIFEST).unwrap();
        let suggestion_error = catalog.resolve("count").unwrap_err().to_string();
        assert!(
            suggestion_error.contains("Unknown example 'count'"),
            "{suggestion_error}"
        );
        assert!(
            suggestion_error.contains("desktop_counter"),
            "{suggestion_error}"
        );

        let unknown_error = catalog.resolve("nonexistent").unwrap_err().to_string();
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
        let catalog = Catalog::parse(SAMPLE_MANIFEST).unwrap();

        let plain = LaunchPlan::from_entry(catalog.resolve("tui").unwrap(), false, &[]);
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
        let mut env = Environment::current();
        env.remove("VMUX_EXAMPLE_HEADLESS");
        plain.apply_environment(&mut env);
        assert_eq!(env.get("VMUX_EXAMPLE_HEADLESS"), None);

        let featured = LaunchPlan::from_entry(
            catalog.resolve("multi_feature").unwrap(),
            true,
            &[OsString::from("--port"), OsString::from("9000")],
        );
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
        featured.apply_environment(&mut env);
        assert_eq!(env.get("VMUX_EXAMPLE_HEADLESS"), Some(OsStr::new("1")));
    }

    #[test]
    fn workspace_catalog_resolves_js_todo_with_js_sdk_feature() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../..")
            .canonicalize()
            .unwrap();
        let catalog = Catalog::load(&root).unwrap();
        let entry = catalog.resolve("js_todo").unwrap();
        assert_eq!(entry.required_features, vec!["js-sdk".to_string()]);
        let plan = LaunchPlan::from_entry(entry, false, &[]);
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
