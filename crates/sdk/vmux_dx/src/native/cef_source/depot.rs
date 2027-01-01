use std::error::Error;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use vmux_path::BoundedFile;

use super::super::dependencies::DownloadedTool;
use super::super::{Native, NativeEnvRequired, NativeRun};
use super::MAX_CEF_TEXT_BYTES;
use crate::Result;
use crate::environment::CommandSpec;
use crate::execution::Execution;

pub(super) struct BootstrappedDepotTools(
    pub(super) PathBuf,
    pub(super) PathBuf,
    pub(super) OsString,
);

impl TryFrom<(&Native, &Path, &str, &str)> for BootstrappedDepotTools {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(
        (native, build, cef_commit, depot_commit): (&Native, &Path, &str, &str),
    ) -> Result<Self> {
        let automate = build.join("automate-git.py");
        let depot = build.join("depot_tools");
        let url = format!(
            "https://raw.githubusercontent.com/chromiumembedded/cef/{cef_commit}/tools/automate/automate-git.py"
        );
        DownloadedTool::try_from((native, url.as_str(), automate.as_path()))?;
        native
            .environment
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .values
            .insert(("GIT_LFS_SKIP_SMUDGE").into(), ("1").into());
        if !depot.join(".git").is_dir() {
            NativeRun::try_from((
                native,
                OsStr::new("git"),
                [
                    OsStr::new("clone"),
                    OsStr::new("https://chromium.googlesource.com/chromium/tools/depot_tools.git"),
                    depot.as_os_str(),
                ]
                .as_slice(),
            ))?;
        }
        DepotGitCommand::try_from((
            native,
            depot.as_path(),
            ["fetch", "origin", depot_commit].as_slice(),
        ))?;
        DepotGitCommand::try_from((
            native,
            depot.as_path(),
            ["checkout", "--force", depot_commit].as_slice(),
        ))?;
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
        let cmd = |prog: PathBuf| {
            let env = native.environment.lock().unwrap_or_else(|p| p.into_inner());
            Command::from(CommandSpec(&*env, prog, &depot))
        };
        let mut cipd = cmd(depot.join("cipd"));
        cipd.args(["ensure", "-log-level", "warning", "-ensure-file"])
            .arg(&manifest)
            .arg("-root")
            .arg(&bootstrap);
        <()>::try_from(Execution::from(cipd))?;
        let mut bootstrap_command = cmd(depot.join(&bootstrap).join("python3/bin/python3"));
        bootstrap_command
            .arg(depot.join("bootstrap/bootstrap.py"))
            .arg("--bootstrap-name")
            .arg(&bootstrap);
        <()>::try_from(Execution::from(bootstrap_command))?;
        let python_rel = BoundedFile::read_following_symlinks_to_string(
            depot.join("python3_bin_reldir.txt"),
            MAX_CEF_TEXT_BYTES,
        )?;
        let python = depot.join(python_rel.trim());
        let old_path = NativeEnvRequired::try_from((native, "PATH"))?.0;
        {
            let mut env = native.environment.lock().unwrap_or_else(|p| p.into_inner());
            let new_path = format!(
                "{}:{}:{}",
                python.display(),
                depot.display(),
                old_path.to_string_lossy()
            );
            env.values.insert("PATH".into(), new_path.into());
            env.values
                .insert("PYTHONPATH".into(), depot.as_os_str().into());
            env.values.insert(
                "VPYTHON_BYPASS".into(),
                "manually managed python not supported by chrome operations".into(),
            );
            env.values.insert("DEPOT_TOOLS_UPDATE".into(), "0".into());
        }
        Ok(Self(automate, depot, old_path))
    }
}

pub(super) struct DepotGitCommand;

impl TryFrom<(&Native, &Path, &[&str])> for DepotGitCommand {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((native, root, args): (&Native, &Path, &[&str])) -> Result<Self> {
        let mut command = Command::from(CommandSpec(
            &*(native.environment.lock().unwrap_or_else(|p| p.into_inner())),
            "git",
            root,
        ));
        command.args(args);
        <()>::try_from(Execution::from(command))?;
        Ok(Self)
    }
}

pub(super) struct DepotGitPatch;

impl TryFrom<(&Native, &Path, &Path, bool)> for DepotGitPatch {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((native, root, path, reverse): (&Native, &Path, &Path, bool)) -> Result<Self> {
        let mut command = Command::from(CommandSpec(
            &*(native.environment.lock().unwrap_or_else(|p| p.into_inner())),
            "git",
            root,
        ));
        command.args(["apply", "--reverse", "--check"]).arg(path);
        let applied = Output::try_from(Execution::from((command, false)))?
            .status
            .success();
        if reverse && !applied || !reverse && applied {
            return Ok(Self);
        }
        let mut command = Command::from(CommandSpec(
            &*(native.environment.lock().unwrap_or_else(|p| p.into_inner())),
            "git",
            root,
        ));
        command.arg("apply");
        if reverse {
            command.arg("--reverse");
        }
        command.arg(path);
        <()>::try_from(Execution::from(command))?;
        Ok(Self)
    }
}
