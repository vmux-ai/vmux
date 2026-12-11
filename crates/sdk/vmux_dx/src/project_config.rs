use std::path::Path;

use bevy_ecs::prelude::*;
use serde::{Deserialize, Serialize};

use crate::Result;

pub use hooks::{
    BeforeBundleHook, PackagingContext, PackagingHookOutcome, PackagingHookOutcomeMut,
    PackagingHookOutcomeOps, VerifyBundleHook,
};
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

#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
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
        DxProjectConfigOps(&config).validate(origin)?;
        Ok(config)
    }
}

pub struct DxProjectConfigOps<'a>(pub &'a DxProjectConfig);

impl<'a> DxProjectConfigOps<'a> {
    pub fn validate(&self, origin: &Path) -> Result<()> {
        if self.0.project.name.trim().is_empty() {
            return Err(format!(
                "Invalid project manifest {}: missing required field 'project.name'",
                origin.display()
            )
            .into());
        }
        if let Some(desktop) = &self.0.targets.desktop {
            if desktop.package.trim().is_empty() {
                return Err(format!(
                    "Invalid project manifest {}: 'targets.desktop.package' must not be empty",
                    origin.display()
                )
                .into());
            }
            if desktop.bundle_mode == BundleMode::MacosApp && self.0.packaging.is_none() {
                return Err(format!(
                    "Invalid project manifest {}: 'targets.desktop.bundle_mode = \"macos-app\"' requires a [packaging] section",
                    origin.display()
                )
                .into());
            }
        }
        if let Some(packaging) = &self.0.packaging
            && let Some(cef) = &packaging.cef
            && (cef.manifest_path.trim().is_empty() || cef.helper_bin.trim().is_empty())
        {
            return Err(format!(
                "Invalid project manifest {}: [packaging.cef] requires non-empty 'manifest_path' and 'helper_bin'",
                origin.display()
            )
            .into());
        }
        if let Some(frontend) = &self.0.targets.frontend
            && frontend.dir.trim().is_empty()
        {
            return Err(format!(
                "Invalid project manifest {}: 'targets.frontend.dir' must not be empty",
                origin.display()
            )
            .into());
        }
        Ok(())
    }

    pub fn is_workspace(&self) -> bool {
        self.0.project.kind == ProjectConfigKind::Workspace
    }

    pub fn uses_macos_app_bundle(&self) -> bool {
        self.uses_macos_app_bundle_for_host(cfg!(target_os = "macos"))
    }

    pub(crate) fn uses_macos_app_bundle_for_host(&self, is_macos: bool) -> bool {
        is_macos
            && self
                .0
                .targets
                .desktop
                .as_ref()
                .is_some_and(|desktop| desktop.bundle_mode == BundleMode::MacosApp)
    }

    pub fn cef(&self) -> Option<&'a CefConfig> {
        self.0.packaging.as_ref().and_then(|pkg| pkg.cef.as_ref())
    }

    pub fn desktop_package(&self) -> &'a str {
        self.0
            .targets
            .desktop
            .as_ref()
            .map(|target| target.package.as_str())
            .filter(|name| !name.is_empty())
            .unwrap_or(self.0.project.name.as_str())
    }

    pub fn desktop_bin(&self) -> &'a str {
        self.0
            .targets
            .desktop
            .as_ref()
            .and_then(|target| target.bin.as_deref())
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| self.desktop_package())
    }
}
