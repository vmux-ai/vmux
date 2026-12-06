use std::ffi::{OsStr, OsString};
use std::fs;
use std::path::PathBuf;

use super::Native;
use crate::Result;
use crate::project_config::DxProjectConfig;

impl Native {
    pub fn conformance(&mut self) -> Result<()> {
        let config = DxProjectConfig::load(&self.checkout.root)?;
        let conformance = config
            .conformance
            .ok_or("Missing [conformance] section in vmux.toml")?;
        let chrome = self.environment.required("CHROME_BIN")?.to_owned();
        let default = self
            .checkout
            .directory("debug")
            .join(&conformance.desktop_bin);
        let binary = PathBuf::from(self.get("VMUX_BIN", &default));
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
            self.cargo(&args)?;
        } else {
            self.environment
                .required("VMUX_CONFORMANCE_BUILD_PROFILE")?;
            let args: Vec<OsString> = vec![
                "build".into(),
                "-p".into(),
                OsString::from(&conformance.harness_package),
                "--features".into(),
                OsString::from(&conformance.harness_features),
                "--bin".into(),
                OsString::from(&conformance.harness_bin),
            ];
            self.cargo(&args)?;
        }
        let output = self.checkout.target.join("extension-conformance");
        fs::create_dir_all(&output)?;
        let harness = self
            .checkout
            .directory("debug")
            .join(&conformance.harness_bin);
        self.run_command(
            &harness,
            &[
                OsStr::new("capture"),
                OsStr::new("--target"),
                OsStr::new("chrome"),
                OsStr::new("--browser"),
                &chrome,
                OsStr::new("--output"),
                output.join("chrome.json").as_os_str(),
            ],
        )?;
        self.run_command(
            &harness,
            &[
                OsStr::new("capture"),
                OsStr::new("--target"),
                OsStr::new("vmux"),
                OsStr::new("--browser"),
                binary.as_os_str(),
                OsStr::new("--output"),
                output.join("vmux.json").as_os_str(),
            ],
        )?;
        self.run_command(
            &harness,
            &[
                OsStr::new("compare"),
                OsStr::new("--baseline"),
                output.join("chrome.json").as_os_str(),
                OsStr::new("--candidate"),
                output.join("vmux.json").as_os_str(),
            ],
        )
    }
}
