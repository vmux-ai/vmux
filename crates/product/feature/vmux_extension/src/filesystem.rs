use std::io::ErrorKind;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;
use sha2::{Digest, Sha256};
use vmux_path::{
    AtomicFile, BoundedFile, DirectoryEntries, DirectoryTreeCreated, DirectoryTreeRemoved,
    EntryRenamed, FileRemoved, PathIdentity,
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

#[derive(Message, Clone)]
pub struct MaterializeRequest {
    pub ticket: Ticket,
    pub operation: Entity,
    pub entry: Box<ExtEntry>,
    pub source: PathBuf,
    _lifetime: Option<Arc<dyn Send + Sync>>,
}

impl MaterializeRequest {
    pub fn new(ticket: Ticket, operation: Entity, entry: Box<ExtEntry>, source: PathBuf) -> Self {
        Self {
            ticket,
            operation,
            entry,
            source,
            _lifetime: None,
        }
    }

    #[cfg(feature = "host")]
    pub(crate) fn with_lifetime(mut self, lifetime: Arc<dyn Send + Sync>) -> Self {
        self._lifetime = Some(lifetime);
        self
    }
}

#[derive(Message)]
pub struct MaterializeCompleted {
    pub ticket: Ticket,
    pub operation: Entity,
    pub result: Result<ExtEntry, String>,
}

impl<'a> FileStore<'a> {
    const MAX_TEXT_BYTES: u64 = 16 * 1024 * 1024;

    pub fn source_dir(directory: &'a Path, id: &str, version: &str) -> PathBuf {
        Self(directory)
            .0
            .join("packages")
            .join(id)
            .join(version)
            .join("source")
    }

    pub fn runtime_dir(directory: &'a Path, profile: &str, id: &str) -> PathBuf {
        Self(directory).0.join("runtime").join(profile).join(id)
    }

    pub fn read_loaded_ids(&self, profile: &str) -> Vec<String> {
        let loaded_path = self.0.join("loaded").join(format!("{profile}.txt"));
        BoundedFile::read_regular_to_string(loaded_path, Self::MAX_TEXT_BYTES)
            .or_else(|error| {
                if error.kind() == ErrorKind::NotFound {
                    BoundedFile::read_regular_to_string(
                        self.0.join("loaded.txt"),
                        Self::MAX_TEXT_BYTES,
                    )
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
            .unwrap_or_default()
    }

    pub fn write_loaded_ids(&self, profile: &str, ids: &[String]) -> Result<(), String> {
        DirectoryTreeCreated::try_from(self.0).map_err(|error| error.to_string())?;
        let path = self.0.join("loaded").join(format!("{profile}.txt"));
        if let Some(parent) = path.parent() {
            DirectoryTreeCreated::try_from(parent).map_err(|error| error.to_string())?;
        }
        AtomicFile::write(path, ids.join("\n").as_bytes()).map_err(|error| error.to_string())
    }

    pub fn source_hash(source: &Path) -> Result<String, String> {
        SourceDigest(source).hash()
    }

    pub fn migrate_legacy_package(
        directory: &Path,
        id: &str,
        version: &str,
        expected_source_hash: &str,
    ) -> Result<PathBuf, String> {
        LegacyPackageMigration(directory).migrate(id, version, expected_source_hash)
    }

    pub fn read(&self) -> Result<Index, String> {
        match BoundedFile::read_regular_to_string(self.0.join("index.json"), Self::MAX_TEXT_BYTES) {
            Ok(source) => source.parse(),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(Index::default()),
            Err(error) => Err(error.to_string()),
        }
    }

    pub fn write(&self, snapshot: &Index) -> Result<(), String> {
        snapshot.validate()?;
        AtomicFile::write_encoded(
            self.0.join("index.json"),
            snapshot,
            serde_json::to_string_pretty,
        )
        .map_err(|error| error.to_string())
    }
}

pub(super) struct ExtensionMaintenance<'a>(pub(super) &'a Path);

impl ExtensionMaintenance<'_> {
    pub(super) fn materialize(&self, request: &MaterializeRequest) -> Result<ExtEntry, String> {
        let entry = request.entry.as_ref();
        let mut snapshot = Index::default();
        snapshot.entries.push(entry.clone());
        snapshot.validate()?;
        let source = PathIdentity::resolve(&request.source);
        let staging = PathIdentity::resolve(self.0.join("staging"));
        if !source.as_path().starts_with(staging.as_path()) || source == staging {
            return Err("extension source is outside its staging directory".into());
        }
        let hash = SourceDigest(source.as_path()).hash()?;
        if hash != entry.source_hash {
            return Err("staged extension source hash mismatch".into());
        }
        let destination = self
            .0
            .join(format!("packages/{}/{}/source", entry.id, entry.version));
        if destination.exists() {
            if SourceDigest(&destination).hash()? != hash {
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

    pub(super) fn cleanup(&self, request: &CleanupRequest) -> Result<(), String> {
        if request.id.len() != 32 || !request.id.bytes().all(|byte| (b'a'..=b'p').contains(&byte)) {
            return Err("invalid extension cleanup identity".into());
        }
        let mut profile = Path::new(&request.profile).components();
        if !matches!(profile.next(), Some(Component::Normal(_))) || profile.next().is_some() {
            return Err("invalid extension cleanup profile".into());
        }
        let runtime = self
            .0
            .join("runtime")
            .join(&request.profile)
            .join(&request.id);
        if runtime.exists() {
            DirectoryTreeRemoved::try_from(runtime.as_path()).map_err(|error| error.to_string())?;
        }
        if request.package {
            for path in [
                self.0.join(&request.id),
                self.0.join("packages").join(&request.id),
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

    pub fn hash(&self) -> Result<String, String> {
        let mut files = Vec::new();
        self.collect_files(self.0, &mut files)?;
        files.sort_by(|a, b| a.0.cmp(&b.0));
        let mut hasher = Sha256::new();
        for (relative, absolute) in files {
            hasher.update(relative.as_bytes());
            hasher.update([0]);
            hasher.update(
                BoundedFile::read_regular(absolute, Self::MAX_SOURCE_FILE_BYTES)
                    .map_err(|error| error.to_string())?,
            );
            hasher.update([0]);
        }
        Ok(format!("{:x}", hasher.finalize()))
    }

    fn collect_files(
        &self,
        current: &Path,
        files: &mut Vec<(String, PathBuf)>,
    ) -> Result<(), String> {
        for entry in DirectoryEntries::try_from(current)
            .map_err(|error| error.to_string())?
            .0
        {
            let entry = entry.map_err(|error| error.to_string())?;
            let kind = entry.file_type().map_err(|error| error.to_string())?;
            let path = entry.path();
            if kind.is_dir() {
                self.collect_files(&path, files)?;
            } else if kind.is_file() {
                let relative = path
                    .strip_prefix(self.0)
                    .map_err(|error| error.to_string())?;
                files.push((relative.to_string_lossy().replace('\\', "/"), path));
            } else {
                return Err("extension source contains an unsupported file type".into());
            }
        }
        Ok(())
    }
}

pub struct LegacyPackageMigration<'a>(pub &'a Path);

impl LegacyPackageMigration<'_> {
    pub fn migrate(
        &self,
        id: &str,
        version: &str,
        expected_source_hash: &str,
    ) -> Result<PathBuf, String> {
        let source = FileStore::source_dir(self.0, id, version);
        if source.exists() {
            Self::validate_manifest_object(&source)?;
            let hash = SourceDigest(&source).hash()?;
            if !expected_source_hash.is_empty() && hash != expected_source_hash {
                return Err(format!("source hash mismatch for {id}"));
            }
            return Ok(source);
        }
        let legacy = self.0.join(id);
        if !legacy.is_dir() {
            return Err(format!("legacy extension package not found: {id}"));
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
        LegacyWorkerRestore(&temporary).restore()?;
        Self::validate_manifest_object(&temporary)?;
        SourceDigest(&temporary).hash()?;
        EntryRenamed::try_from((temporary.as_path(), source.as_path()))
            .map_err(|error| error.to_string())?;
        Ok(source)
    }

    fn validate_manifest_object(dir: &Path) -> Result<(), String> {
        let manifest: serde_json::Value = BoundedFile::read_decoded_str(
            dir.join("manifest.json"),
            FileStore::MAX_TEXT_BYTES,
            |raw| serde_json::from_str(raw),
        )
        .map_err(|error| error.to_string())?;
        if !manifest.is_object() {
            return Err("manifest is not an object".into());
        }
        Ok(())
    }
}

struct LegacyWorkerRestore<'a>(&'a Path);

impl LegacyWorkerRestore<'_> {
    fn is_generated_shim_file(name: &str) -> bool {
        name == "vmux_patch.js"
            || name == "vmux_shim.js"
            || name == "vmux_shim.json"
            || name.starts_with("vmux_sw_") && name.ends_with(".js")
    }

    fn restore(&self) -> Result<(), String> {
        let sidecar_path = self.0.join("vmux_shim.json");
        if sidecar_path.exists() {
            let sidecar: serde_json::Value =
                BoundedFile::read_decoded_str(&sidecar_path, FileStore::MAX_TEXT_BYTES, |raw| {
                    serde_json::from_str(raw)
                })
                .map_err(|error| error.to_string())?;
            let original = sidecar
                .get("original")
                .and_then(serde_json::Value::as_str)
                .ok_or("legacy shim sidecar has no original worker")?;
            if Self::is_generated_shim_file(original) {
                return Err("legacy shim sidecar points to a generated worker".into());
            }
            let manifest_path = self.0.join("manifest.json");
            let mut manifest: serde_json::Value =
                BoundedFile::read_decoded_str(&manifest_path, FileStore::MAX_TEXT_BYTES, |raw| {
                    serde_json::from_str(raw)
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
            AtomicFile::write_encoded(manifest_path, &manifest, serde_json::to_string_pretty)
                .map_err(|error| error.to_string())?;
        }
        ShimCleaner(self.0).remove_all()
    }
}

struct ShimCleaner<'a>(&'a Path);

impl ShimCleaner<'_> {
    fn remove_all(&self) -> Result<(), String> {
        for entry in DirectoryEntries::try_from(self.0)
            .map_err(|error| error.to_string())?
            .0
        {
            let entry = entry.map_err(|error| error.to_string())?;
            let kind = entry.file_type().map_err(|error| error.to_string())?;
            if kind.is_dir() {
                ShimCleaner(&entry.path()).remove_all()?;
            } else if kind.is_file()
                && LegacyWorkerRestore::is_generated_shim_file(&entry.file_name().to_string_lossy())
            {
                FileRemoved::try_from(entry.path().as_path()).map_err(|error| error.to_string())?;
            }
        }
        Ok(())
    }
}
