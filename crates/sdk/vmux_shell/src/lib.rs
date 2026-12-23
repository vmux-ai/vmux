use std::path::PathBuf;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use serde::{Deserialize, Serialize};
use url::Url;
use vmux_ecs::{Active, Operation, OperationBundle, OperationState};
use vmux_job::{BlockingTaskFailed, BlockingTaskPlugin, JobSet};

mod platform;

pub struct ShellPlugin;

impl Plugin for ShellPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            BlockingTaskPlugin::<ShellTaskOutcome>::default(),
            platform::ShellPlatformPlugin,
        ))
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
        .add_systems(Update, complete.in_set(ShellSet::Complete));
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

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
pub enum ShellError {
    #[error("URL is empty")]
    EmptyUrl,
    #[error("URL contains control characters")]
    UrlContainsControlChars,
    #[error("invalid URL: {message}")]
    InvalidUrl { message: String },
    #[error("disallowed URL scheme `{scheme}`")]
    DisallowedUrlScheme { scheme: String },
    #[error("URL is missing a host")]
    MissingUrlHost,
    #[error("path is empty")]
    EmptyPath,
    #[error("path contains NUL byte")]
    PathContainsNul,
    #[error("path is not valid UTF-8")]
    NonUtf8Path,
    #[error("{operation} is not supported on this platform")]
    UnsupportedPlatform { operation: String },
    #[error("failed to launch {program}: {message}")]
    CommandLaunch { program: String, message: String },
    #[error("{program} exited with status {status}")]
    CommandFailed { program: String, status: String },
    #[error("shell {operation} failed: {message}")]
    Platform { operation: String, message: String },
    #[error("shell job execution failed: {message}")]
    JobExecution { message: String },
    #[error("{0}")]
    Backend(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
pub enum DeepLinkError {
    #[error("deep link URI is empty")]
    EmptyUri,
    #[error("deep link URI contains control characters")]
    ContainsControlChars,
    #[error("invalid deep link URI: {message}")]
    InvalidUri { message: String },
    #[error("unregistered deep link scheme `{scheme}`")]
    UnregisteredScheme { scheme: String },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ShellOutcome {
    Ok,
    Rejected(ShellError),
    Failed(ShellError),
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
    pub fail_next: Option<ShellError>,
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
    pub reason: DeepLinkError,
}

#[derive(Component, Clone, Debug)]
pub(crate) struct PendingOpenExternal {
    pub(crate) url: String,
    pub(crate) dry_run: bool,
    pub(crate) forced_error: Option<ShellError>,
}

#[derive(Component, Clone, Debug)]
pub(crate) struct PendingRevealPath {
    pub(crate) path: PathBuf,
    pub(crate) dry_run: bool,
    pub(crate) forced_error: Option<ShellError>,
}

#[derive(Component, Clone, Debug)]
pub(crate) struct PendingTrashPath {
    pub(crate) path: PathBuf,
    pub(crate) dry_run: bool,
    pub(crate) forced_error: Option<ShellError>,
}

#[derive(Component, Clone, Debug)]
pub(crate) struct ShellTaskOutcome(pub(crate) Result<(), ShellError>);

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
                outcome: ShellOutcome::Rejected(ShellError::EmptyUrl),
            });
            continue;
        }
        if raw.chars().any(char::is_control) {
            completed.write(ShellOperationCompleted {
                id: request.id,
                outcome: ShellOutcome::Rejected(ShellError::UrlContainsControlChars),
            });
            continue;
        }
        let parsed = match Url::parse(raw.trim()) {
            Ok(parsed) => parsed,
            Err(error) => {
                completed.write(ShellOperationCompleted {
                    id: request.id,
                    outcome: ShellOutcome::Rejected(ShellError::InvalidUrl {
                        message: error.to_string(),
                    }),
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
                outcome: ShellOutcome::Rejected(ShellError::DisallowedUrlScheme {
                    scheme: scheme.to_string(),
                }),
            });
            continue;
        }
        if matches!(scheme, "http" | "https") && !parsed.has_host() {
            completed.write(ShellOperationCompleted {
                id: request.id,
                outcome: ShellOutcome::Rejected(ShellError::MissingUrlHost),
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
            PendingOpenExternal {
                url: normalized,
                dry_run,
                forced_error,
            },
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
                outcome: ShellOutcome::Rejected(ShellError::EmptyPath),
            });
            continue;
        }
        if request.path.to_string_lossy().contains('\0') {
            completed.write(ShellOperationCompleted {
                id: request.id,
                outcome: ShellOutcome::Rejected(ShellError::PathContainsNul),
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
            PendingRevealPath {
                path: request.path.clone(),
                dry_run,
                forced_error,
            },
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
                outcome: ShellOutcome::Rejected(ShellError::EmptyPath),
            });
            continue;
        }
        if request.path.to_string_lossy().contains('\0') {
            completed.write(ShellOperationCompleted {
                id: request.id,
                outcome: ShellOutcome::Rejected(ShellError::PathContainsNul),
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
            PendingTrashPath {
                path: request.path.clone(),
                dry_run,
                forced_error,
            },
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
                reason: DeepLinkError::EmptyUri,
            });
            continue;
        }
        if raw.chars().any(char::is_control) {
            rejected.write(DeepLinkRejected {
                uri: message.uri.clone(),
                reason: DeepLinkError::ContainsControlChars,
            });
            continue;
        }
        let trimmed = raw.trim();
        let parsed = match Url::parse(trimmed) {
            Ok(parsed) => parsed,
            Err(error) => {
                rejected.write(DeepLinkRejected {
                    uri: message.uri.clone(),
                    reason: DeepLinkError::InvalidUri {
                        message: error.to_string(),
                    },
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
                reason: DeepLinkError::UnregisteredScheme {
                    scheme: scheme.to_string(),
                },
            });
            continue;
        }
        received.write(DeepLinkReceived {
            uri: trimmed.to_string(),
        });
    }
}

type CompletedShellTasks<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static ShellOperationId,
        Option<&'static ShellTaskOutcome>,
        Option<&'static BlockingTaskFailed<ShellTaskOutcome>>,
    ),
    (
        With<Operation>,
        Or<(
            With<ShellTaskOutcome>,
            With<BlockingTaskFailed<ShellTaskOutcome>>,
        )>,
    ),
>;

fn complete(
    tasks: CompletedShellTasks,
    mut completed: MessageWriter<ShellOperationCompleted>,
    mut commands: Commands,
) {
    for (entity, id, outcome, failed) in &tasks {
        let (state, shell_outcome) = if let Some(outcome) = outcome {
            match &outcome.0 {
                Ok(()) => (OperationState::Succeeded, ShellOutcome::Ok),
                Err(error) => (OperationState::Failed, ShellOutcome::Failed(error.clone())),
            }
        } else if let Some(failed) = failed {
            (
                OperationState::Failed,
                ShellOutcome::Failed(ShellError::JobExecution {
                    message: failed.error.to_string(),
                }),
            )
        } else {
            continue;
        };
        completed.write(ShellOperationCompleted {
            id: *id,
            outcome: shell_outcome,
        });
        commands
            .entity(entity)
            .try_remove::<(ShellTaskOutcome, BlockingTaskFailed<ShellTaskOutcome>)>()
            .try_insert(state);
    }
}
