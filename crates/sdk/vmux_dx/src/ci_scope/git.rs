use std::ffi::{OsStr, OsString};
use std::path::Path;
use std::process::Command;

use crate::Result;
use crate::environment::Environment;
use crate::execution::Execution;

pub(super) struct GitProbe<'a> {
    root: &'a Path,
    cargo: OsString,
}

impl<'a> GitProbe<'a> {
    pub(super) fn new(root: &'a Path) -> Self {
        let cargo = Environment::current()
            .get("CARGO_BIN")
            .map(OsStr::to_os_string)
            .unwrap_or_else(|| OsString::from("cargo"));
        Self { root, cargo }
    }

    pub(super) fn cargo_metadata(&self) -> Result<String> {
        let mut command = Command::new(&self.cargo);
        command
            .args(["metadata", "--locked", "--no-deps", "--format-version=1"])
            .current_dir(self.root);
        let metadata = Execution::new(command).output(None)?;
        let mut command = Command::new("jq");
        command.args([
            "-j",
            r#".packages[] | .name, "\u0000", .manifest_path, "\u0000", ([.dependencies[].name] | join(",")), "\u0000""#,
        ]);
        let output = Execution::new(command).output(Some(&metadata.stdout))?;
        Ok(String::from_utf8(output.stdout)?)
    }

    pub(super) fn cargo_tree(&self, args: &[&str]) -> Result<String> {
        let mut command = Command::new(&self.cargo);
        command
            .args([
                "tree",
                "--locked",
                "--target",
                "x86_64-unknown-linux-gnu",
                "--prefix",
                "none",
                "--format",
                "{p}",
            ])
            .args(args)
            .current_dir(self.root);
        let output = Execution::new(command).output(None)?;
        Ok(String::from_utf8(output.stdout)?)
    }

    pub(super) fn show(&self, spec: &str) -> Result<Vec<u8>> {
        let mut command = Command::new("git");
        command.args(["show", spec]).current_dir(self.root);
        Ok(Execution::new(command).output(None)?.stdout)
    }

    pub(super) fn historical_blob(
        &self,
        base: &str,
        file: &Path,
        strict: bool,
    ) -> Result<Option<Vec<u8>>> {
        let mut command = Command::new("git");
        command
            .args(["ls-tree", "-z", base, "--"])
            .arg(file)
            .current_dir(self.root);
        let output = Execution::new(command).output(None)?;
        if output.stdout.is_empty() {
            return Ok(None);
        }
        if !matches!(output.stdout.get(..6), Some(b"100644" | b"100755")) {
            if strict {
                return Err("Historical CI manifest must be a regular Git blob".into());
            }
            return Ok(None);
        }
        let path = file.to_str().ok_or(if strict {
            "Invalid historical CI manifest path"
        } else {
            "Invalid historical CI input path"
        })?;
        Ok(Some(self.show(&format!("{base}:{path}"))?))
    }
}
