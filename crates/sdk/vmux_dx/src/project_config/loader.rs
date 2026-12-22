use std::path::{Path, PathBuf};

use vmux_job::Job;

use crate::Result;

use super::{
    AssetsConfig, BundleMode, DesktopTargetConfig, DxProjectConfig, ProjectConfigKind, ProjectInfo,
    TailwindAssetConfig, TargetsConfig,
};
use crate::fs_jobs::ReadSymlinkMetadata;

pub struct ProjectConfigLoader<'a> {
    root: &'a Path,
}

impl<'a> ProjectConfigLoader<'a> {
    pub fn new(root: &'a Path) -> Self {
        Self { root }
    }

    pub fn load(root: &'a Path) -> Result<DxProjectConfig> {
        Self::new(root).load_manifest()
    }

    pub fn has_manifest(dir: &Path) -> bool {
        ReadSymlinkMetadata(dir.join("vmux.toml"))
            .run()
            .is_ok_and(|metadata| metadata.is_file() && !metadata.file_type().is_symlink())
    }

    pub fn is_workspace_manifest(dir: &Path) -> bool {
        let path = dir.join("vmux.toml");
        if !ReadSymlinkMetadata(path.clone())
            .run()
            .is_ok_and(|metadata| metadata.is_file() && !metadata.file_type().is_symlink())
        {
            return false;
        }
        vmux_path::BoundedFile::read_following_symlinks_to_string(&path, 16 * 1024 * 1024)
            .ok()
            .and_then(|source| DxProjectConfig::from_toml(&source, &path).ok())
            .is_some_and(|config| crate::project_config::DxProjectConfigOps(&config).is_workspace())
    }

    pub fn find_root(dir: &Path) -> Option<PathBuf> {
        let start = dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf());
        for ancestor in start.ancestors() {
            if Self::has_manifest(ancestor) {
                return Some(ancestor.to_path_buf());
            }
        }
        None
    }

    fn load_manifest(&self) -> Result<DxProjectConfig> {
        let vmux_toml = self.root.join("vmux.toml");
        if ReadSymlinkMetadata(vmux_toml.clone())
            .run()
            .is_ok_and(|metadata| metadata.is_file() && !metadata.file_type().is_symlink())
        {
            let source = vmux_path::BoundedFile::read_following_symlinks_to_string(
                &vmux_toml,
                16 * 1024 * 1024,
            )
            .map_err(|error| format!("Cannot read {}: {error}", vmux_toml.display()))?;
            return DxProjectConfig::from_toml(&source, &vmux_toml);
        }
        CargoFallback(self.root).load()
    }
}

struct CargoFallback<'a>(&'a Path);

impl CargoFallback<'_> {
    fn load(&self) -> Result<DxProjectConfig> {
        let cargo_toml = self.0.join("Cargo.toml");
        if !ReadSymlinkMetadata(cargo_toml.clone())
            .run()
            .is_ok_and(|metadata| metadata.is_file() && !metadata.file_type().is_symlink())
        {
            return Err(format!(
                "Missing vmux.toml or Cargo.toml in {}; create a vmux.toml manifest or run inside a Vmux Framework project",
                self.0.display()
            )
            .into());
        }
        let source = vmux_path::BoundedFile::read_following_symlinks_to_string(
            &cargo_toml,
            16 * 1024 * 1024,
        )
        .map_err(|error| format!("Cannot read {}: {error}", cargo_toml.display()))?;
        let table: toml::Table = toml::from_str(&source)
            .map_err(|error| format!("Invalid {}: {error}", cargo_toml.display()))?;
        if let Some(meta) = table
            .get("package")
            .and_then(|pkg| pkg.get("metadata"))
            .and_then(|meta| meta.get("vmux"))
        {
            return self.load_metadata(&cargo_toml, &table, meta);
        }
        CargoSynthesizer(self.0).build(&cargo_toml, &table)
    }

    fn load_metadata(
        &self,
        cargo_toml: &Path,
        table: &toml::Table,
        meta: &toml::Value,
    ) -> Result<DxProjectConfig> {
        let serialized = toml::to_string(meta).map_err(|error| {
            format!(
                "Invalid [package.metadata.vmux] in {}: {error}",
                cargo_toml.display()
            )
        })?;
        let mut config: DxProjectConfig = toml::from_str(&serialized).map_err(|error| {
            format!(
                "Invalid [package.metadata.vmux] in {}: {error}",
                cargo_toml.display()
            )
        })?;
        if config.project.name.trim().is_empty()
            && let Some(name) = CargoSynthesizer::package_name(table)
        {
            config.project.name = name;
        }
        crate::project_config::DxProjectConfigOps(&config).validate(cargo_toml)?;
        Ok(config)
    }
}

struct CargoSynthesizer<'a>(&'a Path);

impl CargoSynthesizer<'_> {
    fn build(&self, cargo_toml: &Path, table: &toml::Table) -> Result<DxProjectConfig> {
        let Some(package) = Self::package_name(table) else {
            return Err(format!(
                "Missing vmux.toml in {} and {} has no [package].name; add a vmux.toml manifest",
                self.0.display(),
                cargo_toml.display()
            )
            .into());
        };
        let bin = table
            .get("bin")
            .and_then(toml::Value::as_array)
            .and_then(|bins| bins.first())
            .and_then(|first| first.get("name"))
            .and_then(toml::Value::as_str)
            .map(str::to_owned);
        let tailwind = self.detect_tailwind();
        Ok(DxProjectConfig {
            project: ProjectInfo {
                name: package.clone(),
                kind: ProjectConfigKind::App,
                display_name: Some(package.clone()),
                ..ProjectInfo::default()
            },
            targets: TargetsConfig {
                desktop: Some(DesktopTargetConfig {
                    package,
                    bin,
                    bundle_mode: BundleMode::Binary,
                    ..DesktopTargetConfig::default()
                }),
                ..TargetsConfig::default()
            },
            assets: AssetsConfig { tailwind },
            ..DxProjectConfig::default()
        })
    }

    #[cfg(feature = "development")]
    fn detect_tailwind(&self) -> Vec<TailwindAssetConfig> {
        crate::tailwind::TailwindTarget::detect(self.0)
            .map(|target| {
                vec![TailwindAssetConfig {
                    platform: None,
                    dir: Some(".".into()),
                    input: target
                        .input
                        .strip_prefix(self.0)
                        .ok()
                        .map(|p| p.to_string_lossy().into_owned()),
                    output: target
                        .output
                        .strip_prefix(self.0)
                        .ok()
                        .map(|p| p.to_string_lossy().into_owned()),
                }]
            })
            .unwrap_or_default()
    }

    #[cfg(not(feature = "development"))]
    fn detect_tailwind(&self) -> Vec<TailwindAssetConfig> {
        Vec::new()
    }

    fn package_name(table: &toml::Table) -> Option<String> {
        table
            .get("package")
            .and_then(|pkg| pkg.get("name"))
            .and_then(toml::Value::as_str)
            .map(str::to_owned)
    }
}
