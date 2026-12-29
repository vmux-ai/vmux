use std::env;
use std::error::Error;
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

pub(super) struct IosTarget {
    pub(super) package: String,
    pub(super) binary: String,
    pub(super) bundle_name: String,
    pub(super) bundle: PathBuf,
}

impl From<&Native> for IosTarget {
    fn from(native: &Native) -> Self {
        let config = DxProjectConfig::load(&native.checkout.root).unwrap_or_default();
        let package = config
            .targets
            .mobile
            .as_ref()
            .map(|mobile| mobile.package.clone())
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| config.project.name.clone());
        let binary = config
            .targets
            .mobile
            .as_ref()
            .and_then(|mobile| mobile.bin.clone())
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| package.clone());
        let bundle_name = config
            .targets
            .mobile
            .as_ref()
            .and_then(|mobile| mobile.bundle_name.clone())
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| "Mobile.app".into());
        let bundle = if let Some(path) = native.env_get("VMUX_IOS_APP_BUNDLE") {
            path.into()
        } else {
            let profile = if native.env_eq("VMUX_BUILD_PROFILE", "dev") {
                "debug"
            } else {
                "release"
            };
            native
                .checkout
                .target
                .join("dx")
                .join(&package)
                .join(profile)
                .join("ios")
                .join(&bundle_name)
        };
        Self {
            package,
            binary,
            bundle_name,
            bundle,
        }
    }
}

pub(crate) struct IosRelease(pub(crate) Native);

impl IosRelease {
    pub(crate) fn release(&self) -> Result<()> {
        let product = self.0.product()?;
        let target = IosTarget::from(&self.0);
        let temporary = Temporary::create(&env::temp_dir(), "vmux-ios-release")?;
        let signing = IosSigning::try_from((
            &self.0,
            temporary.path(),
            product.value("VMUX_HOST_MOBILE_ID"),
        ))?;
        NativeCargo(self.0.clone()).tool(
            OsStr::new("dx"),
            &[
                "build",
                "--platform",
                "ios",
                "--release",
                "-p",
                &target.package,
                "--target",
                "aarch64-apple-ios",
            ]
            .map(Into::into),
        )?;
        IosResources(self.0.clone()).apply()?;
        IosPackager::try_from((
            &self.0,
            target.bundle.as_path(),
            signing.profile.as_path(),
            temporary.path(),
            &product,
            signing.team.as_str(),
        ))?;
        IosVerifier(self.0.clone()).verify(true)?;
        IosPackager::try_from((
            &self.0,
            target.bundle.as_path(),
            temporary.path(),
            product.value("VMUX_HOST_NAME"),
        ))?;
        Ok(())
    }
}

impl TryFrom<Native> for IosRelease {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(native: Native) -> Result<Self> {
        let product = native.product()?;
        let target = IosTarget::from(&native);
        let directory = native
            .checkout
            .target
            .join("dx")
            .join(&target.package)
            .join("release/ios/ipa");
        let ipa = directory.join(format!(
            "{}_{}_aarch64.ipa",
            product.value("VMUX_HOST_NAME"),
            WorkspaceRelease::try_from(&native)?.version
        ));
        if !ipa.is_file() {
            return Err("No IPA was produced for the current version".into());
        }
        let mut upload = native.command("xcrun");
        upload
            .args(["altool", "--upload-app", "-f"])
            .arg(ipa)
            .args(["-t", "ios", "-u"])
            .arg(native.env_required("APPLE_ID")?)
            .arg("-p")
            .arg(native.env_required("APPLE_APP_PASSWORD")?)
            .arg("--team-id")
            .arg(native.env_required("APPLE_TEAM_ID")?);
        Execution::new(upload).run()?;
        Ok(Self(native))
    }
}
