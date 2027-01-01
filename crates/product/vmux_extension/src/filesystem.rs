use std::io::ErrorKind;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;
use sha2::{Digest, Sha256};
use vmux_path::{
    AtomicEncoded, AtomicPublication, BoundedRegular, DirectoryEntries, DirectoryTreeCreated,
    DirectoryTreeRemoved, EntryRenamed, FileCodecError, FileRemoved, PathIdentity,
};

use crate::core::{CleanupCompleted, CleanupRequest, Ticket};
use crate::snapshot::{ExtEntry, Index};
use crate::storage::DirectoryTreeCopy;

use jobs::{Clock, FilesystemJobsPlugin};

mod jobs;
mod queue;
#[cfg(test)]
mod tests;

pub struct FilesystemPlugin;

impl Plugin for FilesystemPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((FilesystemJobsPlugin, queue::QueuePlugin))
            .add_message::<CleanupCompleted>()
            .add_message::<MaterializeRequest>()
            .add_message::<MaterializeCompleted>()
            .init_resource::<Clock>();
    }
}

pub struct FileStore<'a>(pub &'a Path);

impl FileStore<'_> {
    const MAX_TEXT_BYTES: u64 = 16 * 1024 * 1024;
}

pub struct SourceDir<'a>(pub &'a Path, pub &'a str, pub &'a str);

impl From<SourceDir<'_>> for PathBuf {
    fn from(dir: SourceDir<'_>) -> Self {
        dir.0
            .join("packages")
            .join(dir.1)
            .join(dir.2)
            .join("source")
    }
}

pub struct RuntimeDir<'a>(pub &'a Path, pub &'a str, pub &'a str);

impl From<RuntimeDir<'_>> for PathBuf {
    fn from(dir: RuntimeDir<'_>) -> Self {
        dir.0.join("runtime").join(dir.1).join(dir.2)
    }
}

pub struct LoadedIds(pub Vec<String>);

impl From<(FileStore<'_>, &str)> for LoadedIds {
    fn from((store, profile): (FileStore<'_>, &str)) -> Self {
        let loaded_path = store.0.join("loaded").join(format!("{profile}.txt"));
        Self(
            String::try_from(BoundedRegular(
                loaded_path.as_ref(),
                FileStore::MAX_TEXT_BYTES,
            ))
            .or_else(|error| {
                if error.kind() == ErrorKind::NotFound {
                    String::try_from(BoundedRegular(
                        (store.0.join("loaded.txt")).as_ref(),
                        FileStore::MAX_TEXT_BYTES,
                    ))
                } else {
                    Err(error)
                }
            })
            .ok()
            .map(|contents| {
                contents
                    .lines()
                    .filter(|line| !line.is_empty())
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default(),
        )
    }
}

pub struct WriteLoadedIds<'a> {
    pub store: FileStore<'a>,
    pub profile: &'a str,
    pub ids: &'a [String],
}

impl TryFrom<WriteLoadedIds<'_>> for () {
    type Error = String;

    fn try_from(request: WriteLoadedIds<'_>) -> Result<Self, Self::Error> {
        DirectoryTreeCreated::try_from(request.store.0).map_err(|error| error.to_string())?;
        let path = request
            .store
            .0
            .join("loaded")
            .join(format!("{}.txt", request.profile));
        if let Some(parent) = path.parent() {
            DirectoryTreeCreated::try_from(parent).map_err(|error| error.to_string())?;
        }
        AtomicPublication::from((path.as_ref(), request.ids.join("\n").as_bytes()))
            .result
            .map_err(|error| error.to_string())
    }
}

impl TryFrom<FileStore<'_>> for Index {
    type Error = String;

    fn try_from(store: FileStore<'_>) -> Result<Self, Self::Error> {
        match String::try_from(BoundedRegular(
            (store.0.join("index.json")).as_ref(),
            FileStore::MAX_TEXT_BYTES,
        )) {
            Ok(source) => source.parse(),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(Index::default()),
            Err(error) => Err(error.to_string()),
        }
    }
}

pub struct WriteIndex<'a>(pub FileStore<'a>, pub &'a Index);

impl TryFrom<WriteIndex<'_>> for () {
    type Error = String;

    fn try_from(write: WriteIndex<'_>) -> Result<Self, Self::Error> {
        <()>::try_from(write.1)?;
        AtomicEncoded::try_from((
            (write.0.0.join("index.json")).as_ref(),
            write.1,
            serde_json::to_string_pretty,
        ))
        .map(|_| ())
        .map_err(|error| error.to_string())
    }
}

#[derive(Message, Clone)]
pub struct MaterializeRequest {
    pub ticket: Ticket,
    pub operation: Entity,
    pub entry: Box<ExtEntry>,
    pub source: PathBuf,
    _lifetime: Option<Arc<dyn Send + Sync>>,
}

impl From<(Ticket, Entity, Box<ExtEntry>, PathBuf)> for MaterializeRequest {
    fn from((ticket, operation, entry, source): (Ticket, Entity, Box<ExtEntry>, PathBuf)) -> Self {
        Self {
            ticket,
            operation,
            entry,
            source,
            _lifetime: None,
        }
    }
}

#[cfg(feature = "host")]
impl From<(Ticket, Entity, Box<ExtEntry>, PathBuf, Arc<dyn Send + Sync>)> for MaterializeRequest {
    fn from(
        (ticket, operation, entry, source, lifetime): (
            Ticket,
            Entity,
            Box<ExtEntry>,
            PathBuf,
            Arc<dyn Send + Sync>,
        ),
    ) -> Self {
        Self {
            ticket,
            operation,
            entry,
            source,
            _lifetime: Some(lifetime),
        }
    }
}

#[derive(Message)]
pub struct MaterializeCompleted {
    pub ticket: Ticket,
    pub operation: Entity,
    pub result: Result<ExtEntry, String>,
}

pub(super) struct ExtensionMaintenance<'a>(pub(super) &'a Path);

impl TryFrom<(ExtensionMaintenance<'_>, &MaterializeRequest)> for ExtEntry {
    type Error = String;

    fn try_from(
        (maintenance, request): (ExtensionMaintenance<'_>, &MaterializeRequest),
    ) -> Result<Self, Self::Error> {
        let entry = request.entry.as_ref();
        let mut snapshot = Index::default();
        snapshot.entries.push(entry.clone());
        <()>::try_from(&snapshot)?;
        let source = PathIdentity::from(&request.source);
        let staging = PathIdentity::from(maintenance.0.join("staging"));
        if !source.as_path().starts_with(staging.as_path()) || source == staging {
            return Err("extension source is outside its staging directory".into());
        }
        let hash = String::try_from(SourceDigest(source.as_path()))?;
        if hash != entry.source_hash {
            return Err("staged extension source hash mismatch".into());
        }
        let destination = maintenance
            .0
            .join(format!("packages/{}/{}/source", entry.id, entry.version));
        if destination.exists() {
            if String::try_from(SourceDigest(&destination))? != hash {
                return Err("extension version already contains different source".into());
            }
            DirectoryTreeRemoved::try_from(source.as_path()).map_err(|error| error.to_string())?;
        } else {
            let parent = destination
                .parent()
                .ok_or("extension destination has no parent")?;
            DirectoryTreeCreated::try_from(parent).map_err(|error| error.to_string())?;
            EntryRenamed::try_from((source.as_path(), destination.as_path()))
                .map_err(|error| error.to_string())?;
        }
        Ok(entry.clone())
    }
}

pub(super) struct CleanupExecution<'a>(pub(super) &'a Path, pub(super) &'a CleanupRequest);

impl TryFrom<CleanupExecution<'_>> for () {
    type Error = String;

    fn try_from(
        CleanupExecution(root, request): CleanupExecution<'_>,
    ) -> Result<Self, Self::Error> {
        if request.id.len() != 32 || !request.id.bytes().all(|byte| (b'a'..=b'p').contains(&byte)) {
            return Err("invalid extension cleanup identity".into());
        }
        let mut profile = Path::new(&request.profile).components();
        if !matches!(profile.next(), Some(Component::Normal(_))) || profile.next().is_some() {
            return Err("invalid extension cleanup profile".into());
        }
        let runtime = root
            .join("runtime")
            .join(&request.profile)
            .join(&request.id);
        if runtime.exists() {
            DirectoryTreeRemoved::try_from(runtime.as_path()).map_err(|error| error.to_string())?;
        }
        if request.package {
            for path in [
                root.join(&request.id),
                root.join("packages").join(&request.id),
            ] {
                if path.exists() {
                    DirectoryTreeRemoved::try_from(path.as_path())
                        .map_err(|error| error.to_string())?;
                }
            }
        }
        Ok(())
    }
}

pub struct SourceDigest<'a>(pub &'a Path);

impl SourceDigest<'_> {
    const MAX_SOURCE_FILE_BYTES: u64 = 50 * 1024 * 1024;
}

impl TryFrom<SourceDigest<'_>> for String {
    type Error = String;

    fn try_from(digest: SourceDigest<'_>) -> Result<Self, Self::Error> {
        let mut files = Vec::new();
        let mut stack = vec![digest.0.to_path_buf()];
        while let Some(current) = stack.pop() {
            for entry in DirectoryEntries::try_from(current.as_path())
                .map_err(|error| error.to_string())?
                .0
            {
                let entry = entry.map_err(|error| error.to_string())?;
                let kind = entry.file_type().map_err(|error| error.to_string())?;
                let path = entry.path();
                if kind.is_dir() {
                    stack.push(path);
                } else if kind.is_file() {
                    let relative = path
                        .strip_prefix(digest.0)
                        .map_err(|error| error.to_string())?;
                    files.push((relative.to_string_lossy().replace('\\', "/"), path));
                } else {
                    return Err("extension source contains an unsupported file type".into());
                }
            }
        }
        files.sort_by(|a, b| a.0.cmp(&b.0));
        let mut hasher = Sha256::new();
        for (relative, absolute) in files {
            hasher.update(relative.as_bytes());
            hasher.update([0]);
            hasher.update(
                Vec::<u8>::try_from(BoundedRegular(
                    absolute.as_ref(),
                    SourceDigest::MAX_SOURCE_FILE_BYTES,
                ))
                .map_err(|error| error.to_string())?,
            );
            hasher.update([0]);
        }
        Ok(format!("{:x}", hasher.finalize()))
    }
}

pub struct LegacyPackageMigration<'a> {
    pub root: &'a Path,
    pub id: &'a str,
    pub version: &'a str,
    pub expected_source_hash: &'a str,
}

struct ValidatedManifestObject<'a>(&'a Path);

impl TryFrom<ValidatedManifestObject<'_>> for () {
    type Error = String;

    fn try_from(
        ValidatedManifestObject(dir): ValidatedManifestObject<'_>,
    ) -> Result<Self, Self::Error> {
        let manifest: serde_json::Value = String::try_from(BoundedRegular(
            (dir.join("manifest.json")).as_ref(),
            FileStore::MAX_TEXT_BYTES,
        ))
        .map_err(FileCodecError::Io)
        .and_then(|text| {
            let raw: &str = &text;
            (serde_json::from_str(raw)).map_err(FileCodecError::Decode)
        })
        .map_err(|error| error.to_string())?;
        if !manifest.is_object() {
            return Err("manifest is not an object".into());
        }
        Ok(())
    }
}

impl TryFrom<LegacyPackageMigration<'_>> for PathBuf {
    type Error = String;

    fn try_from(migration: LegacyPackageMigration<'_>) -> Result<Self, Self::Error> {
        let source = PathBuf::from(SourceDir(migration.root, migration.id, migration.version));
        if source.exists() {
            <()>::try_from(ValidatedManifestObject(&source))?;
            let hash = String::try_from(SourceDigest(&source))?;
            if !migration.expected_source_hash.is_empty() && hash != migration.expected_source_hash
            {
                return Err(format!("source hash mismatch for {}", migration.id));
            }
            return Ok(source);
        }
        let legacy = migration.root.join(migration.id);
        if !legacy.is_dir() {
            return Err(format!(
                "legacy extension package not found: {}",
                migration.id
            ));
        }
        let parent = source.parent().ok_or("source directory has no parent")?;
        DirectoryTreeCreated::try_from(parent).map_err(|error| error.to_string())?;
        let temporary = parent.join("source.tmp");
        if temporary.exists() {
            DirectoryTreeRemoved::try_from(temporary.as_path())
                .map_err(|error| error.to_string())?;
        }
        <()>::try_from(DirectoryTreeCopy {
            source: &legacy,
            destination: &temporary,
            kind: "legacy package",
        })?;
        <()>::try_from(LegacyWorkerRestore(&temporary))?;
        <()>::try_from(ValidatedManifestObject(&temporary))?;
        let _ = String::try_from(SourceDigest(&temporary))?;
        EntryRenamed::try_from((temporary.as_path(), source.as_path()))
            .map_err(|error| error.to_string())?;
        Ok(source)
    }
}

struct GeneratedShimName<'a>(&'a str);

impl From<GeneratedShimName<'_>> for bool {
    fn from(GeneratedShimName(name): GeneratedShimName<'_>) -> Self {
        name == "vmux_patch.js"
            || name == "vmux_shim.js"
            || name == "vmux_shim.json"
            || name.starts_with("vmux_sw_") && name.ends_with(".js")
    }
}

struct LegacyWorkerRestore<'a>(&'a Path);

impl TryFrom<LegacyWorkerRestore<'_>> for () {
    type Error = String;

    fn try_from(restore: LegacyWorkerRestore<'_>) -> Result<Self, Self::Error> {
        let sidecar_path = restore.0.join("vmux_shim.json");
        if sidecar_path.exists() {
            let sidecar: serde_json::Value = String::try_from(BoundedRegular(
                sidecar_path.as_ref(),
                FileStore::MAX_TEXT_BYTES,
            ))
            .map_err(FileCodecError::Io)
            .and_then(|text| {
                let raw: &str = &text;
                ({ serde_json::from_str(raw) }).map_err(FileCodecError::Decode)
            })
            .map_err(|error| error.to_string())?;
            let original = sidecar
                .get("original")
                .and_then(serde_json::Value::as_str)
                .ok_or("legacy shim sidecar has no original worker")?;
            if bool::from(GeneratedShimName(original)) {
                return Err("legacy shim sidecar points to a generated worker".into());
            }
            let manifest_path = restore.0.join("manifest.json");
            let mut manifest: serde_json::Value = String::try_from(BoundedRegular(
                manifest_path.as_ref(),
                FileStore::MAX_TEXT_BYTES,
            ))
            .map_err(FileCodecError::Io)
            .and_then(|text| {
                let raw: &str = &text;
                ({ serde_json::from_str(raw) }).map_err(FileCodecError::Decode)
            })
            .map_err(|error| error.to_string())?;
            let background = manifest
                .get_mut("background")
                .and_then(serde_json::Value::as_object_mut)
                .ok_or("legacy manifest has no background object")?;
            background.insert(
                "service_worker".into(),
                serde_json::Value::String(original.into()),
            );
            AtomicEncoded::try_from((
                manifest_path.as_ref(),
                &manifest,
                serde_json::to_string_pretty,
            ))
            .map(|_| ())
            .map_err(|error| error.to_string())?;
        }
        <()>::try_from(ShimCleaner(restore.0))
    }
}

struct ShimCleaner<'a>(&'a Path);

impl TryFrom<ShimCleaner<'_>> for () {
    type Error = String;

    fn try_from(cleaner: ShimCleaner<'_>) -> Result<Self, Self::Error> {
        let mut stack = vec![cleaner.0.to_path_buf()];
        while let Some(dir) = stack.pop() {
            for entry in DirectoryEntries::try_from(dir.as_path())
                .map_err(|error| error.to_string())?
                .0
            {
                let entry = entry.map_err(|error| error.to_string())?;
                let kind = entry.file_type().map_err(|error| error.to_string())?;
                if kind.is_dir() {
                    stack.push(entry.path());
                } else if kind.is_file()
                    && bool::from(GeneratedShimName(&entry.file_name().to_string_lossy()))
                {
                    FileRemoved::try_from(entry.path().as_path())
                        .map_err(|error| error.to_string())?;
                }
            }
        }
        Ok(())
    }
}
