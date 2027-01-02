use std::collections::BTreeMap;
use std::io;
#[cfg(test)]
use std::path::Path;
use std::path::PathBuf;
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
use vmux_path::{BoundedRegular, DirectoryTreeCreated, DirectoryTreeRemoved};

use crate::crx::{CrxArchive, UnpackCrx, VerifiedCrxKey};
use crate::download::DownloadRequest;
use crate::manifest::ResolvedManifestName;
use crate::webstore::{ChromeWebStore, CrxUrlFn};
use crate::{ExtensionManifest, store};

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

pub(super) struct ResolveInstallRequest<'a> {
    pub(super) source: &'a str,
    pub(super) profile: String,
    pub(super) store: store::ExtensionStore,
    pub(super) operation: Entity,
}

impl TryFrom<ResolveInstallRequest<'_>> for ResolvedInstall {
    type Error = String;

    fn try_from(request: ResolveInstallRequest<'_>) -> Result<Self, Self::Error> {
        let store_id = ChromeWebStore::try_from(request.source)
            .map_err(|()| "not a Chrome Web Store URL or extension id")?;
        let staging = request
            .store
            .as_ref()
            .join("staging")
            .join(&store_id.0)
            .join(request.operation.to_bits().to_string());
        IoTaskPool::get_or_init(TaskPool::new);
        let staging = Arc::new(StagingDirectory(staging));
        let crx_path = staging.0.join("download.crx");
        let download_url = CrxUrlFn::from(&store_id)("120.0.0.0");
        Ok(Self {
            id: store_id.0,
            profile: request.profile,
            staging,
            crx_path,
            download_url,
        })
    }
}

impl<F: FnMut(u64, Option<u64>)> TryFrom<(ResolvedInstall, F, &vmux_job::CancelToken)>
    for DownloadedInstall
{
    type Error = String;

    fn try_from(
        (install, progress, cancel): (ResolvedInstall, F, &vmux_job::CancelToken),
    ) -> Result<Self, Self::Error> {
        DirectoryTreeCreated::try_from(install.staging.0.as_path())
            .map_err(|error| error.to_string())?;
        <()>::try_from(DownloadRequest {
            cancel,
            url: &install.download_url,
            destination: &install.crx_path,
            progress,
        })?;
        Ok(Self {
            id: install.id,
            profile: install.profile,
            staging: install.staging,
            crx_path: install.crx_path,
        })
    }
}

impl TryFrom<(PackageInstaller, Vec<u8>)> for InstallOutput {
    type Error = String;

    fn try_from((installer, bytes): (PackageInstaller, Vec<u8>)) -> Result<Self, Self::Error> {
        const MAX_ICON_BYTES: u64 = 512 * 1024;
        let archive = CrxArchive(bytes);
        let public_key = VerifiedCrxKey::try_from((&archive, installer.id.as_str()))?.0;
        let public_key_b64 = Some(STANDARD.encode(public_key));
        let unpack_dir = installer.staging.0.join("unpacked");
        <()>::try_from(UnpackCrx {
            archive: &archive,
            destination: &unpack_dir,
        })?;
        let manifest_json = String::try_from(BoundedRegular(
            (unpack_dir.join("manifest.json")).as_ref(),
            2 * 1024 * 1024,
        ))
        .map_err(|error| error.to_string())?;
        let manifest: ExtensionManifest = manifest_json.parse()?;
        let name = ResolvedManifestName::from((&manifest, unpack_dir.as_path())).0;
        let icon = manifest.icon.as_ref().and_then(|relative| {
            let bytes = Vec::<u8>::try_from(BoundedRegular(
                (unpack_dir.join(relative)).as_ref(),
                MAX_ICON_BYTES,
            ))
            .ok()?;
            let mime = if relative.to_ascii_lowercase().ends_with(".svg") {
                "image/svg+xml"
            } else {
                "image/png"
            };
            let encoded = STANDARD.encode(bytes);
            Some(format!("data:{mime};base64,{encoded}"))
        });
        let source_hash = String::try_from(crate::filesystem::SourceDigest(&unpack_dir))?;
        let mut profile_enabled = BTreeMap::new();
        profile_enabled.insert(installer.profile, false);
        let entry = store::ExtEntry {
            id: installer.id.clone(),
            name: if name.trim().is_empty() {
                installer.id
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
        <()>::try_from(&snapshot)?;
        Ok(Self {
            entry,
            source: unpack_dir,
            staging: installer.staging,
        })
    }
}
