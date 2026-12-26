use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use url::Url;
use vmux_ecs::{Active, Operation, OperationBundle, OperationState};
use vmux_job::{BlockingTaskFailed, BlockingTaskPlugin, JobSet};

pub use model::{
    AllowedUrlSchemes, DeepLinkError, DeepLinkIngress, DeepLinkReceived, DeepLinkRejected,
    DeepLinkSchemes, OpenExternalUrlRequest, RevealPathRequest, ShellBackend, ShellDryRunEntry,
    ShellDryRunLog, ShellError, ShellOperationCompleted, ShellOperationId, ShellOperationKind,
    ShellOutcome, TrashPathRequest,
};
pub(crate) use model::{
    PendingOpenExternal, PendingRevealPath, PendingTrashPath, ShellTaskOutcome,
};

mod model;
mod platform;

pub struct ShellPlugin;

impl Plugin for ShellPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            BlockingTaskPlugin::<ShellTaskOutcome>::default(),
            platform::ShellPlatformPlugin,
        ))
        .init_resource::<ShellBackend>()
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
        if app
            .world_mut()
            .query::<&AllowedUrlSchemes>()
            .iter(app.world())
            .next()
            .is_none()
        {
            app.world_mut().spawn((
                Name::new("Allowed URL schemes"),
                AllowedUrlSchemes::default(),
            ));
        }
        if app
            .world_mut()
            .query::<&DeepLinkSchemes>()
            .iter(app.world())
            .next()
            .is_none()
        {
            app.world_mut()
                .spawn((Name::new("Deep link schemes"), DeepLinkSchemes::default()));
        }
        if app
            .world_mut()
            .query_filtered::<Entity, With<ShellDryRunLog>>()
            .iter(app.world())
            .next()
            .is_none()
        {
            app.world_mut()
                .spawn((Name::new("Shell dry-run log"), ShellDryRunLog::default()));
        }
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ShellSet {
    Dispatch,
    Complete,
}

fn dispatch_open_external(
    mut requests: MessageReader<OpenExternalUrlRequest>,
    allowed: Query<&AllowedUrlSchemes>,
    backend: Res<ShellBackend>,
    mut dry_run_log: Single<&mut ShellDryRunLog>,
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
        let scheme_allowed = allowed.iter().any(|entry| {
            entry
                .schemes
                .iter()
                .any(|candidate| candidate.eq_ignore_ascii_case(scheme))
        });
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
    mut dry_run_log: Single<&mut ShellDryRunLog>,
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
    mut dry_run_log: Single<&mut ShellDryRunLog>,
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
    schemes: Query<&DeepLinkSchemes>,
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
        let allowed = schemes.iter().any(|entry| {
            entry
                .schemes
                .iter()
                .any(|candidate| candidate.eq_ignore_ascii_case(scheme))
        });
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

fn complete(
    tasks: Query<
        (
            Entity,
            &ShellOperationId,
            Option<&ShellTaskOutcome>,
            Option<&BlockingTaskFailed<ShellTaskOutcome>>,
        ),
        (
            With<Operation>,
            Or<(
                With<ShellTaskOutcome>,
                With<BlockingTaskFailed<ShellTaskOutcome>>,
            )>,
        ),
    >,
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
