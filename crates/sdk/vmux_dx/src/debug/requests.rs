use super::Request;
use crate::product::ProductMetadata;
use crate::repository::Checkout;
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

impl From<&crate::environment::Environment> for Inheritance {
    fn from(environment: &crate::environment::Environment) -> Self {
        let owner = environment
            .get("VMUX_TARGET_LOCK_OWNER_PID")
            .and_then(OsStr::to_str)
            .and_then(|value| value.parse().ok());
        Self {
            owner,
            root: environment
                .get("VMUX_BUILD_STORAGE_ROOT")
                .map(OsStr::to_os_string),
            target: environment
                .get("VMUX_TARGET_LOCK_TARGET")
                .map(OsStr::to_os_string),
        }
    }
}

impl Default for Inheritance {
    fn default() -> Self {
        Self::from(&crate::environment::Environment::current())
    }
}

pub(super) struct InheritedLockMatch(pub(super) bool);

impl From<(&Inheritance, &Checkout)> for InheritedLockMatch {
    fn from((inheritance, checkout): (&Inheritance, &Checkout)) -> Self {
        let Some(owner) = inheritance.owner else {
            return Self(false);
        };
        Self(
            owner != std::process::id()
                && inheritance.root.as_deref() == Some(checkout.root.as_os_str())
                && inheritance.target.as_deref() == Some(checkout.target.as_os_str())
                && crate::platform::SignalAlive::from(owner).0,
        )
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

pub(super) struct MissingRunMessage(pub(super) String);

impl From<(&Run, &str, Option<&str>)> for MissingRunMessage {
    fn from((run, branch, commit): (&Run, &str, Option<&str>)) -> Self {
        let revision = match commit {
            Some(commit) if commit != branch => format!("{branch} ({commit})"),
            _ => branch.to_owned(),
        };
        let message = if run.profile == "dev" {
            format!("No completed dev app for branch {revision}; run vmux build {branch} first")
        } else {
            format!(
                "No completed {} app for branch {revision}; run vmux build {branch} -p {} first",
                run.profile, run.profile
            )
        };
        Self(message)
    }
}

struct BundleNameMatch(bool);

impl From<(&str, &str, &str)> for BundleNameMatch {
    fn from((profile, product_name, name): (&str, &str, &str)) -> Self {
        if profile == "dev" {
            return Self(name == format!("{product_name} Dev.app"));
        }
        if profile == "local" {
            let prefix = format!("{product_name} (");
            let Some(rest) = name.strip_prefix(&prefix) else {
                return Self(false);
            };
            let Some(revision) = rest.strip_suffix(").app") else {
                return Self(false);
            };
            return Self(
                revision.len() == 7
                    && revision
                        .bytes()
                        .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)),
            );
        }
        Self(name == format!("{product_name}.app"))
    }
}

pub(super) struct ConflictingRunningApp(pub(super) Option<(u32, PathBuf)>);

impl From<(&Run, &str, &str, &Path, &str)> for ConflictingRunningApp {
    fn from(
        (run, product_name, desktop_bin, target, ps_output): (&Run, &str, &str, &Path, &str),
    ) -> Self {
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
            let Some((before, after)) = command.split_once(&marker) else {
                continue;
            };
            if !after.is_empty() && !after.starts_with(char::is_whitespace) {
                continue;
            }
            let running = PathBuf::from(before);
            let Some(name) = running.file_name().and_then(|name| name.to_str()) else {
                continue;
            };
            if !BundleNameMatch::from((run.profile.as_str(), product_name, name)).0 {
                continue;
            }
            if running != target {
                return Self(Some((pid, running)));
            }
        }
        Self(None)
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

pub(super) struct DevSignatureTargets(pub(super) Vec<(PathBuf, String, Option<PathBuf>)>);

impl TryFrom<(&Checkout, &crate::environment::Environment)> for DevSignatureTargets {
    type Error = Box<dyn std::error::Error + Send + Sync>;

    fn try_from(
        (checkout, environment): (&Checkout, &crate::environment::Environment),
    ) -> crate::Result<Self> {
        let product = environment.product(&checkout.root)?;
        let config = crate::project_config::DxProjectConfig::load(&checkout.root)?;
        let mut items = Vec::new();
        if let Some(cef) = config.packaging.as_ref().and_then(|pkg| pkg.cef.as_ref()) {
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
            crate::repository::CheckoutDirectory::from((checkout, "debug"))
                .0
                .join(config.targets.desktop_bin(&config.project.name)),
            format!("{}.dev", product.value("VMUX_HOST_BUNDLE_ID")),
            None,
        ));
        if let Some(desktop) = config.targets.desktop.as_ref() {
            for helper in &desktop.helpers {
                if let Some(suffix) = &helper.bundle_id_suffix {
                    items.push((
                        crate::repository::CheckoutDirectory::from((checkout, "debug"))
                            .0
                            .join(&helper.bin),
                        format!("{}.dev.{suffix}", product.value("VMUX_HOST_NAMESPACE")),
                        helper
                            .entitlements
                            .as_deref()
                            .map(|path| checkout.root.join(path)),
                    ));
                }
            }
        }
        Ok(Self(items))
    }
}

pub(super) struct SignatureEntitlements(pub(super) PathBuf);

impl From<(&Signature, &Checkout, &ProductMetadata)> for SignatureEntitlements {
    fn from((signature, checkout, product): (&Signature, &Checkout, &ProductMetadata)) -> Self {
        if let Ok(config) = crate::project_config::DxProjectConfig::load(&checkout.root)
            && let Some(desktop) = config.targets.desktop.as_ref()
            && let Some(file_name) = signature.path.file_name().and_then(OsStr::to_str)
            && let Some(helper) = desktop.helpers.iter().find(|h| h.bin == file_name)
            && let Some(entitlements) = helper.entitlements.as_deref()
        {
            return Self(checkout.root.join(entitlements));
        }
        Self(product.value("VMUX_HOST_DEV_ENTITLEMENTS").into())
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
