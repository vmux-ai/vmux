use std::error::Error;
use std::path::{Path, PathBuf};

use crate::Result;
use crate::fs_jobs::ReadSymlinkMetadata;
use crate::project_config::{DxProjectConfig, HasProjectManifest, IsWorkspaceManifest};
use crate::tailwind::TailwindPlan;

const UI_FEATURES: &[&str] = &[
    "desktop",
    "mobile",
    "page",
    "page-host",
    "page-host-native",
    "page-hot-reload",
    "ui",
    "web",
    "window",
    "window-native",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProjectKind {
    VmuxMonorepo {
        root: PathBuf,
    },
    ExternalVmuxApp {
        root: PathBuf,
        package: String,
        bin: Option<String>,
        has_ui: bool,
        tailwind: Option<TailwindPlan>,
    },
}

impl TryFrom<&Path> for ProjectKind {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(dir: &Path) -> Result<Self> {
        let start = dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf());
        for ancestor in start.ancestors() {
            if HasProjectManifest::from(ancestor).0 {
                let config = DxProjectConfig::try_from(ancestor)?;
                if config.project.kind == crate::project_config::ProjectConfigKind::Workspace {
                    return Ok(Self::VmuxMonorepo {
                        root: ancestor.to_path_buf(),
                    });
                }
                let tailwind = TailwindPlan::try_from((ancestor, false)).ok();
                let has_ui = tailwind.is_some()
                    || !config.assets.tailwind.is_empty()
                    || MaybeManifest::try_from(ancestor)
                        .ok()
                        .and_then(|manifest| manifest.0)
                        .is_some_and(|manifest| ManifestHasUi::from(&manifest).0);
                let package = <(&str, &str)>::from(&config).0.to_owned();
                let bin = config
                    .targets
                    .desktop
                    .as_ref()
                    .and_then(|target| target.bin.clone())
                    .filter(|name| name != &package);
                return Ok(Self::ExternalVmuxApp {
                    root: ancestor.to_path_buf(),
                    package,
                    bin,
                    has_ui,
                    tailwind,
                });
            }
            if let Some(app) = DetectedExternalApp::try_from(ancestor)?.0 {
                return Ok(app);
            }
        }
        Err(format!(
            "Not inside a Vmux project or workspace (searched from {}); expected vmux.toml or a Cargo.toml depending on vmux_sdk or vmux_app",
            start.display()
        )
        .into())
    }
}

impl TryFrom<&PathBuf> for ProjectKind {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(dir: &PathBuf) -> Result<Self> {
        Self::try_from(dir.as_path())
    }
}

impl AsRef<Path> for ProjectKind {
    fn as_ref(&self) -> &Path {
        match self {
            Self::VmuxMonorepo { root } | Self::ExternalVmuxApp { root, .. } => root,
        }
    }
}

impl From<&ProjectKind> for Vec<String> {
    fn from(kind: &ProjectKind) -> Self {
        match kind {
            ProjectKind::VmuxMonorepo { .. } => Self::new(),
            ProjectKind::ExternalVmuxApp { root, .. } => {
                let Ok(MaybeManifest(Some(manifest))) = MaybeManifest::try_from(root.as_path())
                else {
                    return Self::new();
                };
                manifest
                    .table
                    .get("features")
                    .and_then(toml::Value::as_table)
                    .map(|features| features.keys().cloned().collect())
                    .unwrap_or_default()
            }
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct IsExternalProjectRoot(pub(crate) bool);

impl From<&Path> for IsExternalProjectRoot {
    fn from(dir: &Path) -> Self {
        if IsWorkspaceManifest::from(dir).0 {
            return Self(false);
        }
        Self(
            HasProjectManifest::from(dir).0
                || DetectedExternalApp::try_from(dir)
                    .ok()
                    .and_then(|detected| detected.0)
                    .is_some(),
        )
    }
}

#[cfg(feature = "package")]
pub(crate) struct PackagerConfigPresent(pub(crate) bool);

#[cfg(feature = "package")]
impl From<&Path> for PackagerConfigPresent {
    fn from(root: &Path) -> Self {
        let has_file = ReadSymlinkMetadata::try_from(root.join("Packager.toml"))
            .is_ok_and(|metadata| metadata.0.is_file() && !metadata.0.file_type().is_symlink());
        if has_file {
            return Self(true);
        }
        let has_metadata = MaybeManifest::try_from(root)
            .ok()
            .and_then(|manifest| manifest.0)
            .is_some_and(|manifest| {
                manifest
                    .table
                    .get("package")
                    .and_then(|value| value.get("metadata"))
                    .and_then(|value| value.get("packager"))
                    .is_some()
            });
        Self(has_metadata)
    }
}

struct ParsedManifest {
    table: toml::Table,
}

struct MaybeManifest(Option<ParsedManifest>);

impl TryFrom<&Path> for MaybeManifest {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(dir: &Path) -> Result<Self> {
        let path = dir.join("Cargo.toml");
        if !ReadSymlinkMetadata::try_from(path.clone())
            .is_ok_and(|metadata| metadata.0.is_file() && !metadata.0.file_type().is_symlink())
        {
            return Ok(Self(None));
        }
        let source =
            vmux_path::BoundedFile::read_following_symlinks_to_string(&path, 16 * 1024 * 1024)
                .map_err(|error| format!("Cannot read {}: {error}", path.display()))?;
        let table: toml::Table = toml::from_str(&source)
            .map_err(|error| format!("Invalid {}: {error}", path.display()))?;
        Ok(Self(Some(ParsedManifest { table })))
    }
}

struct ManifestHasUi(bool);

impl From<&ParsedManifest> for ManifestHasUi {
    fn from(manifest: &ParsedManifest) -> Self {
        let mut tables = Vec::new();
        for key in ["dependencies", "dev-dependencies"] {
            if let Some(table) = manifest.table.get(key).and_then(toml::Value::as_table) {
                tables.push(table);
            }
        }
        if let Some(targets) = manifest.table.get("target").and_then(toml::Value::as_table) {
            for target in targets.values() {
                if let Some(table) = target.get("dependencies").and_then(toml::Value::as_table) {
                    tables.push(table);
                }
            }
        }
        let has_ui = tables.iter().any(|table| {
            table.contains_key("dioxus")
                || table.contains_key("vmux_ui")
                || ["vmux_sdk", "vmux_app"].into_iter().any(|dep| {
                    table
                        .get(dep)
                        .and_then(|value| value.get("features"))
                        .and_then(toml::Value::as_array)
                        .is_some_and(|features| {
                            features
                                .iter()
                                .any(|f| f.as_str().is_some_and(|name| UI_FEATURES.contains(&name)))
                        })
                })
        });
        Self(has_ui)
    }
}

struct DetectedExternalApp(Option<ProjectKind>);

impl TryFrom<&Path> for DetectedExternalApp {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(dir: &Path) -> Result<Self> {
        let Some(manifest) = MaybeManifest::try_from(dir)?.0 else {
            return Ok(Self(None));
        };
        let Some(package) = manifest
            .table
            .get("package")
            .and_then(|value| value.get("name"))
            .and_then(toml::Value::as_str)
            .map(str::to_owned)
        else {
            return Ok(Self(None));
        };
        let has_metadata = manifest
            .table
            .get("package")
            .and_then(|value| value.get("metadata"))
            .and_then(|value| value.get("vmux"))
            .is_some();
        let mut tables = Vec::new();
        for key in ["dependencies", "dev-dependencies"] {
            if let Some(table) = manifest.table.get(key).and_then(toml::Value::as_table) {
                tables.push(table);
            }
        }
        if let Some(targets) = manifest.table.get("target").and_then(toml::Value::as_table) {
            for target in targets.values() {
                if let Some(table) = target.get("dependencies").and_then(toml::Value::as_table) {
                    tables.push(table);
                }
            }
        }
        if !has_metadata
            && !tables
                .iter()
                .any(|table| table.contains_key("vmux_sdk") || table.contains_key("vmux_app"))
        {
            return Ok(Self(None));
        }
        let tailwind = TailwindPlan::try_from((dir, false)).ok();
        let has_ui = tailwind.is_some() || ManifestHasUi::from(&manifest).0;
        let bin = manifest
            .table
            .get("bin")
            .and_then(toml::Value::as_array)
            .and_then(|bins| bins.first())
            .and_then(|first| first.get("name"))
            .and_then(toml::Value::as_str)
            .map(str::to_owned);
        Ok(Self(Some(ProjectKind::ExternalVmuxApp {
            root: dir.to_path_buf(),
            package,
            bin,
            has_ui,
            tailwind,
        })))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn detects_workspace_from_vmux_toml_root_and_nested_subdirectories() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("repo");
        fs::create_dir_all(root.join("crates/feature/demo/src")).unwrap();
        fs::write(
            root.join("vmux.toml"),
            "[project]\nname = \"demo_ws\"\nkind = \"workspace\"\n",
        )
        .unwrap();

        let from_root = ProjectKind::try_from(&root).unwrap();
        assert_eq!(
            from_root,
            ProjectKind::VmuxMonorepo {
                root: root.canonicalize().unwrap()
            }
        );
        let from_nested = ProjectKind::try_from(&root.join("crates/feature/demo/src")).unwrap();
        assert_eq!(from_nested, from_root);
    }

    #[test]
    fn detects_external_vmux_sdk_app_with_tailwind_and_ui_features() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("my_app");
        fs::create_dir_all(root.join("src")).unwrap();
        fs::create_dir_all(root.join("assets")).unwrap();
        fs::write(
            root.join("Cargo.toml"),
            r#"
[package]
name = "my_app"
version = "0.1.0"
edition = "2024"

[dependencies]
vmux_sdk = { version = "0.0.35", features = ["window"] }
"#,
        )
        .unwrap();
        fs::write(
            root.join("assets/tailwind.css"),
            "@import \"tailwindcss\";\n",
        )
        .unwrap();

        let detected = ProjectKind::try_from(&root.join("src")).unwrap();
        let canonical = root.canonicalize().unwrap();
        match detected {
            ProjectKind::ExternalVmuxApp {
                root,
                package,
                bin,
                has_ui,
                tailwind,
            } => {
                assert_eq!(root, canonical);
                assert_eq!(package, "my_app");
                assert_eq!(bin, None);
                assert!(has_ui);
                let plan = tailwind.expect("tailwind detected");
                assert_eq!(plan.target.input, canonical.join("assets/tailwind.css"));
            }
            other => panic!("expected external app, got {other:?}"),
        }
    }

    #[test]
    fn detects_external_service_app_with_explicit_bin_and_no_ui() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("svc");
        fs::create_dir_all(&root).unwrap();
        fs::write(
            root.join("Cargo.toml"),
            r#"
[package]
name = "my_service"
version = "0.1.0"
edition = "2024"

[[bin]]
name = "my_daemon"
path = "src/main.rs"

[dependencies]
vmux_app = { version = "0.0.35", features = ["http-server"] }
"#,
        )
        .unwrap();

        let detected = ProjectKind::try_from(&root).unwrap();
        match detected {
            ProjectKind::ExternalVmuxApp {
                package,
                bin,
                has_ui,
                tailwind,
                ..
            } => {
                assert_eq!(package, "my_service");
                assert_eq!(bin.as_deref(), Some("my_daemon"));
                assert!(!has_ui);
                assert!(tailwind.is_none());
            }
            other => panic!("expected external app, got {other:?}"),
        }
    }

    #[test]
    fn rejects_non_vmux_cargo_project_and_empty_directories() {
        let empty = tempfile::tempdir().unwrap();
        assert!(ProjectKind::try_from(empty.path()).is_err());

        let plain = tempfile::tempdir().unwrap();
        fs::write(
            plain.path().join("Cargo.toml"),
            "[package]\nname = \"plain\"\nversion = \"0.1.0\"\n\n[dependencies]\nserde = \"1\"\n",
        )
        .unwrap();
        let error = ProjectKind::try_from(plain.path()).unwrap_err().to_string();
        assert!(error.contains("vmux.toml"), "{error}");
    }
}
