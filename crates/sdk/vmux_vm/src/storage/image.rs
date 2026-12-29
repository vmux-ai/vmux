use std::fmt::Write;
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::Path;
use std::process::Command;

use flate2::read::GzDecoder;
use ring::digest::{Context, SHA256};

use super::root::Root;
use crate::client::Preparation;
use crate::{Settings, SettingsPaths};

const IMAGE_URL: &str = "https://dl-cdn.alpinelinux.org/alpine/v3.24/releases/aarch64/alpine-minirootfs-3.24.4-aarch64.tar.gz";
const IMAGE_SHA256: &str = "4b14c18f7e90a063b61462ea1462a5732c154bf6adad594974fe6487cd98a8de";
const MAX_MARKER_BYTES: u64 = 256;
const MAX_ARCHIVE_BYTES: u64 = 128 * 1024 * 1024;

struct GuestArchive(Option<File>);

impl TryFrom<(&Path, u64)> for GuestArchive {
    type Error = io::Error;

    fn try_from((path, max_bytes): (&Path, u64)) -> io::Result<Self> {
        let meta = std::fs::symlink_metadata(path)?;
        if meta.file_type().is_symlink() || !meta.file_type().is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "guest image path must be a regular file",
            ));
        }
        if meta.len() > max_bytes {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "guest image file exceeds size limit",
            ));
        }
        let file = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(path)?;
        let opened = file.metadata()?;
        if !opened.file_type().is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "guest image path must be a regular file",
            ));
        }
        if opened.len() > max_bytes {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "guest image file exceeds size limit",
            ));
        }
        Ok(Self(Some(file)))
    }
}

impl<R: Read> TryFrom<(R, &str)> for GuestArchive {
    type Error = io::Error;

    fn try_from((mut source, expected): (R, &str)) -> io::Result<Self> {
        let mut digest = Context::new(&SHA256);
        let mut buffer = [0; 65536];
        loop {
            let read = source.read(&mut buffer)?;
            if read == 0 {
                break;
            }
            digest.update(&buffer[..read]);
        }
        let mut actual = String::new();
        for byte in digest.finish().as_ref() {
            write!(&mut actual, "{byte:02x}").map_err(io::Error::other)?;
        }
        if actual != expected {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "guest image checksum mismatch",
            ));
        }
        Ok(Self(None))
    }
}

impl TryFrom<(&Path, &Path, &Preparation<'_>)> for GuestArchive {
    type Error = io::Error;

    fn try_from(
        (archive_path, directory, preparation): (&Path, &Path, &Preparation<'_>),
    ) -> io::Result<Self> {
        let valid = Self::try_from((archive_path, MAX_ARCHIVE_BYTES))
            .ok()
            .and_then(|archive| archive.0)
            .and_then(|file| Self::try_from((file, IMAGE_SHA256)).ok())
            .is_some();
        if !valid {
            let _ = std::fs::remove_file(archive_path);
            let temporary = tempfile::NamedTempFile::new_in(directory)?;
            let status = preparation.run(
                Command::new("curl")
                    .args([
                        "--fail",
                        "--location",
                        "--proto",
                        "=https",
                        "--max-time",
                        "180",
                        "--output",
                    ])
                    .arg(temporary.path())
                    .arg(IMAGE_URL),
            )?;
            if !status.success() {
                return Err(io::Error::other(format!("download guest image: {status}")));
            }
            let downloaded = Self::try_from((temporary.path(), MAX_ARCHIVE_BYTES))?
                .0
                .ok_or_else(|| io::Error::other("missing downloaded archive"))?;
            Self::try_from((downloaded, IMAGE_SHA256))?;
            temporary.persist(archive_path).map_err(io::Error::other)?;
        }
        let mut archive_file = Self::try_from((archive_path, MAX_ARCHIVE_BYTES))?
            .0
            .ok_or_else(|| io::Error::other("missing verified archive"))?;
        Self::try_from((archive_file.try_clone()?, IMAGE_SHA256))?;
        archive_file.seek(SeekFrom::Start(0))?;
        Ok(Self(Some(archive_file)))
    }
}

struct GuestDisk;

impl TryFrom<(&Settings, &Preparation<'_>)> for GuestDisk {
    type Error = io::Error;

    fn try_from((settings, preparation): (&Settings, &Preparation<'_>)) -> io::Result<Self> {
        preparation.check()?;
        let disk_path = SettingsPaths::from(settings).disk;
        let marker = settings.directory.join("data.new");
        match std::fs::metadata(&disk_path) {
            Ok(metadata) if metadata.len() > 0 => {
                if metadata.blocks() == 0 && !marker.exists() {
                    let mut pending = tempfile::NamedTempFile::new_in(&settings.directory)?;
                    io::Write::write_all(&mut pending, b"new")?;
                    pending.as_file().sync_all()?;
                    pending.persist(marker).map_err(io::Error::other)?;
                }
                return Ok(Self);
            }
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
        let disk = tempfile::NamedTempFile::new_in(&settings.directory)?;
        disk.as_file()
            .set_len(settings.disk_gib * 1024 * 1024 * 1024)?;
        disk.as_file().sync_all()?;
        let mut pending = tempfile::NamedTempFile::new_in(&settings.directory)?;
        io::Write::write_all(&mut pending, b"new")?;
        pending.as_file().sync_all()?;
        preparation.check()?;
        pending.persist(marker).map_err(io::Error::other)?;
        preparation.check()?;
        disk.persist(&disk_path).map_err(io::Error::other)?;
        Ok(Self)
    }
}

pub(crate) struct GuestImage(Settings);

impl GuestImage {
    pub(crate) fn new(settings: &Settings) -> Self {
        Self(settings.clone())
    }

    pub(crate) fn prepare(&self, preparation: &Preparation<'_>) -> io::Result<()> {
        preparation.check()?;
        let rootfs = SettingsPaths::from(&self.0).rootfs;
        let marker_path = rootfs.join(".vmux-image");
        let marker_matches = GuestArchive::try_from((marker_path.as_path(), MAX_MARKER_BYTES))
            .ok()
            .and_then(|archive| archive.0)
            .and_then(|file| {
                let mut bytes = Vec::new();
                file.take(MAX_MARKER_BYTES + 1)
                    .read_to_end(&mut bytes)
                    .ok()?;
                (bytes.len() as u64 <= MAX_MARKER_BYTES)
                    .then(|| String::from_utf8(bytes).ok())
                    .flatten()
            })
            .is_some_and(|text| text.trim() == IMAGE_SHA256);
        let image_ready = std::fs::symlink_metadata(&rootfs)
            .is_ok_and(|meta| meta.file_type().is_dir())
            && marker_matches;
        if !image_ready {
            let archive_path = self.0.directory.join("alpine.tar.gz");
            let archive_file = GuestArchive::try_from((
                archive_path.as_path(),
                self.0.directory.as_path(),
                preparation,
            ))?
            .0
            .ok_or_else(|| io::Error::other("missing archive file"))?;
            preparation.check()?;
            let staging = tempfile::tempdir_in(&self.0.directory)?;
            let mut tar = tar::Archive::new(GzDecoder::new(archive_file));
            tar.set_preserve_permissions(true);
            tar.unpack(staging.path())?;
            preparation.check()?;
            vmux_path::AtomicFile::write(
                staging.path().join(".vmux-image"),
                IMAGE_SHA256.as_bytes(),
            )?;
            if let Ok(meta) = std::fs::symlink_metadata(&rootfs) {
                if meta.file_type().is_dir() {
                    std::fs::remove_dir_all(&rootfs)?;
                } else {
                    std::fs::remove_file(&rootfs)?;
                }
            }
            std::fs::rename(staging.path(), &rootfs)?;
            let _ = staging.keep();
        }
        preparation.check()?;
        let root = Root::try_from(&self.0)?;
        Root::try_from((
            &root,
            "sbin/vmux-init",
            include_str!("../guest-init.sh").as_bytes(),
            0o755,
        ))?;
        Root::try_from((
            &root,
            "sbin/vmux-control",
            include_str!("../guest-control.sh").as_bytes(),
            0o755,
        ))?;
        GuestDisk::try_from((&self.0, preparation))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disk_initialization_failure_publishes_nothing_and_retry_recovers() {
        let directory = vmux_test::TempDir::new("vm").unwrap();
        let mut settings = Settings::new(directory.path().join("engine"), directory.path());
        settings.disk_gib = 1;
        crate::SettingsIo::validate(&mut settings).unwrap();
        let marker = settings.directory.join("data.new");
        std::fs::create_dir(&marker).unwrap();
        assert!(GuestDisk::try_from((&settings, &Preparation::new(None))).is_err());
        assert!(!SettingsPaths::from(&settings).disk.exists());
        std::fs::remove_dir(&marker).unwrap();
        GuestDisk::try_from((&settings, &Preparation::new(None))).unwrap();
        assert_eq!(
            std::fs::metadata(SettingsPaths::from(&settings).disk)
                .unwrap()
                .len(),
            1024 * 1024 * 1024
        );
        assert_eq!(std::fs::read(marker).unwrap(), b"new");
    }

    #[test]
    fn disk_preparation_repairs_empty_legacy_disks_and_preserves_existing_data() {
        let directory = vmux_test::TempDir::new("vm").unwrap();
        let mut settings = Settings::new(directory.path().join("engine"), directory.path());
        settings.disk_gib = 1;
        crate::SettingsIo::validate(&mut settings).unwrap();
        std::fs::write(SettingsPaths::from(&settings).disk, b"").unwrap();
        GuestDisk::try_from((&settings, &Preparation::new(None))).unwrap();
        assert_eq!(
            std::fs::metadata(SettingsPaths::from(&settings).disk)
                .unwrap()
                .len(),
            1024 * 1024 * 1024
        );
        std::fs::write(
            SettingsPaths::from(&settings).disk,
            b"existing disk contents",
        )
        .unwrap();
        std::fs::remove_file(settings.directory.join("data.new")).unwrap();
        GuestDisk::try_from((&settings, &Preparation::new(None))).unwrap();
        assert_eq!(
            std::fs::read(SettingsPaths::from(&settings).disk).unwrap(),
            b"existing disk contents"
        );
        assert!(!settings.directory.join("data.new").exists());
    }

    #[test]
    fn corrupted_guest_image_is_refused_before_extraction() {
        let digest = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        GuestArchive::try_from((&b"abc"[..], digest)).unwrap();
        let error = GuestArchive::try_from((&b"abd"[..], digest))
            .err()
            .expect("mismatch must fail");
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
    }
}
