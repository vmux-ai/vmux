use std::collections::BTreeMap;
use std::env::consts;
use std::io::Read;
use std::mem;
use std::sync::Arc;
use std::time::Duration;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use semver::Version;
use serde::Deserialize;
use vmux_ecs::{AsyncIoTask, JobWake, TaskError};
use vmux_http::client::{
    BoundedResponse, Client, ClientConfig, ClientRequest, ClientResponse, RedirectPolicy,
};

use super::minisign::VerifiedSignature;
use super::storage::UpdateBundleInstaller;
use super::{
    DownloadOutcome, InstallOutcome, ManifestOutcome, PendingDownload, PendingInstall,
    PendingManifestCheck, UpdateChecker, UpdateEndpoint, UpdatePhase, UpdateRelease, UpdateSet,
    UpdateStatus,
};

#[vmux_ecs::system_set]
enum ApplyPhase {
    Manifest,
    Download,
    Install,
}

pub(super) struct TransferPlugin;

impl Plugin for TransferPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (
                ApplyPhase::Manifest,
                ApplyPhase::Download,
                ApplyPhase::Install,
            )
                .chain()
                .in_set(UpdateSet::Apply),
        )
        .add_systems(Update, finish_manifest.in_set(ApplyPhase::Manifest))
        .add_systems(Update, finish_download.in_set(ApplyPhase::Download))
        .add_systems(Update, finish_install.in_set(ApplyPhase::Install))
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

impl From<UpdateHttpConfig> for ClientConfig {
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

fn start_manifest(
    pending: Query<
        (Entity, &PendingManifestCheck),
        (
            Without<AsyncIoTask<ManifestOutcome>>,
            Without<ManifestOutcome>,
            Without<TaskError<ManifestOutcome>>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, check) in &pending {
        let current_version = check.current_version.clone();
        let endpoint = check.endpoint.clone();
        let pubkey = check.pubkey.clone();
        commands
            .entity(entity)
            .insert(AsyncIoTask::spawn(async move {
                let current: Version = current_version
                    .trim_start_matches('v')
                    .parse()
                    .map_err(|error| format!("bad current version: {error}"))?;
                let url = UpdateEndpoint::try_from(endpoint.as_str())?.0;
                if pubkey.trim().is_empty() {
                    return Err("update public key is not configured".to_string());
                }
                let client = Client::try_from(ClientConfig::from(UpdateHttpConfig))
                    .map_err(|error| error.to_string())?;
                let response = ClientResponse::try_from((&client, ClientRequest::from(url)))
                    .map_err(|error| error.to_string())?;
                if response.status.is_client_error() || response.status.is_server_error() {
                    return Err(format!("HTTP {} for {}", response.status, response.url));
                }
                let manifest_bytes = Vec::<u8>::try_from(BoundedResponse(
                    response,
                    MAX_MANIFEST_BYTES,
                    "update manifest",
                ))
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
                let keys: &[&str] = match (consts::OS, consts::ARCH) {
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
    mut ready: Query<
        (
            Entity,
            &mut UpdateChecker,
            &PendingManifestCheck,
            Option<&mut ManifestOutcome>,
            Option<&TaskError<ManifestOutcome>>,
        ),
        Or<(Added<ManifestOutcome>, Added<TaskError<ManifestOutcome>>)>,
    >,
    mut status: Single<&mut UpdateStatus>,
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
            **status = UpdateStatus {
                phase: UpdatePhase::Failed,
                error: Some(error.to_string()),
                ..Default::default()
            };
            continue;
        }
        let Some(mut outcome) = outcome else {
            continue;
        };
        match outcome.0.take() {
            None => {
                checker.in_flight = false;
                **status = UpdateStatus {
                    phase: UpdatePhase::UpToDate,
                    ..Default::default()
                };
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

fn start_download(
    pending: Query<
        (Entity, &UpdateChecker, &PendingDownload),
        (
            Without<AsyncIoTask<DownloadOutcome>>,
            Without<DownloadOutcome>,
            Without<TaskError<DownloadOutcome>>,
        ),
    >,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let waker = wake.as_deref().map(|wake| wake.0.clone());
    for (entity, checker, download) in &pending {
        let url = download.url.clone();
        let version = download.version.clone();
        let sender = checker.sender.clone();
        let waker = waker.clone();
        commands
            .entity(entity)
            .insert(AsyncIoTask::spawn(async move {
                let client = Client::try_from(ClientConfig::from(UpdateHttpConfig))
                    .map_err(|error| error.to_string())?;
                let mut response = ClientResponse::try_from((&client, ClientRequest::from(url)))
                    .map_err(|error| error.to_string())?;
                if response.status.is_client_error() || response.status.is_server_error() {
                    return Err(format!("HTTP {} for {}", response.status, response.url));
                }
                let total = response.content_length.unwrap_or(0);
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
                    let downloaded = bytes.len() as u64;
                    let next_marker = match downloaded.saturating_mul(100).checked_div(total) {
                        Some(pct) => pct.min(100),
                        None => downloaded / (512 * 1024),
                    };
                    if next_marker > marker {
                        marker = next_marker;
                        let _ = sender.send(UpdateStatus {
                            phase: UpdatePhase::Downloading,
                            version: Some(version.clone()),
                            downloaded,
                            total,
                            error: None,
                        });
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
    mut ready: Query<
        (
            Entity,
            &mut UpdateChecker,
            &PendingDownload,
            Option<&mut DownloadOutcome>,
            Option<&TaskError<DownloadOutcome>>,
        ),
        Or<(Added<DownloadOutcome>, Added<TaskError<DownloadOutcome>>)>,
    >,
    mut status: Single<&mut UpdateStatus>,
    mut commands: Commands,
) {
    for (entity, mut checker, download, outcome, error) in &mut ready {
        commands
            .entity(entity)
            .remove::<(PendingDownload, DownloadOutcome, TaskError<DownloadOutcome>)>();
        if let Some(error) = error {
            checker.in_flight = false;
            tracing::debug!("update check failed: {error}");
            **status = UpdateStatus {
                phase: UpdatePhase::Failed,
                error: Some(error.to_string()),
                ..Default::default()
            };
            continue;
        }
        let Some(mut outcome) = outcome else {
            continue;
        };
        **status = UpdateStatus {
            phase: UpdatePhase::Installing,
            version: Some(download.version.clone()),
            ..Default::default()
        };
        commands.entity(entity).insert(PendingInstall {
            version: download.version.clone(),
            archive: mem::take(&mut outcome.0),
            signature: download.signature.clone(),
            pubkey: download.pubkey.clone(),
        });
    }
}

fn start_install(
    mut pending: Query<
        (Entity, &mut PendingInstall),
        (
            Without<AsyncIoTask<InstallOutcome>>,
            Without<InstallOutcome>,
            Without<TaskError<InstallOutcome>>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, mut install) in &mut pending {
        let version = install.version.clone();
        let archive = mem::take(&mut install.archive);
        let signature_b64 = install.signature.clone();
        let pubkey_b64 = install.pubkey.clone();
        commands
            .entity(entity)
            .insert(AsyncIoTask::<InstallOutcome>::spawn(async move {
                VerifiedSignature::try_from((
                    archive.as_slice(),
                    signature_b64.as_str(),
                    pubkey_b64.as_str(),
                ))?;
                let installed = String::try_from(UpdateBundleInstaller { archive, version })?;
                Ok(InstallOutcome(installed))
            }));
    }
}

fn finish_install(
    mut ready: Query<
        (
            Entity,
            &mut UpdateChecker,
            Option<&InstallOutcome>,
            Option<&TaskError<InstallOutcome>>,
        ),
        Or<(Added<InstallOutcome>, Added<TaskError<InstallOutcome>>)>,
    >,
    mut status: Single<&mut UpdateStatus>,
    mut commands: Commands,
) {
    for (entity, mut checker, outcome, error) in &mut ready {
        commands
            .entity(entity)
            .remove::<(PendingInstall, InstallOutcome, TaskError<InstallOutcome>)>();
        checker.in_flight = false;
        if let Some(error) = error {
            tracing::debug!("update check failed: {error}");
            **status = UpdateStatus {
                phase: UpdatePhase::Failed,
                error: Some(error.to_string()),
                ..Default::default()
            };
        } else if let Some(InstallOutcome(version)) = outcome {
            tracing::info!("update v{version} installed, will take effect on next launch");
            **status = UpdateStatus {
                phase: UpdatePhase::ReadyToRestart,
                version: Some(version.clone()),
                ..Default::default()
            };
            checker.done = true;
        }
    }
}
