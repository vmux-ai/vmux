use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use vmux_path::BoundedFile;

use super::super::dependencies::ToolProbe;
use super::super::{Native, NativeCommand};
use super::MAX_CEF_TEXT_BYTES;
use crate::Result;
use crate::execution::Execution;

pub(super) struct DepotTools(pub(super) Native);

impl DepotTools {
    pub(super) fn bootstrap(
        &self,
        build: &Path,
        cef_commit: &str,
        depot_commit: &str,
    ) -> Result<(PathBuf, PathBuf, OsString)> {
        let automate = build.join("automate-git.py");
        let depot = build.join("depot_tools");
        ToolProbe(self.0.clone()).download(
            &format!("https://raw.githubusercontent.com/chromiumembedded/cef/{cef_commit}/tools/automate/automate-git.py"),
            &automate,
        )?;
        self.0.env_set("GIT_LFS_SKIP_SMUDGE", "1");
        if !depot.join(".git").is_dir() {
            NativeCommand(self.0.clone()).run(
                "git",
                &[
                    OsStr::new("clone"),
                    OsStr::new("https://chromium.googlesource.com/chromium/tools/depot_tools.git"),
                    depot.as_os_str(),
                ],
            )?;
        }
        let git = DepotGit(self.0.clone());
        git.git_at(&depot, &["fetch", "origin", depot_commit])?;
        git.git_at(&depot, &["checkout", "--force", depot_commit])?;
        let manifest = depot.join(if depot.join(".bleeding_edge").exists() {
            "bootstrap/manifest_bleeding_edge.txt"
        } else {
            "bootstrap/manifest.txt"
        });
        let manifest_text =
            BoundedFile::read_following_symlinks_to_string(&manifest, MAX_CEF_TEXT_BYTES)?;
        let mut python_version = None;
        for line in manifest_text.lines() {
            if !line.starts_with('#')
                && line.contains("cpython3/")
                && let Some((_, version)) = line.split_once("version:")
            {
                python_version = Some(version.split_whitespace().collect::<String>());
            }
        }
        let bootstrap = format!(
            "bootstrap-{}_bin",
            python_version.ok_or("CIPD manifest has no Python version")?
        );
        let mut cipd = self.0.env_command(depot.join("cipd"), &depot);
        cipd.args(["ensure", "-log-level", "warning", "-ensure-file"])
            .arg(&manifest)
            .arg("-root")
            .arg(&bootstrap);
        Execution::new(cipd).run()?;
        let mut bootstrap_command = self
            .0
            .env_command(depot.join(&bootstrap).join("python3/bin/python3"), &depot);
        bootstrap_command
            .arg(depot.join("bootstrap/bootstrap.py"))
            .arg("--bootstrap-name")
            .arg(&bootstrap);
        Execution::new(bootstrap_command).run()?;
        let python_rel = BoundedFile::read_following_symlinks_to_string(
            depot.join("python3_bin_reldir.txt"),
            MAX_CEF_TEXT_BYTES,
        )?;
        let python = depot.join(python_rel.trim());
        let old_path = self.0.env_required("PATH")?;
        self.0.env_set(
            "PATH",
            format!(
                "{}:{}:{}",
                python.display(),
                depot.display(),
                old_path.to_string_lossy()
            ),
        );
        self.0.env_set("PYTHONPATH", depot.as_os_str());
        self.0.env_set(
            "VPYTHON_BYPASS",
            "manually managed python not supported by chrome operations",
        );
        self.0.env_set("DEPOT_TOOLS_UPDATE", "0");
        Ok((automate, depot, old_path))
    }
}

pub(super) struct DepotGit(pub(super) Native);

impl DepotGit {
    pub(super) fn git_at(&self, root: &Path, args: &[&str]) -> Result<()> {
        let mut command = self.0.env_command("git", root);
        command.args(args);
        Execution::new(command).run()
    }

    pub(super) fn patch(&self, root: &Path, path: &Path, reverse: bool) -> Result<()> {
        let mut command = self.0.env_command("git", root);
        command.args(["apply", "--reverse", "--check"]).arg(path);
        let applied = Execution::new(command).output_any(None)?.status.success();
        if reverse && !applied || !reverse && applied {
            return Ok(());
        }
        let mut command = self.0.env_command("git", root);
        command.arg("apply");
        if reverse {
            command.arg("--reverse");
        }
        command.arg(path);
        Execution::new(command).run()
    }
}
