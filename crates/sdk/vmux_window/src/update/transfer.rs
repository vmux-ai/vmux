use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::io::Read;
use std::path::{Component, Path};
use std::process;
use std::sync::Arc;
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use flate2::read::GzDecoder;
use minisign_verify::{PublicKey, Signature};
use semver::Version;
use serde::Deserialize;
use tar::Archive;
use vmux_ecs::{IoTask, JobWake, TaskError};
use vmux_http::client::{HttpClient, HttpClientConfig, HttpClientRequest, RedirectPolicy};

use super::schedule::UpdateSchedule;
use super::{
    DownloadOutcome, InstallOutcome, ManifestOutcome, PendingDownload, PendingInstall,
    PendingManifestCheck, UpdateChecker, UpdateEndpoint, UpdateRelease, UpdateSet, UpdateStatus,
};

pub(super) struct TransferPlugin;

impl Plugin for TransferPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (finish_manifest, finish_download, finish_install)
                .chain()
                .in_set(UpdateSet::Apply),
        )
        .add_systems(
            Update,
            (start_manifest, start_download, start_install).in_set(UpdateSet::Transfer),
        );
    }
}

const MAX_MANIFEST_BYTES: usize = 1024 * 1024;
const MAX_ARCHIVE_BYTES: usize = 512 * 1024 * 1024;

#[derive(Deserialize)]
struct ReleaseManifest {
    version: String,
    #[serde(default)]
    platforms: BTreeMap<String, PlatformEntry>,
}

#[derive(Deserialize)]
struct PlatformEntry {
    url: String,
    signature: String,
}

struct UpdateHttpConfig;

impl From<UpdateHttpConfig> for HttpClientConfig {
    fn from(_: UpdateHttpConfig) -> Self {
        Self {
            connect_timeout: Duration::from_secs(10),
            timeout: Duration::from_secs(300),
            user_agent: Some(concat!("vmux/", env!("CARGO_PKG_VERSION")).into()),
            redirect: RedirectPolicy::Custom(Arc::new(|previous, next| {
                if previous.len() >= 5 {
                    return Err("too many redirects".into());
                }
                if next.scheme() == "https" {
                    Ok(true)
                } else {
                    Err("update redirect must use https".into())
                }
            })),
            ..Default::default()
        }
    }
}

type PendingManifests<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static PendingManifestCheck),
    (
        Without<IoTask<ManifestOutcome>>,
        Without<ManifestOutcome>,
        Without<TaskError<ManifestOutcome>>,
    ),
>;

type ReadyManifests<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static mut UpdateChecker,
        &'static PendingManifestCheck,
        Option<&'static mut ManifestOutcome>,
        Option<&'static TaskError<ManifestOutcome>>,
    ),
    Or<(Added<ManifestOutcome>, Added<TaskError<ManifestOutcome>>)>,
>;

type PendingDownloads<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static UpdateChecker, &'static PendingDownload),
    (
        Without<IoTask<DownloadOutcome>>,
        Without<DownloadOutcome>,
        Without<TaskError<DownloadOutcome>>,
    ),
>;

type ReadyDownloads<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static mut UpdateChecker,
        &'static PendingDownload,
        Option<&'static mut DownloadOutcome>,
        Option<&'static TaskError<DownloadOutcome>>,
    ),
    Or<(Added<DownloadOutcome>, Added<TaskError<DownloadOutcome>>)>,
>;

type PendingInstalls<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static mut PendingInstall),
    (
        Without<IoTask<InstallOutcome>>,
        Without<InstallOutcome>,
        Without<TaskError<InstallOutcome>>,
    ),
>;

type ReadyInstalls<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static mut UpdateChecker,
        Option<&'static InstallOutcome>,
        Option<&'static TaskError<InstallOutcome>>,
    ),
    Or<(Added<InstallOutcome>, Added<TaskError<InstallOutcome>>)>,
>;

fn start_manifest(pending: PendingManifests, mut commands: Commands) {
    for (entity, check) in &pending {
        let current_version = check.current_version.clone();
        let endpoint = check.endpoint.clone();
        let pubkey = check.pubkey.clone();
        commands.entity(entity).insert(IoTask::spawn(async move {
            let current: Version = current_version
                .trim_start_matches('v')
                .parse()
                .map_err(|error| format!("bad current version: {error}"))?;
            let url = UpdateEndpoint::try_from(endpoint.as_str())?.0;
            if pubkey.trim().is_empty() {
                return Err("update public key is not configured".to_string());
            }
            let client = HttpClient::new(HttpClientConfig::from(UpdateHttpConfig))
                .map_err(|error| error.to_string())?;
            let response = client
                .send(HttpClientRequest::get(url))
                .map_err(|error| error.to_string())?
                .error_for_status()
                .map_err(|error| error.to_string())?;
            let manifest_bytes = response
                .read_bounded(MAX_MANIFEST_BYTES, "update manifest")
                .map_err(|error| error.to_string())?;
            let manifest: ReleaseManifest = serde_json::from_slice(&manifest_bytes)
                .map_err(|error| format!("bad update manifest: {error}"))?;
            let remote: Version = manifest
                .version
                .trim_start_matches('v')
                .parse()
                .map_err(|error| format!("bad remote version: {error}"))?;
            if remote <= current {
                return Ok(ManifestOutcome(None));
            }
            let keys: &[&str] = match (env::consts::OS, env::consts::ARCH) {
                ("macos", "aarch64") => &["macos-aarch64", "darwin-aarch64"],
                ("macos", "x86_64") => &["macos-x86_64", "darwin-x86_64"],
                ("linux", "x86_64") => &["linux-x86_64"],
                ("linux", "aarch64") => &["linux-aarch64"],
                ("windows", "x86_64") => &["windows-x86_64"],
                _ => &[],
            };
            let platform = keys
                .iter()
                .find_map(|key| manifest.platforms.get(*key))
                .ok_or_else(|| "no update asset for current platform".to_string())?;
            let asset_url = UpdateEndpoint::try_from(platform.url.as_str())?.0;
            Ok(ManifestOutcome(Some(UpdateRelease {
                version: remote.to_string(),
                url: asset_url,
                signature: platform.signature.clone(),
            })))
        }));
    }
}

fn finish_manifest(
    mut ready: ReadyManifests,
    mut status: ResMut<UpdateStatus>,
    mut commands: Commands,
) {
    for (entity, mut checker, check, outcome, error) in &mut ready {
        commands.entity(entity).remove::<(
            PendingManifestCheck,
            ManifestOutcome,
            TaskError<ManifestOutcome>,
        )>();
        if let Some(error) = error {
            checker.in_flight = false;
            tracing::debug!("update check failed: {error}");
            *status = UpdateStatus::failed(error.to_string());
            continue;
        }
        let Some(mut outcome) = outcome else {
            continue;
        };
        match outcome.0.take() {
            None => {
                checker.in_flight = false;
                *status = UpdateStatus::up_to_date();
                tracing::debug!("no update available");
            }
            Some(release) => {
                commands.entity(entity).insert(PendingDownload {
                    version: release.version,
                    url: release.url,
                    signature: release.signature,
                    pubkey: check.pubkey.clone(),
                });
            }
        }
    }
}

fn start_download(pending: PendingDownloads, wake: Option<Res<JobWake>>, mut commands: Commands) {
    let waker = wake.as_deref().map(|wake| wake.0.clone());
    for (entity, checker, download) in &pending {
        let url = download.url.clone();
        let version = download.version.clone();
        let sender = checker.sender.clone();
        let waker = waker.clone();
        commands.entity(entity).insert(IoTask::spawn(async move {
            let client = HttpClient::new(HttpClientConfig::from(UpdateHttpConfig))
                .map_err(|error| error.to_string())?;
            let mut response = client
                .send(HttpClientRequest::get(url))
                .map_err(|error| error.to_string())?
                .error_for_status()
                .map_err(|error| error.to_string())?;
            let total = response.content_length().unwrap_or(0);
            if total > MAX_ARCHIVE_BYTES as u64 {
                return Err("update archive exceeds size limit".to_string());
            }
            let mut bytes = Vec::new();
            let mut buf = [0u8; 32 * 1024];
            let mut marker = 0u64;
            loop {
                let count = response
                    .read(&mut buf)
                    .map_err(|error| format!("update download failed: {error}"))?;
                if count == 0 {
                    break;
                }
                if bytes.len().saturating_add(count) > MAX_ARCHIVE_BYTES {
                    return Err("update archive exceeds size limit".to_string());
                }
                bytes.extend_from_slice(&buf[..count]);
                if let Some(next_marker) =
                    UpdateSchedule::progress_step(bytes.len() as u64, total, marker)
                {
                    marker = next_marker;
                    let _ = sender.send(UpdateStatus::downloading(
                        version.clone(),
                        bytes.len() as u64,
                        total,
                    ));
                    if let Some(waker) = waker.as_ref() {
                        waker.wake_by_ref();
                    }
                }
            }
            Ok(DownloadOutcome(bytes))
        }));
    }
}

fn finish_download(
    mut ready: ReadyDownloads,
    mut status: ResMut<UpdateStatus>,
    mut commands: Commands,
) {
    for (entity, mut checker, download, outcome, error) in &mut ready {
        commands
            .entity(entity)
            .remove::<(PendingDownload, DownloadOutcome, TaskError<DownloadOutcome>)>();
        if let Some(error) = error {
            checker.in_flight = false;
            tracing::debug!("update check failed: {error}");
            *status = UpdateStatus::failed(error.to_string());
            continue;
        }
        let Some(mut outcome) = outcome else {
            continue;
        };
        *status = UpdateStatus::installing(download.version.clone());
        commands.entity(entity).insert(PendingInstall {
            version: download.version.clone(),
            archive: std::mem::take(&mut outcome.0),
            signature: download.signature.clone(),
            pubkey: download.pubkey.clone(),
        });
    }
}

struct VerifiedSignature;

impl TryFrom<(&[u8], &str, &str)> for VerifiedSignature {
    type Error = String;

    fn try_from((archive, signature_b64, pubkey_b64): (&[u8], &str, &str)) -> Result<Self, String> {
        let sig_bytes = STANDARD
            .decode(signature_b64.trim())
            .map_err(|error| format!("bad update signature base64: {error}"))?;
        let sig_text = String::from_utf8(sig_bytes)
            .map_err(|error| format!("bad update signature utf8: {error}"))?;
        let signature = Signature::decode(&sig_text)
            .map_err(|error| format!("bad update signature: {error}"))?;
        let key_bytes = STANDARD
            .decode(pubkey_b64.trim())
            .map_err(|error| format!("bad update pubkey base64: {error}"))?;
        let key_text = String::from_utf8(key_bytes)
            .map_err(|error| format!("bad update pubkey utf8: {error}"))?;
        let key =
            PublicKey::decode(&key_text).map_err(|error| format!("bad update pubkey: {error}"))?;
        key.verify(archive, &signature, false)
            .map_err(|error| format!("update signature verification failed: {error}"))?;
        Ok(Self)
    }
}

fn start_install(mut pending: PendingInstalls, mut commands: Commands) {
    for (entity, mut install) in &mut pending {
        let version = install.version.clone();
        let archive = std::mem::take(&mut install.archive);
        let signature_b64 = install.signature.clone();
        let pubkey_b64 = install.pubkey.clone();
        commands.entity(entity).insert(IoTask::spawn(async move {
            VerifiedSignature::try_from((
                archive.as_slice(),
                signature_b64.as_str(),
                pubkey_b64.as_str(),
            ))?;
            let exe = env::current_exe().map_err(|error| format!("install failed: {error}"))?;
            let target_bundle = exe
                .ancestors()
                .find(|ancestor| ancestor.extension().is_some_and(|ext| ext == "app"))
                .map(Path::to_path_buf)
                .ok_or_else(|| {
                    "install failed: cannot locate installed app bundle for self-update".to_string()
                })?;
            let parent = target_bundle
                .parent()
                .ok_or_else(|| "install failed: app bundle has no parent directory".to_string())?;
            let stamp = process::id();
            let stage_dir = parent.join(format!(".vmux-update-stage-{stamp}"));
            let backup_dir = parent.join(format!(".vmux-update-backup-{stamp}"));
            let _ = fs::remove_dir_all(&stage_dir);
            let _ = fs::remove_dir_all(&backup_dir);
            fs::create_dir_all(&stage_dir).map_err(|error| format!("install failed: {error}"))?;
            let mut tar_archive = Archive::new(GzDecoder::new(archive.as_slice()));
            let entries = tar_archive.entries().map_err(|error| {
                let _ = fs::remove_dir_all(&stage_dir);
                format!("install failed: {error}")
            })?;
            for entry in entries {
                let mut entry = entry.map_err(|error| {
                    let _ = fs::remove_dir_all(&stage_dir);
                    format!("install failed: {error}")
                })?;
                let rel = entry.path().map_err(|error| {
                    let _ = fs::remove_dir_all(&stage_dir);
                    format!("install failed: {error}")
                })?;
                if rel.is_absolute()
                    || rel
                        .components()
                        .any(|component| matches!(component, Component::ParentDir))
                {
                    let _ = fs::remove_dir_all(&stage_dir);
                    return Err("install failed: update archive contains unsafe path".to_string());
                }
                entry.unpack_in(&stage_dir).map_err(|error| {
                    let _ = fs::remove_dir_all(&stage_dir);
                    format!("install failed: {error}")
                })?;
            }
            let mut staged_bundle = None;
            for entry in fs::read_dir(&stage_dir).map_err(|error| {
                let _ = fs::remove_dir_all(&stage_dir);
                format!("install failed: {error}")
            })? {
                let path = entry
                    .map_err(|error| {
                        let _ = fs::remove_dir_all(&stage_dir);
                        format!("install failed: {error}")
                    })?
                    .path();
                if path.is_dir() && path.extension().is_some_and(|ext| ext == "app") {
                    staged_bundle = Some(path);
                    break;
                }
            }
            let Some(staged_bundle) = staged_bundle else {
                let _ = fs::remove_dir_all(&stage_dir);
                return Err(
                    "install failed: update archive did not contain a .app bundle".to_string(),
                );
            };
            fs::rename(&target_bundle, &backup_dir).map_err(|error| {
                let _ = fs::remove_dir_all(&stage_dir);
                format!("install failed: {error}")
            })?;
            if let Err(error) = fs::rename(&staged_bundle, &target_bundle) {
                let _ = fs::rename(&backup_dir, &target_bundle);
                let _ = fs::remove_dir_all(&stage_dir);
                return Err(format!("install failed: {error}"));
            }
            let _ = fs::remove_dir_all(&backup_dir);
            let _ = fs::remove_dir_all(&stage_dir);
            Ok(InstallOutcome(version))
        }));
    }
}

fn finish_install(
    mut ready: ReadyInstalls,
    mut status: ResMut<UpdateStatus>,
    mut commands: Commands,
) {
    for (entity, mut checker, outcome, error) in &mut ready {
        commands
            .entity(entity)
            .remove::<(PendingInstall, InstallOutcome, TaskError<InstallOutcome>)>();
        checker.in_flight = false;
        if let Some(error) = error {
            tracing::debug!("update check failed: {error}");
            *status = UpdateStatus::failed(error.to_string());
        } else if let Some(InstallOutcome(version)) = outcome {
            tracing::info!("update v{version} installed, will take effect on next launch");
            *status = UpdateStatus::ready_to_restart(version.clone());
            checker.done = true;
        }
    }
}
