use std::path::Path;

use bevy_ecs::prelude::*;
use serde::{Deserialize, Serialize};

use crate::Result;

pub use hooks::{BeforeBundleHook, PackagingContext, PackagingHookOutcome, VerifyBundleHook};
pub use loader::ProjectConfigLoader;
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

impl DxProjectConfig {
    pub fn load(root: &Path) -> Result<Self> {
        ProjectConfigLoader::load(root)
    }

    pub fn from_toml(source: &str, origin: &Path) -> Result<Self> {
        let config: Self = toml::from_str(source)
            .map_err(|error| format!("Invalid project manifest {}: {error}", origin.display()))?;
        config.validated(origin)
    }

    pub fn validated(self, origin: &Path) -> Result<Self> {
        if self.project.name.trim().is_empty() {
            return Err(format!(
                "Invalid project manifest {}: missing required field 'project.name'",
                origin.display()
            )
            .into());
        }
        if let Some(desktop) = &self.targets.desktop {
            if desktop.package.trim().is_empty() {
                return Err(format!(
                    "Invalid project manifest {}: 'targets.desktop.package' must not be empty",
                    origin.display()
                )
                .into());
            }
            if desktop.bundle_mode == BundleMode::MacosApp && self.packaging.is_none() {
                return Err(format!(
                    "Invalid project manifest {}: 'targets.desktop.bundle_mode = \"macos-app\"' requires a [packaging] section",
                    origin.display()
                )
                .into());
            }
        }
        if let Some(packaging) = &self.packaging
            && let Some(cef) = &packaging.cef
            && (cef.manifest_path.trim().is_empty() || cef.helper_bin.trim().is_empty())
        {
            return Err(format!(
                "Invalid project manifest {}: [packaging.cef] requires non-empty 'manifest_path' and 'helper_bin'",
                origin.display()
            )
            .into());
        }
        if let Some(frontend) = &self.targets.frontend
            && frontend.dir.trim().is_empty()
        {
            return Err(format!(
                "Invalid project manifest {}: 'targets.frontend.dir' must not be empty",
                origin.display()
            )
            .into());
        }
        Ok(self)
    }
}
