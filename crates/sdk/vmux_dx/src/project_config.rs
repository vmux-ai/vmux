use std::error::Error;
use std::path::{Path, PathBuf};

use bevy_ecs::prelude::*;
use serde::{Deserialize, Serialize};

use crate::Result;

pub use hooks::{BeforeBundleHook, PackagingContext, PackagingHookOutcome, VerifyBundleHook};
pub use loader::{HasProjectManifest, IsWorkspaceManifest, ProjectConfigLoader};
pub use schema::{
    AssetsConfig, BundleMode, CefConfig, CiConfig, CliTargetConfig, ConformanceConfig,
    ConsumerGraphRule, DesktopTargetConfig, FrontendTargetConfig, HelperBinaryConfig, LintConfig,
    MobileTargetConfig, PackagingConfig, ProjectConfigKind, ProjectInfo, PublishConfig,
    PublishCrateConfig, PublishTier, ServiceDaemonConfig, ServiceTargetConfig, TailwindAssetConfig,
    TargetsConfig, TuiTargetConfig, WebTargetConfig, WorkspaceConfig,
};

mod hooks;
mod loader;
mod schema;
#[cfg(test)]
mod tests;

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct DxConfiguredProject(pub DxProjectConfig);

#[derive(Component, Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct DxProjectConfig {
    pub project: ProjectInfo,
    #[serde(default)]
    pub targets: TargetsConfig,
    #[serde(default)]
    pub packaging: Option<PackagingConfig>,
    #[serde(default)]
    pub assets: AssetsConfig,
    #[serde(default)]
    pub lint: LintConfig,
    #[serde(default)]
    pub workspace: WorkspaceConfig,
    #[serde(default)]
    pub conformance: Option<ConformanceConfig>,
    #[serde(default)]
    pub ci: CiConfig,
    #[serde(default)]
    pub publish: PublishConfig,
}

impl TryFrom<&Path> for DxProjectConfig {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(root: &Path) -> Result<Self> {
        Self::try_from(ProjectConfigLoader::from(root))
    }
}

impl TryFrom<&PathBuf> for DxProjectConfig {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(root: &PathBuf) -> Result<Self> {
        Self::try_from(root.as_path())
    }
}

impl<S: AsRef<str>, P: AsRef<Path>> TryFrom<(S, P)> for DxProjectConfig {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((source, origin): (S, P)) -> Result<Self> {
        let origin = origin.as_ref();
        let config: Self = toml::from_str(source.as_ref())
            .map_err(|error| format!("Invalid project manifest {}: {error}", origin.display()))?;
        Ok(ValidatedProjectConfig::try_from((config, origin))?.0)
    }
}

impl<'a> From<&'a DxProjectConfig> for (&'a str, &'a str) {
    fn from(config: &'a DxProjectConfig) -> Self {
        let package = config
            .targets
            .desktop
            .as_ref()
            .map(|target| target.package.as_str())
            .filter(|name| !name.is_empty())
            .unwrap_or(config.project.name.as_str());
        let bin = config
            .targets
            .desktop
            .as_ref()
            .and_then(|target| target.bin.as_deref())
            .filter(|name| !name.is_empty())
            .unwrap_or(package);
        (package, bin)
    }
}

pub(super) struct ValidatedProjectConfig(pub(super) DxProjectConfig);

impl TryFrom<(DxProjectConfig, &Path)> for ValidatedProjectConfig {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((config, origin): (DxProjectConfig, &Path)) -> Result<Self> {
        if config.project.name.trim().is_empty() {
            return Err(format!(
                "Invalid project manifest {}: missing required field 'project.name'",
                origin.display()
            )
            .into());
        }
        if let Some(desktop) = &config.targets.desktop {
            if desktop.package.trim().is_empty() {
                return Err(format!(
                    "Invalid project manifest {}: 'targets.desktop.package' must not be empty",
                    origin.display()
                )
                .into());
            }
            if desktop.bundle_mode == BundleMode::MacosApp && config.packaging.is_none() {
                return Err(format!(
                    "Invalid project manifest {}: 'targets.desktop.bundle_mode = \"macos-app\"' requires a [packaging] section",
                    origin.display()
                )
                .into());
            }
        }
        if let Some(packaging) = &config.packaging
            && let Some(cef) = &packaging.cef
            && (cef.manifest_path.trim().is_empty() || cef.helper_bin.trim().is_empty())
        {
            return Err(format!(
                "Invalid project manifest {}: [packaging.cef] requires non-empty 'manifest_path' and 'helper_bin'",
                origin.display()
            )
            .into());
        }
        if let Some(frontend) = &config.targets.frontend
            && frontend.dir.trim().is_empty()
        {
            return Err(format!(
                "Invalid project manifest {}: 'targets.frontend.dir' must not be empty",
                origin.display()
            )
            .into());
        }
        Ok(Self(config))
    }
}
