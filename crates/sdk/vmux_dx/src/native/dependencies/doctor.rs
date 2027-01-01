use std::error::Error;
use std::ffi::{OsStr, OsString};
use std::path::PathBuf;
use std::process::{Command, Output};
use std::result;

use super::super::Native;
use super::super::cef::CefManifest;
use crate::Result;
use crate::environment::{CommandSpec, EnvVar};
use crate::execution::Execution;
use crate::platform::Host;
use crate::project_config::{DxProjectConfig, ProjectConfigKind};

pub(crate) struct Doctor(pub(crate) Native);

impl TryFrom<&Doctor> for Vec<(String, result::Result<String, String>)> {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(doctor: &Doctor) -> Result<Self> {
        let config = DxProjectConfig::try_from(&doctor.0.checkout.root).ok();
        let mut tools: Vec<(String, String)> = vec![
            ("CARGO_BIN".into(), "cargo".into()),
            ("RUSTUP_BIN".into(), "rustup".into()),
        ];
        if config.as_ref().is_none_or(|c| {
            (c.project.kind == ProjectConfigKind::Workspace)
                || c.targets.web.is_some()
                || c.targets.mobile.is_some()
        }) {
            tools.push(("DX_BIN".into(), "dx".into()));
        }
        if config.as_ref().is_some_and(|c| bool::from(&c.targets)) {
            tools.push(("CARGO_PACKAGER_BIN".into(), "cargo-packager".into()));
        }
        if let Some(cef) = config
            .as_ref()
            .and_then(|c| c.packaging.as_ref().and_then(|pkg| pkg.cef.as_ref()))
        {
            tools.push((cef.bundle_tool_env.clone(), cef.bundle_tool.clone()));
        }
        let mut results = Self::new();
        for (key, name) in &tools {
            let binary = EnvVar::from((
                &*(doctor
                    .0
                    .environment
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())),
                key.as_str(),
            ))
            .0
            .map(OsStr::to_os_string)
            .unwrap_or_else(|| OsString::from(name));
            let mut command = Command::from(CommandSpec(
                &*(doctor
                    .0
                    .environment
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())),
                &binary,
                &doctor.0.checkout.root,
            ));
            command.arg("--version");
            let status = match Output::try_from(Execution::from((command, false))) {
                Ok(output) if output.status.success() => {
                    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
                }
                _ => Err("missing".into()),
            };
            results.push((name.clone(), status));
        }
        if Host::IS_MACOS
            && config
                .as_ref()
                .and_then(|c| c.packaging.as_ref().and_then(|pkg| pkg.cef.as_ref()))
                .is_some()
        {
            let manifest = CefManifest(doctor.0.clone());
            let framework = PathBuf::try_from(&manifest)?;
            let status = CefManifest::try_from((&doctor.0, framework.as_path()))
                .map(|_| "verified".into())
                .map_err(|e| e.to_string());
            results.push(("CEF".to_owned(), status));
        }
        Ok(results)
    }
}

impl TryFrom<Doctor> for () {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(doctor: Doctor) -> Result<Self> {
        let mut missing = false;
        for (name, status) in Vec::<(String, result::Result<String, String>)>::try_from(&doctor)? {
            match status {
                Ok(detail) => println!("{name}: {detail}"),
                Err(error) => {
                    eprintln!("{name}: {error}");
                    missing = true;
                }
            }
        }
        if missing {
            return Err("Development tools are incomplete".into());
        }
        Ok(())
    }
}
