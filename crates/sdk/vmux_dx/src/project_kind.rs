use std::path::{Path, PathBuf};

use vmux_job::Job;

use crate::Result;
use crate::fs_jobs::ReadSymlinkMetadata;
use crate::project_config::{DxProjectConfig, ProjectConfigLoader};
use crate::tailwind::{TailwindConfig, TailwindPlan};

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

impl ProjectKind {
    pub fn detect(dir: &Path) -> Result<Self> {
        let start = dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf());
        for ancestor in start.ancestors() {
            if ProjectConfigLoader::has_manifest(ancestor) {
                let config = DxProjectConfig::load(ancestor)?;
                if config.project.kind == crate::project_config::ProjectConfigKind::Workspace {
                    return Ok(Self::VmuxMonorepo {
                        root: ancestor.to_path_buf(),
                    });
                }
                return Ok(Self::from_app_config(ancestor, &config));
            }
            if let Some(app) = ParsedManifest::detect(ancestor)? {
                return Ok(app);
            }
        }
        Err(format!(
            "Not inside a Vmux project or workspace (searched from {}); expected vmux.toml or a Cargo.toml depending on vmux_sdk or vmux_app",
            start.display()
        )
        .into())
    }

    pub fn is_monorepo_root(dir: &Path) -> bool {
        ProjectConfigLoader::is_workspace_manifest(dir)
    }

    pub fn is_external_root(dir: &Path) -> bool {
        if Self::is_monorepo_root(dir) {
            return false;
        }
        ProjectConfigLoader::has_manifest(dir)
            || ParsedManifest::detect(dir).ok().flatten().is_some()
    }

    pub fn root(&self) -> &Path {
        match self {
            Self::VmuxMonorepo { root } | Self::ExternalVmuxApp { root, .. } => root,
        }
    }

    pub fn declared_features(&self) -> Vec<String> {
        match self {
            Self::VmuxMonorepo { .. } => Vec::new(),
            Self::ExternalVmuxApp { root, .. } => ManifestMetadata(root).declared_features(),
        }
    }

    pub fn has_packager_config(&self) -> bool {
        let root = self.root();
        ReadSymlinkMetadata(root.join("Packager.toml"))
            .run()
            .is_ok_and(|metadata| metadata.is_file() && !metadata.file_type().is_symlink())
            || ManifestMetadata(root).has_packager_metadata()
    }

    fn from_app_config(root: &Path, config: &DxProjectConfig) -> Self {
        let tailwind = TailwindConfig::detect(root, false);
        let has_ui = tailwind.is_some()
            || !config.assets.tailwind.is_empty()
            || ParsedManifest::load(root)
                .ok()
                .flatten()
                .is_some_and(|m| ParsedManifest::tables_have_ui(&m.dependency_tables()));
        let package = config
            .targets
            .desktop_package(&config.project.name)
            .to_owned();
        let bin = config
            .targets
            .desktop
            .as_ref()
            .and_then(|target| target.bin.clone())
            .filter(|name| name != &package);
        Self::ExternalVmuxApp {
            root: root.to_path_buf(),
            package,
            bin,
            has_ui,
            tailwind,
        }
    }
}

pub struct ProjectManifest;

impl ProjectManifest {
    pub fn detect(dir: &Path) -> Result<ProjectKind> {
        ProjectKind::detect(dir)
    }
}

struct ParsedManifest {
    table: toml::Table,
}

impl ParsedManifest {
    fn load(dir: &Path) -> Result<Option<Self>> {
        let path = dir.join("Cargo.toml");
        if !ReadSymlinkMetadata(path.clone())
            .run()
            .is_ok_and(|metadata| metadata.is_file() && !metadata.file_type().is_symlink())
        {
            return Ok(None);
        }
        let source =
            vmux_path::BoundedFile::read_following_symlinks_to_string(&path, 16 * 1024 * 1024)
                .map_err(|error| format!("Cannot read {}: {error}", path.display()))?;
        let table: toml::Table = toml::from_str(&source)
            .map_err(|error| format!("Invalid {}: {error}", path.display()))?;
        Ok(Some(Self { table }))
    }

    fn detect(dir: &Path) -> Result<Option<ProjectKind>> {
        let Some(manifest) = Self::load(dir)? else {
            return Ok(None);
        };
        let Some(package) = manifest
            .table
            .get("package")
            .and_then(|v| v.get("name"))
            .and_then(toml::Value::as_str)
            .map(str::to_owned)
        else {
            return Ok(None);
        };
        let has_metadata = manifest.has_vmux_metadata();
        let deps = manifest.dependency_tables();
        if !has_metadata
            && !deps
                .iter()
                .any(|t| t.contains_key("vmux_sdk") || t.contains_key("vmux_app"))
        {
            return Ok(None);
        }
        let tailwind = TailwindConfig::detect(dir, false);
        let has_ui = tailwind.is_some() || Self::tables_have_ui(&deps);
        let bin = manifest
            .table
            .get("bin")
            .and_then(toml::Value::as_array)
            .and_then(|bins| bins.first())
            .and_then(|first| first.get("name"))
            .and_then(toml::Value::as_str)
            .map(str::to_owned);
        Ok(Some(ProjectKind::ExternalVmuxApp {
            root: dir.to_path_buf(),
            package,
            bin,
            has_ui,
            tailwind,
        }))
    }

    fn has_vmux_metadata(&self) -> bool {
        self.table
            .get("package")
            .and_then(|v| v.get("metadata"))
            .and_then(|v| v.get("vmux"))
            .is_some()
    }

    fn dependency_tables(&self) -> Vec<&toml::Table> {
        let mut tables = Vec::new();
        for key in ["dependencies", "dev-dependencies"] {
            if let Some(t) = self.table.get(key).and_then(toml::Value::as_table) {
                tables.push(t);
            }
        }
        if let Some(targets) = self.table.get("target").and_then(toml::Value::as_table) {
            for target in targets.values() {
                if let Some(t) = target.get("dependencies").and_then(toml::Value::as_table) {
                    tables.push(t);
                }
            }
        }
        tables
    }

    fn tables_have_ui(tables: &[&toml::Table]) -> bool {
        tables.iter().any(|table| {
            table.contains_key("dioxus")
                || table.contains_key("vmux_ui")
                || ["vmux_sdk", "vmux_app"].into_iter().any(|dep| {
                    table
                        .get(dep)
                        .and_then(|v| v.get("features"))
                        .and_then(toml::Value::as_array)
                        .is_some_and(|fs| {
                            fs.iter()
                                .any(|f| f.as_str().is_some_and(|n| UI_FEATURES.contains(&n)))
                        })
                })
        })
    }
}

struct ManifestMetadata<'a>(&'a Path);

impl ManifestMetadata<'_> {
    fn declared_features(&self) -> Vec<String> {
        let Ok(Some(m)) = ParsedManifest::load(self.0) else {
            return Vec::new();
        };
        m.table
            .get("features")
            .and_then(toml::Value::as_table)
            .map(|f| f.keys().cloned().collect())
            .unwrap_or_default()
    }

    fn has_packager_metadata(&self) -> bool {
        ParsedManifest::load(self.0)
            .ok()
            .flatten()
            .is_some_and(|m| {
                m.table
                    .get("package")
                    .and_then(|v| v.get("metadata"))
                    .and_then(|v| v.get("packager"))
                    .is_some()
            })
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

        let from_root = ProjectManifest::detect(&root).unwrap();
        assert_eq!(
            from_root,
            ProjectKind::VmuxMonorepo {
                root: root.canonicalize().unwrap()
            }
        );
        let from_nested = ProjectManifest::detect(&root.join("crates/feature/demo/src")).unwrap();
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

        let detected = ProjectManifest::detect(&root.join("src")).unwrap();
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

        let detected = ProjectManifest::detect(&root).unwrap();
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
        assert!(ProjectManifest::detect(empty.path()).is_err());

        let plain = tempfile::tempdir().unwrap();
        fs::write(
            plain.path().join("Cargo.toml"),
            "[package]\nname = \"plain\"\nversion = \"0.1.0\"\n\n[dependencies]\nserde = \"1\"\n",
        )
        .unwrap();
        let error = ProjectManifest::detect(plain.path())
            .unwrap_err()
            .to_string();
        assert!(error.contains("vmux.toml"), "{error}");
    }
}
