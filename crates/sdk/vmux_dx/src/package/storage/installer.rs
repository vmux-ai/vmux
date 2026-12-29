use std::env;
use std::error::Error;
use std::ffi::OsStr;
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::str;
use std::sync::{Arc, atomic::Ordering};
use std::thread;
use std::time::Duration;

use base64::{Engine, engine::general_purpose::STANDARD};
use flate2::read::GzDecoder;

use crate::Result;
use crate::execution::{Execution, Failure};
use crate::fs_jobs::{OpenRead, RemoveDirAll, Rename};
use crate::package::updates::{
    Channel, Download, Installation, InstallationPolicy, Manifest, Preferences,
};
use crate::temporary::Temporary;

use super::minisign::{
    MinisignPublicKey, MinisignSignature, MinisignVerification, VerifiedMinisign,
};

const PREFERENCES_FILE: &str = "update.json";

pub(crate) struct InspectedInstall(pub(crate) Option<(Preferences, Arc<Guard>)>);

impl TryFrom<(PathBuf, bool)> for InspectedInstall {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((root, nonblocking): (PathBuf, bool)) -> Result<Self> {
        crate::platform::SignalChecked::try_from(()).map(|value| value.0)?;
        let Some(lease) = AcquiredUpdateLock::try_from((root.clone(), nonblocking))?.0 else {
            return Ok(Self(None));
        };
        let preferences = LoadedPreferences::try_from(root)?.0;
        Ok(Self(Some((preferences, Arc::new(lease)))))
    }
}

pub(crate) struct AcquiredUpdateLock(pub(crate) Option<Guard>);

impl TryFrom<(PathBuf, bool)> for AcquiredUpdateLock {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((root, nonblocking): (PathBuf, bool)) -> Result<Self> {
        if !root.is_absolute() {
            return Err("CLI update storage must be an absolute path".into());
        }
        if fs::symlink_metadata(&root).is_ok_and(|metadata| metadata.is_symlink()) {
            return Err("CLI update storage must not be a symlink".into());
        }
        fs::create_dir_all(&root)?;
        crate::platform::PermissionsModeSet::try_from((root.as_ref(), 0o700))
            .map(|value| value.0)?;
        let path = root.join("update.lock");
        if fs::symlink_metadata(&path).is_ok_and(|metadata| metadata.is_symlink()) {
            return Err("CLI update lock must not be a symlink".into());
        }
        let file =
            crate::platform::OpenedLockNofollow::try_from(path.as_ref()).map(|value| value.0)?;
        loop {
            crate::platform::SignalChecked::try_from(()).map(|value| value.0)?;
            match file.try_lock() {
                Ok(()) => return Ok(Self(Some(Guard(file)))),
                Err(TryLockError::WouldBlock) if nonblocking => return Ok(Self(None)),
                Err(TryLockError::WouldBlock) => thread::sleep(Duration::from_millis(20)),
                Err(TryLockError::Error(error)) if error.kind() == ErrorKind::Interrupted => {
                    continue;
                }
                Err(TryLockError::Error(error)) => return Err(error.into()),
            }
        }
    }
}

pub(crate) struct LoadedPreferences(pub(crate) Preferences);

impl TryFrom<PathBuf> for LoadedPreferences {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(root: PathBuf) -> Result<Self> {
        let path = root.join(PREFERENCES_FILE);
        if fs::symlink_metadata(&path).is_ok_and(|metadata| metadata.is_symlink()) {
            return Err("CLI update preferences must not be a symlink".into());
        }
        match crate::platform::OpenedReadNofollowNonblock::try_from(path.as_ref())
            .map(|value| value.0)
        {
            Ok(file) => {
                if !file.metadata()?.file_type().is_file() {
                    return Err("CLI update preferences must be a regular file".into());
                }
                let mut bytes = Vec::new();
                file.take(16385).read_to_end(&mut bytes)?;
                if bytes.len() > 16384 {
                    return Err("CLI update preferences exceed 16 KiB".into());
                }
                Ok(Self(serde_json::from_slice(&bytes)?))
            }
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(Self(Preferences::default())),
            Err(error) => Err(error.into()),
        }
    }
}

pub(crate) struct SavedPreferences(pub(crate) ());

impl TryFrom<(PathBuf, Preferences)> for SavedPreferences {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((root, preferences): (PathBuf, Preferences)) -> Result<Self> {
        crate::platform::SignalChecked::try_from(()).map(|value| value.0)?;
        if !root.is_absolute() {
            return Err("CLI update storage must be an absolute path".into());
        }
        if fs::symlink_metadata(&root).is_ok_and(|metadata| metadata.is_symlink()) {
            return Err("CLI update storage must not be a symlink".into());
        }
        fs::create_dir_all(&root)?;
        crate::platform::PermissionsModeSet::try_from((root.as_ref(), 0o700))
            .map(|value| value.0)?;
        let temporary = Temporary::create(&root, ".preferences")?;
        let source = temporary.path().join(PREFERENCES_FILE);
        let mut file = OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&source)?;
        file.write_all(&serde_json::to_vec(&preferences)?)?;
        file.sync_all()?;
        fs::rename(source, root.join(PREFERENCES_FILE))?;
        Ok(Self(()))
    }
}

pub(crate) struct CheckedReleaseManifest(pub(crate) Manifest);

impl TryFrom<(Installation, Channel)> for CheckedReleaseManifest {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((installation, channel): (Installation, Channel)) -> Result<Self> {
        crate::platform::SignalChecked::try_from(()).map(|value| value.0)?;
        let curl_bin = if cfg!(any(test, debug_assertions)) {
            installation
                .environment
                .get("CURL_BIN")
                .unwrap_or(OsStr::new("curl"))
        } else {
            OsStr::new("curl")
        };
        let mut command = installation
            .environment
            .command(curl_bin, &installation.root);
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
            <&'static str>::from(channel),
        ]);
        let output = Execution::new(command).output(None)?;
        if output.stdout.len() > 1024 * 1024 {
            return Err("CLI release manifest exceeds 1 MiB".into());
        }
        let manifest: Manifest = serde_json::from_slice(&output.stdout)?;
        if manifest.cli.len() > 16 {
            return Err("CLI release manifest has too many platform entries".into());
        }
        Ok(Self(manifest))
    }
}

pub(crate) struct DownloadedRelease(pub(crate) Verified);

impl TryFrom<(Installation, String, Download)> for DownloadedRelease {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(
        (installation, version, download): (Installation, String, Download),
    ) -> Result<Self> {
        crate::platform::SignalChecked::try_from(()).map(|value| value.0)?;
        if !InstallationPolicy::from(&installation).trusted {
            return Err("This source-built CLI has no release verification key; use a signed standalone CLI release or rebuild with VMUX_UPDATE_PUBLIC_KEY".into());
        }
        let parent = installation
            .executable
            .parent()
            .ok_or("Missing CLI installation directory")?;
        let temporary = Arc::new(Temporary::create(parent, ".vmux-cli-update")?);
        let archive = temporary.path().join("cli.tar.gz");
        let curl_bin = if cfg!(any(test, debug_assertions)) {
            installation
                .environment
                .get("CURL_BIN")
                .unwrap_or(OsStr::new("curl"))
        } else {
            OsStr::new("curl")
        };
        let mut command = installation
            .environment
            .command(curl_bin, &installation.root);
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
            .args(["--", &download.url]);
        let _ = crate::platform::DownloadRlimits::from(&mut command);
        Execution::new(command).run()?;
        let mut bytes = Vec::new();
        OpenRead::try_from(archive)?
            .0
            .take(64 * 1024 * 1024 + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() > 64 * 1024 * 1024 {
            return Err("CLI release archive exceeds 64 MiB".into());
        }
        let signature_text = String::from_utf8(STANDARD.decode(download.signature.trim())?)?;
        let signature = MinisignSignature::try_from(signature_text.as_str())?;
        let key_bytes = STANDARD.decode(installation.key.trim())?;
        let key_text = String::from_utf8(key_bytes)?;
        let key = MinisignPublicKey::try_from(key_text.as_str())?;
        VerifiedMinisign::try_from(MinisignVerification {
            public_key: &key,
            signature: &signature,
            payload: &bytes,
            allow_legacy: false,
        })?;
        let path = temporary.path().join("vmux");
        ExtractedArchive::try_from((bytes, path.clone()))?;
        crate::platform::PermissionsModeSet::try_from((path.as_ref(), 0o755))
            .map(|value| value.0)?;
        let mut probe = installation.environment.command(&path, temporary.path());
        probe.arg("--version").env("VMUX_CLI_UPDATE_HANDOFF", "1");
        let output = Execution::new(probe).output(None)?;
        let expected = format!("vmux {}", version.trim_start_matches('v'));
        if str::from_utf8(&output.stdout)?.trim() != expected {
            return Err("CLI archive executable does not match its release version".into());
        }
        Ok(Self(Verified {
            path,
            temporary,
            version,
        }))
    }
}

struct ExtractedArchive(());

impl TryFrom<(Vec<u8>, PathBuf)> for ExtractedArchive {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((bytes, destination): (Vec<u8>, PathBuf)) -> Result<Self> {
        let reader = GzDecoder::new(bytes.as_slice()).take(65 * 1024 * 1024);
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
                .open(&destination)?;
            io::copy(&mut entry, &mut file)?;
            file.sync_all()?;
            found = true;
        }
        if !found {
            return Err("CLI release archive contains no executable".into());
        }
        Ok(Self(()))
    }
}

pub(crate) struct PublishedRelease(pub(crate) Published);

impl TryFrom<(Installation, Verified)> for PublishedRelease {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((installation, verified): (Installation, Verified)) -> Result<Self> {
        crate::platform::SignalChecked::try_from(()).map(|value| value.0)?;
        if fs::symlink_metadata(&installation.executable)?.is_symlink() {
            return Err("CLI installation changed to a symlink during update".into());
        }
        let backup = verified.temporary.path().join("previous");
        fs::copy(&installation.executable, &backup)?;
        OpenRead::try_from(backup.clone())?.0.sync_all()?;
        crate::platform::SignalChecked::try_from(()).map(|value| value.0)?;
        fs::rename(&verified.path, &installation.executable)?;
        Ok(Self(Published {
            executable: installation.executable,
            backup,
            temporary: verified.temporary,
            version: verified.version,
        }))
    }
}

pub(crate) struct HandedOffRelease(pub(crate) u8);

impl TryFrom<(Installation, Published)> for HandedOffRelease {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((installation, published): (Installation, Published)) -> Result<Self> {
        crate::platform::SignalChecked::try_from(()).map(|value| value.0)?;
        let mut command = installation
            .environment
            .command(&installation.executable, &env::current_dir()?);
        command
            .args(env::args_os().skip(1))
            .env("VMUX_CLI_UPDATE_HANDOFF", "1");
        let result = Execution::new(command).run();
        let code = match result {
            Ok(()) => 0,
            Err(error) => match error.downcast::<Failure>() {
                Ok(error) => error.code() as u8,
                Err(error) => {
                    RestoredRelease::try_from(&published)?;
                    return Err(error);
                }
            },
        };
        if let Err(error) = published.complete() {
            eprintln!("CLI update backup retained: {error}");
        }
        Ok(Self(code))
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
        if let Err(error) = RemoveDirAll::try_from(self.temporary.path().to_path_buf()) {
            self.temporary.retention().store(true, Ordering::Release);
            return Err(format!("{}: {error}", self.temporary.path().display()).into());
        }
        Ok(())
    }
}

struct RestoredRelease;

impl TryFrom<&Published> for RestoredRelease {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(published: &Published) -> Result<Self> {
        if let Err(error) =
            Rename::try_from((published.backup.clone(), published.executable.clone()))
        {
            published
                .temporary
                .retention()
                .store(true, Ordering::Release);
            return Err(format!(
                "CLI rollback failed; backup retained at {}: {error}",
                published.backup.display()
            )
            .into());
        }
        Ok(Self)
    }
}

#[cfg(test)]
mod tests {
    use flate2::write::GzEncoder;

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
            let mut encoder = GzEncoder::new(Vec::new(), flate2::Compression::default());
            encoder.write_all(&bytes).unwrap();
            let archive = encoder.finish().unwrap();
            let destination = directory.path().join(format!("vmux-{length}-{duplicate}"));
            assert!(ExtractedArchive::try_from((archive, destination)).is_err());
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
        let published = PublishedRelease::try_from((installation.clone(), verified))
            .unwrap()
            .0;
        assert_eq!(fs::read(&executable).unwrap(), b"verified new CLI");
        assert_eq!(fs::read(&published.backup).unwrap(), b"original CLI");
        RestoredRelease::try_from(&published).unwrap();
        assert_eq!(fs::read(&executable).unwrap(), b"original CLI");

        let source = temporary.path().join("next");
        fs::write(&source, b"verified next CLI").unwrap();
        let verified = Verified {
            path: source,
            temporary: temporary.clone(),
            version: "3.0.0".into(),
        };
        let published = PublishedRelease::try_from((installation, verified))
            .unwrap()
            .0;
        fs::remove_file(&executable).unwrap();
        fs::create_dir(&executable).unwrap();
        let backup = published.backup.clone();
        assert!(RestoredRelease::try_from(&published).is_err());
        drop(published);
        drop(temporary);
        assert_eq!(fs::read(backup).unwrap(), b"original CLI");
    }
}
