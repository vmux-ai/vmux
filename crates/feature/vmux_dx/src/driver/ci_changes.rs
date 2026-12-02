use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use crate::Result;
use crate::execution::Execution;

pub(crate) struct GitChanges {
    root: PathBuf,
}

impl GitChanges {
    pub(crate) fn new(root: PathBuf) -> Result<Self> {
        Ok(Self {
            root: root.canonicalize()?,
        })
    }

    pub(crate) fn root(&self) -> &Path {
        &self.root
    }

    pub(crate) fn default_base(&self) -> Option<String> {
        std::env::var("VMUX_CI_BASE")
            .ok()
            .filter(|base| !base.is_empty())
    }

    pub(crate) fn merge_base(&self, base: &str, head: &str) -> Result<String> {
        let output = self.git(&["merge-base", "--", base, head])?;
        Ok(String::from_utf8(output.stdout)?.trim().to_owned())
    }

    pub(crate) fn changed_paths(&self, base: &str, head: &str) -> Result<String> {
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

    pub(crate) fn tree_entry(&self, revision: &str, path: &str) -> Result<Vec<u8>> {
        Ok(self.git(&["ls-tree", revision, "--", path])?.stdout)
    }

    pub(crate) fn show_text(&self, revision: &str, path: &str) -> Result<String> {
        let output = self.git(&["show", &format!("{revision}:{path}")])?;
        Ok(String::from_utf8(output.stdout)?)
    }

    pub(crate) fn library_metadata(&self) -> Result<String> {
        let mut command =
            Command::new(std::env::var_os("CARGO_BIN").unwrap_or_else(|| "cargo".into()));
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
        for name in [
            "GIT_DIR",
            "GIT_WORK_TREE",
            "GIT_INDEX_FILE",
            "GIT_COMMON_DIR",
            "GIT_OBJECT_DIRECTORY",
            "GIT_ALTERNATE_OBJECT_DIRECTORIES",
            "GIT_PREFIX",
            "GIT_CONFIG",
            "GIT_CONFIG_PARAMETERS",
            "GIT_CONFIG_COUNT",
            "GIT_SHALLOW_FILE",
        ] {
            command.env_remove(name);
        }
        Execution::new(command).output(None)
    }
}
