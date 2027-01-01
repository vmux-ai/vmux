use std::fs;
use std::io;
use std::path::PathBuf;
use std::process::{Command, Stdio};

use vmux_path::{BoundedRegular, FileModeSet, SecurePath};

use crate::client::Preparation;
use crate::http::{Response, UnixHttp};
use crate::platform::CancellableProcessExit;
use crate::storage::root::Root;
use crate::{Settings, SettingsPaths};

const SSHD_CONFIG: &[u8] = b"Port 22\nListenAddress 192.168.127.2\nPermitRootLogin prohibit-password\nPasswordAuthentication no\nKbdInteractiveAuthentication no\nPubkeyAuthentication yes\nAuthorizedKeysFile /run/vmux-authorized-keys\nAllowUsers root\n";

pub(crate) struct SshConfig {
    directory: PathBuf,
    paths: SettingsPaths,
}

impl From<&Settings> for SshConfig {
    fn from(settings: &Settings) -> Self {
        Self {
            directory: settings.directory.clone(),
            paths: SettingsPaths::from(settings),
        }
    }
}

impl TryFrom<(&Settings, &Preparation<'_>)> for SshConfig {
    type Error = io::Error;

    fn try_from((settings, preparation): (&Settings, &Preparation<'_>)) -> io::Result<Self> {
        let ssh = Self::from(settings);
        <()>::try_from(preparation)?;
        let key = ssh.directory.join("ssh-key");
        let public = ssh.directory.join("ssh-key.pub");
        let derived = tempfile::NamedTempFile::new_in(&ssh.directory)?;
        if key.exists() {
            let metadata = fs::symlink_metadata(&key)?;
            if !metadata.is_file() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "engine SSH key is not a regular file",
                ));
            }
            FileModeSet::try_from((key.as_path(), SecurePath::PRIVATE_FILE_MODE)).map(|_| ())?;
        }
        for attempt in 0..2 {
            if key.exists() {
                let status = CancellableProcessExit::try_from((
                    preparation,
                    Command::new("ssh-keygen")
                        .args(["-y", "-P", "", "-f"])
                        .arg(&key)
                        .stdin(Stdio::null())
                        .stdout(derived.reopen()?)
                        .stderr(Stdio::null()),
                ))?
                .0;
                if status.success() {
                    break;
                }
            }
            if attempt == 1 {
                return Err(io::Error::other("derive engine SSH public key"));
            }
            let staging = tempfile::tempdir_in(&ssh.directory)?;
            let staged_key = staging.path().join("ssh-key");
            let status = CancellableProcessExit::try_from((
                preparation,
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
            ))?
            .0;
            if !status.success() {
                return Err(io::Error::other(format!("create engine SSH key: {status}")));
            }
            <()>::try_from(preparation)?;
            fs::rename(staged_key, &key)?;
            derived.as_file().set_len(0)?;
        }
        <()>::try_from(preparation)?;
        derived.as_file().sync_all()?;
        derived.persist(&public).map_err(io::Error::other)?;
        <()>::try_from(preparation)?;
        let root = Root::try_from(ssh.directory.as_path())?;
        Root::try_from((&root, "root/.ssh", 0o700))?;
        let keys = Vec::<u8>::try_from(BoundedRegular(public.as_ref(), 64 * 1024))?;
        Root::try_from((&root, "root/.ssh/authorized_keys", keys.as_slice(), 0o600))?;
        FileModeSet::try_from((key.as_path(), SecurePath::PRIVATE_FILE_MODE)).map(|_| ())?;
        Root::try_from((&root, "etc/ssh/sshd_config", SSHD_CONFIG, 0o600))?;
        Ok(ssh)
    }
}

impl TryFrom<&SshConfig> for () {
    type Error = io::Error;

    fn try_from(ssh: &SshConfig) -> io::Result<Self> {
        let mut remote = url::Url::parse("ssh-tunnel://root@192.168.127.2:22/run/docker.sock")
            .map_err(io::Error::other)?;
        remote
            .query_pairs_mut()
            .append_pair("key", &ssh.directory.join("ssh-key").to_string_lossy());
        let body = serde_json::to_vec(&serde_json::json!({
            "protocol": "unix",
            "local": ssh.paths.socket,
            "remote": remote.as_str(),
        }))
        .map_err(io::Error::other)?;
        Vec::<u8>::try_from(Response::try_from((
            &UnixHttp::from(ssh.paths.network_api.as_path()),
            "/services/forwarder/expose",
            body.as_slice(),
        ))?)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mismatched_public_keys_are_repaired_without_rotating_a_valid_private_key() {
        let directory = vmux_test::TempDir::new("vm").unwrap();
        let mut settings = Settings::from((directory.path().join("engine"), directory.path()));
        crate::SettingsIo::try_from(&mut settings).unwrap();
        let rootfs = SettingsPaths::from(&settings).rootfs;
        fs::create_dir(&rootfs).unwrap();
        SshConfig::try_from((&settings, &Preparation::from(None))).unwrap();
        let private = fs::read(settings.directory.join("ssh-key")).unwrap();
        let public = fs::read(settings.directory.join("ssh-key.pub")).unwrap();
        fs::write(settings.directory.join("ssh-key.pub"), b"stale public key").unwrap();
        SshConfig::try_from((&settings, &Preparation::from(None))).unwrap();
        assert_eq!(
            fs::read(settings.directory.join("ssh-key")).unwrap(),
            private
        );
        assert_eq!(
            fs::read(settings.directory.join("ssh-key.pub")).unwrap(),
            public
        );
        assert_eq!(
            fs::read(rootfs.join("root/.ssh/authorized_keys")).unwrap(),
            public
        );
    }

    #[test]
    fn preparation_recovers_from_an_incomplete_key_pair() {
        let temp = vmux_test::TempDir::new("vm").unwrap();
        let mut settings = Settings::from((temp.path().join("engine"), temp.path()));
        crate::SettingsIo::try_from(&mut settings).unwrap();
        let rootfs = SettingsPaths::from(&settings).rootfs;
        fs::create_dir(&rootfs).unwrap();
        let key = settings.directory.join("ssh-key");
        fs::write(&key, "incomplete private key").unwrap();
        SshConfig::try_from((&settings, &Preparation::from(None))).unwrap();
        let output = Command::new("ssh-keygen")
            .args(["-y", "-f"])
            .arg(&key)
            .output()
            .unwrap();
        assert!(output.status.success());
        let authorized = fs::read(rootfs.join("root/.ssh/authorized_keys")).unwrap();
        let derived = String::from_utf8(output.stdout).unwrap();
        assert!(
            String::from_utf8(authorized)
                .unwrap()
                .starts_with(derived.trim())
        );
    }
}
