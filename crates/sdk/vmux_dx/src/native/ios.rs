use std::env;
use std::ffi::OsStr;
use std::path::PathBuf;

use resources::{IosResources, IosVerifier};
use signing::{IosPackager, IosSigning};

use super::release::WorkspaceRelease;
use super::{Native, NativeCargo};
use crate::Result;
use crate::execution::Execution;
use crate::project_config::DxProjectConfig;
use crate::temporary::Temporary;

pub(crate) mod resources;
mod signing;

pub(super) struct IosTarget(pub(super) Native);

impl IosTarget {
    pub(super) fn mobile_target(&self) -> (String, String, String) {
        let config = DxProjectConfig::load(&self.0.checkout.root).unwrap_or_default();
        let pkg = config
            .targets
            .mobile
            .as_ref()
            .map(|mobile| mobile.package.clone())
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| config.project.name.clone());
        let bin = config
            .targets
            .mobile
            .as_ref()
            .and_then(|mobile| mobile.bin.clone())
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| pkg.clone());
        let bundle = config
            .targets
            .mobile
            .as_ref()
            .and_then(|mobile| mobile.bundle_name.clone())
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| "Mobile.app".into());
        (pkg, bin, bundle)
    }

    pub(super) fn bundle(&self) -> PathBuf {
        if let Some(path) = self.0.env_get("VMUX_IOS_APP_BUNDLE") {
            return path.into();
        }
        let (mobile_pkg, _, mobile_bundle) = self.mobile_target();
        let profile = if self.0.env_eq("VMUX_BUILD_PROFILE", "dev") {
            "debug"
        } else {
            "release"
        };
        self.0
            .checkout
            .target
            .join("dx")
            .join(mobile_pkg)
            .join(profile)
            .join("ios")
            .join(mobile_bundle)
    }
}

pub(crate) struct IosRelease(pub(crate) Native);

impl IosRelease {
    pub(crate) fn release(&self) -> Result<()> {
        let product = self.0.product()?;
        let target = IosTarget(self.0.clone());
        let (mobile_pkg, _, _) = target.mobile_target();
        let signing = IosSigning(self.0.clone());
        let (team, provisioning, _keychain) = signing.prepare()?;
        let temporary = Temporary::create(&env::temp_dir(), "vmux-ios-release")?;
        let profile = signing.extract_profile(
            temporary.path(),
            &provisioning,
            &team,
            product.value("VMUX_HOST_MOBILE_ID"),
        )?;
        NativeCargo(self.0.clone()).tool(
            OsStr::new("dx"),
            &[
                "build",
                "--platform",
                "ios",
                "--release",
                "-p",
                &mobile_pkg,
                "--target",
                "aarch64-apple-ios",
            ]
            .map(Into::into),
        )?;
        IosResources(self.0.clone()).apply()?;
        let app = target.bundle();
        let packager = IosPackager(self.0.clone());
        packager.sign_bundle(&app, &profile, temporary.path(), &product, &team)?;
        IosVerifier(self.0.clone()).verify(true)?;
        packager.archive_ipa(&app, temporary.path(), product.value("VMUX_HOST_NAME"))
    }

    pub(crate) fn upload(&self) -> Result<()> {
        let product = self.0.product()?;
        let (mobile_pkg, _, _) = IosTarget(self.0.clone()).mobile_target();
        let directory = self
            .0
            .checkout
            .target
            .join("dx")
            .join(&mobile_pkg)
            .join("release/ios/ipa");
        let ipa = directory.join(format!(
            "{}_{}_aarch64.ipa",
            product.value("VMUX_HOST_NAME"),
            WorkspaceRelease(self.0.clone()).workspace_version()?
        ));
        if !ipa.is_file() {
            return Err("No IPA was produced for the current version".into());
        }
        let mut upload = self.0.command("xcrun");
        upload
            .args(["altool", "--upload-app", "-f"])
            .arg(ipa)
            .args(["-t", "ios", "-u"])
            .arg(self.0.env_required("APPLE_ID")?)
            .arg("-p")
            .arg(self.0.env_required("APPLE_APP_PASSWORD")?)
            .arg("--team-id")
            .arg(self.0.env_required("APPLE_TEAM_ID")?);
        Execution::new(upload).run()
    }
}
