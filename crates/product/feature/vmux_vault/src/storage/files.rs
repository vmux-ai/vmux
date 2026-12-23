use std::fs::File;
use std::path::Path;

use crate::platform::{Platform, VaultPlatform};
#[cfg(feature = "host")]
use crate::storage::{EntryKind, LocalEntry, LocalPath, SnapshotPath};

pub(crate) struct VaultFile<'a>(pub(crate) &'a Path);

impl VaultFile<'_> {
    const MAX_FILE_BYTES: u64 = 64 * 1024 * 1024;

    pub(crate) fn read_regular_bounded(&self) -> Result<Vec<u8>, String> {
        let mut options = std::fs::OpenOptions::new();
        options.read(true);
        Platform::apply_regular_read_flags(&mut options);
        let file = options.open(self.0).map_err(|error| error.to_string())?;
        self.read_opened(file)
    }

    pub(crate) fn read_regular_utf8_optional(&self) -> Result<Option<String>, String> {
        let mut options = std::fs::OpenOptions::new();
        options.read(true);
        Platform::apply_regular_read_flags(&mut options);
        let file = match options.open(self.0) {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.to_string()),
        };
        let bytes = self.read_opened(file)?;
        String::from_utf8(bytes)
            .map(Some)
            .map_err(|error| error.to_string())
    }

    fn read_opened(&self, file: File) -> Result<Vec<u8>, String> {
        let meta = file.metadata().map_err(|error| error.to_string())?;
        if !meta.file_type().is_file() || meta.len() > Self::MAX_FILE_BYTES {
            return Err(format!(
                "Vault file is not a regular file within size limit: {}",
                self.0.display()
            ));
        }
        let mut bytes = Vec::with_capacity(meta.len() as usize);
        std::io::Read::read_to_end(
            &mut std::io::Read::take(file, Self::MAX_FILE_BYTES + 1),
            &mut bytes,
        )
        .map_err(|error| error.to_string())?;
        if bytes.len() as u64 > Self::MAX_FILE_BYTES {
            return Err(format!(
                "Vault file exceeds size limit: {}",
                self.0.display()
            ));
        }
        Ok(bytes)
    }
}

#[cfg(feature = "host")]
pub(crate) struct VaultRoot<'a>(pub(crate) &'a Path);

#[cfg(feature = "host")]
impl VaultRoot<'_> {
    fn ensure_no_symlink_ancestors(&self, relative: &str) -> Result<(), String> {
        let mut cursor = self.0.to_path_buf();
        let components: Vec<_> = Path::new(relative).components().collect();
        for component in components.iter().take(components.len().saturating_sub(1)) {
            cursor.push(component.as_os_str());
            if let Ok(meta) = std::fs::symlink_metadata(&cursor)
                && meta.file_type().is_symlink()
            {
                return Err("Vault mutation cannot traverse symlink directory".to_string());
            }
        }
        Ok(())
    }

    pub(crate) fn apply_mutation(
        &self,
        relative: &str,
        entry: Option<&LocalEntry>,
    ) -> Result<(), String> {
        SnapshotPath(relative).validate()?;
        self.ensure_no_symlink_ancestors(relative)?;
        let path = self.0.join(relative);
        match entry {
            Some(entry) => {
                if entry.kind == EntryKind::Symlink {
                    SnapshotPath(relative).validate_symlink_target(&entry.data)?;
                }
                if let Some(parent) = path.parent() {
                    std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
                }
                match entry.kind {
                    EntryKind::File => {
                        if std::fs::symlink_metadata(&path)
                            .is_ok_and(|meta| !meta.file_type().is_file())
                        {
                            LocalPath(&path).remove()?;
                        }
                        vmux_path::AtomicFile::write_with_mode(
                            &path,
                            &entry.data,
                            entry.mode & 0o777,
                        )
                        .map_err(|error| error.to_string())?;
                    }
                    EntryKind::Symlink => {
                        LocalPath(&path).remove()?;
                        Platform::create_symlink(&path, &entry.data)?;
                        if let Err(error) = vmux_path::ScopedPath::resolve(self.0, relative) {
                            let _ = LocalPath(&path).remove();
                            return Err(format!(
                                "Vault symlink target escapes Vault root: {error}"
                            ));
                        }
                    }
                }
            }
            None => {
                LocalPath(&path).remove()?;
                let mut parent = path.parent();
                while let Some(directory) = parent {
                    if directory == self.0 || !directory.starts_with(self.0) {
                        break;
                    }
                    if std::fs::remove_dir(directory).is_err() {
                        break;
                    }
                    parent = directory.parent();
                }
            }
        }
        Ok(())
    }
}

#[cfg(all(test, feature = "host"))]
mod tests {
    use super::*;

    #[test]
    fn validate_symlink_target_rejects_parent_after_normal_segment() {
        assert!(
            SnapshotPath("sub/up")
                .validate_symlink_target(b"..")
                .is_ok()
        );
        assert!(
            SnapshotPath("sub/escape")
                .validate_symlink_target(b"up/../outside")
                .is_err()
        );
    }

    #[cfg(unix)]
    #[test]
    fn apply_mutation_rejects_chained_symlink_escape() {
        let root = tempfile::tempdir().unwrap();
        let up_entry = LocalEntry {
            kind: EntryKind::Symlink,
            mode: 0o120000,
            size: 2,
            modified_secs: 0,
            modified_nanos: 0,
            data: b"..".to_vec(),
            digest: String::new(),
        };
        VaultRoot(root.path())
            .apply_mutation("sub/up", Some(&up_entry))
            .unwrap();

        let escape_entry = LocalEntry {
            kind: EntryKind::Symlink,
            mode: 0o120000,
            size: 13,
            modified_secs: 0,
            modified_nanos: 0,
            data: b"up/../outside".to_vec(),
            digest: String::new(),
        };
        assert!(
            VaultRoot(root.path())
                .apply_mutation("sub/escape", Some(&escape_entry))
                .is_err()
        );
        assert!(std::fs::symlink_metadata(root.path().join("sub/escape")).is_err());
    }
}
