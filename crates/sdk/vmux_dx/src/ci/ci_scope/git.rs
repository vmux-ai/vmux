use std::error::Error;
use std::ffi::{OsStr, OsString};
use std::path::Path;

use crate::Result;
use crate::environment::Environment;
use crate::execution::Execution;

pub(super) struct GitProbe<'a> {
    root: &'a Path,
    cargo: OsString,
    env: Environment,
}

impl<'a> GitProbe<'a> {
    pub(super) fn new(root: &'a Path) -> Self {
        let env = Environment::current();
        let cargo = env
            .get("CARGO_BIN")
            .map(OsStr::to_os_string)
            .unwrap_or_else(|| OsString::from("cargo"));
        Self { root, cargo, env }
    }

    pub(super) fn cargo_tree(&self, args: &[&str]) -> Result<String> {
        let mut command = self.env.command(&self.cargo, self.root);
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
            .args(args);
        let output = Execution::new(command).output(None)?;
        Ok(String::from_utf8(output.stdout)?)
    }

    pub(super) fn historical_blob(
        &self,
        base: &str,
        file: &Path,
        strict: bool,
    ) -> Result<Option<Vec<u8>>> {
        let mut command = self.env.command("git", self.root);
        command.args(["ls-tree", "-z", base, "--"]).arg(file);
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
        Ok(Some(
            GitBlob::try_from((self, format!("{base}:{path}").as_str()))?.0,
        ))
    }
}

pub(super) struct CargoMetadataRecords(pub(super) String);

impl TryFrom<&GitProbe<'_>> for CargoMetadataRecords {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(probe: &GitProbe<'_>) -> Result<Self> {
        let mut command = probe.env.command(&probe.cargo, probe.root);
        command.args(["metadata", "--locked", "--no-deps", "--format-version=1"]);
        let metadata = Execution::new(command).output(None)?;
        let mut command = probe.env.command("jq", probe.root);
        command.args([
            "-j",
            r#".packages[] | .name, "\u0000", .manifest_path, "\u0000", ([.dependencies[].name] | join(",")), "\u0000""#,
        ]);
        let output = Execution::new(command).output(Some(&metadata.stdout))?;
        Ok(Self(String::from_utf8(output.stdout)?))
    }
}

pub(super) struct GitBlob(pub(super) Vec<u8>);

impl TryFrom<(&GitProbe<'_>, &str)> for GitBlob {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((probe, spec): (&GitProbe<'_>, &str)) -> Result<Self> {
        let mut command = probe.env.command("git", probe.root);
        command.args(["show", spec]);
        Ok(Self(Execution::new(command).output(None)?.stdout))
    }
}
