use std::io;
use std::path::PathBuf;
use std::process::{Command, Stdio};

use vmux_path::{BoundedFile, SecurePath};

use crate::client::Preparation;
use crate::http::UnixHttp;
use crate::storage::root::Root;
use crate::{Settings, SettingsPaths};

const SSHD_CONFIG: &[u8] = b"Port 22\nListenAddress 192.168.127.2\nPermitRootLogin prohibit-password\nPasswordAuthentication no\nKbdInteractiveAuthentication no\nPubkeyAuthentication yes\nAuthorizedKeysFile /run/vmux-authorized-keys\nAllowUsers root\n";

pub(crate) struct SshConfig {
    directory: PathBuf,
    paths: SettingsPaths,
}

impl SshConfig {
    pub(crate) fn new(settings: &Settings) -> Self {
        Self {
            directory: settings.directory.clone(),
            paths: SettingsPaths::from(settings),
        }
    }

    pub(crate) fn prepare(&self, preparation: &Preparation<'_>) -> io::Result<()> {
        preparation.check()?;
        let key = self.directory.join("ssh-key");
        let public = self.directory.join("ssh-key.pub");
        let derived = tempfile::NamedTempFile::new_in(&self.directory)?;
        if key.exists() {
            let metadata = std::fs::symlink_metadata(&key)?;
            if !metadata.is_file() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "engine SSH key is not a regular file",
                ));
            }
            SecurePath::restrict_file(&key)?;
        }
        for attempt in 0..2 {
            if key.exists() {
                let status = preparation.run(
                    Command::new("ssh-keygen")
                        .args(["-y", "-P", "", "-f"])
                        .arg(&key)
                        .stdin(Stdio::null())
                        .stdout(derived.reopen()?)
                        .stderr(Stdio::null()),
                )?;
                if status.success() {
                    break;
                }
            }
            if attempt == 1 {
                return Err(io::Error::other("derive engine SSH public key"));
            }
            let staging = tempfile::tempdir_in(&self.directory)?;
            let staged_key = staging.path().join("ssh-key");
            let status = preparation.run(
                Command::new("ssh-keygen")
                    .args([
                        "-q",
                        "-t",
                        "ed25519",
                        "-N",
                        "",
                        "-C",
                        "vmux-container",
                        "-f",
                    ])
                    .arg(&staged_key)
                    .stdin(Stdio::null()),
            )?;
            if !status.success() {
                return Err(io::Error::other(format!("create engine SSH key: {status}")));
            }
            preparation.check()?;
            std::fs::rename(staged_key, &key)?;
            derived.as_file().set_len(0)?;
        }
        preparation.check()?;
        derived.as_file().sync_all()?;
        derived.persist(&public).map_err(io::Error::other)?;
        preparation.check()?;
        let root = Root::try_from(self.directory.as_path())?;
        Root::try_from((&root, "root/.ssh", 0o700))?;
        let keys = BoundedFile::read_regular(&public, 64 * 1024)?;
        Root::try_from((&root, "root/.ssh/authorized_keys", keys.as_slice(), 0o600))?;
        SecurePath::restrict_file(&key)?;
        Root::try_from((&root, "etc/ssh/sshd_config", SSHD_CONFIG, 0o600))?;
        Ok(())
    }

    pub(crate) fn forward(&self) -> io::Result<()> {
        let mut remote = url::Url::parse("ssh-tunnel://root@192.168.127.2:22/run/docker.sock")
            .map_err(io::Error::other)?;
        remote
            .query_pairs_mut()
            .append_pair("key", &self.directory.join("ssh-key").to_string_lossy());
        let body = serde_json::to_vec(&serde_json::json!({
            "protocol": "unix",
            "local": self.paths.socket,
            "remote": remote.as_str(),
        }))
        .map_err(io::Error::other)?;
        UnixHttp::new(&self.paths.network_api)
            .post("/services/forwarder/expose", &body)?
            .require_success()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mismatched_public_keys_are_repaired_without_rotating_a_valid_private_key() {
        let directory = vmux_test::TempDir::new("vm").unwrap();
        let mut settings = Settings::new(directory.path().join("engine"), directory.path());
        crate::SettingsIo::validate(&mut settings).unwrap();
        let rootfs = SettingsPaths::from(&settings).rootfs;
        std::fs::create_dir(&rootfs).unwrap();
        let ssh = SshConfig::new(&settings);
        ssh.prepare(&Preparation::new(None)).unwrap();
        let private = std::fs::read(settings.directory.join("ssh-key")).unwrap();
        let public = std::fs::read(settings.directory.join("ssh-key.pub")).unwrap();
        std::fs::write(settings.directory.join("ssh-key.pub"), b"stale public key").unwrap();
        ssh.prepare(&Preparation::new(None)).unwrap();
        assert_eq!(
            std::fs::read(settings.directory.join("ssh-key")).unwrap(),
            private
        );
        assert_eq!(
            std::fs::read(settings.directory.join("ssh-key.pub")).unwrap(),
            public
        );
        assert_eq!(
            std::fs::read(rootfs.join("root/.ssh/authorized_keys")).unwrap(),
            public
        );
    }

    #[test]
    fn preparation_recovers_from_an_incomplete_key_pair() {
        let temp = vmux_test::TempDir::new("vm").unwrap();
        let mut settings = Settings::new(temp.path().join("engine"), temp.path());
        crate::SettingsIo::validate(&mut settings).unwrap();
        let rootfs = SettingsPaths::from(&settings).rootfs;
        std::fs::create_dir(&rootfs).unwrap();
        let key = settings.directory.join("ssh-key");
        std::fs::write(&key, "incomplete private key").unwrap();
        SshConfig::new(&settings)
            .prepare(&Preparation::new(None))
            .unwrap();
        let output = Command::new("ssh-keygen")
            .args(["-y", "-f"])
            .arg(&key)
            .output()
            .unwrap();
        assert!(output.status.success());
        let authorized = std::fs::read(rootfs.join("root/.ssh/authorized_keys")).unwrap();
        let derived = String::from_utf8(output.stdout).unwrap();
        assert!(
            String::from_utf8(authorized)
                .unwrap()
                .starts_with(derived.trim())
        );
    }
}
