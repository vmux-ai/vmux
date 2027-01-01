use std::env;
use std::error::Error;
use std::ffi::OsString;

use super::dependencies::TailwindInstaller;
use super::{Native, NativeEnvPresent, NativeEnvValue};
use crate::Result;
use crate::environment::CommandSpec;
use crate::execution::Execution;
use crate::fs_jobs::{CreateDirAll, ReadMetadata};
use crate::platform::ExecutableFile;
use crate::tailwind::TailwindPlan;
use std::process::Command;

pub struct NativeTailwind(pub Native);

impl From<&NativeTailwind> for Option<OsString> {
    fn from(tailwind: &NativeTailwind) -> Self {
        NativeEnvValue::from((&tailwind.0, "TAILWINDCSS"))
            .0
            .filter(|value| !value.is_empty())
            .or_else(|| {
                NativeEnvValue::from((&tailwind.0, "TAILWINDCSS_BIN"))
                    .0
                    .filter(|value| !value.is_empty())
            })
    }
}

impl TryFrom<&NativeTailwind> for OsString {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(tailwind: &NativeTailwind) -> Result<Self> {
        if let Some(binary) = Option::<Self>::from(tailwind) {
            tailwind
                .0
                .environment
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .values
                .insert(("TAILWINDCSS").into(), binary.clone());
            tailwind
                .0
                .environment
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .values
                .insert(("TAILWINDCSS_BIN").into(), binary.clone());
            return Ok(binary);
        }
        if let Some(path_env) = NativeEnvValue::from((&tailwind.0, "PATH")).0 {
            for directory in env::split_paths(&path_env) {
                let candidate = directory.join("tailwindcss");
                if ReadMetadata::try_from(candidate.clone()).is_ok_and(|metadata| {
                    metadata.0.is_file() && ExecutableFile::from(&metadata.0).0
                }) {
                    let path = candidate.into_os_string();
                    tailwind
                        .0
                        .environment
                        .lock()
                        .unwrap_or_else(|p| p.into_inner())
                        .values
                        .insert(("TAILWINDCSS").into(), path.clone());
                    tailwind
                        .0
                        .environment
                        .lock()
                        .unwrap_or_else(|p| p.into_inner())
                        .values
                        .insert(("TAILWINDCSS_BIN").into(), path.clone());
                    return Ok(path);
                }
            }
        }
        TailwindInstaller::try_from(&tailwind.0)?;
        let resolved = Option::<Self>::from(tailwind).unwrap_or_else(|| Self::from("tailwindcss"));
        tailwind
            .0
            .environment
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .values
            .insert(("TAILWINDCSS").into(), resolved.clone());
        tailwind
            .0
            .environment
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .values
            .insert(("TAILWINDCSS_BIN").into(), resolved.clone());
        Ok(resolved)
    }
}

impl TryFrom<(&Native, &TailwindPlan)> for NativeTailwind {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((native, plan): (&Native, &TailwindPlan)) -> Result<Self> {
        let runner = Self(native.clone());
        if NativeEnvPresent::from((native, "VMUX_SKIP_DX_BUILD")).0 {
            return Ok(runner);
        }
        let binary = OsString::try_from(&runner)?;
        if !plan.target.input.is_file() {
            return Ok(runner);
        }
        if let Some(parent) = plan.target.output.parent() {
            CreateDirAll::try_from(parent.to_path_buf())?;
        }
        let mut command = Command::from(CommandSpec(
            &*(native.environment.lock().unwrap_or_else(|p| p.into_inner())),
            &binary,
            &native.checkout.root,
        ));
        command
            .current_dir(&plan.target.root)
            .args(Vec::<OsString>::from(plan));
        <()>::try_from(Execution::from(command))?;
        Ok(runner)
    }
}
