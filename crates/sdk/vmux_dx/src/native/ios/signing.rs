use std::error::Error;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::Output;
use std::str;

use vmux_path::AtomicFile;

use super::super::keychain::{Keychain, KeychainSetup};
use super::super::release::WorkspaceRelease;
use super::super::{
    Native, NativeCopy, NativeEnvPresent, NativeEnvRequired, NativeEnvValue, NativeOutput,
    NativeRun,
};
use crate::Result;
use crate::environment::Environment;
use crate::execution::Execution;
use crate::fs_jobs::{CreateDir, CreateDirAll};
use crate::product::ProductMetadata;

pub(super) struct IosSigning {
    pub(super) team: String,
    pub(super) profile: PathBuf,
    _keychain: Keychain,
}

impl TryFrom<(&Native, &Path, &str)> for IosSigning {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((native, stage, mobile_id): (&Native, &Path, &str)) -> Result<Self> {
        let team = NativeEnvRequired::try_from((native, "APPLE_TEAM_ID"))?
            .0
            .to_string_lossy()
            .into_owned();
        if !team.bytes().all(|byte| byte.is_ascii_alphanumeric()) {
            return Err("Invalid Apple team identifier".into());
        }
        let identity = NativeEnvRequired::try_from((native, "APPLE_IOS_SIGNING_IDENTITY"))?.0;
        let provisioning =
            NativeEnvRequired::try_from((native, "APPLE_IOS_PROVISIONING_PROFILE"))?.0;
        native
            .environment
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .set("APPLE_SIGNING_IDENTITY", identity);
        native
            .environment
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .set("VMUX_BUILD_PROFILE", "release");
        let snapshot = Environment::from(native);
        let mut keychain = Keychain::try_from((native.checkout.root.as_path(), &snapshot))?;
        if NativeEnvPresent::from((native, "APPLE_IOS_CERTIFICATE")).0
            || NativeEnvPresent::from((native, "APPLE_IOS_CERTIFICATE_PASSWORD")).0
        {
            native
                .environment
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .set(
                    "APPLE_CERTIFICATE",
                    NativeEnvRequired::try_from((native, "APPLE_IOS_CERTIFICATE"))?.0,
                );
            native
                .environment
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .set(
                    "APPLE_CERTIFICATE_PASSWORD",
                    NativeEnvRequired::try_from((native, "APPLE_IOS_CERTIFICATE_PASSWORD"))?.0,
                );
            let updated_env = Environment::from(native);
            let path = KeychainSetup::try_from((
                native.checkout.root.as_path(),
                &updated_env,
                &mut keychain,
            ))?
            .0;
            native
                .environment
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .set("CODESIGN_KEYCHAIN", path.as_os_str());
        }
        let profile = stage.join("profile.mobileprovision");
        let mut decode = native
            .environment
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .command("base64", &native.checkout.root);
        decode.arg("--decode");
        let bytes =
            Output::try_from(Execution::from((decode, provisioning.as_encoded_bytes())))?.stdout;
        AtomicFile::write(&profile, &bytes)?;
        let profile_xml = NativeOutput::try_from((
            native,
            OsStr::new("security"),
            [
                OsStr::new("cms"),
                OsStr::new("-D"),
                OsStr::new("-i"),
                profile.as_os_str(),
            ]
            .as_slice(),
        ))?
        .0;
        let mut inspect = native
            .environment
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .command("plutil", &native.checkout.root);
        inspect.args([
            "-extract",
            "Entitlements.application-identifier",
            "raw",
            "-",
        ]);
        let identifier = Output::try_from(Execution::from((inspect, &profile_xml)))?.stdout;
        if str::from_utf8(&identifier)?.trim() != format!("{team}.{mobile_id}") {
            return Err("Provisioning profile does not match the selected application".into());
        }
        Ok(Self {
            team,
            profile,
            _keychain: keychain,
        })
    }
}

pub(super) struct IosPackager;

impl TryFrom<(&Native, &Path, &Path, &Path, &ProductMetadata, &str)> for IosPackager {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(
        (native, app, profile, stage, product, team): (
            &Native,
            &Path,
            &Path,
            &Path,
            &ProductMetadata,
            &str,
        ),
    ) -> Result<Self> {
        NativeCopy::try_from((profile, app.join("embedded.mobileprovision").as_path()))?;
        let entitlements = stage.join("host.entitlements");
        let mut projected = plist::Value::from_file(&product["VMUX_HOST_MOBILE_ENTITLEMENTS"])?;
        let mobile_id = &product["VMUX_HOST_MOBILE_ID"];
        let mut stack = vec![&mut projected];
        while let Some(value) = stack.pop() {
            match value {
                plist::Value::String(text) => {
                    for (token, replacement) in [
                        ("{{TEAM_ID}}", team.to_string()),
                        ("{{BUNDLE_ID}}", mobile_id.to_string()),
                        ("$(AppIdentifierPrefix)", format!("{team}.")),
                        ("$(TeamIdentifierPrefix)", format!("{team}.")),
                        ("$(PRODUCT_BUNDLE_IDENTIFIER)", mobile_id.to_string()),
                    ] {
                        *text = text.replace(token, &replacement);
                    }
                }
                plist::Value::Array(values) => stack.extend(values.iter_mut()),
                plist::Value::Dictionary(values) => stack.extend(values.values_mut()),
                _ => {}
            }
        }
        let values = projected
            .as_dictionary_mut()
            .ok_or("Mobile entitlements must be a dictionary")?;
        values.insert(
            "application-identifier".into(),
            format!("{team}.{mobile_id}").into(),
        );
        values.insert(
            "com.apple.developer.team-identifier".into(),
            team.to_string().into(),
        );
        projected.to_file_xml(&entitlements)?;
        let mut sign = native
            .environment
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .command("codesign", &native.checkout.root);
        sign.args([
            "--force",
            "--timestamp",
            "--options",
            "runtime",
            "--entitlements",
        ])
        .arg(&entitlements)
        .arg("--sign")
        .arg(NativeEnvRequired::try_from((native, "APPLE_IOS_SIGNING_IDENTITY"))?.0);
        if let Some(path) = NativeEnvValue::from((native, "CODESIGN_KEYCHAIN")).0 {
            sign.arg("--keychain").arg(path);
        }
        sign.arg(app);
        <()>::try_from(Execution::from(sign))?;
        NativeRun::try_from((
            native,
            OsStr::new("codesign"),
            [
                OsStr::new("--verify"),
                OsStr::new("--deep"),
                OsStr::new("--strict"),
                app.as_os_str(),
            ]
            .as_slice(),
        ))?;
        Ok(Self)
    }
}

impl TryFrom<(&Native, &Path, &Path, &str)> for IosPackager {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((native, app, stage, host_name): (&Native, &Path, &Path, &str)) -> Result<Self> {
        let version = WorkspaceRelease::try_from(native)?.version;
        let out = app
            .parent()
            .ok_or("Missing iOS app parent directory")?
            .join("ipa");
        CreateDirAll::try_from(out.clone())?;
        let ipa = out.join(format!("{host_name}_{version}_aarch64.ipa"));
        let payload = stage.join("Payload");
        CreateDir::try_from(payload.clone())?;
        NativeRun::try_from((
            native,
            OsStr::new("cp"),
            [OsStr::new("-R"), app.as_os_str(), payload.as_os_str()].as_slice(),
        ))?;
        let mut archive = native
            .environment
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .command("ditto", &native.checkout.root);
        archive
            .current_dir(stage)
            .args(["-c", "-k", "--sequesterRsrc", "--keepParent", "Payload"])
            .arg(&ipa);
        <()>::try_from(Execution::from(archive))?;
        println!("IPA ready: {}", ipa.display());
        Ok(Self)
    }
}
