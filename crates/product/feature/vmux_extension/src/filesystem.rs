use std::path::Path;
use std::sync::Arc;

use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;
use sha2::{Digest, Sha256};
use vmux_job::JobPlugin;

use crate::core::{CleanupCompleted, CleanupRequest, Ticket};
use crate::snapshot::{ExtEntry, Index};

use jobs::{CleanupJob, Clock, MaterializeJob, ReadJob, WriteJob};

mod jobs;
mod queue;
#[cfg(test)]
mod tests;

pub struct FilesystemPlugin;

impl Plugin for FilesystemPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            JobPlugin::<ReadJob>::default(),
            JobPlugin::<WriteJob>::default(),
            JobPlugin::<CleanupJob>::default(),
            JobPlugin::<MaterializeJob>::default(),
            queue::QueuePlugin,
        ))
        .add_message::<CleanupCompleted>()
        .add_message::<MaterializeRequest>()
        .add_message::<MaterializeCompleted>()
        .init_resource::<Clock>();
    }
}

pub struct FileStore;

#[derive(Message, Clone)]
pub struct MaterializeRequest {
    pub ticket: Ticket,
    pub operation: Entity,
    pub entry: Box<ExtEntry>,
    pub source: std::path::PathBuf,
    _lifetime: Option<Arc<dyn Send + Sync>>,
}

impl MaterializeRequest {
    pub fn new(
        ticket: Ticket,
        operation: Entity,
        entry: Box<ExtEntry>,
        source: std::path::PathBuf,
    ) -> Self {
        Self {
            ticket,
            operation,
            entry,
            source,
            _lifetime: None,
        }
    }

    #[cfg(all(host, feature = "host"))]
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

impl FileStore {
    pub fn source_dir(directory: &Path, id: &str, version: &str) -> std::path::PathBuf {
        directory
            .join("packages")
            .join(id)
            .join(version)
            .join("source")
    }

    pub fn runtime_dir(directory: &Path, profile: &str, id: &str) -> std::path::PathBuf {
        directory.join("runtime").join(profile).join(id)
    }

    pub fn read_loaded_ids(directory: &Path, profile: &str) -> Vec<String> {
        let loaded_path = directory.join("loaded").join(format!("{profile}.txt"));
        crate::driver::fs::ExtensionFsIo::read_to_string(loaded_path)
            .or_else(|error| {
                if error.kind() == std::io::ErrorKind::NotFound {
                    crate::driver::fs::ExtensionFsIo::read_to_string(directory.join("loaded.txt"))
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

    pub fn write_loaded_ids(directory: &Path, profile: &str, ids: &[String]) -> Result<(), String> {
        crate::driver::fs::ExtensionFsIo::create_dir_all(directory)
            .map_err(|error| error.to_string())?;
        let path = directory.join("loaded").join(format!("{profile}.txt"));
        if let Some(parent) = path.parent() {
            crate::driver::fs::ExtensionFsIo::create_dir_all(parent)
                .map_err(|error| error.to_string())?;
        }
        crate::driver::fs::ExtensionFsIo::write(path, ids.join("\n"))
            .map_err(|error| error.to_string())
    }

    pub fn migrate_legacy_package(
        directory: &Path,
        id: &str,
        version: &str,
        expected_source_hash: &str,
    ) -> Result<std::path::PathBuf, String> {
        let source = Self::source_dir(directory, id, version);
        if source.exists() {
            Self::validate_manifest_object(&source)?;
            let hash = Self::source_hash(&source)?;
            if !expected_source_hash.is_empty() && hash != expected_source_hash {
                return Err(format!("source hash mismatch for {id}"));
            }
            return Ok(source);
        }
        let legacy = directory.join(id);
        if !legacy.is_dir() {
            return Err(format!("legacy extension package not found: {id}"));
        }
        let parent = source.parent().ok_or("source directory has no parent")?;
        crate::driver::fs::ExtensionFsIo::create_dir_all(parent)
            .map_err(|error| error.to_string())?;
        let temporary = parent.join("source.tmp");
        if temporary.exists() {
            crate::driver::fs::ExtensionFsIo::remove_dir_all(&temporary)
                .map_err(|error| error.to_string())?;
        }
        Self::copy_legacy_tree(&legacy, &temporary)?;
        Self::restore_legacy_worker(&temporary)?;
        Self::validate_manifest_object(&temporary)?;
        Self::source_hash(&temporary)?;
        crate::driver::fs::ExtensionFsIo::rename(&temporary, &source)
            .map_err(|error| error.to_string())?;
        Ok(source)
    }

    fn copy_legacy_tree(source: &Path, destination: &Path) -> Result<(), String> {
        crate::driver::fs::ExtensionFsIo::create_dir_all(destination)
            .map_err(|error| error.to_string())?;
        for entry in
            crate::driver::fs::ExtensionFsIo::read_dir(source).map_err(|error| error.to_string())?
        {
            let entry = entry.map_err(|error| error.to_string())?;
            let file_type = entry.file_type().map_err(|error| error.to_string())?;
            let target = destination.join(entry.file_name());
            if file_type.is_dir() {
                Self::copy_legacy_tree(&entry.path(), &target)?;
            } else if file_type.is_file() {
                crate::driver::fs::ExtensionFsIo::copy(entry.path(), target)
                    .map_err(|error| error.to_string())?;
            } else {
                return Err(format!(
                    "unsupported legacy package entry: {}",
                    entry.path().display()
                ));
            }
        }
        Ok(())
    }

    fn is_generated_shim_file(name: &str) -> bool {
        name == "vmux_patch.js"
            || name == "vmux_shim.js"
            || name == "vmux_shim.json"
            || name.starts_with("vmux_sw_") && name.ends_with(".js")
    }

    fn remove_generated_shim_files(dir: &Path) -> Result<(), String> {
        for entry in
            crate::driver::fs::ExtensionFsIo::read_dir(dir).map_err(|error| error.to_string())?
        {
            let entry = entry.map_err(|error| error.to_string())?;
            let file_type = entry.file_type().map_err(|error| error.to_string())?;
            if file_type.is_symlink() {
                continue;
            }
            let path = entry.path();
            if file_type.is_dir() {
                Self::remove_generated_shim_files(&path)?;
            } else if file_type.is_file()
                && Self::is_generated_shim_file(&entry.file_name().to_string_lossy())
            {
                crate::driver::fs::ExtensionFsIo::remove_file(path)
                    .map_err(|error| error.to_string())?;
            }
        }
        Ok(())
    }

    fn restore_legacy_worker(dir: &Path) -> Result<(), String> {
        let sidecar_path = dir.join("vmux_shim.json");
        if sidecar_path.exists() {
            let sidecar: serde_json::Value = serde_json::from_str(
                &crate::driver::fs::ExtensionFsIo::read_to_string(&sidecar_path)
                    .map_err(|error| error.to_string())?,
            )
            .map_err(|error| error.to_string())?;
            let original = sidecar
                .get("original")
                .and_then(serde_json::Value::as_str)
                .ok_or("legacy shim sidecar has no original worker")?;
            if Self::is_generated_shim_file(original) {
                return Err("legacy shim sidecar points to a generated worker".into());
            }
            let manifest_path = dir.join("manifest.json");
            let mut manifest: serde_json::Value = serde_json::from_str(
                &crate::driver::fs::ExtensionFsIo::read_to_string(&manifest_path)
                    .map_err(|error| error.to_string())?,
            )
            .map_err(|error| error.to_string())?;
            let background = manifest
                .get_mut("background")
                .and_then(serde_json::Value::as_object_mut)
                .ok_or("legacy manifest has no background object")?;
            background.insert(
                "service_worker".into(),
                serde_json::Value::String(original.into()),
            );
            crate::driver::fs::ExtensionFsIo::write(
                manifest_path,
                serde_json::to_string_pretty(&manifest).map_err(|error| error.to_string())?,
            )
            .map_err(|error| error.to_string())?;
        }
        Self::remove_generated_shim_files(dir)
    }

    fn validate_manifest_object(dir: &Path) -> Result<(), String> {
        let manifest_path = dir.join("manifest.json");
        let manifest: serde_json::Value = serde_json::from_str(
            &crate::driver::fs::ExtensionFsIo::read_to_string(&manifest_path)
                .map_err(|error| error.to_string())?,
        )
        .map_err(|error| error.to_string())?;
        if !manifest.is_object() {
            return Err("manifest is not an object".into());
        }
        Ok(())
    }

    pub fn source_hash(source: &Path) -> Result<String, String> {
        let mut files = Vec::new();
        Self::collect_files(source, source, &mut files)?;
        files.sort_by(|a, b| a.0.cmp(&b.0));
        let mut hasher = Sha256::new();
        for (relative, absolute) in files {
            hasher.update(relative.as_bytes());
            hasher.update([0]);
            hasher.update(
                crate::driver::fs::ExtensionFsIo::read(absolute)
                    .map_err(|error| error.to_string())?,
            );
            hasher.update([0]);
        }
        Ok(format!("{:x}", hasher.finalize()))
    }

    fn collect_files(
        root: &Path,
        current: &Path,
        files: &mut Vec<(String, std::path::PathBuf)>,
    ) -> Result<(), String> {
        for entry in crate::driver::fs::ExtensionFsIo::read_dir(current)
            .map_err(|error| error.to_string())?
        {
            let entry = entry.map_err(|error| error.to_string())?;
            let kind = entry.file_type().map_err(|error| error.to_string())?;
            let path = entry.path();
            if kind.is_dir() {
                Self::collect_files(root, &path, files)?;
            } else if kind.is_file() {
                let relative = path.strip_prefix(root).map_err(|error| error.to_string())?;
                files.push((relative.to_string_lossy().replace('\\', "/"), path));
            } else {
                return Err("extension source contains an unsupported file type".into());
            }
        }
        Ok(())
    }

    fn materialize(directory: &Path, request: &MaterializeRequest) -> Result<ExtEntry, String> {
        let entry = request.entry.as_ref();
        let mut snapshot = Index::default();
        snapshot.entries.push(entry.clone());
        snapshot.validate()?;
        let source = vmux_path::PathIdentity::resolve(&request.source).into_path_buf();
        let staging = vmux_path::PathIdentity::resolve(directory.join("staging")).into_path_buf();
        if !source.starts_with(&staging) || source == staging {
            return Err("extension source is outside its staging directory".into());
        }
        let hash = Self::source_hash(&source)?;
        if hash != entry.source_hash {
            return Err("staged extension source hash mismatch".into());
        }
        let destination = directory
            .join("packages")
            .join(&entry.id)
            .join(&entry.version)
            .join("source");
        if destination.exists() {
            if Self::source_hash(&destination)? != hash {
                return Err("extension version already contains different source".into());
            }
            crate::driver::fs::ExtensionFsIo::remove_dir_all(&source)
                .map_err(|error| error.to_string())?;
        } else {
            crate::driver::fs::ExtensionFsIo::create_dir_all(destination.parent().unwrap())
                .map_err(|error| error.to_string())?;
            crate::driver::fs::ExtensionFsIo::rename(&source, &destination)
                .map_err(|error| error.to_string())?;
        }
        Ok(entry.clone())
    }

    pub fn read(directory: &Path) -> Result<Index, String> {
        let source =
            match crate::driver::fs::ExtensionFsIo::read_to_string(directory.join("index.json")) {
                Ok(source) => source,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                    return Ok(Index::default());
                }
                Err(error) => return Err(error.to_string()),
            };
        Index::decode(&source)
    }

    pub fn write(directory: &Path, snapshot: &Index) -> Result<(), String> {
        snapshot.validate()?;
        let source = serde_json::to_string_pretty(snapshot).map_err(|error| error.to_string())?;
        vmux_path::AtomicFile::write(directory.join("index.json"), source.as_bytes())
            .map_err(|error| error.to_string())
    }

    fn cleanup(directory: &Path, request: &CleanupRequest) -> Result<(), String> {
        if request.id.len() != 32 || !request.id.bytes().all(|byte| (b'a'..=b'p').contains(&byte)) {
            return Err("invalid extension cleanup identity".into());
        }
        let mut profile = Path::new(&request.profile).components();
        if !matches!(profile.next(), Some(std::path::Component::Normal(_)))
            || profile.next().is_some()
        {
            return Err("invalid extension cleanup profile".into());
        }
        let runtime = directory
            .join("runtime")
            .join(&request.profile)
            .join(&request.id);
        if runtime.exists() {
            crate::driver::fs::ExtensionFsIo::remove_dir_all(runtime)
                .map_err(|error| error.to_string())?;
        }
        if request.package {
            for path in [
                directory.join(&request.id),
                directory.join("packages").join(&request.id),
            ] {
                if path.exists() {
                    crate::driver::fs::ExtensionFsIo::remove_dir_all(path)
                        .map_err(|error| error.to_string())?;
                }
            }
        }
        Ok(())
    }
}
