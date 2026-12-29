use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::str;

use vmux_path::AtomicFile;

use super::super::keychain::{Keychain, KeychainSetup};
use super::super::release::WorkspaceRelease;
use super::super::{Native, NativeCommand};
use crate::Result;
use crate::execution::Execution;
use crate::fs_jobs::{CreateDir, CreateDirAll};
use crate::product::ProductMetadata;

pub(super) struct IosSigning(pub(super) Native);

impl IosSigning {
    pub(super) fn prepare(&self) -> Result<(String, OsString, Keychain)> {
        let team = self
            .0
            .env_required("APPLE_TEAM_ID")?
            .to_string_lossy()
            .into_owned();
        if !team.bytes().all(|byte| byte.is_ascii_alphanumeric()) {
            return Err("Invalid Apple team identifier".into());
        }
        let identity = self.0.env_required("APPLE_IOS_SIGNING_IDENTITY")?;
        let provisioning = self.0.env_required("APPLE_IOS_PROVISIONING_PROFILE")?;
        self.0.env_set("APPLE_SIGNING_IDENTITY", identity);
        self.0.env_set("VMUX_BUILD_PROFILE", "release");
        let mut keychain = Keychain::new(&self.0.checkout.root, &self.0.env_snapshot())?;
        if self.0.env_present("APPLE_IOS_CERTIFICATE")
            || self.0.env_present("APPLE_IOS_CERTIFICATE_PASSWORD")
        {
            self.0.env_set(
                "APPLE_CERTIFICATE",
                self.0.env_required("APPLE_IOS_CERTIFICATE")?,
            );
            self.0.env_set(
                "APPLE_CERTIFICATE_PASSWORD",
                self.0.env_required("APPLE_IOS_CERTIFICATE_PASSWORD")?,
            );
            let path = KeychainSetup {
                root: self.0.checkout.root.clone(),
                environment: self.0.env_snapshot(),
            }
            .install(&mut keychain)?;
            self.0.env_set("CODESIGN_KEYCHAIN", path.as_os_str());
        }
        Ok((team, provisioning, keychain))
    }

    pub(super) fn extract_profile(
        &self,
        stage: &Path,
        provisioning: &OsStr,
        team: &str,
        mobile_id: &str,
    ) -> Result<PathBuf> {
        let profile = stage.join("profile.mobileprovision");
        let mut decode = self.0.command("base64");
        decode.arg("--decode");
        let bytes = Execution::new(decode)
            .output(Some(provisioning.as_encoded_bytes()))?
            .stdout;
        AtomicFile::write(&profile, &bytes)?;
        let profile_xml = NativeCommand(self.0.clone()).output(
            "security",
            &[
                OsStr::new("cms"),
                OsStr::new("-D"),
                OsStr::new("-i"),
                profile.as_os_str(),
            ],
        )?;
        let mut inspect = self.0.command("plutil");
        inspect.args([
            "-extract",
            "Entitlements.application-identifier",
            "raw",
            "-",
        ]);
        let identifier = Execution::new(inspect).output(Some(&profile_xml))?.stdout;
        if str::from_utf8(&identifier)?.trim() != format!("{team}.{mobile_id}") {
            return Err("Provisioning profile does not match the selected application".into());
        }
        Ok(profile)
    }
}

pub(super) struct IosPackager(pub(super) Native);

impl IosPackager {
    pub(super) fn sign_bundle(
        &self,
        app: &Path,
        profile: &Path,
        stage: &Path,
        product: &ProductMetadata,
        team: &str,
    ) -> Result<()> {
        let command = NativeCommand(self.0.clone());
        command.copy(profile, &app.join("embedded.mobileprovision"))?;
        let entitlements = stage.join("host.entitlements");
        let mut projected =
            plist::Value::from_file(product.value("VMUX_HOST_MOBILE_ENTITLEMENTS"))?;
        EntitlementsProjector {
            team: team.to_string(),
            identifier: product.value("VMUX_HOST_MOBILE_ID").to_string(),
        }
        .apply(&mut projected);
        let values = projected
            .as_dictionary_mut()
            .ok_or("Mobile entitlements must be a dictionary")?;
        values.insert(
            "application-identifier".into(),
            format!("{team}.{}", product.value("VMUX_HOST_MOBILE_ID")).into(),
        );
        values.insert(
            "com.apple.developer.team-identifier".into(),
            team.to_string().into(),
        );
        projected.to_file_xml(&entitlements)?;
        let mut sign = self.0.command("codesign");
        sign.args([
            "--force",
            "--timestamp",
            "--options",
            "runtime",
            "--entitlements",
        ])
        .arg(&entitlements)
        .arg("--sign")
        .arg(self.0.env_required("APPLE_IOS_SIGNING_IDENTITY")?);
        if let Some(path) = self.0.env_get("CODESIGN_KEYCHAIN") {
            sign.arg("--keychain").arg(path);
        }
        sign.arg(app);
        Execution::new(sign).run()?;
        command.run(
            "codesign",
            &[
                OsStr::new("--verify"),
                OsStr::new("--deep"),
                OsStr::new("--strict"),
                app.as_os_str(),
            ],
        )
    }

    pub(super) fn archive_ipa(&self, app: &Path, stage: &Path, host_name: &str) -> Result<()> {
        let version = WorkspaceRelease(self.0.clone()).workspace_version()?;
        let out = app
            .parent()
            .ok_or("Missing iOS app parent directory")?
            .join("ipa");
        CreateDirAll::try_from(out.clone())?;
        let ipa = out.join(format!("{host_name}_{version}_aarch64.ipa"));
        let payload = stage.join("Payload");
        CreateDir::try_from(payload.clone())?;
        NativeCommand(self.0.clone()).run(
            "cp",
            &[OsStr::new("-R"), app.as_os_str(), payload.as_os_str()],
        )?;
        let mut archive = self.0.command("ditto");
        archive
            .current_dir(stage)
            .args(["-c", "-k", "--sequesterRsrc", "--keepParent", "Payload"])
            .arg(&ipa);
        Execution::new(archive).run()?;
        println!("IPA ready: {}", ipa.display());
        Ok(())
    }
}

struct EntitlementsProjector {
    team: String,
    identifier: String,
}

impl EntitlementsProjector {
    fn apply(&self, value: &mut plist::Value) {
        match value {
            plist::Value::String(value) => {
                for (token, replacement) in [
                    ("{{TEAM_ID}}", self.team.clone()),
                    ("{{BUNDLE_ID}}", self.identifier.clone()),
                    ("$(AppIdentifierPrefix)", format!("{}.", self.team)),
                    ("$(TeamIdentifierPrefix)", format!("{}.", self.team)),
                    ("$(PRODUCT_BUNDLE_IDENTIFIER)", self.identifier.clone()),
                ] {
                    *value = value.replace(token, &replacement);
                }
            }
            plist::Value::Array(values) => {
                for value in values {
                    self.apply(value);
                }
            }
            plist::Value::Dictionary(values) => {
                for (_, value) in values.iter_mut() {
                    self.apply(value);
                }
            }
            _ => {}
        }
    }
}
