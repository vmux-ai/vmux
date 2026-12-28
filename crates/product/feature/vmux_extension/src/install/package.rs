use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
#[cfg(test)]
use std::thread;
#[cfg(test)]
use std::time::{Duration, Instant};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use bevy_ecs::prelude::*;
use bevy_log::prelude::*;
use bevy_tasks::{IoTaskPool, TaskPool};
use vmux_path::{BoundedFile, DirectoryTreeCreated, DirectoryTreeRemoved};

use crate::crx::CrxArchive;
use crate::webstore::ChromeWebStore;
use crate::{ExtensionManifest, download, store};

#[derive(Component, Clone)]
pub(super) struct Staging {
    pub(super) _dir: Arc<StagingDirectory>,
}

pub(super) struct StagingDirectory(pub(super) PathBuf);

#[cfg(test)]
impl StagingDirectory {
    pub(super) fn await_removal(path: &Path) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while path.exists() {
            assert!(
                Instant::now() < deadline,
                "staging cleanup did not complete"
            );
            thread::sleep(Duration::from_millis(10));
        }
    }
}

impl Drop for StagingDirectory {
    fn drop(&mut self) {
        let path = self.0.clone();
        IoTaskPool::get()
            .spawn(async move {
                if let Err(error) = DirectoryTreeRemoved::try_from(path.as_path())
                    && error.kind() != io::ErrorKind::NotFound
                {
                    warn!(path = %path.display(), %error, "failed to remove extension staging");
                }
            })
            .detach();
    }
}

#[derive(Clone)]
pub(super) struct ResolvedInstall {
    pub(super) id: String,
    pub(super) profile: String,
    pub(super) staging: Arc<StagingDirectory>,
    pub(super) crx_path: PathBuf,
    pub(super) download_url: String,
}

#[derive(Clone)]
pub(super) struct DownloadedInstall {
    pub(super) id: String,
    pub(super) profile: String,
    pub(super) staging: Arc<StagingDirectory>,
    pub(super) crx_path: PathBuf,
}

pub(super) struct PackageInstaller {
    pub(super) id: String,
    pub(super) profile: String,
    pub(super) staging: Arc<StagingDirectory>,
}

pub(super) struct InstallOutput {
    pub(super) entry: store::ExtEntry,
    pub(super) source: PathBuf,
    pub(super) staging: Arc<StagingDirectory>,
}

impl ResolvedInstall {
    pub(super) fn resolve(
        source: &str,
        profile: String,
        store: store::ExtensionStore,
        operation: Entity,
    ) -> Result<Self, String> {
        let store_id = ChromeWebStore::try_from(source)
            .map_err(|()| "not a Chrome Web Store URL or extension id")?;
        let staging = store
            .path()
            .join("staging")
            .join(&store_id.0)
            .join(operation.to_bits().to_string());
        IoTaskPool::get_or_init(TaskPool::new);
        let staging = Arc::new(StagingDirectory(staging));
        let crx_path = staging.0.join("download.crx");
        let download_url = store_id.crx_url("120.0.0.0");
        Ok(Self {
            id: store_id.0,
            profile,
            staging,
            crx_path,
            download_url,
        })
    }

    pub(super) fn download(
        self,
        progress: impl FnMut(u64, Option<u64>),
        cancel: &vmux_job::CancelToken,
    ) -> Result<DownloadedInstall, String> {
        DirectoryTreeCreated::try_from(self.staging.0.as_path())
            .map_err(|error| error.to_string())?;
        download::Downloader(cancel).fetch(&self.download_url, &self.crx_path, progress)?;
        Ok(DownloadedInstall {
            id: self.id,
            profile: self.profile,
            staging: self.staging,
            crx_path: self.crx_path,
        })
    }
}

impl PackageInstaller {
    pub(super) fn unpack(self, bytes: Vec<u8>) -> Result<InstallOutput, String> {
        let archive = CrxArchive::new(bytes);
        let public_key = archive.verify_for(&self.id)?;
        let public_key_b64 = Some(STANDARD.encode(public_key));
        let unpack_dir = self.staging.0.join("unpacked");
        archive.unpack(&unpack_dir)?;
        let manifest_json =
            BoundedFile::read_regular_to_string(unpack_dir.join("manifest.json"), 2 * 1024 * 1024)
                .map_err(|error| error.to_string())?;
        let manifest = ExtensionManifest::parse(&manifest_json)?;
        let name = manifest.resolve_name(&unpack_dir);
        let icon = manifest
            .icon
            .as_ref()
            .and_then(|relative| self.icon_data_url(&unpack_dir, relative));
        let source_hash = crate::filesystem::SourceDigest(&unpack_dir).hash()?;
        let mut profile_enabled = BTreeMap::new();
        profile_enabled.insert(self.profile, false);
        let entry = store::ExtEntry {
            id: self.id.clone(),
            name: if name.trim().is_empty() {
                self.id
            } else {
                name
            },
            version: manifest.version,
            popup: manifest.popup,
            icon,
            enabled: false,
            profile_enabled,
            profile_pinned: BTreeMap::new(),
            permissions: manifest.permissions,
            optional_permissions: manifest.optional_permissions,
            host_permissions: manifest.host_permissions,
            optional_host_permissions: manifest.optional_host_permissions,
            approved_grants: BTreeMap::new(),
            source_hash,
            public_key_b64,
        };
        let mut snapshot = store::Index::default();
        snapshot.entries.push(entry.clone());
        snapshot.validate()?;
        Ok(InstallOutput {
            entry,
            source: unpack_dir,
            staging: self.staging,
        })
    }

    fn icon_data_url(&self, directory: &Path, relative: &str) -> Option<String> {
        const MAX_ICON_BYTES: u64 = 512 * 1024;
        let bytes = BoundedFile::read_regular(directory.join(relative), MAX_ICON_BYTES).ok()?;
        let mime = if relative.to_ascii_lowercase().ends_with(".svg") {
            "image/svg+xml"
        } else {
            "image/png"
        };
        let encoded = STANDARD.encode(bytes);
        Some(format!("data:{mime};base64,{encoded}"))
    }
}
