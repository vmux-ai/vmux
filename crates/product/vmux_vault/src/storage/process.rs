use std::env;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::str;

use vmux_job::process::GitEnv;

use super::Hex;

const GIT_PROTO_ARGS: [&str; 4] = [
    "-c",
    "protocol.ext.allow=never",
    "-c",
    "protocol.fd.allow=never",
];

const GH_SCRUB_VARS: [&str; 7] = [
    "GH_CONFIG_DIR",
    "GH_ENTERPRISE_TOKEN",
    "GH_HOST",
    "GH_PROMPT_DISABLED",
    "GH_TOKEN",
    "GITHUB_ENTERPRISE_TOKEN",
    "GITHUB_TOKEN",
];

pub(crate) struct VaultGitExec {
    pub(crate) dir: Option<PathBuf>,
    pub(crate) args: Vec<String>,
}

impl TryFrom<VaultGitExec> for Output {
    type Error = String;

    fn try_from(exec: VaultGitExec) -> Result<Self, String> {
        let mut cmd = Command::new("git");
        GitEnv::scrub(&mut cmd);
        cmd.args(GIT_PROTO_ARGS);
        if let Some(dir) = exec.dir {
            cmd.current_dir(dir);
            if let Some(exe) = vmux_path::Executable::find("gh") {
                let cfg = vmux_profile::Paths::current()
                    .application_data()
                    .join("auth/github");
                let q = exe.into_path().to_string_lossy().replace('\'', "'\\''");
                let h = format!(
                    "credential.https://github.com.helper=!'{}' auth git-credential",
                    q
                );
                cmd.args(["-c", "credential.https://github.com.helper=", "-c", &h])
                    .env("GH_CONFIG_DIR", cfg);
                for v in GH_SCRUB_VARS {
                    cmd.env_remove(v);
                }
            }
        }
        cmd.args(&exec.args)
            .output()
            .map_err(|error| format!("failed to run git: {error}"))
    }
}

pub(crate) struct VaultGhExec {
    pub(crate) dir: Option<PathBuf>,
    pub(crate) args: Vec<String>,
}

impl TryFrom<VaultGhExec> for Output {
    type Error = String;

    fn try_from(exec: VaultGhExec) -> Result<Self, String> {
        let exe = vmux_path::Executable::find("gh")
            .ok_or_else(|| "GitHub CLI is not installed".to_string())?
            .into_path();
        let cfg = vmux_profile::Paths::current()
            .application_data()
            .join("auth/github");
        fs::create_dir_all(&cfg)
            .map_err(|error| format!("failed to create GitHub config directory: {error}"))?;
        let mut cmd = Command::new(exe);
        for v in GH_SCRUB_VARS {
            cmd.env_remove(v);
        }
        cmd.env("GH_CONFIG_DIR", cfg)
            .env("GH_NO_UPDATE_NOTIFIER", "1");
        if let Some(dir) = exec.dir {
            cmd.current_dir(dir);
        }
        cmd.args(&exec.args)
            .output()
            .map_err(|error| format!("failed to run gh: {error}"))
    }
}

pub(crate) struct BareFolderInit<'a> {
    pub(crate) folder: &'a Path,
    pub(crate) remote_arg: &'a str,
}

impl TryFrom<BareFolderInit<'_>> for Output {
    type Error = String;

    fn try_from(init: BareFolderInit<'_>) -> Result<Self, String> {
        fs::create_dir_all(init.folder).map_err(|error| error.to_string())?;
        let mut command = Command::new("git");
        GitEnv::scrub(&mut command);
        command
            .env("GIT_TERMINAL_PROMPT", "0")
            .args(GIT_PROTO_ARGS)
            .args(["init", "--bare", "--", init.remote_arg])
            .output()
            .map_err(|error| format!("failed to run git: {error}"))
    }
}

pub(crate) struct VaultTextMerge<'a> {
    pub(crate) baseline: &'a [u8],
    pub(crate) local: &'a [u8],
    pub(crate) remote: &'a [u8],
    pub(crate) flag: &'a str,
}

impl TryFrom<VaultTextMerge<'_>> for Vec<u8> {
    type Error = String;

    fn try_from(merge: VaultTextMerge<'_>) -> Result<Self, String> {
        if str::from_utf8(merge.baseline).is_err()
            || str::from_utf8(merge.local).is_err()
            || str::from_utf8(merge.remote).is_err()
        {
            return Err("Vault text merge requires UTF-8 files".to_string());
        }
        let directory = env::temp_dir().join(format!(
            "vmux-vault-merge-{}",
            String::from(Hex::try_from(8)?)
        ));
        vmux_path::SecurePath::ensure_private_dir(&directory).map_err(|error| error.to_string())?;
        let baseline_path = directory.join("baseline");
        let local_path = directory.join("local");
        let remote_path = directory.join("remote");
        let result = (|| {
            for (path, bytes) in [
                (&baseline_path, merge.baseline),
                (&local_path, merge.local),
                (&remote_path, merge.remote),
            ] {
                let mut options = OpenOptions::new();
                options.write(true).create_new(true);
                vmux_path::SecurePath::apply_private_create_mode(&mut options);
                let mut file = options.open(path).map_err(|error| error.to_string())?;
                file.write_all(bytes).map_err(|error| error.to_string())?;
            }
            let mut command = Command::new("git");
            GitEnv::scrub(&mut command);
            let output = command
                .args(["merge-file", merge.flag, "--stdout"])
                .args([&local_path, &baseline_path, &remote_path])
                .output()
                .map_err(|error| format!("failed to merge Vault text: {error}"))?;
            if output.status.code().is_some_and(|code| code <= 127) {
                Ok(output.stdout)
            } else {
                Err(String::from_utf8_lossy(&output.stderr).trim().to_string())
            }
        })();
        let _ = fs::remove_dir_all(directory);
        result
    }
}
