use super::super::Native;
use super::super::cef::CefManifest;
use crate::Result;
use crate::execution::Execution;
use crate::platform::{DxPlatform, Host};
use crate::project_config::DxProjectConfig;

pub(crate) struct Doctor(pub(crate) Native);

impl Doctor {
    pub(crate) fn checks(&self) -> Result<Vec<(String, std::result::Result<String, String>)>> {
        let config = DxProjectConfig::load(&self.0.checkout.root).ok();
        let mut tools: Vec<(String, String)> = vec![
            ("CARGO_BIN".into(), "cargo".into()),
            ("RUSTUP_BIN".into(), "rustup".into()),
        ];
        if config.as_ref().is_none_or(|c| {
            (c.project.kind == crate::project_config::ProjectConfigKind::Workspace)
                || c.targets.web.is_some()
                || c.targets.mobile.is_some()
        }) {
            tools.push(("DX_BIN".into(), "dx".into()));
        }
        if config
            .as_ref()
            .is_some_and(|c| c.targets.uses_macos_app_bundle())
        {
            tools.push(("CARGO_PACKAGER_BIN".into(), "cargo-packager".into()));
        }
        if let Some(cef) = config
            .as_ref()
            .and_then(|c| c.packaging.as_ref().and_then(|pkg| pkg.cef.as_ref()))
        {
            tools.push((cef.bundle_tool_env.clone(), cef.bundle_tool.clone()));
        }
        let mut results = Vec::new();
        for (key, name) in &tools {
            let binary = self.0.get(key, name);
            let mut command = self.0.command(&binary);
            command.arg("--version");
            let status = match Execution::new(command).output_any(None) {
                Ok(output) if output.status.success() => {
                    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
                }
                _ => Err("missing".into()),
            };
            results.push((name.clone(), status));
        }
        if Host::is_macos()
            && config
                .as_ref()
                .and_then(|c| c.packaging.as_ref().and_then(|pkg| pkg.cef.as_ref()))
                .is_some()
        {
            let manifest = CefManifest(self.0.clone());
            let status = manifest
                .validate(&manifest.framework()?)
                .map(|()| "verified".into())
                .map_err(|e| e.to_string());
            results.push(("CEF".to_owned(), status));
        }
        Ok(results)
    }

    pub(crate) fn run(&self) -> Result<()> {
        let mut missing = false;
        for (name, status) in self.checks()? {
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
