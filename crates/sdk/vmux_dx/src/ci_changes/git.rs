use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use crate::Result;
use crate::environment::Environment;
use crate::execution::Execution;

pub(super) struct GitChanges {
    root: PathBuf,
    env: Environment,
}

impl GitChanges {
    pub(super) fn new(root: PathBuf) -> Result<Self> {
        Ok(Self {
            root: root.canonicalize()?,
            env: Environment::current(),
        })
    }

    pub(super) fn root(&self) -> &Path {
        &self.root
    }

    pub(super) fn default_base(&self) -> Option<String> {
        self.env
            .get("VMUX_CI_BASE")
            .and_then(OsStr::to_str)
            .filter(|base| !base.is_empty())
            .map(str::to_owned)
    }

    pub(super) fn merge_base(&self, base: &str, head: &str) -> Result<String> {
        let output = self.git(&["merge-base", "--", base, head])?;
        Ok(String::from_utf8(output.stdout)?.trim().to_owned())
    }

    pub(super) fn changed_paths(&self, base: &str, head: &str) -> Result<String> {
        let output = self.git(&[
            "diff",
            "--name-only",
            "--no-renames",
            "-z",
            base,
            head,
            "--",
        ])?;
        Ok(String::from_utf8(output.stdout)?)
    }

    pub(super) fn tree_entry(&self, revision: &str, path: &str) -> Result<Vec<u8>> {
        Ok(self.git(&["ls-tree", revision, "--", path])?.stdout)
    }

    pub(super) fn show_text(&self, revision: &str, path: &str) -> Result<String> {
        let output = self.git(&["show", &format!("{revision}:{path}")])?;
        Ok(String::from_utf8(output.stdout)?)
    }

    pub(super) fn library_metadata(&self) -> Result<String> {
        let cargo = self
            .env
            .get("CARGO_BIN")
            .unwrap_or_else(|| OsStr::new("cargo"));
        let mut command = Command::new(cargo);
        command
            .args(["metadata", "--locked", "--no-deps", "--format-version=1"])
            .current_dir(&self.root);
        let metadata = Execution::new(command).output(None)?;
        let mut command = Command::new("jq");
        command.args(["-j", r#".packages[] | .manifest_path as $manifest | .targets[] | select(any(.kind[]; . == "lib" or . == "proc-macro")) | $manifest, "\u0000", .src_path, "\u0000""#]);
        let output = Execution::new(command).output(Some(&metadata.stdout))?;
        Ok(String::from_utf8(output.stdout)?)
    }

    fn git(&self, args: &[&str]) -> Result<Output> {
        let mut command = Command::new("git");
        command.args(args).current_dir(&self.root);
        vmux_job::process::GitEnv::scrub(&mut command);
        Execution::new(command).output(None)
    }
}
