use std::path::PathBuf;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use serde::{Deserialize, Serialize};
use url::Url;
use vmux_ecs::{Active, Operation, OperationBundle, OperationState};
use vmux_job::{Job, JobPlugin, JobReady, JobRequest, JobResult, JobSet};

use jobs::{OpenExternalJob, RevealPathJob, TrashPathJob};

mod jobs;
mod platform;

pub struct ShellPlugin;

impl Plugin for ShellPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(JobPlugin::<(OpenExternalJob, RevealPathJob, TrashPathJob)>::default())
            .init_resource::<AllowedUrlSchemes>()
            .init_resource::<DeepLinkSchemes>()
            .init_resource::<ShellBackend>()
            .init_resource::<ShellDryRunLog>()
            .add_message::<OpenExternalUrlRequest>()
            .add_message::<RevealPathRequest>()
            .add_message::<TrashPathRequest>()
            .add_message::<ShellOperationCompleted>()
            .add_message::<DeepLinkIngress>()
            .add_message::<DeepLinkReceived>()
            .add_message::<DeepLinkRejected>()
            .configure_sets(
                Update,
                (
                    ShellSet::Dispatch.before(JobSet::Submit),
                    ShellSet::Complete.in_set(JobSet::Apply),
                ),
            )
            .add_systems(
                Update,
                (
                    dispatch_open_external,
                    dispatch_reveal_path,
                    dispatch_trash_path,
                    dispatch_deep_links,
                )
                    .in_set(ShellSet::Dispatch),
            )
            .add_systems(
                Update,
                (
                    complete::<OpenExternalJob>,
                    complete::<RevealPathJob>,
                    complete::<TrashPathJob>,
                )
                    .in_set(ShellSet::Complete),
            );
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ShellSet {
    Dispatch,
    Complete,
}

#[derive(
    Component, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub struct ShellOperationId(pub u64);

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ShellOutcome {
    Ok,
    Rejected(String),
    Failed(String),
}

#[derive(Resource, Default, Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ShellBackend {
    #[default]
    Native,
    DryRun,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ShellOperationKind {
    OpenExternalUrl,
    RevealPath,
    TrashPath,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShellDryRunEntry {
    pub id: ShellOperationId,
    pub kind: ShellOperationKind,
    pub target: String,
}

#[derive(Resource, Default, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShellDryRunLog {
    pub entries: Vec<ShellDryRunEntry>,
    pub fail_next: Option<String>,
}

#[derive(Resource, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AllowedUrlSchemes {
    pub schemes: Vec<String>,
}

impl Default for AllowedUrlSchemes {
    fn default() -> Self {
        Self {
            schemes: vec![
                "http".to_string(),
                "https".to_string(),
                "mailto".to_string(),
            ],
        }
    }
}

#[derive(Resource, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeepLinkSchemes {
    pub schemes: Vec<String>,
}

impl Default for DeepLinkSchemes {
    fn default() -> Self {
        Self {
            schemes: vec!["vmux".to_string()],
        }
    }
}

#[derive(Message, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenExternalUrlRequest {
    pub id: ShellOperationId,
    pub url: String,
}

#[derive(Message, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RevealPathRequest {
    pub id: ShellOperationId,
    pub path: PathBuf,
}

#[derive(Message, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrashPathRequest {
    pub id: ShellOperationId,
    pub path: PathBuf,
}

#[derive(Message, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShellOperationCompleted {
    pub id: ShellOperationId,
    pub outcome: ShellOutcome,
}

#[derive(Message, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeepLinkIngress {
    pub uri: String,
}

#[derive(Message, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeepLinkReceived {
    pub uri: String,
}

#[derive(Message, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeepLinkRejected {
    pub uri: String,
    pub reason: String,
}

fn dispatch_open_external(
    mut requests: MessageReader<OpenExternalUrlRequest>,
    allowed: Res<AllowedUrlSchemes>,
    backend: Res<ShellBackend>,
    mut dry_run_log: ResMut<ShellDryRunLog>,
    mut completed: MessageWriter<ShellOperationCompleted>,
    mut commands: Commands,
) {
    for request in requests.read() {
        let raw = request.url.as_str();
        if raw.trim().is_empty() {
            completed.write(ShellOperationCompleted {
                id: request.id,
                outcome: ShellOutcome::Rejected("URL is empty".to_string()),
            });
            continue;
        }
        if raw.chars().any(char::is_control) {
            completed.write(ShellOperationCompleted {
                id: request.id,
                outcome: ShellOutcome::Rejected("URL contains control characters".to_string()),
            });
            continue;
        }
        let parsed = match Url::parse(raw.trim()) {
            Ok(parsed) => parsed,
            Err(error) => {
                completed.write(ShellOperationCompleted {
                    id: request.id,
                    outcome: ShellOutcome::Rejected(format!("invalid URL: {error}")),
                });
                continue;
            }
        };
        let scheme = parsed.scheme();
        let scheme_allowed = allowed
            .schemes
            .iter()
            .any(|candidate| candidate.eq_ignore_ascii_case(scheme));
        if !scheme_allowed {
            completed.write(ShellOperationCompleted {
                id: request.id,
                outcome: ShellOutcome::Rejected(format!("disallowed URL scheme `{scheme}`")),
            });
            continue;
        }
        if matches!(scheme, "http" | "https") && !parsed.has_host() {
            completed.write(ShellOperationCompleted {
                id: request.id,
                outcome: ShellOutcome::Rejected("URL is missing a host".to_string()),
            });
            continue;
        }
        let normalized = parsed.to_string();
        let dry_run = *backend == ShellBackend::DryRun;
        let forced_error = if dry_run {
            dry_run_log.entries.push(ShellDryRunEntry {
                id: request.id,
                kind: ShellOperationKind::OpenExternalUrl,
                target: normalized.clone(),
            });
            dry_run_log.fail_next.take()
        } else {
            None
        };
        commands.spawn((
            OperationBundle::named("shell-open-external"),
            Name::new("Shell open external URL"),
            Active,
            request.id,
            JobRequest(OpenExternalJob {
                url: normalized,
                dry_run,
                forced_error,
            }),
        ));
    }
}

fn dispatch_reveal_path(
    mut requests: MessageReader<RevealPathRequest>,
    backend: Res<ShellBackend>,
    mut dry_run_log: ResMut<ShellDryRunLog>,
    mut completed: MessageWriter<ShellOperationCompleted>,
    mut commands: Commands,
) {
    for request in requests.read() {
        if request.path.as_os_str().is_empty() {
            completed.write(ShellOperationCompleted {
                id: request.id,
                outcome: ShellOutcome::Rejected("path is empty".to_string()),
            });
            continue;
        }
        if request.path.to_string_lossy().contains('\0') {
            completed.write(ShellOperationCompleted {
                id: request.id,
                outcome: ShellOutcome::Rejected("path contains NUL byte".to_string()),
            });
            continue;
        }
        let dry_run = *backend == ShellBackend::DryRun;
        let forced_error = if dry_run {
            dry_run_log.entries.push(ShellDryRunEntry {
                id: request.id,
                kind: ShellOperationKind::RevealPath,
                target: request.path.to_string_lossy().into_owned(),
            });
            dry_run_log.fail_next.take()
        } else {
            None
        };
        commands.spawn((
            OperationBundle::named("shell-reveal-path"),
            Name::new("Shell reveal path"),
            Active,
            request.id,
            JobRequest(RevealPathJob {
                path: request.path.clone(),
                dry_run,
                forced_error,
            }),
        ));
    }
}

fn dispatch_trash_path(
    mut requests: MessageReader<TrashPathRequest>,
    backend: Res<ShellBackend>,
    mut dry_run_log: ResMut<ShellDryRunLog>,
    mut completed: MessageWriter<ShellOperationCompleted>,
    mut commands: Commands,
) {
    for request in requests.read() {
        if request.path.as_os_str().is_empty() {
            completed.write(ShellOperationCompleted {
                id: request.id,
                outcome: ShellOutcome::Rejected("path is empty".to_string()),
            });
            continue;
        }
        if request.path.to_string_lossy().contains('\0') {
            completed.write(ShellOperationCompleted {
                id: request.id,
                outcome: ShellOutcome::Rejected("path contains NUL byte".to_string()),
            });
            continue;
        }
        let dry_run = *backend == ShellBackend::DryRun;
        let forced_error = if dry_run {
            dry_run_log.entries.push(ShellDryRunEntry {
                id: request.id,
                kind: ShellOperationKind::TrashPath,
                target: request.path.to_string_lossy().into_owned(),
            });
            dry_run_log.fail_next.take()
        } else {
            None
        };
        commands.spawn((
            OperationBundle::named("shell-trash-path"),
            Name::new("Shell trash path"),
            Active,
            request.id,
            JobRequest(TrashPathJob {
                path: request.path.clone(),
                dry_run,
                forced_error,
            }),
        ));
    }
}

fn dispatch_deep_links(
    mut ingress: MessageReader<DeepLinkIngress>,
    schemes: Res<DeepLinkSchemes>,
    mut received: MessageWriter<DeepLinkReceived>,
    mut rejected: MessageWriter<DeepLinkRejected>,
) {
    for message in ingress.read() {
        let raw = message.uri.as_str();
        if raw.trim().is_empty() {
            rejected.write(DeepLinkRejected {
                uri: message.uri.clone(),
                reason: "deep link URI is empty".to_string(),
            });
            continue;
        }
        if raw.chars().any(char::is_control) {
            rejected.write(DeepLinkRejected {
                uri: message.uri.clone(),
                reason: "deep link URI contains control characters".to_string(),
            });
            continue;
        }
        let trimmed = raw.trim();
        let parsed = match Url::parse(trimmed) {
            Ok(parsed) => parsed,
            Err(error) => {
                rejected.write(DeepLinkRejected {
                    uri: message.uri.clone(),
                    reason: format!("invalid deep link URI: {error}"),
                });
                continue;
            }
        };
        let scheme = parsed.scheme();
        let allowed = schemes
            .schemes
            .iter()
            .any(|candidate| candidate.eq_ignore_ascii_case(scheme));
        if !allowed {
            rejected.write(DeepLinkRejected {
                uri: message.uri.clone(),
                reason: format!("unregistered deep link scheme `{scheme}`"),
            });
            continue;
        }
        received.write(DeepLinkReceived {
            uri: trimmed.to_string(),
        });
    }
}

fn complete<J: Job<Output = Result<(), String>>>(
    mut ready: MessageReader<JobReady<J>>,
    jobs: Query<(&ShellOperationId, &JobResult<J>), With<Operation>>,
    mut completed: MessageWriter<ShellOperationCompleted>,
    mut commands: Commands,
) {
    for event in ready.read() {
        let Ok((id, result)) = jobs.get(event.entity) else {
            continue;
        };
        let (state, outcome) = match &result.0 {
            Ok(Ok(())) => (OperationState::Succeeded, ShellOutcome::Ok),
            Ok(Err(error)) => (OperationState::Failed, ShellOutcome::Failed(error.clone())),
            Err(error) => (OperationState::Failed, ShellOutcome::Failed(error.clone())),
        };
        completed.write(ShellOperationCompleted { id: *id, outcome });
        commands
            .entity(event.entity)
            .try_remove::<JobResult<J>>()
            .try_insert(state);
    }
}
