use bevy::prelude::*;
use vmux_api::extension::{ExtInstallPhase, ExtInstallProgress};
use vmux_ecs::{
    JobWake, Operation, OperationCompleted, OperationError, OperationState, OperationTarget,
};
use vmux_job::{JobPlugin, JobRequest, JobResult, JobSet};

use crate::filesystem::{MaterializeCompleted, MaterializeRequest};
use crate::host::Binding;
use crate::webstore::ChromeWebStore;
use crate::{
    Catalog, ExtensionSet, Install, InstallOwner, InstallRequest, catalog::CatalogProgress, store,
};

use jobs::{DownloadJob, DownloadProgressChannel, UnpackJob};
use package::{ResolvedInstall, Staging};

mod jobs;
mod package;
#[cfg(test)]
mod tests;

pub(crate) struct InstallPlugin;

impl Plugin for InstallPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            JobPlugin::<DownloadJob>::default(),
            JobPlugin::<UnpackJob>::default(),
        ))
        .add_message::<ExtensionInstallRequest>()
        .add_message::<ExtensionInstallCompleted>()
        .add_systems(
            Update,
            (
                start.run_if(on_message::<ExtensionInstallRequest>),
                download
                    .run_if(any_with_component::<Resolved>)
                    .run_if(any_with_component::<InstallOwner>),
                unpack.run_if(any_with_component::<DownloadProgressChannel>),
                materialize.run_if(
                    any_with_component::<JobResult<UnpackJob>>
                        .or_else(on_message::<MaterializeCompleted>),
                ),
                finish.run_if(any_with_component::<ExtensionInstallOperation>),
            )
                .chain()
                .after(ExtensionSet::Step)
                .after(JobSet::Collect),
        );
    }
}

#[derive(Message, Component, Clone, Debug)]
pub struct ExtensionInstallRequest {
    pub source: String,
    pub requester: Option<Entity>,
}

#[derive(Message, Clone, Debug)]
pub struct ExtensionInstallCompleted {
    pub requester: Entity,
    pub id: String,
    pub success: bool,
}

#[derive(Component)]
struct ExtensionInstallOperation;

#[derive(Component)]
struct Resolved(ResolvedInstall);

#[derive(Component)]
struct Materializing;

fn start(
    mut requests: MessageReader<ExtensionInstallRequest>,
    root: Single<Entity, With<Binding>>,
    source: Catalog,
    profile: vmux_ecs::profile::CurrentProfile,
    mut catalog: CatalogProgress,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let Some(profile) = profile.profile() else {
        return;
    };
    let Some(ticket) = source.ticket(*root).filter(|ticket| source.ready(ticket)) else {
        return;
    };
    for request in requests.read() {
        let operation = commands
            .spawn((
                Operation::bundle("extension.install").unwrap().running(),
                OperationTarget::new(*root),
                Name::new("Extension install"),
                ExtensionInstallOperation,
                request.clone(),
            ))
            .id();
        match ResolvedInstall::resolve(
            &request.source,
            profile.id().to_string(),
            store::ExtensionStore::at(&ticket.directory),
            operation,
        ) {
            Ok(resolved) => {
                commands.entity(operation).insert((
                    InstallRequest {
                        ticket: ticket.clone(),
                        profile: resolved.profile.clone(),
                        id: resolved.id.clone(),
                    },
                    Resolved(resolved),
                ));
                catalog.update(ExtInstallProgress {
                    key: request.source.clone(),
                    phase: ExtInstallPhase::Resolving,
                    pct: None,
                    message: "resolving".into(),
                });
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
    ready: Query<
        (Entity, &Resolved, &ExtensionInstallRequest, &OperationState),
        With<InstallOwner>,
    >,
    mut catalog: CatalogProgress,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, resolved, request, state) in &ready {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let (job, channel) = DownloadJob::pair(
            resolved.0.clone(),
            wake.as_deref().map(|wake| wake.0.clone()),
        );
        commands
            .entity(entity)
            .remove::<Resolved>()
            .insert((channel, JobRequest(job)));
        catalog.update(ExtInstallProgress {
            key: request.source.clone(),
            phase: ExtInstallPhase::Downloading,
            pct: None,
            message: "downloading".into(),
        });
        if let Some(wake) = &wake {
            wake.0.wake_by_ref()
        }
    }
}

fn unpack(
    operations: Query<(
        Entity,
        &ExtensionInstallRequest,
        &InstallRequest,
        &DownloadProgressChannel,
        Option<&JobResult<DownloadJob>>,
        &OperationState,
    )>,
    mut catalog: CatalogProgress,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, request, install, progress, result, state) in &operations {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let mut latest = None;
        for progress in progress.0.try_iter() {
            latest = Some(progress)
        }
        if let Some(progress) = latest {
            let pct = progress.total.and_then(|total| {
                if total == 0 {
                    return None;
                }
                Some(((progress.received.saturating_mul(100) / total).min(99)) as u8)
            });
            catalog.update(ExtInstallProgress {
                key: request.source.clone(),
                phase: ExtInstallPhase::Downloading,
                pct,
                message: "downloading".into(),
            });
        }
        let Some(result) = result else { continue };
        commands.entity(entity).remove::<(
            DownloadProgressChannel,
            JobResult<DownloadJob>,
            vmux_job::JobOwner<DownloadJob>,
        )>();
        match &result.0 {
            Ok(Ok(downloaded)) => {
                commands.entity(entity).insert(JobRequest(UnpackJob {
                    downloaded: downloaded.clone(),
                    request: install.clone(),
                }));
                catalog.update(ExtInstallProgress {
                    key: request.source.clone(),
                    phase: ExtInstallPhase::Unpacking,
                    pct: None,
                    message: "unpacking".into(),
                });
                if let Some(wake) = &wake {
                    wake.0.wake_by_ref()
                }
            }
            Ok(Err(error)) | Err(error) => {
                commands.trigger(OperationCompleted {
                    entity,
                    result: Err(error.clone()),
                });
            }
        }
    }
}

fn materialize(
    unpacked: Query<(Entity, &InstallRequest, &JobResult<UnpackJob>), With<InstallOwner>>,
    mut completed: MessageReader<MaterializeCompleted>,
    current: Query<&InstallRequest, With<InstallOwner>>,
    mut materialize: MessageWriter<MaterializeRequest>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, install, result) in &unpacked {
        commands
            .entity(entity)
            .remove::<(JobResult<UnpackJob>, vmux_job::JobOwner<UnpackJob>)>();
        match &result.0 {
            Ok(Ok(output)) => {
                materialize.write(
                    MaterializeRequest::new(
                        install.ticket.clone(),
                        entity,
                        Box::new(output.entry.clone()),
                        output.source.clone(),
                    )
                    .with_lifetime(output.staging.0.clone()),
                );
                commands
                    .entity(entity)
                    .insert((Materializing, output.staging.clone()));
                if let Some(wake) = &wake {
                    wake.0.wake_by_ref()
                }
            }
            Ok(Err(error)) | Err(error) => {
                commands.trigger(OperationCompleted {
                    entity,
                    result: Err(error.clone()),
                });
            }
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
                commands
                    .entity(completion.operation)
                    .insert(Install::prepared(
                        install.ticket.clone(),
                        install.profile.clone(),
                        entry.clone(),
                    ));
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
    operations: Query<
        (
            Entity,
            &ExtensionInstallRequest,
            &OperationState,
            Option<&OperationError>,
        ),
        With<ExtensionInstallOperation>,
    >,
    mut catalog: CatalogProgress,
    mut completed: MessageWriter<ExtensionInstallCompleted>,
    mut commands: Commands,
) {
    for (entity, request, state, error) in &operations {
        if matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let success = *state == OperationState::Succeeded;
        catalog.update(ExtInstallProgress {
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
        });
        if let Some(requester) = request.requester {
            completed.write(ExtensionInstallCompleted {
                requester,
                id: ChromeWebStore::extension_id(&request.source)
                    .unwrap_or_else(|| request.source.clone()),
                success,
            });
        }
        commands.entity(entity).remove::<(
            ExtensionInstallOperation,
            ExtensionInstallRequest,
            Resolved,
            DownloadProgressChannel,
            Materializing,
            Staging,
        )>();
    }
}
