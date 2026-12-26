use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use semver::Version;

use crate::UpdateSet;
use crate::model::{
    AvailableUpdate, CheckUpdateRequest, UpdateAvailable, UpdateCheckFailed, UpdateConfig,
    UpdateManifestReceived, UpdatePhase, UpdateState, UpdateUpToDate,
};

pub(super) struct CheckPlugin;

impl Plugin for CheckPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, begin.in_set(UpdateSet::Request))
            .add_systems(
                Update,
                (evaluate_manifest, record_failure)
                    .chain()
                    .in_set(UpdateSet::Evaluate),
            );
    }
}

fn begin(
    mut requests: MessageReader<CheckUpdateRequest>,
    config: Single<&UpdateConfig>,
    mut state: Single<&mut UpdateState>,
    mut failed: MessageWriter<UpdateCheckFailed>,
) {
    if requests.read().count() == 0 {
        return;
    }
    if !config.endpoint_url.is_empty() {
        let valid_endpoint = config
            .endpoint_url
            .strip_prefix("https://")
            .and_then(|rest| rest.split(['/', '?', '#']).next())
            .is_some_and(|authority| {
                !authority.is_empty()
                    && !authority.contains('@')
                    && !config
                        .endpoint_url
                        .bytes()
                        .any(|byte| byte.is_ascii_whitespace() || byte.is_ascii_control())
            });
        if !valid_endpoint {
            failed.write(UpdateCheckFailed {
                error: format!(
                    "update endpoint URL must use https://: '{}'",
                    config.endpoint_url
                ),
            });
            return;
        }
    }
    state.phase = UpdatePhase::Checking;
    state.last_error = None;
}

fn evaluate_manifest(
    mut manifests: MessageReader<UpdateManifestReceived>,
    config: Single<&UpdateConfig>,
    mut state: Single<&mut UpdateState>,
    mut available: MessageWriter<UpdateAvailable>,
    mut up_to_date: MessageWriter<UpdateUpToDate>,
    mut failed: MessageWriter<UpdateCheckFailed>,
    mut commands: Commands,
) {
    for received in manifests.read() {
        let manifest = &received.manifest;
        if manifest.channel != config.channel {
            state.phase = UpdatePhase::UpToDate;
            state.available = None;
            state.last_error = None;
            up_to_date.write(UpdateUpToDate {
                current_version: config.current_version.clone(),
            });
            continue;
        }
        let current = match Version::parse(&config.current_version) {
            Ok(version) => version,
            Err(error) => {
                failed.write(UpdateCheckFailed {
                    error: format!(
                        "invalid current version '{}': {error}",
                        config.current_version
                    ),
                });
                continue;
            }
        };
        let remote = match Version::parse(&manifest.version) {
            Ok(version) => version,
            Err(error) => {
                failed.write(UpdateCheckFailed {
                    error: format!("invalid manifest version '{}': {error}", manifest.version),
                });
                continue;
            }
        };
        if remote <= current {
            state.phase = UpdatePhase::UpToDate;
            state.available = None;
            state.last_error = None;
            up_to_date.write(UpdateUpToDate {
                current_version: current.to_string(),
            });
            continue;
        }
        let target_key = config.target.to_string();
        let Some(artifact) = manifest.artifacts.get(&target_key) else {
            failed.write(UpdateCheckFailed {
                error: format!("no update artifact for target '{target_key}'"),
            });
            continue;
        };
        let valid_url = artifact
            .url
            .strip_prefix("https://")
            .and_then(|rest| rest.split(['/', '?', '#']).next())
            .is_some_and(|authority| {
                !authority.is_empty()
                    && !authority.contains('@')
                    && !artifact
                        .url
                        .bytes()
                        .any(|byte| byte.is_ascii_whitespace() || byte.is_ascii_control())
            });
        if !valid_url {
            failed.write(UpdateCheckFailed {
                error: format!("artifact URL must use https://: '{}'", artifact.url),
            });
            continue;
        }
        let update = AvailableUpdate {
            version: remote.to_string(),
            notes: manifest.notes.clone(),
            artifact: artifact.clone(),
        };
        state.phase = UpdatePhase::Available;
        state.available = Some(update.clone());
        state.progress_bytes = 0;
        state.total_bytes = artifact.size_bytes;
        state.staged_path = None;
        state.last_error = None;
        let event = UpdateAvailable { update };
        available.write(event.clone());
        commands.trigger(event);
    }
}

fn record_failure(
    mut failures: MessageReader<UpdateCheckFailed>,
    mut state: Single<&mut UpdateState>,
) {
    for failure in failures.read() {
        state.phase = UpdatePhase::Failed;
        state.last_error = Some(failure.error.clone());
    }
}
