use std::io;
use std::path::Path;
#[cfg(feature = "recording")]
use std::sync::atomic::{AtomicU64, Ordering};

#[cfg(feature = "recording")]
static RENAME_SEQUENCE: AtomicU64 = AtomicU64::new(0);

#[allow(dead_code)]
pub(crate) struct CaptureFsIo;

impl CaptureFsIo {
    #[allow(dead_code)]
    pub(crate) fn create_dir_all(path: &Path) -> io::Result<()> {
        std::fs::create_dir_all(path)
    }

    #[cfg(feature = "recording")]
    pub(crate) fn create_dir(path: &Path) -> io::Result<()> {
        std::fs::create_dir(path)
    }

    #[cfg(feature = "recording")]
    pub(crate) fn rename(source: &Path, target: &Path) -> io::Result<()> {
        match std::fs::rename(source, target) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == io::ErrorKind::CrossesDevices => {
                Self::copy_replace(source, target)
            }
            Err(error) => Err(error),
        }
    }

    #[cfg(feature = "recording")]
    pub(crate) fn copy_replace(source: &Path, target: &Path) -> io::Result<()> {
        let parent = target.parent().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "rename target parent is unavailable",
            )
        })?;
        let sequence = RENAME_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let staging = parent.join(format!(
            ".vmux-capture-{}-{sequence}.tmp",
            std::process::id()
        ));
        let mut reader = std::fs::File::open(source)?;
        let mut writer = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&staging)?;
        let write_result = io::copy(&mut reader, &mut writer).and_then(|_| writer.sync_all());
        drop(writer);
        if let Err(error) = write_result {
            let _ = std::fs::remove_file(&staging);
            return Err(error);
        }
        if let Err(error) = std::fs::rename(&staging, target) {
            let _ = std::fs::remove_file(&staging);
            return Err(error);
        }
        if let Err(error) = std::fs::remove_file(source)
            && error.kind() != io::ErrorKind::NotFound
        {
            return Err(error);
        }
        Ok(())
    }

    #[cfg(feature = "recording")]
    pub(crate) fn file_size(path: &Path) -> io::Result<u64> {
        std::fs::metadata(path).map(|metadata| metadata.len())
    }

    #[cfg(feature = "recording")]
    pub(crate) fn remove_file(path: &Path) -> io::Result<()> {
        std::fs::remove_file(path)
    }

    #[cfg(feature = "recording")]
    pub(crate) fn remove_dir(path: &Path) -> io::Result<()> {
        std::fs::remove_dir(path)
    }
}

#[cfg(all(test, feature = "recording"))]
mod tests {
    use super::*;

    #[test]
    fn copy_replace_copies_syncs_replaces_and_removes_source() {
        let source_dir = tempfile::tempdir().unwrap();
        let target_dir = tempfile::tempdir().unwrap();
        let source = source_dir.path().join("recording.mp4");
        let target = target_dir.path().join("published.mp4");
        std::fs::write(&source, b"encoded video payload").unwrap();

        CaptureFsIo::copy_replace(&source, &target).unwrap();

        assert_eq!(std::fs::read(&target).unwrap(), b"encoded video payload");
        assert!(!source.exists());
        let leftover = std::fs::read_dir(target_dir.path())
            .unwrap()
            .filter_map(|entry| entry.ok())
            .filter(|entry| {
                entry
                    .file_name()
                    .to_str()
                    .is_some_and(|name| name.ends_with(".tmp"))
            })
            .count();
        assert_eq!(leftover, 0);
    }

    #[test]
    fn copy_replace_cleans_up_staging_and_preserves_source_when_target_fails() {
        let source_dir = tempfile::tempdir().unwrap();
        let target_dir = tempfile::tempdir().unwrap();
        let source = source_dir.path().join("recording.mp4");
        let target = target_dir.path().join("blocked.mp4");
        std::fs::write(&source, b"encoded video payload").unwrap();
        std::fs::create_dir(&target).unwrap();
        std::fs::write(target.join("nested"), b"keep").unwrap();

        assert!(CaptureFsIo::copy_replace(&source, &target).is_err());
        assert_eq!(std::fs::read(&source).unwrap(), b"encoded video payload");
        let leftover = std::fs::read_dir(target_dir.path())
            .unwrap()
            .filter_map(|entry| entry.ok())
            .filter(|entry| {
                entry
                    .file_name()
                    .to_str()
                    .is_some_and(|name| name.ends_with(".tmp"))
            })
            .count();
        assert_eq!(leftover, 0);
    }
}
