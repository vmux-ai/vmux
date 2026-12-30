use std::collections::BTreeMap;
use std::fs::{self, DirEntry, Metadata};
use std::path::{Component, MAIN_SEPARATOR, Path, PathBuf};

use ron::ser;
use ron::value::Map;
use vmux_path::{AtomicFile, BoundedFile};

use super::files::VaultFile;
use super::repository::VaultRepositoryPath;
use super::snapshot::{
    EntryKind, FileTimestamp, Hex, LocalEntry, LocalFingerprint, LocalState, LocalStateEntry,
    SnapshotPath,
};
use crate::platform::{FileMode, SymlinkTarget};

pub(crate) struct VaultSync<'a>(pub(crate) &'a Path);

pub(crate) struct VaultLocalState<'a>(pub(crate) &'a Path);

pub(crate) struct VaultLocalStateFile<'a>(
    pub(crate) &'a Path,
    pub(crate) &'a BTreeMap<String, LocalEntry>,
);

pub(crate) struct ManagedPath<'a> {
    pub(crate) path: &'a Path,
    pub(crate) include_suffixes: bool,
}

pub(crate) struct LocalPath<'a>(pub(crate) &'a Path);

pub(crate) struct RonMap<'a>(pub(crate) &'a Map);

impl TryFrom<VaultSync<'_>> for Vec<(String, PathBuf, EntryKind, Metadata)> {
    type Error = String;

    fn try_from(sync: VaultSync<'_>) -> Result<Self, String> {
        let mut results = Vec::new();
        if !sync.0.exists() {
            return Ok(results);
        }
        let mut stack = vec![sync.0.to_path_buf()];
        while let Some(directory) = stack.pop() {
            let mut entries = fs::read_dir(&directory)
                .map_err(|error| error.to_string())?
                .collect::<Result<Vec<_>, _>>()
                .map_err(|error| error.to_string())?;
            entries.sort_by_key(DirEntry::file_name);
            let mut subdirs = Vec::new();
            for entry in entries {
                let path = entry.path();
                let relative = path
                    .strip_prefix(sync.0)
                    .map_err(|error| error.to_string())?;
                if bool::from(ManagedPath {
                    path: relative,
                    include_suffixes: true,
                }) {
                    continue;
                }
                let metadata = fs::symlink_metadata(&path).map_err(|error| error.to_string())?;
                if metadata.file_type().is_dir() {
                    subdirs.push(path);
                    continue;
                }
                let kind = if metadata.file_type().is_symlink() {
                    EntryKind::Symlink
                } else if metadata.file_type().is_file() {
                    EntryKind::File
                } else {
                    continue;
                };
                let relative = relative
                    .to_str()
                    .ok_or_else(|| "Vault paths must be valid UTF-8".to_string())?
                    .replace(MAIN_SEPARATOR, "/");
                <()>::try_from(SnapshotPath(&relative))?;
                results.push((relative, path, kind, metadata));
            }
            for subdir in subdirs.into_iter().rev() {
                stack.push(subdir);
            }
        }
        Ok(results)
    }
}

impl TryFrom<VaultSync<'_>> for BTreeMap<String, LocalEntry> {
    type Error = String;

    fn try_from(sync: VaultSync<'_>) -> Result<Self, String> {
        let mut files = BTreeMap::new();
        for (relative, path, kind, metadata) in
            Vec::<(String, PathBuf, EntryKind, Metadata)>::try_from(sync)?
        {
            let data = match kind {
                EntryKind::File => Vec::try_from(VaultFile(&path))?,
                EntryKind::Symlink => {
                    let target = SymlinkTarget::try_from(path.as_path())?.0;
                    SnapshotPath::try_from((SnapshotPath(&relative), target.as_slice()))?;
                    target
                }
            };
            let mode = FileMode::from(&metadata).0;
            let (modified_secs, modified_nanos) = <(u64, u32)>::from(FileTimestamp(&metadata));
            let digest = String::from(Hex::from((kind, mode, data.as_slice())));
            files.insert(
                relative,
                LocalEntry {
                    kind,
                    mode,
                    size: metadata.len(),
                    modified_secs,
                    modified_nanos,
                    data,
                    digest,
                },
            );
        }
        Ok(files)
    }
}

impl TryFrom<VaultSync<'_>> for BTreeMap<String, LocalFingerprint> {
    type Error = String;

    fn try_from(sync: VaultSync<'_>) -> Result<Self, String> {
        let mut files = BTreeMap::new();
        for (relative, _path, kind, metadata) in
            Vec::<(String, PathBuf, EntryKind, Metadata)>::try_from(sync)?
        {
            let (modified_secs, modified_nanos) = <(u64, u32)>::from(FileTimestamp(&metadata));
            files.insert(
                relative,
                LocalFingerprint {
                    kind,
                    mode: FileMode::from(&metadata).0,
                    size: metadata.len(),
                    modified_secs,
                    modified_nanos,
                },
            );
        }
        Ok(files)
    }
}

impl From<ManagedPath<'_>> for bool {
    fn from(managed: ManagedPath<'_>) -> Self {
        if managed
            .path
            .file_name()
            .is_some_and(|name| name == ".DS_Store")
        {
            return true;
        }
        if managed.path.components().any(|component| {
            matches!(
                component,
                Component::Normal(value) if value == ".git" || value == ".vmux-vault"
            )
        }) {
            return true;
        }
        let first = managed
            .path
            .components()
            .next()
            .and_then(|component| match component {
                Component::Normal(value) => value.to_str(),
                _ => None,
            });
        if first.is_some_and(|name| vmux_profile::VAULT_IGNORED_ROOTS.contains(&name)) {
            return true;
        }
        managed.include_suffixes
            && managed
                .path
                .file_name()
                .and_then(|value| value.to_str())
                .is_some_and(|name| {
                    vmux_profile::VAULT_IGNORED_SUFFIXES
                        .iter()
                        .any(|suffix| name.ends_with(suffix))
                })
    }
}

impl<'a> RonMap<'a> {
    pub(crate) fn get(&self, key: &ron::Value) -> Option<&'a ron::Value> {
        self.0
            .iter()
            .find_map(|(candidate, value)| (candidate == key).then_some(value))
    }
}

impl LocalEntry {
    pub(crate) fn same(left: Option<&Self>, right: Option<&Self>) -> bool {
        match (left, right) {
            (Some(l), Some(r)) => l.digest == r.digest && l.kind == r.kind && l.mode == r.mode,
            (None, None) => true,
            _ => false,
        }
    }
}

impl TryFrom<LocalPath<'_>> for () {
    type Error = String;

    fn try_from(path: LocalPath<'_>) -> Result<Self, String> {
        let Ok(metadata) = fs::symlink_metadata(path.0) else {
            return Ok(());
        };
        if metadata.file_type().is_dir() && !metadata.file_type().is_symlink() {
            fs::remove_dir_all(path.0).map_err(|error| error.to_string())
        } else {
            fs::remove_file(path.0).map_err(|error| error.to_string())
        }
    }
}

impl VaultLocalState<'_> {
    const FORMAT_VERSION: u32 = 1;

    pub(crate) fn write(&self, root: &Path) -> Result<(), String> {
        let files = BTreeMap::<String, LocalEntry>::try_from(VaultSync(root))?;
        <()>::try_from(VaultLocalStateFile(self.0, &files))
    }
}

impl TryFrom<VaultLocalState<'_>> for BTreeMap<String, LocalEntry> {
    type Error = String;

    fn try_from(state: VaultLocalState<'_>) -> Result<Self, String> {
        BTreeMap::<String, LocalStateEntry>::try_from(state)?
            .into_iter()
            .map(|(path, entry)| {
                let data = entry
                    .data
                    .ok_or_else(|| "Vault baseline needs refresh".to_string())?;
                Ok((
                    path,
                    LocalEntry {
                        kind: entry.kind,
                        mode: entry.mode,
                        size: entry.size,
                        modified_secs: entry.modified_secs,
                        modified_nanos: entry.modified_nanos,
                        data,
                        digest: entry.digest,
                    },
                ))
            })
            .collect::<Result<_, String>>()
    }
}

impl TryFrom<VaultLocalState<'_>> for BTreeMap<String, LocalStateEntry> {
    type Error = String;

    fn try_from(state: VaultLocalState<'_>) -> Result<Self, String> {
        let state = BoundedFile::read_decoded_str(
            PathBuf::from(&VaultRepositoryPath::at(state.0)),
            VaultFile::MAX_FILE_BYTES,
            |source| ron::from_str::<LocalState>(source),
        )
        .map_err(|error| error.to_string())?;
        if state.version != VaultLocalState::FORMAT_VERSION {
            return Err("unsupported Vault local state".to_string());
        }
        Ok(state
            .files
            .into_iter()
            .map(|entry| (entry.path.clone(), entry))
            .collect())
    }
}

impl TryFrom<VaultLocalStateFile<'_>> for () {
    type Error = String;

    fn try_from(file: VaultLocalStateFile<'_>) -> Result<Self, String> {
        let state = LocalState {
            version: VaultLocalState::FORMAT_VERSION,
            files: file
                .1
                .iter()
                .map(|(path, entry)| LocalStateEntry {
                    path: path.clone(),
                    digest: entry.digest.clone(),
                    kind: entry.kind,
                    mode: entry.mode,
                    data: Some(entry.data.clone()),
                    size: entry.size,
                    modified_secs: entry.modified_secs,
                    modified_nanos: entry.modified_nanos,
                })
                .collect(),
        };
        AtomicFile::write_encoded_private(
            PathBuf::from(&VaultRepositoryPath::at(file.0)),
            &state,
            ser::to_string,
        )
        .map_err(|error| error.to_string())
    }
}
