use std::ffi::OsStr;
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, atomic::Ordering};
use std::thread;
use std::time::Duration;

use base64::{Engine, engine::general_purpose::STANDARD};
use flate2::read::GzDecoder;
use vmux_job::Job;
use vmux_job::blocking::Lane;

use super::{Channel, Download, Installation, InstallationStatus, Manifest, Preferences};
use crate::Result;
use crate::execution::{Execution, Failure};
use crate::fs_jobs::{OpenRead, RemoveDirAll, Rename};
use crate::platform::{DxPlatform, Host};
use crate::temporary::Temporary;

const PREFERENCES_FILE: &str = "update.json";

#[derive(Clone)]
pub(super) struct InspectInstall {
    pub(super) root: PathBuf,
    pub(super) nonblocking: bool,
}

impl Job for InspectInstall {
    type Output = Result<Option<(Preferences, Arc<Guard>)>>;

    fn lane(&self) -> Lane {
        Lane::Process
    }

    fn run(self) -> Self::Output {
        Host::check_signal()?;
        let Some(lease) = AcquireUpdateLock {
            root: self.root.clone(),
            nonblocking: self.nonblocking,
        }
        .run()?
        else {
            return Ok(None);
        };
        let preferences = LoadPreferences { root: self.root }.run()?;
        Ok(Some((preferences, Arc::new(lease))))
    }
}

#[derive(Clone)]
pub(super) struct AcquireUpdateLock {
    pub(super) root: PathBuf,
    pub(super) nonblocking: bool,
}

impl Job for AcquireUpdateLock {
    type Output = Result<Option<Guard>>;

    fn lane(&self) -> Lane {
        Lane::Process
    }

    fn run(self) -> Self::Output {
        if !self.root.is_absolute() {
            return Err("CLI update storage must be an absolute path".into());
        }
        if fs::symlink_metadata(&self.root).is_ok_and(|metadata| metadata.is_symlink()) {
            return Err("CLI update storage must not be a symlink".into());
        }
        fs::create_dir_all(&self.root)?;
        Host::set_permissions_mode(&self.root, 0o700)?;
        let path = self.root.join("update.lock");
        if fs::symlink_metadata(&path).is_ok_and(|metadata| metadata.is_symlink()) {
            return Err("CLI update lock must not be a symlink".into());
        }
        let file = Host::open_lock_nofollow(&path)?;
        loop {
            Host::check_signal()?;
            match file.try_lock() {
                Ok(()) => return Ok(Some(Guard(file))),
                Err(TryLockError::WouldBlock) if self.nonblocking => return Ok(None),
                Err(TryLockError::WouldBlock) => thread::sleep(Duration::from_millis(20)),
                Err(TryLockError::Error(error))
                    if error.kind() == std::io::ErrorKind::Interrupted =>
                {
                    continue;
                }
                Err(TryLockError::Error(error)) => return Err(error.into()),
            }
        }
    }
}

#[derive(Clone)]
pub(super) struct LoadPreferences {
    pub(super) root: PathBuf,
}

impl Job for LoadPreferences {
    type Output = Result<Preferences>;

    fn lane(&self) -> Lane {
        Lane::Process
    }

    fn run(self) -> Self::Output {
        let path = self.root.join(PREFERENCES_FILE);
        if fs::symlink_metadata(&path).is_ok_and(|metadata| metadata.is_symlink()) {
            return Err("CLI update preferences must not be a symlink".into());
        }
        match Host::open_read_nofollow_nonblock(&path) {
            Ok(file) => {
                if !file.metadata()?.file_type().is_file() {
                    return Err("CLI update preferences must be a regular file".into());
                }
                let mut bytes = Vec::new();
                file.take(16385).read_to_end(&mut bytes)?;
                if bytes.len() > 16384 {
                    return Err("CLI update preferences exceed 16 KiB".into());
                }
                Ok(serde_json::from_slice(&bytes)?)
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                Ok(Preferences::default())
            }
            Err(error) => Err(error.into()),
        }
    }
}

#[derive(Clone)]
pub(super) struct SavePreferences {
    pub(super) root: PathBuf,
    pub(super) preferences: Preferences,
}

impl Job for SavePreferences {
    type Output = Result<()>;

    fn lane(&self) -> Lane {
        Lane::Process
    }

    fn run(self) -> Self::Output {
        Host::check_signal()?;
        if !self.root.is_absolute() {
            return Err("CLI update storage must be an absolute path".into());
        }
        if fs::symlink_metadata(&self.root).is_ok_and(|metadata| metadata.is_symlink()) {
            return Err("CLI update storage must not be a symlink".into());
        }
        fs::create_dir_all(&self.root)?;
        Host::set_permissions_mode(&self.root, 0o700)?;
        let temporary = Temporary::create(&self.root, ".preferences")?;
        let source = temporary.path().join(PREFERENCES_FILE);
        let mut file = OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&source)?;
        file.write_all(&serde_json::to_vec(&self.preferences)?)?;
        file.sync_all()?;
        fs::rename(source, self.root.join(PREFERENCES_FILE))?;
        Ok(())
    }
}

#[derive(Clone)]
pub(super) struct CheckManifest {
    pub(super) installation: Installation,
    pub(super) channel: Channel,
}

impl Job for CheckManifest {
    type Output = Result<Manifest>;

    fn lane(&self) -> Lane {
        Lane::Process
    }

    fn run(self) -> Self::Output {
        Host::check_signal()?;
        let curl_bin = if cfg!(any(test, debug_assertions)) {
            self.installation
                .environment
                .get("CURL_BIN")
                .unwrap_or(OsStr::new("curl"))
        } else {
            OsStr::new("curl")
        };
        let mut command = self
            .installation
            .environment
            .command(curl_bin, &self.installation.root);
        command.args([
            "--fail",
            "--silent",
            "--show-error",
            "--location",
            "--proto",
            "=https",
            "--proto-redir",
            "=https",
            "--connect-timeout",
            "5",
            "--max-time",
            "10",
            "--max-filesize",
            "1048576",
            "--",
            self.channel.endpoint(),
        ]);
        let output = Execution::new(command).output(None)?;
        if output.stdout.len() > 1024 * 1024 {
            return Err("CLI release manifest exceeds 1 MiB".into());
        }
        let manifest: Manifest = serde_json::from_slice(&output.stdout)?;
        if manifest.cli.len() > 16 {
            return Err("CLI release manifest has too many platform entries".into());
        }
        Ok(manifest)
    }
}

#[derive(Clone)]
pub(super) struct DownloadRelease {
    pub(super) installation: Installation,
    pub(super) version: String,
    pub(super) download: Download,
}

impl Job for DownloadRelease {
    type Output = Result<Verified>;

    fn lane(&self) -> Lane {
        Lane::Process
    }

    fn run(self) -> Self::Output {
        Host::check_signal()?;
        if !self.installation.trusted() {
            return Err("This source-built CLI has no release verification key; use a signed standalone CLI release or rebuild with VMUX_UPDATE_PUBLIC_KEY".into());
        }
        let parent = self
            .installation
            .executable
            .parent()
            .ok_or("Missing CLI installation directory")?;
        let temporary = Arc::new(Temporary::create(parent, ".vmux-cli-update")?);
        let archive = temporary.path().join("cli.tar.gz");
        let curl_bin = if cfg!(any(test, debug_assertions)) {
            self.installation
                .environment
                .get("CURL_BIN")
                .unwrap_or(OsStr::new("curl"))
        } else {
            OsStr::new("curl")
        };
        let mut command = self
            .installation
            .environment
            .command(curl_bin, &self.installation.root);
        command
            .args([
                "--fail",
                "--silent",
                "--show-error",
                "--location",
                "--proto",
                "=https",
                "--proto-redir",
                "=https",
                "--connect-timeout",
                "5",
                "--max-time",
                "300",
                "--max-filesize",
                "67108864",
                "--output",
            ])
            .arg(&archive)
            .args(["--", &self.download.url]);
        Host::apply_download_rlimits(&mut command);
        Execution::new(command).run()?;
        let mut bytes = Vec::new();
        OpenRead(archive)
            .run()?
            .take(64 * 1024 * 1024 + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() > 64 * 1024 * 1024 {
            return Err("CLI release archive exceeds 64 MiB".into());
        }
        let signature = String::from_utf8(STANDARD.decode(self.download.signature.trim())?)?;
        let signature = minisign_verify::Signature::decode(&signature)?;
        let key_bytes = STANDARD.decode(self.installation.key.trim())?;
        let key_text = String::from_utf8(key_bytes)?;
        let key = minisign_verify::PublicKey::decode(&key_text)?;
        key.verify(&bytes, &signature, false)?;
        let path = temporary.path().join("vmux");
        ExtractArchive {
            bytes,
            destination: path.clone(),
        }
        .run()?;
        Host::set_permissions_mode(&path, 0o755)?;
        let mut probe = self
            .installation
            .environment
            .command(&path, temporary.path());
        probe.arg("--version").env("VMUX_CLI_UPDATE_HANDOFF", "1");
        let output = Execution::new(probe).output(None)?;
        let expected = format!("vmux {}", self.version.trim_start_matches('v'));
        if std::str::from_utf8(&output.stdout)?.trim() != expected {
            return Err("CLI archive executable does not match its release version".into());
        }
        Ok(Verified {
            path,
            temporary,
            version: self.version,
        })
    }
}

#[derive(Clone)]
struct ExtractArchive {
    bytes: Vec<u8>,
    destination: PathBuf,
}

impl Job for ExtractArchive {
    type Output = Result<()>;

    fn lane(&self) -> Lane {
        Lane::Process
    }

    fn run(self) -> Self::Output {
        let reader = GzDecoder::new(self.bytes.as_slice()).take(65 * 1024 * 1024);
        let mut archive = tar::Archive::new(reader);
        let mut found = false;
        for entry in archive.entries()? {
            let mut entry = entry?;
            if found
                || entry.path()?.as_ref() != Path::new("vmux")
                || !entry.header().entry_type().is_file()
            {
                return Err("CLI archive must contain exactly one regular file named vmux".into());
            }
            if entry.size() == 0 || entry.size() > 64 * 1024 * 1024 {
                return Err("CLI archive executable has an invalid size".into());
            }
            let mut file = OpenOptions::new()
                .create_new(true)
                .write(true)
                .open(&self.destination)?;
            std::io::copy(&mut entry, &mut file)?;
            file.sync_all()?;
            found = true;
        }
        if !found {
            return Err("CLI release archive contains no executable".into());
        }
        Ok(())
    }
}

#[derive(Clone)]
pub(super) struct PublishRelease {
    pub(super) installation: Installation,
    pub(super) verified: Verified,
}

impl Job for PublishRelease {
    type Output = Result<Published>;

    fn lane(&self) -> Lane {
        Lane::Process
    }

    fn run(self) -> Self::Output {
        Host::check_signal()?;
        if fs::symlink_metadata(&self.installation.executable)?.is_symlink() {
            return Err("CLI installation changed to a symlink during update".into());
        }
        let backup = self.verified.temporary.path().join("previous");
        fs::copy(&self.installation.executable, &backup)?;
        OpenRead(backup.clone()).run()?.sync_all()?;
        Host::check_signal()?;
        fs::rename(&self.verified.path, &self.installation.executable)?;
        Ok(Published {
            executable: self.installation.executable,
            backup,
            temporary: self.verified.temporary,
            version: self.verified.version,
        })
    }
}

#[derive(Clone)]
pub(super) struct HandoffRelease {
    pub(super) installation: Installation,
    pub(super) published: Published,
}

impl Job for HandoffRelease {
    type Output = Result<u8>;

    fn lane(&self) -> Lane {
        Lane::Process
    }

    fn run(self) -> Self::Output {
        Host::check_signal()?;
        let mut command = self
            .installation
            .environment
            .command(&self.installation.executable, &std::env::current_dir()?);
        command
            .args(std::env::args_os().skip(1))
            .env("VMUX_CLI_UPDATE_HANDOFF", "1");
        let result = Execution::new(command).run();
        let code = match result {
            Ok(()) => 0,
            Err(error) => match error.downcast::<Failure>() {
                Ok(error) => error.code() as u8,
                Err(error) => {
                    self.published.restore()?;
                    return Err(error);
                }
            },
        };
        if let Err(error) = self.published.complete() {
            eprintln!("CLI update backup retained: {error}");
        }
        Ok(code)
    }
}

pub(crate) struct Guard(File);

impl Drop for Guard {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

#[derive(Clone)]
pub(crate) struct Verified {
    path: PathBuf,
    temporary: Arc<Temporary>,
    version: String,
}

#[derive(Clone)]
pub(crate) struct Published {
    executable: PathBuf,
    backup: PathBuf,
    temporary: Arc<Temporary>,
    version: String,
}

impl Published {
    pub(crate) fn executable(&self) -> &Path {
        &self.executable
    }

    pub(crate) fn version(&self) -> &str {
        &self.version
    }

    pub(crate) fn complete(&self) -> Result<()> {
        if let Err(error) = RemoveDirAll(self.temporary.path().to_path_buf()).run() {
            self.temporary.retention().store(true, Ordering::Release);
            return Err(format!("{}: {error}", self.temporary.path().display()).into());
        }
        Ok(())
    }

    fn restore(&self) -> Result<()> {
        if let Err(error) = (Rename {
            from: self.backup.clone(),
            to: self.executable.clone(),
        })
        .run()
        {
            self.temporary.retention().store(true, Ordering::Release);
            return Err(format!(
                "CLI rollback failed; backup retained at {}: {error}",
                self.backup.display()
            )
            .into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::environment::Environment;

    #[test]
    fn cli_archives_refuse_links_duplicate_members_and_excessive_declared_sizes() {
        let directory = tempfile::tempdir().unwrap();
        for (kind, duplicate, length) in [
            (tar::EntryType::Symlink, false, 0),
            (tar::EntryType::Regular, true, 1),
            (tar::EntryType::Regular, false, 64 * 1024 * 1024 + 1),
        ] {
            let mut bytes = Vec::new();
            let mut header = tar::Header::new_gnu();
            header.set_path("vmux").unwrap();
            header.set_entry_type(kind);
            header.set_size(length);
            header.set_mode(0o755);
            header.set_cksum();
            bytes.extend_from_slice(header.as_bytes());
            if length == 1 {
                bytes.extend_from_slice(&[42; 512]);
            }
            if duplicate {
                bytes.extend_from_slice(header.as_bytes());
                bytes.extend_from_slice(&[42; 512]);
            }
            bytes.extend_from_slice(&[0; 1024]);
            let mut encoder =
                flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
            encoder.write_all(&bytes).unwrap();
            let archive = encoder.finish().unwrap();
            let destination = directory.path().join(format!("vmux-{length}-{duplicate}"));
            assert!(
                ExtractArchive {
                    bytes: archive,
                    destination,
                }
                .run()
                .is_err()
            );
        }
    }

    #[test]
    fn published_cli_keeps_a_recoverable_backup_until_handoff_and_retains_failed_rollback() {
        let directory = tempfile::tempdir().unwrap();
        let executable = directory.path().join("vmux");
        fs::write(&executable, b"original CLI").unwrap();
        let installation = Installation {
            executable: executable.clone(),
            root: directory.path().join("updates"),
            version: "1.0.0".into(),
            platform: "macos-aarch64".into(),
            release_compatible: true,
            key: String::new(),
            environment: Environment::current(),
        };
        let temporary = Arc::new(Temporary::create(directory.path(), ".verified").unwrap());
        let source = temporary.path().join("vmux");
        fs::write(&source, b"verified new CLI").unwrap();
        let verified = Verified {
            path: source,
            temporary: temporary.clone(),
            version: "2.0.0".into(),
        };
        let published = PublishRelease {
            installation: installation.clone(),
            verified,
        }
        .run()
        .unwrap();
        assert_eq!(fs::read(&executable).unwrap(), b"verified new CLI");
        assert_eq!(fs::read(&published.backup).unwrap(), b"original CLI");
        published.restore().unwrap();
        assert_eq!(fs::read(&executable).unwrap(), b"original CLI");

        let source = temporary.path().join("next");
        fs::write(&source, b"verified next CLI").unwrap();
        let verified = Verified {
            path: source,
            temporary: temporary.clone(),
            version: "3.0.0".into(),
        };
        let published = PublishRelease {
            installation,
            verified,
        }
        .run()
        .unwrap();
        fs::remove_file(&executable).unwrap();
        fs::create_dir(&executable).unwrap();
        let backup = published.backup.clone();
        assert!(published.restore().is_err());
        drop(published);
        drop(temporary);
        assert_eq!(fs::read(backup).unwrap(), b"original CLI");
    }
}
