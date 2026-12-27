use std::path::Path;

#[cfg(feature = "host")]
use crate::platform::{CreatedSymlink, FileMode};
#[cfg(feature = "host")]
use crate::storage::{
    EntryKind, FileTimestamp, LocalEntry, LocalFingerprint, LocalPath, SnapshotPath,
};

pub(crate) struct VaultFile<'a>(pub(crate) &'a Path);

impl VaultFile<'_> {
    pub(crate) const MAX_FILE_BYTES: u64 = 64 * 1024 * 1024;

    pub(crate) fn read_regular_bounded(&self) -> Result<Vec<u8>, String> {
        vmux_path::BoundedFile::read_regular(self.0, Self::MAX_FILE_BYTES)
            .map_err(|error| error.to_string())
    }
}

#[cfg(feature = "host")]
pub(crate) struct VaultRoot<'a>(pub(crate) &'a Path);

#[cfg(feature = "host")]
impl VaultRoot<'_> {
    pub(crate) fn ensure_dir(&self) -> Result<(), String> {
        std::fs::create_dir_all(self.0).map_err(|error| error.to_string())
    }

    pub(crate) fn read_entry(&self, relative: &str) -> Result<LocalEntry, String> {
        SnapshotPath(relative).validate()?;
        self.ensure_no_symlink_ancestors(relative)?;
        let path = self.0.join(relative);
        let metadata = std::fs::symlink_metadata(&path).map_err(|error| error.to_string())?;
        if !metadata.file_type().is_file() {
            return Err(format!("Vault entry is not a regular file: {relative}"));
        }
        let data = VaultFile(&path).read_regular_bounded()?;
        let (modified_secs, modified_nanos) = FileTimestamp(&metadata).get();
        Ok(LocalEntry {
            kind: EntryKind::File,
            mode: FileMode::from(&metadata).0,
            size: data.len() as u64,
            modified_secs,
            modified_nanos,
            data,
            digest: String::new(),
        })
    }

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
                        CreatedSymlink::try_from((path.as_path(), entry.data.as_slice()))?;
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

#[cfg(feature = "host")]
pub(crate) struct VaultFingerprintVerifier<'a>(pub(crate) &'a Path);

#[cfg(feature = "host")]
impl VaultFingerprintVerifier<'_> {
    pub(crate) fn verify(
        &self,
        expected: &[(String, Option<LocalFingerprint>)],
    ) -> Result<(), String> {
        for (relative, expected) in expected {
            let path = self.0.join(relative);
            let observed = match std::fs::symlink_metadata(&path) {
                Ok(metadata) => {
                    let kind = if metadata.file_type().is_symlink() {
                        EntryKind::Symlink
                    } else if metadata.file_type().is_file() {
                        EntryKind::File
                    } else {
                        return Err(format!("Vault local file changed during sync: {relative}"));
                    };
                    let (modified_secs, modified_nanos) = FileTimestamp(&metadata).get();
                    Some(LocalFingerprint {
                        kind,
                        mode: FileMode::from(&metadata).0,
                        size: metadata.len(),
                        modified_secs,
                        modified_nanos,
                    })
                }
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
                Err(error) => return Err(error.to_string()),
            };
            let matches = match (expected, observed) {
                (Some(expected), Some(observed)) => {
                    expected.kind == observed.kind
                        && expected.mode == observed.mode
                        && expected.size == observed.size
                        && expected.modified_secs == observed.modified_secs
                        && expected.modified_nanos == observed.modified_nanos
                }
                (None, None) => true,
                _ => false,
            };
            if !matches {
                return Err(format!("Vault local file changed during sync: {relative}"));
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
        let root = vmux_test::TestTempDir::new("vmux-vault-files").unwrap();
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
