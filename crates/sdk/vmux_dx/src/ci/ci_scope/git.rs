use std::error::Error;
use std::ffi::{OsStr, OsString};
use std::path::Path;
use std::process::{Command, Output};

use crate::Result;
use crate::environment::{CommandSpec, EnvVar, Environment};
use crate::execution::Execution;

pub(super) struct GitProbe<'a> {
    root: &'a Path,
    cargo: OsString,
    env: Environment,
}

impl<'a> From<&'a Path> for GitProbe<'a> {
    fn from(root: &'a Path) -> Self {
        let env = Environment::default();
        let cargo = EnvVar::from((&env, "CARGO_BIN"))
            .0
            .map(OsStr::to_os_string)
            .unwrap_or_else(|| OsString::from("cargo"));
        Self { root, cargo, env }
    }
}

pub(super) struct CargoTreeOutput(pub(super) String);

impl TryFrom<(&GitProbe<'_>, &[&str])> for CargoTreeOutput {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((probe, args): (&GitProbe<'_>, &[&str])) -> Result<Self> {
        let mut command = Command::from(CommandSpec(&probe.env, &probe.cargo, probe.root));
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
        let output = Output::try_from(Execution::from(command))?;
        Ok(Self(String::from_utf8(output.stdout)?))
    }
}

pub(super) struct HistoricalBlob(pub(super) Option<Vec<u8>>);

impl TryFrom<(&GitProbe<'_>, &str, &Path, bool)> for HistoricalBlob {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((probe, base, file, strict): (&GitProbe<'_>, &str, &Path, bool)) -> Result<Self> {
        let mut command = Command::from(CommandSpec(&probe.env, "git", probe.root));
        command.args(["ls-tree", "-z", base, "--"]).arg(file);
        let output = Output::try_from(Execution::from(command))?;
        if output.stdout.is_empty() {
            return Ok(Self(None));
        }
        if !matches!(output.stdout.get(..6), Some(b"100644" | b"100755")) {
            if strict {
                return Err("Historical CI manifest must be a regular Git blob".into());
            }
            return Ok(Self(None));
        }
        let path = file.to_str().ok_or(if strict {
            "Invalid historical CI manifest path"
        } else {
            "Invalid historical CI input path"
        })?;
        Ok(Self(Some(
            GitBlob::try_from((probe, format!("{base}:{path}").as_str()))?.0,
        )))
    }
}

pub(super) struct CargoMetadataRecords(pub(super) String);

impl TryFrom<&GitProbe<'_>> for CargoMetadataRecords {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(probe: &GitProbe<'_>) -> Result<Self> {
        let mut command = Command::from(CommandSpec(&probe.env, &probe.cargo, probe.root));
        command.args(["metadata", "--locked", "--no-deps", "--format-version=1"]);
        let metadata = Output::try_from(Execution::from(command))?;
        let mut command = Command::from(CommandSpec(&probe.env, "jq", probe.root));
        command.args([
            "-j",
            r#".packages[] | .name, "\u0000", .manifest_path, "\u0000", ([.dependencies[].name] | join(",")), "\u0000""#,
        ]);
        let output = Output::try_from(Execution::from((command, &metadata.stdout)))?;
        Ok(Self(String::from_utf8(output.stdout)?))
    }
}

pub(super) struct GitBlob(pub(super) Vec<u8>);

impl TryFrom<(&GitProbe<'_>, &str)> for GitBlob {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((probe, spec): (&GitProbe<'_>, &str)) -> Result<Self> {
        let mut command = Command::from(CommandSpec(&probe.env, "git", probe.root));
        command.args(["show", spec]);
        Ok(Self(Output::try_from(Execution::from(command))?.stdout))
    }
}
