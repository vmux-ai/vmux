use super::Request;
use crate::product::ProductMetadata;
use crate::repository::Checkout;
use crate::signals::SignalDriver;
use bevy_ecs::prelude::*;
use std::ffi::OsStr;
use std::ffi::OsString;
use std::path::Path;
use std::path::PathBuf;

#[derive(Component, Clone)]
#[require(Request, AcquirePhase)]
pub struct Acquire {
    pub inherit: bool,
}

#[derive(Component, Clone)]
#[require(Request, ToolPhase)]
pub struct Tool {
    pub program: OsString,
    pub arguments: Vec<OsString>,
}

#[derive(Component, Default, Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ToolPhase {
    #[default]
    Start,
    Done,
}

#[derive(Component, Default, Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum AcquirePhase {
    #[default]
    Start,
    Wait,
    Done,
}

#[derive(Resource)]
pub(super) struct Inheritance {
    pub(super) owner: Option<u32>,
    pub(super) root: Option<OsString>,
    pub(super) target: Option<OsString>,
}

impl Default for Inheritance {
    fn default() -> Self {
        let owner = match std::env::var("VMUX_TARGET_LOCK_OWNER_PID") {
            Ok(value) => value.parse().ok(),
            Err(_) => None,
        };
        Self {
            owner,
            root: std::env::var_os("VMUX_BUILD_STORAGE_ROOT"),
            target: std::env::var_os("VMUX_TARGET_LOCK_TARGET"),
        }
    }
}

pub(super) struct InheritanceMatch<'a>(pub(super) &'a Inheritance);

impl InheritanceMatch<'_> {
    pub(super) fn matches(self, checkout: &Checkout) -> bool {
        let Some(owner) = self.0.owner else {
            return false;
        };
        owner != std::process::id()
            && self.0.root.as_deref() == Some(checkout.root.as_os_str())
            && self.0.target.as_deref() == Some(checkout.target.as_os_str())
            && SignalDriver::alive(owner)
    }
}

#[derive(Component, Clone)]
#[require(Request, CapacityPhase)]
pub struct Capacity {
    pub minimum: u64,
}

#[derive(Component, Default, Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CapacityPhase {
    #[default]
    Start,
    Inspect,
    Read,
}

#[derive(Component, Clone)]
#[require(Request, IdentityPhase)]
pub struct IdentityRequest {
    pub print: bool,
}

#[derive(Component, Default, Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum IdentityPhase {
    #[default]
    Start,
    Keychain,
    Lookup,
    Provision,
    Export,
    Trust,
    Confirm,
}

#[derive(Component, Clone)]
#[require(Request, ClearPhase)]
pub struct Clear;

#[derive(Component, Default, Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ClearPhase {
    #[default]
    Start,
    Inspect,
    Finish,
}

#[derive(Component, Clone)]
#[require(Request, SignPhase)]
pub struct Sign;

#[derive(Component, Default, Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SignPhase {
    #[default]
    Start,
    Waiting,
}

#[derive(Component, Clone)]
#[require(Request, BundlePhase)]
pub struct Bundle;

#[derive(Component, Default, Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum BundlePhase {
    #[default]
    Start,
    Branch,
    Plan,
    Directories,
    AppPlist,
    Resources,
    ServicePlist,
    Service,
    ServiceWait,
    Desktop,
    Wait,
}

#[derive(Component, Clone)]
#[require(Request, RunPhase)]
pub struct Run {
    pub profile: String,
    pub platform: String,
    pub allow_build: bool,
}

pub(super) struct RunSpec<'a>(pub(super) &'a Run);

impl RunSpec<'_> {
    pub(super) fn missing_message(&self, branch: &str, commit: Option<&str>) -> String {
        let revision = match commit {
            Some(commit) if commit != branch => format!("{branch} ({commit})"),
            _ => branch.to_owned(),
        };
        if self.0.profile == "dev" {
            format!("No completed dev app for branch {revision}; run vmux build {branch} first")
        } else {
            format!(
                "No completed {} app for branch {revision}; run vmux build {branch} -p {} first",
                self.0.profile, self.0.profile
            )
        }
    }

    pub(super) fn matches_bundle_name(&self, product_name: &str, name: &str) -> bool {
        if self.0.profile == "dev" {
            return name == format!("{product_name} Dev.app");
        }
        if self.0.profile == "local" {
            let prefix = format!("{product_name} (");
            let Some(rest) = name.strip_prefix(&prefix) else {
                return false;
            };
            let Some(revision) = rest.strip_suffix(").app") else {
                return false;
            };
            return revision.len() == 7
                && revision
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte));
        }
        name == format!("{product_name}.app")
    }

    pub(super) fn conflicting_running_app(
        &self,
        product_name: &str,
        desktop_bin: &str,
        target: &Path,
        ps_output: &str,
    ) -> Option<(u32, PathBuf)> {
        let marker = format!("/Contents/MacOS/{desktop_bin}");
        for line in ps_output.lines() {
            let trimmed = line.trim_start();
            let Some((pid_text, command)) = trimmed.split_once(char::is_whitespace) else {
                continue;
            };
            let Ok(pid) = pid_text.parse::<u32>() else {
                continue;
            };
            let command = command.trim_start();
            let Some(index) = command.find(&marker) else {
                continue;
            };
            let after = &command[index + marker.len()..];
            if !after.is_empty() && !after.starts_with(char::is_whitespace) {
                continue;
            }
            let running = PathBuf::from(&command[..index]);
            let Some(name) = running.file_name().and_then(|name| name.to_str()) else {
                continue;
            };
            if !self.matches_bundle_name(product_name, name) {
                continue;
            }
            if running != target {
                return Some((pid, running));
            }
        }
        None
    }
}

#[derive(Component, Default, Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RunPhase {
    #[default]
    Start,
    Inspect,
    ReadStamp,
    Inputs,
    Select,
    Missing,
    MissingBranch,
    MissingReport,
    Verify,
    Execute,
    Done,
}

#[derive(Component, Clone)]
#[require(Request, StopPhase)]
pub struct Stop;

#[derive(Component, Default, Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum StopPhase {
    #[default]
    Start,
    Execute,
    Done,
}

#[derive(Component, Clone)]
#[require(Request, CompilePhase)]
pub struct Compile {
    pub package: String,
    pub binary: String,
    pub manifest: PathBuf,
}

#[derive(Component, Default, Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CompilePhase {
    #[default]
    Start,
    Done,
}

#[derive(Component, Clone)]
#[require(Request, SnapshotPhase)]
pub struct Snapshot {
    pub binary: String,
}

#[derive(Component, Default, Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SnapshotPhase {
    #[default]
    Start,
    Inspect,
    Copy,
    Check,
}

#[derive(Component, Clone)]
#[require(Request, InvokePhase)]
pub struct Invoke {
    pub arguments: Vec<OsString>,
}

#[derive(Component, Default, Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum InvokePhase {
    #[default]
    Start,
    Done,
}

#[derive(Component, Clone)]
#[require(Request, SignaturePhase)]
pub struct Signature {
    pub path: PathBuf,
    pub binary: PathBuf,
    pub stamp: PathBuf,
    pub identifier: Option<String>,
    pub suffix: String,
}

pub(super) struct DevSignatureTargets<'a>(pub(super) &'a Checkout);

impl DevSignatureTargets<'_> {
    pub(super) fn resolve(
        self,
        environment: &crate::environment::Environment,
    ) -> crate::Result<Vec<(PathBuf, String, Option<PathBuf>)>> {
        let product = environment.product(&self.0.root)?;
        let config = crate::project_config::DxProjectConfig::load(&self.0.root)?;
        let mut items = Vec::new();
        if let Some(cef) = crate::project_config::DxProjectConfigOps(&config).cef() {
            let framework = match environment.get("CEF_FRAMEWORK_DIR") {
                Some(path) => PathBuf::from(path),
                None => match environment.get("HOME") {
                    Some(path) => PathBuf::from(path)
                        .join(".local/share/Chromium Embedded Framework.framework"),
                    None => return Err("Missing HOME".into()),
                },
            };
            let slug = cef.helper_bin.replace('_', "-");
            items.push((
                framework.join("Libraries").join(&cef.helper_bin),
                format!("{}.dev.helper.{slug}", product.value("VMUX_HOST_BUNDLE_ID")),
                None,
            ));
        }
        items.push((
            crate::repository::CheckoutOps(self.0)
                .directory("debug")
                .join(crate::project_config::DxProjectConfigOps(&config).desktop_bin()),
            format!("{}.dev", product.value("VMUX_HOST_BUNDLE_ID")),
            None,
        ));
        if let Some(desktop) = config.targets.desktop.as_ref() {
            for helper in &desktop.helpers {
                if let Some(suffix) = &helper.bundle_id_suffix {
                    items.push((
                        crate::repository::CheckoutOps(self.0)
                            .directory("debug")
                            .join(&helper.bin),
                        format!("{}.dev.{suffix}", product.value("VMUX_HOST_NAMESPACE")),
                        helper
                            .entitlements
                            .as_deref()
                            .map(|path| self.0.root.join(path)),
                    ));
                }
            }
        }
        Ok(items)
    }
}

pub(super) struct SignatureSpec<'a>(pub(super) &'a Signature);

impl SignatureSpec<'_> {
    pub(super) fn entitlements(self, checkout: &Checkout, product: &ProductMetadata) -> PathBuf {
        if let Ok(config) = crate::project_config::DxProjectConfig::load(&checkout.root)
            && let Some(desktop) = config.targets.desktop.as_ref()
            && let Some(file_name) = self.0.path.file_name().and_then(OsStr::to_str)
            && let Some(helper) = desktop.helpers.iter().find(|h| h.bin == file_name)
            && let Some(entitlements) = helper.entitlements.as_deref()
        {
            return checkout.root.join(entitlements);
        }
        product.value("VMUX_HOST_DEV_ENTITLEMENTS").into()
    }
}

#[derive(Component, Default, Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SignaturePhase {
    #[default]
    Start,
    Inputs,
    InspectCache,
    Save,
    Cache,
    Prepare,
    Copy,
    InspectFormat,
    Sign,
    Format,
    Refresh,
    Record,
    Done,
    Rpaths,
    Libraries,
    Bindings,
}
