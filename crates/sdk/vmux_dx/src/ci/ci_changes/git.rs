use std::error::Error;
use std::ffi::OsStr;
use std::path::PathBuf;
use std::process::{Command, Output};

use vmux_job::process::GitEnv;

use crate::Result;
use crate::environment::{CommandSpec, EnvVar, Environment};
use crate::execution::Execution;

pub(super) struct GitChanges {
    pub(super) root: PathBuf,
    pub(super) env: Environment,
}

impl TryFrom<PathBuf> for GitChanges {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(root: PathBuf) -> Result<Self> {
        Ok(Self {
            root: root.canonicalize()?,
            env: Environment::default(),
        })
    }
}

pub(super) struct TreeEntry(pub(super) Vec<u8>);

impl TryFrom<(&GitChanges, &str, &str)> for TreeEntry {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((git, revision, path): (&GitChanges, &str, &str)) -> Result<Self> {
        Ok(Self(
            GitCommandOutput::try_from((git, ["ls-tree", revision, "--", path].as_slice()))?
                .0
                .stdout,
        ))
    }
}

pub(super) struct RevisionText(pub(super) String);

impl TryFrom<(&GitChanges, &str, &str)> for RevisionText {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((git, revision, path): (&GitChanges, &str, &str)) -> Result<Self> {
        let spec = format!("{revision}:{path}");
        let output = GitCommandOutput::try_from((git, ["show", spec.as_str()].as_slice()))?.0;
        Ok(Self(String::from_utf8(output.stdout)?))
    }
}

struct GitCommandOutput(Output);

impl TryFrom<(&GitChanges, &[&str])> for GitCommandOutput {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((git, args): (&GitChanges, &[&str])) -> Result<Self> {
        let mut command = GitEnv::from(Command::from(CommandSpec(&git.env, "git", &git.root))).0;
        command.args(args);
        Ok(Self(Output::try_from(Execution::from(command))?))
    }
}

pub(super) struct MergeBase(pub(super) String);

impl TryFrom<(&GitChanges, &str, &str)> for MergeBase {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((git, base, head): (&GitChanges, &str, &str)) -> Result<Self> {
        let output =
            GitCommandOutput::try_from((git, ["merge-base", "--", base, head].as_slice()))?.0;
        Ok(Self(String::from_utf8(output.stdout)?.trim().to_owned()))
    }
}

pub(super) struct ChangedPaths(pub(super) String);

impl TryFrom<(&GitChanges, &str, &str)> for ChangedPaths {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((git, base, head): (&GitChanges, &str, &str)) -> Result<Self> {
        let output = GitCommandOutput::try_from((
            git,
            [
                "diff",
                "--name-only",
                "--no-renames",
                "-z",
                base,
                head,
                "--",
            ]
            .as_slice(),
        ))?
        .0;
        Ok(Self(String::from_utf8(output.stdout)?))
    }
}

pub(super) struct LibraryMetadata(pub(super) String);

impl TryFrom<&GitChanges> for LibraryMetadata {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(git: &GitChanges) -> Result<Self> {
        let cargo = EnvVar::from((&git.env, "CARGO_BIN"))
            .0
            .unwrap_or_else(|| OsStr::new("cargo"));
        let mut command = Command::from(CommandSpec(&git.env, cargo, &git.root));
        command.args(["metadata", "--locked", "--no-deps", "--format-version=1"]);
        let metadata = Output::try_from(Execution::from(command))?;
        let mut command = Command::from(CommandSpec(&git.env, "jq", &git.root));
        command.args(["-j", r#".packages[] | .manifest_path as $manifest | .targets[] | select(any(.kind[]; . == "lib" or . == "proc-macro")) | $manifest, "\u0000", .src_path, "\u0000""#]);
        let output = Output::try_from(Execution::from((command, &metadata.stdout)))?;
        Ok(Self(String::from_utf8(output.stdout)?))
    }
}
