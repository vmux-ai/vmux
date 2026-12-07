use std::ffi::OsStr;
use std::fs;
use std::path::PathBuf;

use super::super::Native;
use super::super::keychain::Keychain;
use crate::Result;
use crate::execution::Execution;

impl Native {
    pub(super) fn prepare_ios_signing(&mut self) -> Result<(String, std::ffi::OsString, Keychain)> {
        let team = self
            .environment
            .required("APPLE_TEAM_ID")?
            .to_string_lossy()
            .into_owned();
        if !team.bytes().all(|byte| byte.is_ascii_alphanumeric()) {
            return Err("Invalid Apple team identifier".into());
        }
        let identity = self
            .environment
            .required("APPLE_IOS_SIGNING_IDENTITY")?
            .to_owned();
        let provisioning = self
            .environment
            .required("APPLE_IOS_PROVISIONING_PROFILE")?
            .to_owned();
        self.environment.set("APPLE_SIGNING_IDENTITY", identity);
        self.environment.set("VMUX_BUILD_PROFILE", "release");
        let mut keychain = Keychain::capture(&self.checkout.root, &self.environment)?;
        if self.environment.present("APPLE_IOS_CERTIFICATE")
            || self.environment.present("APPLE_IOS_CERTIFICATE_PASSWORD")
        {
            self.environment.set(
                "APPLE_CERTIFICATE",
                self.environment
                    .required("APPLE_IOS_CERTIFICATE")?
                    .to_owned(),
            );
            self.environment.set(
                "APPLE_CERTIFICATE_PASSWORD",
                self.environment
                    .required("APPLE_IOS_CERTIFICATE_PASSWORD")?
                    .to_owned(),
            );
            let path = super::super::keychain::KeychainInstaller.install(
                &mut keychain,
                &self.checkout.root,
                &self.environment,
            )?;
            self.environment.set("CODESIGN_KEYCHAIN", path.as_os_str());
        }
        Ok((team, provisioning, keychain))
    }

    pub(super) fn decode_ios_profile(
        &self,
        stage: &std::path::Path,
        provisioning: &OsStr,
        team: &str,
        mobile_id: &str,
    ) -> Result<PathBuf> {
        let profile = stage.join("profile.mobileprovision");
        let mut decode = self.command("base64");
        decode.arg("--decode");
        let bytes = Execution::new(decode)
            .output(Some(provisioning.as_encoded_bytes()))?
            .stdout;
        fs::write(&profile, bytes)?;
        let profile_xml = self.output(
            "security",
            &[
                OsStr::new("cms"),
                OsStr::new("-D"),
                OsStr::new("-i"),
                profile.as_os_str(),
            ],
        )?;
        let mut inspect = self.command("plutil");
        inspect.args([
            "-extract",
            "Entitlements.application-identifier",
            "raw",
            "-",
        ]);
        let identifier = Execution::new(inspect).output(Some(&profile_xml))?.stdout;
        if std::str::from_utf8(&identifier)?.trim() != format!("{team}.{mobile_id}") {
            return Err("Provisioning profile does not match the selected application".into());
        }
        Ok(profile)
    }

    pub(super) fn sign_ios_bundle(
        &self,
        app: &std::path::Path,
        profile: &std::path::Path,
        stage: &std::path::Path,
        product: &crate::product::ProductMetadata,
        team: &str,
    ) -> Result<()> {
        self.copy(profile, &app.join("embedded.mobileprovision"))?;
        let entitlements = stage.join("host.entitlements");
        let mut projected =
            plist::Value::from_file(product.value("VMUX_HOST_MOBILE_ENTITLEMENTS"))?;
        Self::project_mobile_entitlements(
            &mut projected,
            team,
            product.value("VMUX_HOST_MOBILE_ID"),
        );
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
        let mut sign = self.command("codesign");
        sign.args([
            "--force",
            "--timestamp",
            "--options",
            "runtime",
            "--entitlements",
        ])
        .arg(&entitlements)
        .arg("--sign")
        .arg(self.environment.required("APPLE_IOS_SIGNING_IDENTITY")?);
        if let Some(path) = self.environment.get("CODESIGN_KEYCHAIN") {
            sign.arg("--keychain").arg(path);
        }
        sign.arg(app);
        Execution::new(sign).run()?;
        self.run_command(
            "codesign",
            &[
                OsStr::new("--verify"),
                OsStr::new("--deep"),
                OsStr::new("--strict"),
                app.as_os_str(),
            ],
        )
    }

    pub(super) fn archive_ios_ipa(
        &self,
        app: &std::path::Path,
        stage: &std::path::Path,
        host_name: &str,
    ) -> Result<()> {
        let version = self.workspace_version()?;
        let out = app.parent().unwrap().join("ipa");
        fs::create_dir_all(&out)?;
        let ipa = out.join(format!("{host_name}_{version}_aarch64.ipa"));
        let payload = stage.join("Payload");
        fs::create_dir(&payload)?;
        self.run_command(
            "cp",
            &[OsStr::new("-R"), app.as_os_str(), payload.as_os_str()],
        )?;
        let mut archive = self.command("ditto");
        archive
            .current_dir(stage)
            .args(["-c", "-k", "--sequesterRsrc", "--keepParent", "Payload"])
            .arg(&ipa);
        Execution::new(archive).run()?;
        println!("IPA ready: {}", ipa.display());
        Ok(())
    }

    fn project_mobile_entitlements(value: &mut plist::Value, team: &str, identifier: &str) {
        match value {
            plist::Value::String(value) => {
                for (token, replacement) in [
                    ("{{TEAM_ID}}", team.to_string()),
                    ("{{BUNDLE_ID}}", identifier.to_string()),
                    ("$(AppIdentifierPrefix)", format!("{team}.")),
                    ("$(TeamIdentifierPrefix)", format!("{team}.")),
                    ("$(PRODUCT_BUNDLE_IDENTIFIER)", identifier.to_string()),
                ] {
                    *value = value.replace(token, &replacement);
                }
            }
            plist::Value::Array(values) => {
                for value in values {
                    Self::project_mobile_entitlements(value, team, identifier);
                }
            }
            plist::Value::Dictionary(values) => {
                for (_, value) in values.iter_mut() {
                    Self::project_mobile_entitlements(value, team, identifier);
                }
            }
            _ => {}
        }
    }
}
