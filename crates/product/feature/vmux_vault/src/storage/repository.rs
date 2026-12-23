use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use super::recovery::{RECOVERY_FILE, RecoveryEnvelope};
use super::snapshot::{
    EncryptedSnapshotReader, EncryptedSnapshotWriter, FORMAT_VERSION, INDEX_FILE, LocalEntry,
    MANIFEST_FILE, MANIFEST_VERSION, OBJECTS_DIR, RemoteManifest,
};

pub(crate) struct VaultRepositoryPath {
    root: PathBuf,
}

pub(super) struct GitRepository {
    root: PathBuf,
}

pub(super) struct GitHubCli {
    executable: PathBuf,
    config_dir: PathBuf,
}

impl VaultRepositoryPath {
    pub(crate) fn at(root: &Path) -> Self {
        Self {
            root: root.to_path_buf(),
        }
    }

    pub(super) fn git(&self) -> GitRepository {
        GitRepository::at(&self.root)
    }

    pub(crate) fn state_path(&self) -> PathBuf {
        self.root.join(".git").join("vmux-state.ron")
    }

    pub(crate) fn ensure(&self) -> Result<(), String> {
        std::fs::create_dir_all(&self.root).map_err(|error| error.to_string())?;
        if !self.root.join(".git").is_dir() {
            self.git().run(&["init", "-b", "main"])?;
        }
        Ok(())
    }

    pub(crate) fn validate_empty(&self) -> Result<(), String> {
        if self.git().run(&["rev-parse", "--verify", "HEAD"]).is_ok() {
            return Err("Vault staging repository contains unsupported history".to_string());
        }
        let unexpected = std::fs::read_dir(&self.root)
            .map_err(|error| error.to_string())?
            .filter_map(Result::ok)
            .map(|entry| entry.file_name())
            .any(|name| name != ".git");
        if unexpected {
            return Err("Vault staging repository contains unencrypted files".to_string());
        }
        Ok(())
    }

    pub(crate) fn manifest(&self) -> Result<RemoteManifest, String> {
        let bytes =
            crate::storage::VaultFile(&self.root.join(MANIFEST_FILE)).read_regular_bounded()?;
        RemoteManifest::try_from(bytes.as_slice())
    }

    pub(super) fn write_manifest(&self, manifest: &RemoteManifest) -> Result<(), String> {
        let source = ron::ser::to_string_pretty(manifest, ron::ser::PrettyConfig::new())
            .map_err(|error| error.to_string())?;
        vmux_path::AtomicFile::write(
            self.root.join(MANIFEST_FILE),
            format!("{source}\n").as_bytes(),
        )
        .map_err(|error| error.to_string())
    }

    pub(super) fn validate_encrypted_worktree(&self) -> Result<(), String> {
        EncryptedWorktree(&self.root).validate()
    }

    pub(crate) fn write_encrypted_snapshot(
        &self,
        vault_id: &str,
        key: &[u8],
        files: &BTreeMap<String, LocalEntry>,
        previous: Option<&BTreeMap<String, LocalEntry>>,
    ) -> Result<(), String> {
        EncryptedSnapshotWriter {
            root: &self.root,
            vault_id,
            key,
        }
        .write(files, previous)
    }

    pub(crate) fn load_encrypted_snapshot(
        &self,
        key: &[u8],
    ) -> Result<(RemoteManifest, BTreeMap<String, LocalEntry>), String> {
        EncryptedSnapshotReader {
            root: &self.root,
            key,
        }
        .load()
    }
}

struct EncryptedWorktree<'a>(&'a Path);

impl EncryptedWorktree<'_> {
    fn validate(&self) -> Result<(), String> {
        for entry in std::fs::read_dir(self.0).map_err(|error| error.to_string())? {
            let entry = entry.map_err(|error| error.to_string())?;
            let name = entry.file_name();
            if (name == MANIFEST_FILE || name == INDEX_FILE)
                && !entry.file_type().is_ok_and(|file_type| file_type.is_file())
            {
                return Err(format!(
                    "Vault staging repository contains non-regular file: {}",
                    name.to_string_lossy()
                ));
            }
            if name != ".git"
                && name != MANIFEST_FILE
                && name != INDEX_FILE
                && name != OBJECTS_DIR
                && name != "keys"
            {
                return Err(format!(
                    "Vault staging repository contains unencrypted file: {}",
                    name.to_string_lossy()
                ));
            }
        }
        for entry in
            std::fs::read_dir(self.0.join(OBJECTS_DIR)).map_err(|error| error.to_string())?
        {
            let entry = entry.map_err(|error| error.to_string())?;
            let name = entry.file_name().to_string_lossy().into_owned();
            let id = name.as_str();
            if !entry.file_type().is_ok_and(|file_type| file_type.is_file())
                || id.len() != 64
                || !id
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
            {
                return Err(format!("invalid encrypted Vault object: {name}"));
            }
        }
        let keys = self.0.join("keys");
        if !keys.exists() {
            return Ok(());
        }
        for entry in std::fs::read_dir(&keys).map_err(|error| error.to_string())? {
            let entry = entry.map_err(|error| error.to_string())?;
            if !entry.file_type().is_ok_and(|file_type| file_type.is_dir()) {
                return Err("invalid encrypted Vault key recipients".to_string());
            }
            if entry.file_name() != "recovery" {
                return Err("invalid encrypted Vault key recipients".to_string());
            }
            let entries = std::fs::read_dir(entry.path())
                .map_err(|error| error.to_string())?
                .collect::<Result<Vec<_>, _>>()
                .map_err(|error| error.to_string())?;
            if entries.len() != 1
                || entries[0].file_name() != RECOVERY_FILE
                || !entries[0]
                    .file_type()
                    .is_ok_and(|file_type| file_type.is_file())
            {
                return Err("invalid Vault Recovery Key recipients".to_string());
            }
            let _ = RecoveryEnvelope::read(self.0)?;
        }
        Ok(())
    }
}

impl GitRepository {
    pub(super) fn at(root: &Path) -> Self {
        Self {
            root: root.to_path_buf(),
        }
    }

    pub(super) fn run(&self, args: &[&str]) -> Result<String, String> {
        let mut command = Command::new("git");
        command.current_dir(&self.root);
        vmux_job::process::GitEnv::scrub(&mut command);
        if let Some(cli) = GitHubCli::find() {
            cli.configure_git(&mut command);
        }
        command.args([
            "-c",
            "protocol.ext.allow=never",
            "-c",
            "protocol.fd.allow=never",
        ]);
        command.args(args);
        let output = command
            .output()
            .map_err(|error| format!("failed to run git: {error}"))?;
        Self::output_text(output)
    }

    pub(super) fn output_text(output: Output) -> Result<String, String> {
        let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if output.status.success() {
            return Ok(stdout);
        }
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        if stderr.is_empty() {
            Err(stdout)
        } else {
            Err(stderr)
        }
    }

    pub(super) fn optional(&self, args: &[&str]) -> String {
        self.run(args).unwrap_or_default()
    }

    pub(super) fn commit(&self, message: &str) -> Result<(), String> {
        self.run(&["add", "--all"])?;
        if self.run(&["status", "--porcelain"])?.is_empty() {
            return Ok(());
        }
        self.run(&["-c", "commit.gpgSign=false", "commit", "-m", message])?;
        Ok(())
    }

    pub(super) fn current_branch(&self) -> Result<String, String> {
        let branch = self.run(&["branch", "--show-current"])?;
        if branch.is_empty() {
            return Err("Vault has no current branch".to_string());
        }
        Ok(branch)
    }
}

impl GitHubCli {
    pub(super) fn command() -> Result<Command, String> {
        let cli = Self::find().ok_or_else(|| "GitHub CLI is not installed".to_string())?;
        std::fs::create_dir_all(&cli.config_dir)
            .map_err(|error| format!("failed to create GitHub config directory: {error}"))?;
        let mut command = Command::new(cli.executable);
        Self::remove_inherited_environment(&mut command);
        command
            .env("GH_CONFIG_DIR", cli.config_dir)
            .env("GH_NO_UPDATE_NOTIFIER", "1");
        Ok(command)
    }

    fn find() -> Option<Self> {
        let executable = vmux_path::Executable::find("gh")?.into_path();
        Some(Self {
            executable,
            config_dir: vmux_profile::ProfilePaths::current()
                .application_data()
                .join("auth/github"),
        })
    }

    fn configure_git(&self, command: &mut Command) {
        let executable = self.executable.to_string_lossy();
        let credential_helper = format!(
            "credential.https://github.com.helper=!{} auth git-credential",
            Self::shell_quote(&executable)
        );
        command
            .args([
                "-c",
                "credential.https://github.com.helper=",
                "-c",
                &credential_helper,
            ])
            .env("GH_CONFIG_DIR", &self.config_dir);
        for variable in Self::environment_variables() {
            if variable != "GH_CONFIG_DIR" {
                command.env_remove(variable);
            }
        }
    }

    fn shell_quote(value: &str) -> String {
        format!("'{}'", value.replace('\'', "'\\''"))
    }

    fn remove_inherited_environment(command: &mut Command) {
        for variable in Self::environment_variables() {
            command.env_remove(variable);
        }
    }

    fn environment_variables() -> [&'static str; 7] {
        [
            "GH_CONFIG_DIR",
            "GH_ENTERPRISE_TOKEN",
            "GH_HOST",
            "GH_PROMPT_DISABLED",
            "GH_TOKEN",
            "GITHUB_ENTERPRISE_TOKEN",
            "GITHUB_TOKEN",
        ]
    }
}

impl TryFrom<&[u8]> for RemoteManifest {
    type Error = String;

    fn try_from(source: &[u8]) -> Result<Self, Self::Error> {
        let source = std::str::from_utf8(source).map_err(|error| {
            format!("selected repository is not an encrypted vmux Vault: {error}")
        })?;
        let manifest = ron::from_str::<Self>(source).map_err(|error| {
            format!("selected repository is not an encrypted vmux Vault: {error}")
        })?;
        if !(FORMAT_VERSION..=MANIFEST_VERSION).contains(&manifest.version)
            || manifest.cipher != "AES-256-GCM"
            || manifest.index != INDEX_FILE
            || manifest.vault_id.is_empty()
        {
            return Err(
                "selected repository uses an unsupported Vault encryption format".to_string(),
            );
        }
        Ok(manifest)
    }
}
