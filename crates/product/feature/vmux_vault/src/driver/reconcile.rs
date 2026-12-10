use std::io::Write;
#[cfg(unix)]
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::Path;
use std::process::Command;

use crate::storage::{
    EntryKind, FileAttributes, FileTimestamp, Hex, LocalEntry, LocalFingerprint, LocalPath,
    SnapshotPath,
};

pub(crate) struct ReconcileIo;

impl ReconcileIo {
    pub(crate) fn conflict_label() -> String {
        let device = Command::new("/bin/hostname")
            .output()
            .ok()
            .filter(|output| output.status.success())
            .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_string())
            .filter(|device| !device.is_empty())
            .unwrap_or_else(|| "device".to_string());
        let cleaned = device
            .chars()
            .map(|character| {
                if character.is_ascii_alphanumeric() || matches!(character, '-' | '_') {
                    character
                } else {
                    '-'
                }
            })
            .collect::<String>();
        let trimmed = cleaned.trim_matches('-');
        let label_host = if trimmed.is_empty() {
            "device"
        } else {
            trimmed
        };
        format!(
            "{} {}",
            label_host,
            chrono::Local::now().format("%Y-%m-%d %H-%M-%S")
        )
    }

    pub(crate) fn merge_text(
        baseline: &[u8],
        local: &[u8],
        remote: &[u8],
        strategy_flag: &str,
    ) -> Result<Vec<u8>, String> {
        if std::str::from_utf8(baseline).is_err()
            || std::str::from_utf8(local).is_err()
            || std::str::from_utf8(remote).is_err()
        {
            return Err("Vault text merge requires UTF-8 files".to_string());
        }
        let directory = std::env::temp_dir().join(format!("vmux-vault-merge-{}", Hex::random(8)?));
        #[cfg(unix)]
        std::fs::DirBuilder::new()
            .mode(0o700)
            .create(&directory)
            .map_err(|error| error.to_string())?;
        #[cfg(not(unix))]
        std::fs::create_dir(&directory).map_err(|error| error.to_string())?;
        let baseline_path = directory.join("baseline");
        let local_path = directory.join("local");
        let remote_path = directory.join("remote");
        let result = (|| {
            Self::write_private_temp(&baseline_path, baseline)?;
            Self::write_private_temp(&local_path, local)?;
            Self::write_private_temp(&remote_path, remote)?;
            let mut command = Command::new("git");
            vmux_job::process::GitEnv.scrub(&mut command);
            let output = command
                .arg("merge-file")
                .arg(strategy_flag)
                .arg("--stdout")
                .arg(&local_path)
                .arg(&baseline_path)
                .arg(&remote_path)
                .output()
                .map_err(|error| format!("failed to merge Vault text: {error}"))?;
            if output.status.code().is_some_and(|code| code <= 127) {
                Ok(output.stdout)
            } else {
                Err(String::from_utf8_lossy(&output.stderr).trim().to_string())
            }
        })();
        let _ = std::fs::remove_dir_all(directory);
        result
    }

    fn write_private_temp(path: &Path, bytes: &[u8]) -> Result<(), String> {
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        options.mode(0o600);
        let mut file = options.open(path).map_err(|error| error.to_string())?;
        file.write_all(bytes).map_err(|error| error.to_string())
    }

    fn ensure_no_symlink_ancestors(root: &Path, relative: &str) -> Result<(), String> {
        let mut cursor = root.to_path_buf();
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

    pub(crate) fn verify_fingerprints(
        root: &Path,
        expected: &[(String, Option<LocalFingerprint>)],
    ) -> Result<(), String> {
        for (relative, expected) in expected {
            let path = root.join(relative);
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
                        mode: FileAttributes::mode(&metadata),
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

    pub(crate) fn apply_mutation(
        root: &Path,
        relative: &str,
        entry: Option<&LocalEntry>,
    ) -> Result<(), String> {
        SnapshotPath(relative).validate()?;
        Self::ensure_no_symlink_ancestors(root, relative)?;
        let path = root.join(relative);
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
                        FileAttributes::create_symlink(&path, &entry.data)?;
                        if let Err(error) = vmux_path::ScopedPath::resolve(root, relative) {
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
                    if directory == root || !directory.starts_with(root) {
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

#[cfg(test)]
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
        ReconcileIo::apply_mutation(root.path(), "sub/up", Some(&up_entry)).unwrap();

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
            ReconcileIo::apply_mutation(root.path(), "sub/escape", Some(&escape_entry)).is_err()
        );
        assert!(std::fs::symlink_metadata(root.path().join("sub/escape")).is_err());
    }
}
