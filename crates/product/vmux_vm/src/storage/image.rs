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

pub(crate) struct GuestImage;

impl GuestImage {
    const URL: &str = "https://dl-cdn.alpinelinux.org/alpine/v3.24/releases/aarch64/alpine-minirootfs-3.24.4-aarch64.tar.gz";
    const SHA256: &str = "4b14c18f7e90a063b61462ea1462a5732c154bf6adad594974fe6487cd98a8de";
    const MAX_MARKER_BYTES: u64 = 256;
    const MAX_ARCHIVE_BYTES: u64 = 128 * 1024 * 1024;

    fn open_regular(path: &Path, max_bytes: u64) -> io::Result<File> {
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
        Ok(file)
    }

    pub(crate) fn prepare(settings: &Settings, preparation: &Preparation<'_>) -> io::Result<()> {
        preparation.check()?;
        let rootfs = SettingsPaths::from(settings).rootfs;
        let marker_matches =
            Self::open_regular(&rootfs.join(".vmux-image"), Self::MAX_MARKER_BYTES)
                .ok()
                .and_then(|file| {
                    let mut bytes = Vec::new();
                    file.take(Self::MAX_MARKER_BYTES + 1)
                        .read_to_end(&mut bytes)
                        .ok()?;
                    (bytes.len() as u64 <= Self::MAX_MARKER_BYTES)
                        .then(|| String::from_utf8(bytes).ok())
                        .flatten()
                })
                .is_some_and(|text| text.trim() == Self::SHA256);
        let image_ready = std::fs::symlink_metadata(&rootfs)
            .is_ok_and(|meta| meta.file_type().is_dir())
            && marker_matches;
        if !image_ready {
            let archive = settings.directory.join("alpine.tar.gz");
            let archive_valid = Self::open_regular(&archive, Self::MAX_ARCHIVE_BYTES)
                .ok()
                .and_then(|file| Self::verify(file, Self::SHA256).ok())
                .is_some();
            if !archive_valid {
                let _ = std::fs::remove_file(&archive);
                let temporary = tempfile::NamedTempFile::new_in(&settings.directory)?;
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
                        .arg(Self::URL),
                )?;
                if !status.success() {
                    return Err(io::Error::other(format!("download guest image: {status}")));
                }
                Self::verify(
                    Self::open_regular(temporary.path(), Self::MAX_ARCHIVE_BYTES)?,
                    Self::SHA256,
                )?;
                temporary.persist(&archive).map_err(io::Error::other)?;
            }
            let mut archive_file = Self::open_regular(&archive, Self::MAX_ARCHIVE_BYTES)?;
            Self::verify(archive_file.try_clone()?, Self::SHA256)?;
            archive_file.seek(SeekFrom::Start(0))?;
            preparation.check()?;
            let staging = tempfile::tempdir_in(&settings.directory)?;
            let mut tar = tar::Archive::new(GzDecoder::new(archive_file));
            tar.set_preserve_permissions(true);
            tar.unpack(staging.path())?;
            preparation.check()?;
            vmux_path::AtomicFile::write(
                staging.path().join(".vmux-image"),
                Self::SHA256.as_bytes(),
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
        let root = Root::open(settings)?;
        root.write(
            "sbin/vmux-init",
            include_str!("../guest-init.sh").as_bytes(),
            0o755,
        )?;
        root.write(
            "sbin/vmux-control",
            include_str!("../guest-control.sh").as_bytes(),
            0o755,
        )?;
        Self::prepare_disk(settings, preparation)?;
        Ok(())
    }

    fn prepare_disk(settings: &Settings, preparation: &Preparation<'_>) -> io::Result<()> {
        preparation.check()?;
        let marker = settings.directory.join("data.new");
        match std::fs::metadata(SettingsPaths::from(settings).disk) {
            Ok(metadata) if metadata.len() > 0 => {
                if metadata.blocks() == 0 && !marker.exists() {
                    let mut pending = tempfile::NamedTempFile::new_in(&settings.directory)?;
                    io::Write::write_all(&mut pending, b"new")?;
                    pending.as_file().sync_all()?;
                    pending.persist(marker).map_err(io::Error::other)?;
                }
                return Ok(());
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
        disk.persist(SettingsPaths::from(settings).disk)
            .map_err(io::Error::other)?;
        Ok(())
    }

    fn verify(mut source: impl Read, expected: &str) -> io::Result<()> {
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
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disk_initialization_failure_publishes_nothing_and_retry_recovers() {
        let directory = tempfile::tempdir().unwrap();
        let mut settings = Settings::new(directory.path().join("engine"), directory.path());
        settings.disk_gib = 1;
        crate::SettingsIo::validate(&mut settings).unwrap();
        let marker = settings.directory.join("data.new");
        std::fs::create_dir(&marker).unwrap();
        assert!(GuestImage::prepare_disk(&settings, &Preparation::new(None)).is_err());
        assert!(!SettingsPaths::from(&settings).disk.exists());
        std::fs::remove_dir(&marker).unwrap();
        GuestImage::prepare_disk(&settings, &Preparation::new(None)).unwrap();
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
        let directory = tempfile::tempdir().unwrap();
        let mut settings = Settings::new(directory.path().join("engine"), directory.path());
        settings.disk_gib = 1;
        crate::SettingsIo::validate(&mut settings).unwrap();
        std::fs::write(SettingsPaths::from(&settings).disk, b"").unwrap();
        GuestImage::prepare_disk(&settings, &Preparation::new(None)).unwrap();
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
        GuestImage::prepare_disk(&settings, &Preparation::new(None)).unwrap();
        assert_eq!(
            std::fs::read(SettingsPaths::from(&settings).disk).unwrap(),
            b"existing disk contents"
        );
        assert!(!settings.directory.join("data.new").exists());
    }

    #[test]
    fn corrupted_guest_image_is_refused_before_extraction() {
        let digest = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        GuestImage::verify(&b"abc"[..], digest).unwrap();
        let error = GuestImage::verify(&b"abd"[..], digest).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
    }
}
