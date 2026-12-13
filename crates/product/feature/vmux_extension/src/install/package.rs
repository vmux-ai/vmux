use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use base64::Engine;
use bevy_ecs::prelude::*;
use bevy_tasks::{IoTaskPool, TaskPool};

use crate::driver::crx::CrxArchive;
use crate::webstore::ChromeWebStore;
use crate::{download, driver, store};

#[derive(Component, Clone)]
pub(super) struct Staging(pub(super) Arc<StagingDirectory>);

pub(super) struct StagingDirectory(pub(super) PathBuf);

impl Staging {
    pub(super) fn new(path: PathBuf) -> Self {
        IoTaskPool::get_or_init(TaskPool::new);
        Self(Arc::new(StagingDirectory(path)))
    }
}

pub(super) struct StagingHandle<'a>(pub(super) &'a Staging);

impl StagingHandle<'_> {
    pub(super) fn path(&self) -> &Path {
        &self.0.0.0
    }

    pub(super) fn lifetime(&self) -> Arc<dyn Send + Sync> {
        self.0.0.clone()
    }

    #[cfg(test)]
    pub(super) fn await_removal(path: &Path) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while path.exists() {
            assert!(
                std::time::Instant::now() < deadline,
                "staging cleanup did not complete"
            );
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }
}

impl Drop for StagingDirectory {
    fn drop(&mut self) {
        let path = self.0.clone();
        IoTaskPool::get()
            .spawn(async move {
                if let Err(error) = driver::fs::ExtensionFsIo::remove_dir_all(&path)
                    && error.kind() != std::io::ErrorKind::NotFound
                {
                    tracing::warn!(path = %path.display(), %error, "failed to remove extension staging");
                }
            })
            .detach();
    }
}

#[derive(Clone)]
pub(super) struct ResolvedInstall {
    pub(super) id: String,
    pub(super) profile: String,
    pub(super) staging: Staging,
    pub(super) crx_path: PathBuf,
    pub(super) download_url: String,
}

#[derive(Clone)]
pub(super) struct DownloadedInstall {
    pub(super) id: String,
    pub(super) profile: String,
    pub(super) staging: Staging,
    pub(super) crx_path: PathBuf,
}

pub(super) struct PackageInstaller {
    pub(super) id: String,
    pub(super) profile: String,
    pub(super) staging: Staging,
}

pub(super) struct InstallOutput {
    pub(super) entry: store::ExtEntry,
    pub(super) source: PathBuf,
    pub(super) staging: Staging,
}

impl ResolvedInstall {
    pub(super) fn resolve(
        source: &str,
        profile: String,
        store: store::ExtensionStore,
        operation: Entity,
    ) -> Result<Self, String> {
        let id = ChromeWebStore::extension_id(source)
            .ok_or("not a Chrome Web Store URL or extension id")?;
        let staging = store
            .path()
            .join("staging")
            .join(&id)
            .join(operation.to_bits().to_string());
        let staging = Staging::new(staging);
        let crx_path = StagingHandle(&staging).path().join("download.crx");
        let download_url = ChromeWebStore::crx_url(&id, "120.0.0.0");
        Ok(Self {
            id,
            profile,
            staging,
            crx_path,
            download_url,
        })
    }

    pub(super) fn download(
        self,
        progress: impl FnMut(u64, Option<u64>),
    ) -> Result<DownloadedInstall, String> {
        driver::fs::ExtensionFsIo::create_dir_all(StagingHandle(&self.staging).path())
            .map_err(|error| error.to_string())?;
        download::Downloader::fetch(&self.download_url, &self.crx_path, progress)?;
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
        let public_key_b64 = Some(base64::engine::general_purpose::STANDARD.encode(public_key));
        let unpack_dir = StagingHandle(&self.staging).path().join("unpacked");
        archive.unpack(&unpack_dir)?;
        let manifest_json =
            driver::fs::ExtensionFsIo::read_to_string(unpack_dir.join("manifest.json"))
                .map_err(|error| error.to_string())?;
        let manifest = driver::ExtensionManifest::parse(&manifest_json)?;
        let name = manifest.resolve_name(&unpack_dir);
        let icon = manifest
            .icon
            .as_ref()
            .and_then(|relative| self.icon_data_url(&unpack_dir, relative));
        let source_hash = crate::filesystem::FileStore::source_hash(&unpack_dir)?;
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
        let bytes = driver::fs::ExtensionFsIo::read_regular_bounded(
            directory.join(relative),
            MAX_ICON_BYTES,
        )
        .ok()?;
        let mime = if relative.to_ascii_lowercase().ends_with(".svg") {
            "image/svg+xml"
        } else {
            "image/png"
        };
        let encoded = base64::engine::general_purpose::STANDARD.encode(bytes);
        Some(format!("data:{mime};base64,{encoded}"))
    }
}
