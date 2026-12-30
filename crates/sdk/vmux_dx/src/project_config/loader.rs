use std::error::Error;
use std::path::Path;

use crate::Result;

use super::{
    AssetsConfig, BundleMode, DesktopTargetConfig, DxProjectConfig, ProjectConfigKind, ProjectInfo,
    TailwindAssetConfig, TargetsConfig, ValidatedProjectConfig,
};
use crate::fs_jobs::ReadSymlinkMetadata;

pub struct ProjectConfigLoader<'a> {
    root: &'a Path,
}

impl<'a> From<&'a Path> for ProjectConfigLoader<'a> {
    fn from(root: &'a Path) -> Self {
        Self { root }
    }
}

impl TryFrom<ProjectConfigLoader<'_>> for DxProjectConfig {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(loader: ProjectConfigLoader<'_>) -> Result<Self> {
        let vmux_toml = loader.root.join("vmux.toml");
        if ReadSymlinkMetadata::try_from(vmux_toml.clone())
            .is_ok_and(|metadata| metadata.0.is_file() && !metadata.0.file_type().is_symlink())
        {
            let source = vmux_path::BoundedFile::read_following_symlinks_to_string(
                &vmux_toml,
                16 * 1024 * 1024,
            )
            .map_err(|error| format!("Cannot read {}: {error}", vmux_toml.display()))?;
            return DxProjectConfig::try_from((source.as_str(), vmux_toml.as_path()));
        }
        Self::try_from(CargoFallback(loader.root))
    }
}

pub struct HasProjectManifest(pub bool);

impl From<&Path> for HasProjectManifest {
    fn from(dir: &Path) -> Self {
        Self(
            ReadSymlinkMetadata::try_from(dir.join("vmux.toml"))
                .is_ok_and(|metadata| metadata.0.is_file() && !metadata.0.file_type().is_symlink()),
        )
    }
}

pub struct IsWorkspaceManifest(pub bool);

impl From<&Path> for IsWorkspaceManifest {
    fn from(dir: &Path) -> Self {
        let path = dir.join("vmux.toml");
        if !ReadSymlinkMetadata::try_from(path.clone())
            .is_ok_and(|metadata| metadata.0.is_file() && !metadata.0.file_type().is_symlink())
        {
            return Self(false);
        }
        Self(
            vmux_path::BoundedFile::read_following_symlinks_to_string(&path, 16 * 1024 * 1024)
                .ok()
                .and_then(|source| DxProjectConfig::try_from((&source, &path)).ok())
                .is_some_and(|config| config.project.kind == ProjectConfigKind::Workspace),
        )
    }
}

struct CargoFallback<'a>(&'a Path);

impl TryFrom<CargoFallback<'_>> for DxProjectConfig {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(fallback: CargoFallback<'_>) -> Result<Self> {
        let cargo_toml = fallback.0.join("Cargo.toml");
        if !ReadSymlinkMetadata::try_from(cargo_toml.clone())
            .is_ok_and(|metadata| metadata.0.is_file() && !metadata.0.file_type().is_symlink())
        {
            return Err(format!(
                "Missing vmux.toml or Cargo.toml in {}; create a vmux.toml manifest or run inside a Vmux Framework project",
                fallback.0.display()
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
                && let Some(name) = table
                    .get("package")
                    .and_then(|pkg| pkg.get("name"))
                    .and_then(toml::Value::as_str)
            {
                config.project.name = name.to_owned();
            }
            return Ok(ValidatedProjectConfig::try_from((config, cargo_toml.as_path()))?.0);
        }
        Self::try_from((CargoSynthesizer(fallback.0), cargo_toml.as_path(), &table))
    }
}

struct CargoSynthesizer<'a>(&'a Path);

impl TryFrom<(CargoSynthesizer<'_>, &Path, &toml::Table)> for DxProjectConfig {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(
        (synthesizer, cargo_toml, table): (CargoSynthesizer<'_>, &Path, &toml::Table),
    ) -> Result<Self> {
        let Some(package) = table
            .get("package")
            .and_then(|pkg| pkg.get("name"))
            .and_then(toml::Value::as_str)
            .map(str::to_owned)
        else {
            return Err(format!(
                "Missing vmux.toml in {} and {} has no [package].name; add a vmux.toml manifest",
                synthesizer.0.display(),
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
        #[cfg(feature = "development")]
        let tailwind = crate::tailwind::DetectedTailwindTarget::from(synthesizer.0)
            .0
            .map(|target| {
                vec![TailwindAssetConfig {
                    platform: None,
                    dir: Some(".".into()),
                    input: target
                        .input
                        .strip_prefix(synthesizer.0)
                        .ok()
                        .map(|p| p.to_string_lossy().into_owned()),
                    output: target
                        .output
                        .strip_prefix(synthesizer.0)
                        .ok()
                        .map(|p| p.to_string_lossy().into_owned()),
                }]
            })
            .unwrap_or_default();
        #[cfg(not(feature = "development"))]
        let tailwind: Vec<TailwindAssetConfig> = Vec::new();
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
}
