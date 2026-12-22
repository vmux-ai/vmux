use std::ffi::OsString;
use std::path::PathBuf;

use vmux_job::Job;

use super::Native;
use super::dependencies::TailwindInstaller;
use crate::Result;
use crate::execution::Execution;
use crate::fs_jobs::{CreateDirAll, ReadMetadata};
use crate::platform::{DxPlatform, Host};
use crate::tailwind::TailwindPlan;

pub(crate) struct NativeTailwind(pub(crate) Native);

impl NativeTailwind {
    pub(crate) fn find_in_path(&self, program: &str) -> Option<PathBuf> {
        let path_env = self.0.env_get("PATH")?;
        for directory in std::env::split_paths(&path_env) {
            let candidate = directory.join(program);
            if ReadMetadata(candidate.clone())
                .run()
                .is_ok_and(|metadata| metadata.is_file() && Host::is_executable(&metadata))
            {
                return Some(candidate);
            }
        }
        None
    }

    pub(crate) fn configured(&self) -> Option<OsString> {
        self.0
            .env_get("TAILWINDCSS")
            .filter(|value| !value.is_empty())
            .or_else(|| {
                self.0
                    .env_get("TAILWINDCSS_BIN")
                    .filter(|value| !value.is_empty())
            })
    }

    pub(crate) fn prepare(&self) -> Result<OsString> {
        self.resolve()
    }

    pub(crate) fn resolve(&self) -> Result<OsString> {
        if let Some(binary) = self.configured() {
            self.0.env_set("TAILWINDCSS", binary.clone());
            self.0.env_set("TAILWINDCSS_BIN", binary.clone());
            return Ok(binary);
        }
        if let Some(found) = self.find_in_path("tailwindcss") {
            let path = found.into_os_string();
            self.0.env_set("TAILWINDCSS", path.clone());
            self.0.env_set("TAILWINDCSS_BIN", path.clone());
            return Ok(path);
        }
        TailwindInstaller(self.0.clone()).install()?;
        let resolved = self
            .configured()
            .unwrap_or_else(|| OsString::from("tailwindcss"));
        self.0.env_set("TAILWINDCSS", resolved.clone());
        self.0.env_set("TAILWINDCSS_BIN", resolved.clone());
        Ok(resolved)
    }

    pub(crate) fn compile(&self, plan: &TailwindPlan) -> Result<Option<OsString>> {
        if self.0.env_present("VMUX_SKIP_DX_BUILD") {
            return Ok(None);
        }
        let binary = self.resolve()?;
        if !plan.target.input.is_file() {
            return Ok(Some(binary));
        }
        if let Some(parent) = plan.target.output.parent() {
            CreateDirAll(parent.to_path_buf()).run()?;
        }
        let mut command = self.0.command(&binary);
        command.current_dir(&plan.target.root).args(plan.args());
        Execution::new(command).run()?;
        Ok(Some(binary))
    }
}
