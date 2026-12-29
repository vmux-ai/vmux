use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::str;

use vmux_job::process::GitEnv;

use super::files::VaultFile;
use super::recovery::{RECOVERY_FILE, RecoveryEnvelope};
use super::snapshot::{
    EncryptedSnapshotReader, EncryptedSnapshotWriter, FORMAT_VERSION, INDEX_FILE, LocalEntry,
    MANIFEST_FILE, MANIFEST_VERSION, OBJECTS_DIR, RemoteManifest,
};

const GH_ENV_VARS: [&str; 7] = [
    "GH_CONFIG_DIR",
    "GH_ENTERPRISE_TOKEN",
    "GH_HOST",
    "GH_PROMPT_DISABLED",
    "GH_TOKEN",
    "GITHUB_ENTERPRISE_TOKEN",
    "GITHUB_TOKEN",
];

pub(crate) struct VaultRepositoryPath {
    pub(super) root: PathBuf,
}

pub(super) struct GitRepository {
    pub(super) root: PathBuf,
    pub(super) args: Vec<String>,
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

    pub(crate) fn ensure(&self) -> Result<(), String> {
        fs::create_dir_all(&self.root).map_err(|error| error.to_string())?;
        if !self.root.join(".git").is_dir() {
            String::try_from(GitRepository {
                root: self.root.clone(),
                args: vec!["init".into(), "-b".into(), "main".into()],
            })?;
        }
        Ok(())
    }
}

impl From<&VaultRepositoryPath> for PathBuf {
    fn from(vault: &VaultRepositoryPath) -> Self {
        vault.root.join(".git").join("vmux-state.ron")
    }
}

impl TryFrom<&VaultRepositoryPath> for () {
    type Error = String;

    fn try_from(vault: &VaultRepositoryPath) -> Result<Self, String> {
        if String::try_from(GitRepository {
            root: vault.root.clone(),
            args: vec!["rev-parse".into(), "--verify".into(), "HEAD".into()],
        })
        .is_ok()
        {
            return Err("Vault staging repository contains unsupported history".to_string());
        }
        let unexpected = fs::read_dir(&vault.root)
            .map_err(|error| error.to_string())?
            .filter_map(Result::ok)
            .map(|entry| entry.file_name())
            .any(|name| name != ".git");
        if unexpected {
            return Err("Vault staging repository contains unencrypted files".to_string());
        }
        Ok(())
    }
}

impl TryFrom<&VaultRepositoryPath> for RemoteManifest {
    type Error = String;

    fn try_from(vault: &VaultRepositoryPath) -> Result<Self, String> {
        let bytes = Vec::try_from(VaultFile(&vault.root.join(MANIFEST_FILE)))?;
        Self::try_from(bytes.as_slice())
    }
}

impl
    TryFrom<(
        &VaultRepositoryPath,
        &str,
        &[u8],
        &BTreeMap<String, LocalEntry>,
        Option<&BTreeMap<String, LocalEntry>>,
    )> for VaultRepositoryPath
{
    type Error = String;

    fn try_from(
        (vault, vault_id, key, files, previous): (
            &VaultRepositoryPath,
            &str,
            &[u8],
            &BTreeMap<String, LocalEntry>,
            Option<&BTreeMap<String, LocalEntry>>,
        ),
    ) -> Result<Self, String> {
        <()>::try_from(EncryptedSnapshotWriter {
            root: &vault.root,
            vault_id,
            key,
            files,
            previous,
        })?;
        Ok(Self::at(&vault.root))
    }
}

impl
    TryFrom<(
        &VaultRepositoryPath,
        &[u8],
        &mut BTreeMap<String, LocalEntry>,
    )> for RemoteManifest
{
    type Error = String;

    fn try_from(
        (vault, key, out): (
            &VaultRepositoryPath,
            &[u8],
            &mut BTreeMap<String, LocalEntry>,
        ),
    ) -> Result<Self, String> {
        let (manifest, files) =
            <(Self, BTreeMap<String, LocalEntry>)>::try_from(EncryptedSnapshotReader {
                root: &vault.root,
                key,
            })?;
        *out = files;
        Ok(manifest)
    }
}

pub(super) struct EncryptedWorktree<'a>(pub(super) &'a Path);

impl TryFrom<EncryptedWorktree<'_>> for () {
    type Error = String;

    fn try_from(worktree: EncryptedWorktree<'_>) -> Result<Self, String> {
        for entry in fs::read_dir(worktree.0).map_err(|error| error.to_string())? {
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
            fs::read_dir(worktree.0.join(OBJECTS_DIR)).map_err(|error| error.to_string())?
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
        let keys = worktree.0.join("keys");
        if !keys.exists() {
            return Ok(());
        }
        for entry in fs::read_dir(&keys).map_err(|error| error.to_string())? {
            let entry = entry.map_err(|error| error.to_string())?;
            if !entry.file_type().is_ok_and(|file_type| file_type.is_dir()) {
                return Err("invalid encrypted Vault key recipients".to_string());
            }
            if entry.file_name() != "recovery" {
                return Err("invalid encrypted Vault key recipients".to_string());
            }
            let entries = fs::read_dir(entry.path())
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
            let _ = Option::<RecoveryEnvelope>::try_from(&VaultRepositoryPath::at(worktree.0))?;
        }
        Ok(())
    }
}

impl GitRepository {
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
}

impl TryFrom<GitRepository> for String {
    type Error = String;

    fn try_from(repo: GitRepository) -> Result<Self, String> {
        let mut command = Command::new("git");
        command.current_dir(&repo.root);
        GitEnv::scrub(&mut command);
        if let Ok(cli) = GitHubCli::try_from(()) {
            let executable = cli.executable.to_string_lossy();
            let quoted = format!("'{}'", executable.replace('\'', "'\\''"));
            let credential_helper =
                format!("credential.https://github.com.helper=!{quoted} auth git-credential");
            command
                .args([
                    "-c",
                    "credential.https://github.com.helper=",
                    "-c",
                    &credential_helper,
                ])
                .env("GH_CONFIG_DIR", &cli.config_dir);
            for variable in GH_ENV_VARS {
                if variable != "GH_CONFIG_DIR" {
                    command.env_remove(variable);
                }
            }
        }
        command.args([
            "-c",
            "protocol.ext.allow=never",
            "-c",
            "protocol.fd.allow=never",
        ]);
        command.args(&repo.args);
        let output = command
            .output()
            .map_err(|error| format!("failed to run git: {error}"))?;
        GitRepository::output_text(output)
    }
}

impl GitHubCli {
    pub(super) fn command() -> Result<Command, String> {
        let cli = Self::try_from(())?;
        fs::create_dir_all(&cli.config_dir)
            .map_err(|error| format!("failed to create GitHub config directory: {error}"))?;
        let mut command = Command::new(cli.executable);
        for variable in GH_ENV_VARS {
            command.env_remove(variable);
        }
        command
            .env("GH_CONFIG_DIR", cli.config_dir)
            .env("GH_NO_UPDATE_NOTIFIER", "1");
        Ok(command)
    }
}

impl TryFrom<()> for GitHubCli {
    type Error = String;

    fn try_from((): ()) -> Result<Self, String> {
        let executable = vmux_path::Executable::find("gh")
            .ok_or_else(|| "GitHub CLI is not installed".to_string())?
            .into_path();
        Ok(Self {
            executable,
            config_dir: vmux_profile::Paths::current()
                .application_data()
                .join("auth/github"),
        })
    }
}

impl TryFrom<&[u8]> for RemoteManifest {
    type Error = String;

    fn try_from(source: &[u8]) -> Result<Self, Self::Error> {
        let source = str::from_utf8(source).map_err(|error| {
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
