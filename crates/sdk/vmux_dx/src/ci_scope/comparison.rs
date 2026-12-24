use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::Result;
use crate::environment::Environment;
use crate::execution::Execution;

pub(super) struct Comparison {
    base: Option<OsString>,
    head: OsString,
}

impl Comparison {
    pub(super) fn parse(args: &[OsString]) -> Result<Self> {
        let environment = Environment::current();
        let mut comparison = Self {
            base: environment
                .get("VMUX_CI_BASE")
                .filter(|base| !base.is_empty())
                .map(OsStr::to_os_string),
            head: "HEAD".into(),
        };
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            let value = args.next().ok_or("Missing CI comparison reference")?;
            if value.is_empty() || value.to_string_lossy().starts_with('-') {
                return Err("Invalid CI comparison reference".into());
            }
            match arg.to_str() {
                Some("--base") => comparison.base = Some(value.clone()),
                Some("--head") => comparison.head = value.clone(),
                _ => return Err(format!("Unknown CI scope argument: {arg:?}").into()),
            }
        }
        Ok(comparison)
    }

    pub(super) fn files(&self, root: &Path) -> Result<Option<(String, Vec<PathBuf>)>> {
        let Some(base) = &self.base else {
            return Ok(None);
        };
        let mut command = Command::new("git");
        command
            .args(["merge-base", "--"])
            .arg(base)
            .arg(&self.head)
            .current_dir(root);
        let output = Execution::new(command).output(None)?;
        let base = String::from_utf8(output.stdout)?;
        let mut command = Command::new("git");
        command
            .args(["diff", "--name-only", "--no-renames", "-z"])
            .arg(base.trim())
            .arg(&self.head)
            .arg("--")
            .current_dir(root);
        let output = Execution::new(command).output(None)?;
        let paths = String::from_utf8(output.stdout)?;
        let mut files = Vec::new();
        for path in paths.split('\0') {
            if !path.is_empty() {
                files.push(PathBuf::from(path));
            }
        }
        Ok(Some((base.trim().to_owned(), files)))
    }
}
