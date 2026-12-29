use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::platform::Host;

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum ProjectConfigKind {
    Workspace,
    #[default]
    App,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct ProjectInfo {
    pub name: String,
    pub kind: ProjectConfigKind,
    pub display_name: Option<String>,
    pub namespace: Option<String>,
    pub repository: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct TargetsConfig {
    pub desktop: Option<DesktopTargetConfig>,
    pub mobile: Option<MobileTargetConfig>,
    pub web: Option<WebTargetConfig>,
    pub frontend: Option<FrontendTargetConfig>,
    pub tui: Option<TuiTargetConfig>,
    pub service: Option<ServiceTargetConfig>,
    pub cli: Option<CliTargetConfig>,
}

impl TargetsConfig {
    pub fn uses_macos_app_bundle(&self) -> bool {
        self.desktop
            .as_ref()
            .is_some_and(|desktop| Host::IS_MACOS && desktop.bundle_mode == BundleMode::MacosApp)
    }

    #[cfg(test)]
    pub(crate) fn uses_macos_app_bundle_for_host(&self, is_macos: bool) -> bool {
        self.desktop
            .as_ref()
            .is_some_and(|desktop| is_macos && desktop.bundle_mode == BundleMode::MacosApp)
    }

    pub fn desktop_package<'a>(&'a self, fallback: &'a str) -> &'a str {
        self.desktop
            .as_ref()
            .map(|target| target.package.as_str())
            .filter(|name| !name.is_empty())
            .unwrap_or(fallback)
    }

    pub fn desktop_bin<'a>(&'a self, fallback: &'a str) -> &'a str {
        self.desktop
            .as_ref()
            .and_then(|target| target.bin.as_deref())
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| self.desktop_package(fallback))
    }
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum BundleMode {
    #[default]
    Binary,
    MacosApp,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct DesktopTargetConfig {
    pub package: String,
    pub bin: Option<String>,
    pub manifest_path: Option<String>,
    pub bundle_mode: BundleMode,
    pub dev_features: Option<String>,
    pub release_feature: Option<String>,
    pub no_default_features_in_dev: bool,
    pub macos_headerpad: bool,
    pub helpers: Vec<HelperBinaryConfig>,
    pub service_daemon: Option<ServiceDaemonConfig>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct HelperBinaryConfig {
    pub package: String,
    pub bin: String,
    pub release_args: Vec<String>,
    pub entitlements: Option<String>,
    pub bundle_id_key: Option<String>,
    pub bundle_id_suffix: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct ServiceDaemonConfig {
    pub package: String,
    pub bin: String,
    pub features: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct MobileTargetConfig {
    pub package: String,
    pub bin: Option<String>,
    pub bundle_name: Option<String>,
    pub dir: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct WebTargetConfig {
    pub package: Option<String>,
    pub dir: Option<String>,
    pub serve_package: Option<String>,
    pub serve_example: Option<String>,
    pub serve_features: Vec<String>,
    pub default_serve_website: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct FrontendTargetConfig {
    pub dir: String,
    pub dev: Option<String>,
    pub build: Option<String>,
    pub dist: Option<String>,
    pub url: Option<String>,
    pub codegen_out: Option<String>,
    pub codegen_src: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct TuiTargetConfig {
    pub package: Option<String>,
    pub bin: Option<String>,
    pub args: Vec<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct ServiceTargetConfig {
    pub package: Option<String>,
    pub bin: Option<String>,
    pub features: Vec<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct CliTargetConfig {
    pub package: String,
    pub bin: String,
    pub manifest_path: Option<String>,
    pub standalone_features: Option<String>,
    pub bootstrap_features: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct PackagingConfig {
    pub info_plist: Option<String>,
    pub crash_reporter_cfg: Option<String>,
    pub app_icon_name: Option<String>,
    pub tray_icon_name: Option<String>,
    pub web_bundle_dir: Option<String>,
    pub web_bundle_required: Vec<String>,
    pub update_manifest: Option<String>,
    pub homebrew_cask: Option<String>,
    pub cef: Option<CefConfig>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct CefConfig {
    pub manifest_path: String,
    pub helper_package: String,
    pub helper_bin: String,
    pub helper_dev_features: Option<String>,
    pub helper_release_profile: Option<String>,
    pub bundle_tool: String,
    pub bundle_tool_env: String,
    pub bundle_tool_version_key: String,
    pub fingerprint_patches: Vec<String>,
    pub required_helpers: Vec<String>,
    pub forbidden_entries: Vec<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct AssetsConfig {
    pub tailwind: Vec<TailwindAssetConfig>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct TailwindAssetConfig {
    pub platform: Option<String>,
    pub dir: Option<String>,
    pub input: Option<String>,
    pub output: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct LintConfig {
    pub dylint_path: Option<String>,
    pub test_exclude: Vec<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct WorkspaceConfig {
    pub dx_package: Option<String>,
    pub dx_dir: Option<String>,
    pub cli_package: Option<String>,
    pub cli_dir: Option<String>,
    pub client_markers: Vec<String>,
    pub bootstrap_crates: Vec<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct ConformanceConfig {
    pub desktop_bin: String,
    pub build_packages: Vec<String>,
    pub build_features: String,
    pub harness_package: String,
    pub harness_features: String,
    pub harness_bin: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct CiConfig {
    pub desktop_package: Option<String>,
    pub headless_package: Option<String>,
    pub render_free_package: Option<String>,
    pub records_package: Option<String>,
    pub native_package: Option<String>,
    pub framework_dirs: Vec<String>,
    pub sdk_core_packages: Vec<String>,
    pub consumer_graphs: BTreeMap<String, ConsumerGraphRule>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct ConsumerGraphRule {
    pub required: Vec<String>,
    pub forbidden: Vec<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct PublishConfig {
    pub crates: Vec<PublishCrateConfig>,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum PublishTier {
    #[default]
    Sdk,
    Product,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct PublishCrateConfig {
    pub name: String,
    pub dir: String,
    pub tier: PublishTier,
    pub in_sdk_closure: bool,
}
