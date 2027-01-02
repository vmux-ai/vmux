#[cfg(feature = "host")]
use std::fs;
#[cfg(feature = "host")]
use std::io::ErrorKind;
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
}

impl TryFrom<VaultFile<'_>> for Vec<u8> {
    type Error = String;

    fn try_from(file: VaultFile<'_>) -> Result<Self, String> {
        Vec::<u8>::try_from(vmux_path::BoundedRegular(file.0, VaultFile::MAX_FILE_BYTES))
            .map_err(|error| error.to_string())
    }
}

#[cfg(feature = "host")]
pub(crate) struct VaultRoot<'a> {
    pub(crate) root: &'a Path,
    pub(crate) relative: &'a str,
    pub(crate) entry: Option<&'a LocalEntry>,
}

#[cfg(feature = "host")]
impl TryFrom<VaultRoot<'_>> for () {
    type Error = String;

    fn try_from(mutation: VaultRoot<'_>) -> Result<Self, String> {
        let VaultRoot {
            root,
            relative,
            entry,
        } = mutation;
        <()>::try_from(SnapshotPath(relative))?;
        let mut cursor = root.to_path_buf();
        let components: Vec<_> = Path::new(relative).components().collect();
        for component in components.iter().take(components.len().saturating_sub(1)) {
            cursor.push(component.as_os_str());
            if let Ok(meta) = fs::symlink_metadata(&cursor)
                && meta.file_type().is_symlink()
            {
                return Err("Vault mutation cannot traverse symlink directory".to_string());
            }
        }
        let path = root.join(relative);
        match entry {
            Some(entry) => {
                if entry.kind == EntryKind::Symlink {
                    SnapshotPath::try_from((SnapshotPath(relative), entry.data.as_slice()))?;
                }
                if let Some(parent) = path.parent() {
                    fs::create_dir_all(parent).map_err(|error| error.to_string())?;
                }
                match entry.kind {
                    EntryKind::File => {
                        if fs::symlink_metadata(&path).is_ok_and(|meta| !meta.file_type().is_file())
                        {
                            <()>::try_from(LocalPath(&path))?;
                        }
                        vmux_path::AtomicPublication::from((
                            path.as_ref(),
                            entry.data.as_ref(),
                            entry.mode & 0o777,
                        ))
                        .result
                        .map_err(|error| error.to_string())?;
                    }
                    EntryKind::Symlink => {
                        <()>::try_from(LocalPath(&path))?;
                        CreatedSymlink::try_from((path.as_path(), entry.data.as_slice()))?;
                        if let Err(error) =
                            vmux_path::ScopedPath::try_from((root, relative.as_ref()))
                        {
                            let _ = <()>::try_from(LocalPath(&path));
                            return Err(format!(
                                "Vault symlink target escapes Vault root: {error}"
                            ));
                        }
                    }
                }
            }
            None => {
                <()>::try_from(LocalPath(&path))?;
                let mut parent = path.parent();
                while let Some(directory) = parent {
                    if directory == root || !directory.starts_with(root) {
                        break;
                    }
                    if fs::remove_dir(directory).is_err() {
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
impl TryFrom<(&Path, &str)> for LocalEntry {
    type Error = String;

    fn try_from((root, relative): (&Path, &str)) -> Result<Self, String> {
        <()>::try_from(SnapshotPath(relative))?;
        let mut cursor = root.to_path_buf();
        let components: Vec<_> = Path::new(relative).components().collect();
        for component in components.iter().take(components.len().saturating_sub(1)) {
            cursor.push(component.as_os_str());
            if let Ok(meta) = fs::symlink_metadata(&cursor)
                && meta.file_type().is_symlink()
            {
                return Err("Vault mutation cannot traverse symlink directory".to_string());
            }
        }
        let path = root.join(relative);
        let metadata = fs::symlink_metadata(&path).map_err(|error| error.to_string())?;
        if !metadata.file_type().is_file() {
            return Err(format!("Vault entry is not a regular file: {relative}"));
        }
        let data = Vec::try_from(VaultFile(&path))?;
        let (modified_secs, modified_nanos) = <(u64, u32)>::from(FileTimestamp(&metadata));
        Ok(Self {
            kind: EntryKind::File,
            mode: FileMode::from(&metadata).0,
            size: data.len() as u64,
            modified_secs,
            modified_nanos,
            data,
            digest: String::new(),
        })
    }
}

#[cfg(feature = "host")]
pub(crate) struct VaultFingerprintVerifier<'a> {
    pub(crate) root: &'a Path,
    pub(crate) expected: &'a [(String, Option<LocalFingerprint>)],
}

#[cfg(feature = "host")]
impl TryFrom<VaultFingerprintVerifier<'_>> for () {
    type Error = String;

    fn try_from(verifier: VaultFingerprintVerifier<'_>) -> Result<Self, String> {
        for (relative, expected) in verifier.expected {
            let path = verifier.root.join(relative);
            let observed = match fs::symlink_metadata(&path) {
                Ok(metadata) => {
                    let kind = if metadata.file_type().is_symlink() {
                        EntryKind::Symlink
                    } else if metadata.file_type().is_file() {
                        EntryKind::File
                    } else {
                        return Err(format!("Vault local file changed during sync: {relative}"));
                    };
                    let (modified_secs, modified_nanos) =
                        <(u64, u32)>::from(FileTimestamp(&metadata));
                    Some(LocalFingerprint {
                        kind,
                        mode: FileMode::from(&metadata).0,
                        size: metadata.len(),
                        modified_secs,
                        modified_nanos,
                    })
                }
                Err(error) if error.kind() == ErrorKind::NotFound => None,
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
        assert!(SnapshotPath::try_from((SnapshotPath("sub/up"), b"..".as_slice())).is_ok());
        assert!(
            SnapshotPath::try_from((SnapshotPath("sub/escape"), b"up/../outside".as_slice()))
                .is_err()
        );
    }

    #[cfg(unix)]
    #[test]
    fn apply_mutation_rejects_chained_symlink_escape() {
        let root = vmux_test::TempDir::new("vmux-vault-files").unwrap();
        let up_entry = LocalEntry {
            kind: EntryKind::Symlink,
            mode: 0o120000,
            size: 2,
            modified_secs: 0,
            modified_nanos: 0,
            data: b"..".to_vec(),
            digest: String::new(),
        };
        <()>::try_from(VaultRoot {
            root: root.path(),
            relative: "sub/up",
            entry: Some(&up_entry),
        })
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
            <()>::try_from(VaultRoot {
                root: root.path(),
                relative: "sub/escape",
                entry: Some(&escape_entry),
            })
            .is_err()
        );
        assert!(fs::symlink_metadata(root.path().join("sub/escape")).is_err());
    }
}
