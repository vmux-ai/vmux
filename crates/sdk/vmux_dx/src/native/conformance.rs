use std::error::Error;
use std::ffi::{OsStr, OsString};
use std::path::PathBuf;

use super::{Native, NativeCargo, NativeEnvRequired, NativeRun};
use crate::Result;
use crate::environment::EnvVar;
use crate::fs_jobs::CreateDirAll;
use crate::project_config::DxProjectConfig;

const CHROME_REPORT: &str = "chrome.json";
const VMUX_REPORT: &str = "vmux.json";

pub(crate) struct ConformanceRunner;

impl TryFrom<Native> for ConformanceRunner {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(native: Native) -> Result<Self> {
        let config = DxProjectConfig::try_from(&native.checkout.root)?;
        let conformance = config
            .conformance
            .ok_or("Missing [conformance] section in vmux.toml")?;
        let chrome = NativeEnvRequired::try_from((&native, "CHROME_BIN"))?.0;
        let default = crate::repository::CheckoutDirectory::from((&native.checkout, "debug"))
            .0
            .join(&conformance.desktop_bin);
        let binary = PathBuf::from(
            EnvVar::from((
                &*(native.environment.lock().unwrap_or_else(|p| p.into_inner())),
                "VMUX_BIN",
            ))
            .0
            .map(OsStr::to_os_string)
            .unwrap_or_else(|| OsString::from(&default)),
        );
        if binary == default {
            let mut args: Vec<OsString> = vec!["build".into()];
            for pkg in &conformance.build_packages {
                args.extend(["-p".into(), OsString::from(pkg)]);
            }
            if !conformance.build_features.is_empty() {
                args.extend([
                    "--features".into(),
                    OsString::from(&conformance.build_features),
                ]);
            }
            <()>::try_from(NativeCargo::Cargo(native.clone(), &args))?;
        } else {
            NativeEnvRequired::try_from((&native, "VMUX_CONFORMANCE_BUILD_PROFILE"))?;
            let args: Vec<OsString> = vec![
                "build".into(),
                "-p".into(),
                OsString::from(&conformance.harness_package),
                "--features".into(),
                OsString::from(&conformance.harness_features),
                "--bin".into(),
                OsString::from(&conformance.harness_bin),
            ];
            <()>::try_from(NativeCargo::Cargo(native.clone(), &args))?;
        }
        let output = native.checkout.target.join("extension-conformance");
        CreateDirAll::try_from(output.clone())?;
        let harness = crate::repository::CheckoutDirectory::from((&native.checkout, "debug"))
            .0
            .join(&conformance.harness_bin);
        let chrome_report = output.join(CHROME_REPORT);
        let vmux_report = output.join(VMUX_REPORT);
        NativeRun::try_from((
            &native,
            harness.as_os_str(),
            [
                OsStr::new("capture"),
                OsStr::new("--target"),
                OsStr::new("chrome"),
                OsStr::new("--browser"),
                &chrome,
                OsStr::new("--output"),
                chrome_report.as_os_str(),
            ]
            .as_slice(),
        ))?;
        NativeRun::try_from((
            &native,
            harness.as_os_str(),
            [
                OsStr::new("capture"),
                OsStr::new("--target"),
                OsStr::new("vmux"),
                OsStr::new("--browser"),
                binary.as_os_str(),
                OsStr::new("--output"),
                vmux_report.as_os_str(),
            ]
            .as_slice(),
        ))?;
        NativeRun::try_from((
            &native,
            harness.as_os_str(),
            [
                OsStr::new("compare"),
                OsStr::new("--baseline"),
                chrome_report.as_os_str(),
                OsStr::new("--candidate"),
                vmux_report.as_os_str(),
            ]
            .as_slice(),
        ))?;
        Ok(Self)
    }
}
