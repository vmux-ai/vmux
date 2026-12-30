use std::env;
use std::ffi::OsString;

use super::dependencies::TailwindInstaller;
use super::{Native, NativeEnvPresent, NativeEnvValue};
use crate::Result;
use crate::execution::Execution;
use crate::fs_jobs::{CreateDirAll, ReadMetadata};
use crate::platform::ExecutableFile;
use crate::tailwind::TailwindPlan;

pub struct NativeTailwind(pub Native);

impl NativeTailwind {
    pub(crate) fn configured(&self) -> Option<OsString> {
        NativeEnvValue::from((&self.0, "TAILWINDCSS"))
            .0
            .filter(|value| !value.is_empty())
            .or_else(|| {
                NativeEnvValue::from((&self.0, "TAILWINDCSS_BIN"))
                    .0
                    .filter(|value| !value.is_empty())
            })
    }

    pub fn prepare(&self) -> Result<OsString> {
        if let Some(binary) = self.configured() {
            self.0.env_set("TAILWINDCSS", binary.clone());
            self.0.env_set("TAILWINDCSS_BIN", binary.clone());
            return Ok(binary);
        }
        if let Some(path_env) = NativeEnvValue::from((&self.0, "PATH")).0 {
            for directory in env::split_paths(&path_env) {
                let candidate = directory.join("tailwindcss");
                if ReadMetadata::try_from(candidate.clone()).is_ok_and(|metadata| {
                    metadata.0.is_file() && ExecutableFile::from(&metadata.0).0
                }) {
                    let path = candidate.into_os_string();
                    self.0.env_set("TAILWINDCSS", path.clone());
                    self.0.env_set("TAILWINDCSS_BIN", path.clone());
                    return Ok(path);
                }
            }
        }
        TailwindInstaller::try_from(&self.0)?;
        let resolved = self
            .configured()
            .unwrap_or_else(|| OsString::from("tailwindcss"));
        self.0.env_set("TAILWINDCSS", resolved.clone());
        self.0.env_set("TAILWINDCSS_BIN", resolved.clone());
        Ok(resolved)
    }

    pub fn compile(&self, plan: &TailwindPlan) -> Result<Option<OsString>> {
        if NativeEnvPresent::from((&self.0, "VMUX_SKIP_DX_BUILD")).0 {
            return Ok(None);
        }
        let binary = self.prepare()?;
        if !plan.target.input.is_file() {
            return Ok(Some(binary));
        }
        if let Some(parent) = plan.target.output.parent() {
            CreateDirAll::try_from(parent.to_path_buf())?;
        }
        let mut command = self.0.command(&binary);
        command.current_dir(&plan.target.root).args(plan.args());
        Execution::new(command).run()?;
        Ok(Some(binary))
    }
}
