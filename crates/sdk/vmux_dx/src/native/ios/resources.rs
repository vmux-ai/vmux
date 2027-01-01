use std::env;
use std::error::Error;
use std::ffi::{OsStr, OsString};
use std::path::Path;

use super::super::release::WorkspaceRelease;
use super::super::{Native, NativeCopy, NativeEnvPresent, NativePlist, NativeRun, NativeText};
use super::IosTarget;
use crate::Result;
use crate::environment::{CommandSpec, EnvVar};
use crate::execution::Execution;
use crate::fs_jobs::ReadDir;
use crate::product::ProductMetadata;
use crate::temporary::Temporary;
use std::process::Command;

pub(crate) struct IosResources;

impl TryFrom<&Native> for IosResources {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(native: &Native) -> Result<Self> {
        let product = ProductMetadata::try_from(native)?;
        let app = IosTarget::from(native).bundle;
        if !app.join("Info.plist").is_file() {
            return Err("iOS build produced no bundle Info.plist".into());
        }
        let packaging = native.checkout.root.join("packaging/ios");
        let stage = Temporary::try_from((&env::temp_dir(), "vmux-ios-assets"))?;
        let catalog = stage.path.join("Assets.xcassets");
        let src_catalog = packaging.join("Assets.xcassets");
        NativeRun::try_from((
            native,
            OsStr::new("cp"),
            [
                OsStr::new("-R"),
                src_catalog.as_os_str(),
                catalog.as_os_str(),
            ]
            .as_slice(),
        ))?;
        NativeCopy::try_from((
            Path::new(&product["VMUX_HOST_MOBILE_ICON"]),
            catalog
                .join("AppIcon.appiconset/AppIcon-1024.png")
                .as_path(),
        ))?;
        let mut actool = Command::from(CommandSpec(
            &*(native.environment.lock().unwrap_or_else(|p| p.into_inner())),
            "xcrun",
            &native.checkout.root,
        ));
        actool
            .arg("actool")
            .arg(&catalog)
            .arg("--compile")
            .arg(&stage.path)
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
            .arg(stage.path.join("partial.plist"))
            .args(["--output-format", "human-readable-text"]);
        <()>::try_from(Execution::from(actool))?;
        let mut ibtool = Command::from(CommandSpec(
            &*(native.environment.lock().unwrap_or_else(|p| p.into_inner())),
            "xcrun",
            &native.checkout.root,
        ));
        ibtool
            .arg("ibtool")
            .arg(&product["VMUX_HOST_MOBILE_LAUNCH"])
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
        <()>::try_from(Execution::from(ibtool))?;
        NativeCopy::try_from((
            stage.path.join("Assets.car").as_path(),
            app.join("Assets.car").as_path(),
        ))?;
        for entry in ReadDir::try_from(stage.path.to_path_buf())?.0 {
            let entry = entry?;
            let name = entry.file_name();
            let text = name.to_string_lossy();
            if text.starts_with("AppIcon") && text.ends_with(".png") && !text.ends_with("~ipad.png")
            {
                NativeCopy::try_from((entry.path().as_path(), app.join(name).as_path()))?;
            }
        }
        NativeCopy::try_from((
            Path::new(&product["VMUX_HOST_MOBILE_PRIVACY"]),
            app.join("PrivacyInfo.xcprivacy").as_path(),
        ))?;
        let plist = app.join("Info.plist");
        IosInfoPlist::try_from((native, plist.as_path(), &product))?;
        IosSdkMetadata::try_from((native, plist.as_path()))?;
        Ok(Self)
    }
}

struct IosInfoPlist;

impl TryFrom<(&Native, &Path, &ProductMetadata)> for IosInfoPlist {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((native, plist, product): (&Native, &Path, &ProductMetadata)) -> Result<Self> {
        let version = WorkspaceRelease::try_from(native)?.version;
        let mut info = plist::Value::from_file(plist)?;
        let selected = plist::Value::from_file(&product["VMUX_HOST_MOBILE_PLIST"])?;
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
                product["VMUX_HOST_MOBILE_ID"].to_string(),
            ),
            ("CFBundleName", product["VMUX_HOST_NAME"].to_string()),
            ("CFBundleDisplayName", product["VMUX_HOST_NAME"].to_string()),
            ("CFBundleShortVersionString", version),
            (
                "CFBundleVersion",
                EnvVar::from((
                    &*(native.environment.lock().unwrap_or_else(|p| p.into_inner())),
                    "VMUX_IOS_BUILD_NUMBER",
                ))
                .0
                .map(OsStr::to_os_string)
                .unwrap_or_else(|| OsString::from("1"))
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
                        (&product["VMUX_HOST_MOBILE_ID"]).into(),
                    );
                }
            }
        }
        info.to_file_xml(plist)?;
        Ok(Self)
    }
}

struct IosSdkMetadata;

impl TryFrom<(&Native, &Path)> for IosSdkMetadata {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((native, plist): (&Native, &Path)) -> Result<Self> {
        let sdk = NativeText::try_from((
            native,
            OsStr::new("xcrun"),
            [
                OsStr::new("--sdk"),
                OsStr::new("iphoneos"),
                OsStr::new("--show-sdk-version"),
            ]
            .as_slice(),
        ))?
        .0;
        let sdk_build = NativeText::try_from((
            native,
            OsStr::new("xcrun"),
            [
                OsStr::new("--sdk"),
                OsStr::new("iphoneos"),
                OsStr::new("--show-sdk-build-version"),
            ]
            .as_slice(),
        ))?
        .0;
        let xcode = NativeText::try_from((
            native,
            OsStr::new("xcodebuild"),
            [OsStr::new("-version")].as_slice(),
        ))?
        .0;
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
        let system_build = NativeText::try_from((
            native,
            OsStr::new("sw_vers"),
            [OsStr::new("-buildVersion")].as_slice(),
        ))?
        .0;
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
            let set_cmd = format!("Set :{key} {value}");
            if NativePlist::try_from((native, plist, set_cmd.as_str())).is_err() {
                let add_cmd = format!("Add :{key} string {value}");
                NativePlist::try_from((native, plist, add_cmd.as_str()))?;
            }
        }
        Ok(Self)
    }
}

pub(crate) struct IosVerifier(pub(crate) Native, pub(crate) bool);

impl TryFrom<IosVerifier> for () {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(IosVerifier(native, signed): IosVerifier) -> Result<Self> {
        let product = ProductMetadata::try_from(&native)?;
        let target = IosTarget::from(&native);
        let app = if signed && !NativeEnvPresent::from((&native, "VMUX_IOS_APP_BUNDLE")).0 {
            native
                .checkout
                .target
                .join("dx")
                .join(&target.package)
                .join("release/ios")
                .join(&target.bundle_name)
        } else {
            target.bundle
        };
        for name in [
            target.binary.as_str(),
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
        let buddy = EnvVar::from((
            &*(native.environment.lock().unwrap_or_else(|p| p.into_inner())),
            "PLIST_BUDDY",
        ))
        .0
        .map(OsStr::to_os_string)
        .unwrap_or_else(|| OsString::from("/usr/libexec/PlistBuddy"));
        for (key, expected) in [
            ("CFBundleIdentifier", &product["VMUX_HOST_MOBILE_ID"]),
            ("CFBundleName", &product["VMUX_HOST_NAME"]),
            ("CFBundleDisplayName", &product["VMUX_HOST_NAME"]),
            (
                "CFBundleIcons:CFBundlePrimaryIcon:CFBundleIconName",
                "AppIcon",
            ),
            ("CFBundleIconName", "AppIcon"),
            ("ITSAppUsesNonExemptEncryption", "false"),
        ] {
            let print_cmd = format!("Print :{key}");
            let value = NativeText::try_from((
                &native,
                buddy.as_os_str(),
                [OsStr::new("-c"), OsStr::new(&print_cmd), plist.as_os_str()].as_slice(),
            ))?
            .0;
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
            let print_cmd = format!("Print :{key}");
            let value = NativeText::try_from((
                &native,
                buddy.as_os_str(),
                [OsStr::new("-c"), OsStr::new(&print_cmd), plist.as_os_str()].as_slice(),
            ))?
            .0;
            if value.trim().is_empty() {
                return Err(format!("Missing iOS bundle metadata: {key}").into());
            }
        }
        Ok(())
    }
}
