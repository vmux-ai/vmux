use std::sync::Arc;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::extension::{ExtInstallPhase, ExtInstallProgress};
use vmux_ecs::channel::ChannelSender;
use vmux_ecs::{
    JobWake, OperationBundle, OperationCompleted, OperationError, OperationState, OperationTarget,
};
use vmux_job::{JobSet, WorkerTaskFailed};

use crate::core::Scope;
use crate::filesystem::{MaterializeCompleted, MaterializeRequest};
use crate::host::Binding;
use crate::webstore::ChromeWebStore;
use crate::{
    ExtensionSet, InstallOwner, Loaded, PendingInstall, Root, catalog::ExtensionCatalog, store,
};

use jobs::{
    DownloadOutcome, DownloadProgressChannel, InstallJobsPlugin, PendingDownload, PendingUnpack,
    UnpackOutcome,
};
use package::{ResolveInstallRequest, ResolvedInstall, Staging};

mod jobs;
mod package;
#[cfg(test)]
mod tests;

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum InstallPhase {
    Fetch,
    Commit,
}

pub(crate) struct InstallPlugin;

impl Plugin for InstallPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(InstallJobsPlugin)
            .add_message::<ExtensionInstallRequest>()
            .add_message::<ExtensionInstallCompleted>()
            .add_observer(apply_progress)
            .configure_sets(
                Update,
                (InstallPhase::Fetch, InstallPhase::Commit)
                    .chain()
                    .after(ExtensionSet::Step)
                    .after(JobSet::Collect),
            )
            .add_systems(
                Update,
                (
                    start,
                    download
                        .run_if(any_with_component::<Resolved>)
                        .run_if(any_with_component::<InstallOwner>),
                    unpack.run_if(any_with_component::<DownloadProgressChannel>),
                )
                    .chain()
                    .in_set(InstallPhase::Fetch),
            )
            .add_systems(
                Update,
                (
                    materialize.run_if(
                        any_with_component::<UnpackOutcome>
                            .or_else(any_with_component::<WorkerTaskFailed<UnpackOutcome>>)
                            .or_else(on_message::<MaterializeCompleted>),
                    ),
                    finish.run_if(any_with_component::<ExtensionInstallOperation>),
                )
                    .chain()
                    .in_set(InstallPhase::Commit),
            );
    }
}

#[derive(Message, Clone, Debug)]
pub struct ExtensionInstallRequest {
    pub source: String,
    pub requester: Option<Entity>,
}

#[derive(Component, Clone, Debug)]
pub(crate) struct PendingExtensionInstall {
    pub(crate) source: String,
    pub(crate) requester: Option<Entity>,
}

impl From<&ExtensionInstallRequest> for PendingExtensionInstall {
    fn from(request: &ExtensionInstallRequest) -> Self {
        Self {
            source: request.source.clone(),
            requester: request.requester,
        }
    }
}

#[derive(Message, Clone, Debug)]
pub struct ExtensionInstallCompleted {
    pub requester: Entity,
    pub id: String,
    pub success: bool,
}

#[derive(Event)]
pub(crate) struct CatalogProgressUpdated(pub(crate) ExtInstallProgress);

#[derive(Component)]
struct ExtensionInstallOperation;

#[derive(Component)]
struct Resolved(ResolvedInstall);

#[derive(Component)]
struct Materializing;

fn apply_progress(
    trigger: On<CatalogProgressUpdated>,
    If(mut catalog): If<Single<&mut ExtensionCatalog>>,
) {
    let progress = trigger.event().0.clone();
    let current = catalog
        .installing
        .iter()
        .position(|item| item.key == progress.key);
    if matches!(
        progress.phase,
        ExtInstallPhase::Done | ExtInstallPhase::Failed
    ) {
        if let Some(index) = current {
            catalog.installing.remove(index);
        }
    } else if let Some(index) = current {
        catalog.installing[index] = progress;
    } else {
        catalog.installing.push(progress);
    }
    catalog.revision = catalog.revision.wrapping_add(1).max(1);
}

fn start(
    mut requests: PopulatedMessageReader<ExtensionInstallRequest>,
    root: Single<(Entity, &Root, &Scope, Has<Loaded>), With<Binding>>,
    profiles: Query<vmux_profile::ActiveProfileQuery>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let Ok(current) = profiles.single() else {
        return;
    };
    let profile = &current.profile.0;
    let (root_entity, root_dir, scope, loaded) = *root;
    if root_dir.0 != scope.0.directory || !loaded {
        return;
    }
    let ticket = &scope.0;
    for request in requests.read() {
        let operation = commands
            .spawn((
                OperationBundle::named("extension.install").running(),
                OperationTarget::new(root_entity),
                Name::new("Extension install"),
                ExtensionInstallOperation,
                PendingExtensionInstall::from(request),
            ))
            .id();
        match ResolvedInstall::try_from(ResolveInstallRequest {
            source: &request.source,
            profile: profile.id().to_string(),
            store: store::ExtensionStore::from(ticket.directory.as_path()),
            operation,
        }) {
            Ok(resolved) => {
                commands.entity(operation).insert((
                    PendingInstall {
                        ticket: ticket.clone(),
                        profile: resolved.profile.clone(),
                        id: resolved.id.clone(),
                    },
                    Resolved(resolved),
                ));
                commands.trigger(CatalogProgressUpdated(ExtInstallProgress {
                    key: request.source.clone(),
                    phase: ExtInstallPhase::Resolving,
                    pct: None,
                    message: "resolving".into(),
                }));
            }
            Err(error) => {
                commands.trigger(OperationCompleted {
                    entity: operation,
                    result: Err(error),
                });
            }
        }
        if let Some(wake) = &wake {
            wake.0.wake_by_ref();
        }
    }
}

fn download(
    ready: Populated<
        (Entity, &Resolved, &PendingExtensionInstall, &OperationState),
        With<InstallOwner>,
    >,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, resolved, request, state) in &ready {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let (progress, receiver) = ChannelSender::bounded(16);
        commands.entity(entity).remove::<Resolved>().insert((
            DownloadProgressChannel(receiver.0),
            PendingDownload {
                install: resolved.0.clone(),
                progress,
                wake: wake.as_deref().map(|wake| wake.0.clone()),
            },
        ));
        commands.trigger(CatalogProgressUpdated(ExtInstallProgress {
            key: request.source.clone(),
            phase: ExtInstallPhase::Downloading,
            pct: None,
            message: "downloading".into(),
        }));
        if let Some(wake) = &wake {
            wake.0.wake_by_ref()
        }
    }
}

fn unpack(
    operations: Populated<(
        Entity,
        &PendingExtensionInstall,
        &PendingInstall,
        &DownloadProgressChannel,
        Option<&DownloadOutcome>,
        Option<&WorkerTaskFailed<DownloadOutcome>>,
        &OperationState,
    )>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, request, install, progress, outcome, failed, state) in &operations {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let mut latest = None;
        for progress in progress.0.drain() {
            latest = Some(progress)
        }
        if let Some(progress) = latest {
            let pct = progress.total.and_then(|total| {
                if total == 0 {
                    return None;
                }
                Some(((progress.received.saturating_mul(100) / total).min(99)) as u8)
            });
            commands.trigger(CatalogProgressUpdated(ExtInstallProgress {
                key: request.source.clone(),
                phase: ExtInstallPhase::Downloading,
                pct,
                message: "downloading".into(),
            }));
        }
        if outcome.is_none() && failed.is_none() {
            continue;
        }
        commands.entity(entity).remove::<(
            DownloadProgressChannel,
            DownloadOutcome,
            WorkerTaskFailed<DownloadOutcome>,
        )>();
        match (outcome, failed) {
            (Some(DownloadOutcome(Ok(downloaded))), _) => {
                commands.entity(entity).insert(PendingUnpack {
                    downloaded: downloaded.clone(),
                    expected_id: install.id.clone(),
                    expected_profile: install.profile.clone(),
                });
                commands.trigger(CatalogProgressUpdated(ExtInstallProgress {
                    key: request.source.clone(),
                    phase: ExtInstallPhase::Unpacking,
                    pct: None,
                    message: "unpacking".into(),
                }));
                if let Some(wake) = &wake {
                    wake.0.wake_by_ref()
                }
            }
            (Some(DownloadOutcome(Err(error))), _) => {
                commands.trigger(OperationCompleted {
                    entity,
                    result: Err(error.clone()),
                });
            }
            (None, Some(failed)) => {
                commands.trigger(OperationCompleted {
                    entity,
                    result: Err(failed.error.to_string()),
                });
            }
            (None, None) => {}
        }
    }
}

fn materialize(
    unpacked: Query<
        (
            Entity,
            &PendingInstall,
            Option<&UnpackOutcome>,
            Option<&WorkerTaskFailed<UnpackOutcome>>,
        ),
        (
            With<InstallOwner>,
            Or<(With<UnpackOutcome>, With<WorkerTaskFailed<UnpackOutcome>>)>,
        ),
    >,
    mut completed: MessageReader<MaterializeCompleted>,
    current: Query<&PendingInstall, With<InstallOwner>>,
    mut materialize: MessageWriter<MaterializeRequest>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, install, outcome, failed) in &unpacked {
        commands
            .entity(entity)
            .remove::<(UnpackOutcome, WorkerTaskFailed<UnpackOutcome>)>();
        match (outcome, failed) {
            (Some(UnpackOutcome(Ok(output))), _) => {
                materialize.write(MaterializeRequest::from((
                    install.ticket.clone(),
                    entity,
                    Box::new(output.entry.clone()),
                    output.source.clone(),
                    output.staging.clone() as Arc<dyn Send + Sync>,
                )));
                commands.entity(entity).insert((
                    Materializing,
                    Staging {
                        _dir: output.staging.clone(),
                    },
                ));
                if let Some(wake) = &wake {
                    wake.0.wake_by_ref()
                }
            }
            (Some(UnpackOutcome(Err(error))), _) => {
                commands.trigger(OperationCompleted {
                    entity,
                    result: Err(error.clone()),
                });
            }
            (None, Some(failed)) => {
                commands.trigger(OperationCompleted {
                    entity,
                    result: Err(failed.error.to_string()),
                });
            }
            (None, None) => {}
        }
    }
    for completion in completed.read() {
        let Ok(install) = current.get(completion.operation) else {
            continue;
        };
        if completion.ticket != install.ticket {
            continue;
        }
        commands
            .entity(completion.operation)
            .remove::<Materializing>();
        match &completion.result {
            Ok(entry) => {
                commands.entity(completion.operation).insert(
                    crate::core::PreparedInstallBundle::from((
                        install.ticket.clone(),
                        install.profile.clone(),
                        entry.clone(),
                    )),
                );
                if let Some(wake) = &wake {
                    wake.0.wake_by_ref()
                }
            }
            Err(error) => {
                commands.trigger(OperationCompleted {
                    entity: completion.operation,
                    result: Err(error.clone()),
                });
            }
        }
    }
}

fn finish(
    operations: Populated<
        (
            Entity,
            &PendingExtensionInstall,
            &OperationState,
            Option<&OperationError>,
        ),
        With<ExtensionInstallOperation>,
    >,
    mut completed: MessageWriter<ExtensionInstallCompleted>,
    mut commands: Commands,
) {
    for (entity, request, state, error) in &operations {
        if matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let success = *state == OperationState::Succeeded;
        commands.trigger(CatalogProgressUpdated(ExtInstallProgress {
            key: request.source.clone(),
            phase: if success {
                ExtInstallPhase::Done
            } else {
                ExtInstallPhase::Failed
            },
            pct: success.then_some(100),
            message: if success {
                "done".into()
            } else {
                error
                    .map(|error| error.0.as_str().to_string())
                    .unwrap_or_else(|| "extension installation canceled".into())
            },
        }));
        if let Some(requester) = request.requester {
            completed.write(ExtensionInstallCompleted {
                requester,
                id: ChromeWebStore::try_from(request.source.as_str())
                    .map(|store| store.0)
                    .unwrap_or_else(|()| request.source.clone()),
                success,
            });
        }
        commands.entity(entity).remove::<(
            ExtensionInstallOperation,
            PendingExtensionInstall,
            Resolved,
            DownloadProgressChannel,
            PendingDownload,
            PendingUnpack,
            Materializing,
            Staging,
        )>();
    }
}
