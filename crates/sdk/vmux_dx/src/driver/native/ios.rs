use std::ffi::OsStr;
use std::path::PathBuf;

use super::Native;
use crate::Result;
use crate::execution::Execution;
use crate::temporary::Temporary;

mod resources;
mod signing;

impl Native {
    pub(super) fn mobile_target(&self) -> (String, String, String) {
        let config =
            crate::project_config::DxProjectConfig::load(&self.checkout.root).unwrap_or_default();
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

    pub fn ios_release(&mut self) -> Result<()> {
        let product = self.product()?;
        let (mobile_pkg, _, _) = self.mobile_target();
        let (team, provisioning, _keychain) = self.prepare_ios_signing()?;
        let temporary = Temporary::create(&std::env::temp_dir(), "vmux-ios-release")?;
        let profile = self.decode_ios_profile(
            temporary.path(),
            &provisioning,
            &team,
            product.value("VMUX_HOST_MOBILE_ID"),
        )?;
        self.tool(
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
        self.resources_ios()?;
        let app = self.ios_bundle();
        self.sign_ios_bundle(&app, &profile, temporary.path(), &product, &team)?;
        self.verify_ios(true)?;
        self.archive_ios_ipa(&app, temporary.path(), product.value("VMUX_HOST_NAME"))
    }

    pub fn ios_upload(&self) -> Result<()> {
        let product = self.product()?;
        let (mobile_pkg, _, _) = self.mobile_target();
        let directory = self
            .checkout
            .target
            .join("dx")
            .join(&mobile_pkg)
            .join("release/ios/ipa");
        let ipa = directory.join(format!(
            "{}_{}_aarch64.ipa",
            product.value("VMUX_HOST_NAME"),
            self.workspace_version()?
        ));
        if !ipa.is_file() {
            return Err("No IPA was produced for the current version".into());
        }
        let mut upload = self.command("xcrun");
        upload
            .args(["altool", "--upload-app", "-f"])
            .arg(ipa)
            .args(["-t", "ios", "-u"])
            .arg(self.environment.required("APPLE_ID")?)
            .arg("-p")
            .arg(self.environment.required("APPLE_APP_PASSWORD")?)
            .arg("--team-id")
            .arg(self.environment.required("APPLE_TEAM_ID")?);
        Execution::new(upload).run()
    }

    pub(super) fn ios_bundle(&self) -> PathBuf {
        if let Some(path) = self.environment.get("VMUX_IOS_APP_BUNDLE") {
            return path.into();
        }
        let (mobile_pkg, _, mobile_bundle) = self.mobile_target();
        let profile = if self.environment.get("VMUX_BUILD_PROFILE") == Some(OsStr::new("dev")) {
            "debug"
        } else {
            "release"
        };
        self.checkout
            .target
            .join("dx")
            .join(mobile_pkg)
            .join(profile)
            .join("ios")
            .join(mobile_bundle)
    }
}
