use std::ffi::OsStr;
use std::fs;
use std::path::PathBuf;

use super::super::Native;
use crate::Result;
use crate::execution::Execution;
use crate::temporary::Temporary;

impl Native {
    pub fn resources_ios(&self) -> Result<()> {
        let product = self.product()?;
        let app = self.ios_bundle();
        if !app.join("Info.plist").is_file() {
            return Err("iOS build produced no bundle Info.plist".into());
        }
        self.compile_ios_assets(&app, &product)?;
        let plist = app.join("Info.plist");
        self.write_ios_info_plist(&plist, &product)?;
        self.stamp_ios_sdk_metadata(&plist)
    }

    fn compile_ios_assets(
        &self,
        app: &std::path::Path,
        product: &crate::product::ProductMetadata,
    ) -> Result<()> {
        let packaging = self.checkout.root.join("packaging/ios");
        let stage = Temporary::create(&std::env::temp_dir(), "vmux-ios-assets")?;
        let catalog = stage.path().join("Assets.xcassets");
        self.run_command(
            "cp",
            &[
                OsStr::new("-R"),
                packaging.join("Assets.xcassets").as_os_str(),
                catalog.as_os_str(),
            ],
        )?;
        self.copy(
            &PathBuf::from(product.value("VMUX_HOST_MOBILE_ICON")),
            &catalog.join("AppIcon.appiconset/AppIcon-1024.png"),
        )?;
        let mut actool = self.command("xcrun");
        actool
            .arg("actool")
            .arg(&catalog)
            .arg("--compile")
            .arg(stage.path())
            .args([
                "--platform",
                "iphoneos",
                "--target-device",
                "iphone",
                "--minimum-deployment-target",
                "15.0",
                "--app-icon",
                "AppIcon",
                "--output-partial-info-plist",
            ])
            .arg(stage.path().join("partial.plist"))
            .args(["--output-format", "human-readable-text"]);
        Execution::new(actool).run()?;
        let mut ibtool = self.command("xcrun");
        ibtool
            .arg("ibtool")
            .arg(product.value("VMUX_HOST_MOBILE_LAUNCH"))
            .arg("--compile")
            .arg(app.join("LaunchScreen.storyboardc"))
            .args([
                "--target-device",
                "iphone",
                "--minimum-deployment-target",
                "15.0",
                "--output-format",
                "human-readable-text",
            ]);
        Execution::new(ibtool).run()?;
        self.copy(&stage.path().join("Assets.car"), &app.join("Assets.car"))?;
        for entry in fs::read_dir(stage.path())? {
            let entry = entry?;
            let name = entry.file_name();
            let text = name.to_string_lossy();
            if text.starts_with("AppIcon") && text.ends_with(".png") && !text.ends_with("~ipad.png")
            {
                self.copy(&entry.path(), &app.join(name))?;
            }
        }
        self.copy(
            &PathBuf::from(product.value("VMUX_HOST_MOBILE_PRIVACY")),
            &app.join("PrivacyInfo.xcprivacy"),
        )
    }

    fn write_ios_info_plist(
        &self,
        plist: &std::path::Path,
        product: &crate::product::ProductMetadata,
    ) -> Result<()> {
        let version = self.workspace_version()?;
        let mut info = plist::Value::from_file(plist)?;
        let selected = plist::Value::from_file(product.value("VMUX_HOST_MOBILE_PLIST"))?;
        let template = selected
            .as_dictionary()
            .ok_or("Mobile Info.plist must be a dictionary")?;
        let values = info
            .as_dictionary_mut()
            .ok_or("Bundle Info.plist must be a dictionary")?;
        for (key, value) in template {
            values.insert(key.clone(), value.clone());
        }
        for (key, value) in [
            (
                "CFBundleIdentifier",
                product.value("VMUX_HOST_MOBILE_ID").to_string(),
            ),
            ("CFBundleName", product.value("VMUX_HOST_NAME").to_string()),
            (
                "CFBundleDisplayName",
                product.value("VMUX_HOST_NAME").to_string(),
            ),
            ("CFBundleShortVersionString", version),
            (
                "CFBundleVersion",
                self.get("VMUX_IOS_BUILD_NUMBER", "1")
                    .to_string_lossy()
                    .into_owned(),
            ),
        ] {
            values.insert(key.into(), value.into());
        }
        if let Some(plist::Value::Array(types)) = values.get_mut("CFBundleURLTypes") {
            for entry in types {
                if let Some(entry) = entry.as_dictionary_mut() {
                    entry.insert(
                        "CFBundleURLName".into(),
                        product.value("VMUX_HOST_MOBILE_ID").into(),
                    );
                }
            }
        }
        info.to_file_xml(plist)?;
        Ok(())
    }

    fn stamp_ios_sdk_metadata(&self, plist: &std::path::Path) -> Result<()> {
        let sdk = self.text(
            "xcrun",
            &[
                OsStr::new("--sdk"),
                OsStr::new("iphoneos"),
                OsStr::new("--show-sdk-version"),
            ],
        )?;
        let sdk_build = self.text(
            "xcrun",
            &[
                OsStr::new("--sdk"),
                OsStr::new("iphoneos"),
                OsStr::new("--show-sdk-build-version"),
            ],
        )?;
        let xcode = self.text("xcodebuild", &[OsStr::new("-version")])?;
        let xcode_version = xcode
            .lines()
            .next()
            .and_then(|line| line.split_whitespace().nth(1))
            .ok_or("Missing Xcode version")?;
        let mut parts = xcode_version.split('.');
        let major = parts.next().ok_or("Missing Xcode major version")?;
        let minor = parts.next().unwrap_or("0");
        let xcode_build = xcode
            .lines()
            .last()
            .and_then(|line| line.split_whitespace().last())
            .ok_or("Missing Xcode build")?;
        let system_build = self.text("sw_vers", &[OsStr::new("-buildVersion")])?;
        for (key, value) in [
            ("CFBundleIconName", "AppIcon".into()),
            ("MinimumOSVersion", "15.0".into()),
            ("DTPlatformName", "iphoneos".into()),
            ("DTPlatformVersion", sdk.trim().into()),
            ("DTPlatformBuild", sdk_build.trim().into()),
            ("DTSDKName", format!("iphoneos{}", sdk.trim())),
            ("DTSDKBuild", sdk_build.trim().into()),
            ("DTXcode", format!("{major}{minor}0")),
            ("DTXcodeBuild", xcode_build.into()),
            ("BuildMachineOSBuild", system_build.trim().into()),
        ] {
            if self.plist(plist, &format!("Set :{key} {value}")).is_err() {
                self.plist(plist, &format!("Add :{key} string {value}"))?;
            }
        }
        Ok(())
    }

    pub fn verify_ios(&self, signed: bool) -> Result<()> {
        let product = self.product()?;
        let (mobile_pkg, mobile_bin, mobile_bundle) = self.mobile_target();
        let app = if signed && !self.environment.present("VMUX_IOS_APP_BUNDLE") {
            self.checkout
                .target
                .join("dx")
                .join(&mobile_pkg)
                .join("release/ios")
                .join(&mobile_bundle)
        } else {
            self.ios_bundle()
        };
        for name in [
            mobile_bin.as_str(),
            "Info.plist",
            "Assets.car",
            "AppIcon60x60@2x.png",
            "LaunchScreen.storyboardc",
            "PrivacyInfo.xcprivacy",
        ] {
            if !app.join(name).exists() {
                return Err(format!("Missing iOS bundle resource: {name}").into());
            }
        }
        if app.join("AppIcon76x76@2x~ipad.png").exists() {
            return Err("iPad icon must not be bundled in the iPhone app".into());
        }
        if signed {
            for name in ["embedded.mobileprovision", "_CodeSignature"] {
                if !app.join(name).exists() {
                    return Err(format!("Missing signed iOS resource: {name}").into());
                }
            }
        }
        let plist = app.join("Info.plist");
        for (key, expected) in [
            ("CFBundleIdentifier", product.value("VMUX_HOST_MOBILE_ID")),
            ("CFBundleName", product.value("VMUX_HOST_NAME")),
            ("CFBundleDisplayName", product.value("VMUX_HOST_NAME")),
            (
                "CFBundleIcons:CFBundlePrimaryIcon:CFBundleIconName",
                "AppIcon",
            ),
            ("CFBundleIconName", "AppIcon"),
            ("ITSAppUsesNonExemptEncryption", "false"),
        ] {
            let value = self.text(
                self.get("PLIST_BUDDY", "/usr/libexec/PlistBuddy"),
                &[
                    OsStr::new("-c"),
                    OsStr::new(&format!("Print :{key}")),
                    plist.as_os_str(),
                ],
            )?;
            if value.trim() != expected {
                return Err(format!("Invalid iOS bundle property: {key}").into());
            }
        }
        for key in [
            "MinimumOSVersion",
            "DTPlatformName",
            "DTPlatformVersion",
            "DTPlatformBuild",
            "DTSDKName",
            "DTSDKBuild",
            "DTXcode",
            "DTXcodeBuild",
            "BuildMachineOSBuild",
        ] {
            let value = self.text(
                self.get("PLIST_BUDDY", "/usr/libexec/PlistBuddy"),
                &[
                    OsStr::new("-c"),
                    OsStr::new(&format!("Print :{key}")),
                    plist.as_os_str(),
                ],
            )?;
            if value.trim().is_empty() {
                return Err(format!("Missing iOS bundle metadata: {key}").into());
            }
        }
        Ok(())
    }
}
