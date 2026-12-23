use std::ffi::{OsStr, OsString};
use std::path::PathBuf;

use vmux_job::Job;

use super::{Native, NativeCargo, NativeCommand};
use crate::Result;
use crate::fs_jobs::CreateDirAll;
use crate::project_config::DxProjectConfig;

const CHROME_REPORT: &str = "chrome.json";
const VMUX_REPORT: &str = "vmux.json";

pub(crate) struct ConformanceRunner(pub(crate) Native);

impl ConformanceRunner {
    pub(crate) fn run(&self) -> Result<()> {
        let config = DxProjectConfig::load(&self.0.checkout.root)?;
        let conformance = config
            .conformance
            .ok_or("Missing [conformance] section in vmux.toml")?;
        let chrome = self.0.env_required("CHROME_BIN")?;
        let default = crate::repository::CheckoutDirectory::from((&self.0.checkout, "debug"))
            .0
            .join(&conformance.desktop_bin);
        let binary = PathBuf::from(self.0.get("VMUX_BIN", &default));
        let cargo = NativeCargo(self.0.clone());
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
            cargo.cargo(&args)?;
        } else {
            self.0.env_required("VMUX_CONFORMANCE_BUILD_PROFILE")?;
            let args: Vec<OsString> = vec![
                "build".into(),
                "-p".into(),
                OsString::from(&conformance.harness_package),
                "--features".into(),
                OsString::from(&conformance.harness_features),
                "--bin".into(),
                OsString::from(&conformance.harness_bin),
            ];
            cargo.cargo(&args)?;
        }
        let output = self.0.checkout.target.join("extension-conformance");
        CreateDirAll(output.clone()).run()?;
        let harness = crate::repository::CheckoutDirectory::from((&self.0.checkout, "debug"))
            .0
            .join(&conformance.harness_bin);
        let chrome_report = output.join(CHROME_REPORT);
        let vmux_report = output.join(VMUX_REPORT);
        let command = NativeCommand(self.0.clone());
        command.run(
            &harness,
            &[
                OsStr::new("capture"),
                OsStr::new("--target"),
                OsStr::new("chrome"),
                OsStr::new("--browser"),
                &chrome,
                OsStr::new("--output"),
                chrome_report.as_os_str(),
            ],
        )?;
        command.run(
            &harness,
            &[
                OsStr::new("capture"),
                OsStr::new("--target"),
                OsStr::new("vmux"),
                OsStr::new("--browser"),
                binary.as_os_str(),
                OsStr::new("--output"),
                vmux_report.as_os_str(),
            ],
        )?;
        command.run(
            &harness,
            &[
                OsStr::new("compare"),
                OsStr::new("--baseline"),
                chrome_report.as_os_str(),
                OsStr::new("--candidate"),
                vmux_report.as_os_str(),
            ],
        )
    }
}
