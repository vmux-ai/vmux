use std::ffi::OsString;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

use crate::Result;
use crate::execution::Execution;
use crate::tailwind::TailwindPlan;

use super::Native;

impl Native {
    pub(super) fn find_in_path(&self, program: &str) -> Option<PathBuf> {
        let path_env = self.env_get("PATH")?;
        for directory in std::env::split_paths(&path_env) {
            let candidate = directory.join(program);
            if fs::metadata(&candidate).is_ok_and(|metadata| {
                metadata.is_file() && metadata.permissions().mode() & 0o111 != 0
            }) {
                return Some(candidate);
            }
        }
        None
    }

    pub(super) fn configured_tailwind(&self) -> Option<OsString> {
        self.env_get("TAILWINDCSS")
            .filter(|value| !value.is_empty())
            .or_else(|| {
                self.env_get("TAILWINDCSS_BIN")
                    .filter(|value| !value.is_empty())
            })
    }

    pub fn prepare_tailwind(&self) -> Result<OsString> {
        self.resolve_tailwind()
    }

    pub fn resolve_tailwind(&self) -> Result<OsString> {
        if let Some(binary) = self.configured_tailwind() {
            self.env_set("TAILWINDCSS", binary.clone());
            self.env_set("TAILWINDCSS_BIN", binary.clone());
            return Ok(binary);
        }
        if let Some(found) = self.find_in_path("tailwindcss") {
            let path = found.into_os_string();
            self.env_set("TAILWINDCSS", path.clone());
            self.env_set("TAILWINDCSS_BIN", path.clone());
            return Ok(path);
        }
        self.tailwind()?;
        let resolved = self
            .configured_tailwind()
            .unwrap_or_else(|| OsString::from("tailwindcss"));
        self.env_set("TAILWINDCSS", resolved.clone());
        self.env_set("TAILWINDCSS_BIN", resolved.clone());
        Ok(resolved)
    }

    pub fn compile_tailwind(&self, plan: &TailwindPlan) -> Result<Option<OsString>> {
        if self.env_present("VMUX_SKIP_DX_BUILD") {
            return Ok(None);
        }
        let binary = self.resolve_tailwind()?;
        if !plan.target.input.is_file() {
            return Ok(Some(binary));
        }
        if let Some(parent) = plan.target.output.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut command = self.command(&binary);
        command.current_dir(&plan.target.root).args(plan.args());
        Execution::new(command).run()?;
        Ok(Some(binary))
    }
}
