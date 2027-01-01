use std::error::Error;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use crate::Result;
use crate::environment::{CommandSpec, EnvVar, Environment};
use crate::execution::Execution;

pub(super) struct Comparison {
    base: Option<OsString>,
    head: OsString,
}

impl TryFrom<&[OsString]> for Comparison {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(args: &[OsString]) -> Result<Self> {
        let environment = Environment::default();
        let mut comparison = Self {
            base: EnvVar::from((&environment, "VMUX_CI_BASE"))
                .0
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
}

pub(super) struct ComparisonFiles(pub(super) Option<(String, Vec<PathBuf>)>);

impl TryFrom<(&Comparison, &Path)> for ComparisonFiles {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((comparison, root): (&Comparison, &Path)) -> Result<Self> {
        let Some(base) = &comparison.base else {
            return Ok(Self(None));
        };
        let env = Environment::default();
        let mut command = Command::from(CommandSpec(&env, "git", root));
        command
            .args(["merge-base", "--"])
            .arg(base)
            .arg(&comparison.head);
        let output = Output::try_from(Execution::from(command))?;
        let base = String::from_utf8(output.stdout)?;
        let mut command = Command::from(CommandSpec(&env, "git", root));
        command
            .args(["diff", "--name-only", "--no-renames", "-z"])
            .arg(base.trim())
            .arg(&comparison.head)
            .arg("--");
        let output = Output::try_from(Execution::from(command))?;
        let paths = String::from_utf8(output.stdout)?;
        let mut files = Vec::new();
        for path in paths.split('\0') {
            if !path.is_empty() {
                files.push(PathBuf::from(path));
            }
        }
        Ok(Self(Some((base.trim().to_owned(), files))))
    }
}

#[cfg(test)]
impl Comparison {
    pub(super) fn parse(args: &[OsString]) -> Result<Self> {
        Self::try_from(args)
    }

    pub(super) fn files(&self, root: &Path) -> Result<Option<(String, Vec<PathBuf>)>> {
        Ok(ComparisonFiles::try_from((self, root))?.0)
    }
}
