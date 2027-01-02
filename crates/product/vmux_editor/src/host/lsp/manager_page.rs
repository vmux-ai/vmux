use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use std::collections::HashSet;
use std::time::Duration;
use vmux_contract::event::{
    InstallPhase, LspInstallNotice, LspInstallProgress, LspPackageStatus, LspPkgStatus,
};

use crate::host::editor::FileView;
use crate::lsp::catalog::{CatalogReady, Package};
use crate::lsp::manager::{LspOpened, LspStatusSent};
use crate::lsp::registry::{Registry, ResolvedPackage};
use crate::lsp::{install_runtime, store};
use vmux_contract::FileUiStateWrite;
use vmux_ecs::time::{Clock, Deadline, DeadlinePlugin, DeadlineReached};
use vmux_ecs::{OperationBundle, OperationRetained, OperationState};
use vmux_profile::ActiveProfileQuery;

pub struct LspPagePlugin;

impl Plugin for LspPagePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(DeadlinePlugin::<PackageNoticeExpiry>::default())
            .add_message::<PackageInstallRequest>()
            .add_observer(publish_notice)
            .add_observer(clear_notices)
            .add_systems(
                Update,
                (enqueue_package_installs, start_install_jobs)
                    .chain()
                    .before(poll_install_jobs),
            )
            .add_systems(
                Update,
                poll_install_jobs.before(install_runtime::InstallSet),
            )
            .add_systems(
                PostUpdate,
                (
                    deliver_progress_outputs,
                    ApplyDeferred,
                    deliver_status_outputs,
                )
                    .chain(),
            );
    }
}

#[derive(Clone, Message)]
pub(crate) struct PackageInstallRequest {
    pub target: Entity,
    pub name: String,
    pub automatic: bool,
}

#[derive(Component)]
struct PackageProgressOutput {
    target: Entity,
    progress: LspInstallProgress,
}

#[derive(Component)]
struct PackageStatusOutput {
    target: Entity,
    status: LspPackageStatus,
}

#[derive(Component)]
struct PackageNotice {
    target: Entity,
}

#[derive(EntityEvent)]
struct PublishNotice {
    #[event_target]
    target: Entity,
    progress: LspInstallProgress,
    installed: bool,
    duration: Option<Duration>,
}

struct PackageNoticeExpiry;

impl PackageNoticeExpiry {
    const DONE: Duration = Duration::from_millis(2_500);
    const FAILED: Duration = Duration::from_millis(6_000);
}

fn publish_notice(
    trigger: On<PublishNotice>,
    active: Query<(Entity, &PackageNotice)>,
    clock: Option<Res<Clock>>,
    mut commands: Commands,
) {
    let event = trigger.event();
    let target = event.target;
    for (entity, notice) in &active {
        if notice.target == target {
            commands.entity(entity).despawn();
        }
    }
    commands.trigger(FileUiStateWrite::from_event(
        target,
        &LspInstallNotice {
            progress: Some(event.progress.clone()),
            installed: event.installed,
        },
    ));
    let mut notice = commands.spawn((Name::new("LSP install notice"), PackageNotice { target }));
    if let (Some(duration), Some(clock)) = (event.duration, clock.as_deref()) {
        notice.insert(Deadline::<PackageNoticeExpiry>::from((clock, duration)));
    }
}

#[derive(Component)]
struct PendingPackageInstall {
    target: Entity,
    name: String,
    automatic: bool,
}

#[derive(Component)]
struct PackageInstallJob {
    target: Entity,
    name: String,
    store: store::PackageStore,
    work: Entity,
    reported: bool,
}

fn start_install_jobs(
    pending: Populated<(Entity, &PendingPackageInstall)>,
    _catalogs: Populated<(), With<CatalogReady>>,
    packages: Query<(Entity, &Package)>,
    install_jobs: Query<&PackageInstallJob>,
    profiles: Query<ActiveProfileQuery>,
    mut retries: MessageWriter<install_runtime::Retry>,
    mut commands: Commands,
) {
    let mut names = install_jobs
        .iter()
        .map(|job| job.name.clone())
        .collect::<HashSet<_>>();
    for (entity, request) in &pending {
        commands.entity(entity).despawn();
        if !names.insert(request.name.clone()) {
            for job in &install_jobs {
                if job.name == request.name {
                    retries.write(install_runtime::Retry { entity: job.work });
                }
            }
            continue;
        }
        let Some((package, _)) = packages
            .iter()
            .find(|(_, package)| package.name.as_ref() == request.name)
        else {
            if !request.automatic {
                commands.spawn(PackageProgressOutput {
                    target: request.target,
                    progress: LspInstallProgress {
                        name: request.name.clone(),
                        phase: InstallPhase::Failed,
                        pct: None,
                        message: "package not found in catalog".into(),
                    },
                });
            }
            continue;
        };
        let name = request.name.clone();
        let store = match profiles.single() {
            Ok(profile) => store::PackageStore::from(profile.directories.0.data.join("lsp")),
            Err(_) => store::PackageStore::from(vmux_profile::Paths::from(()).data.join("lsp")),
        };
        let work = commands
            .spawn((
                Name::new(format!("LSP install: {name}")),
                OperationBundle::named("lsp.package.install"),
                OperationRetained,
                install_runtime::PendingInstall {
                    package,
                    store: store.clone(),
                },
            ))
            .id();
        commands.spawn((
            Name::new(format!("LSP install: {name}")),
            PackageInstallJob {
                target: request.target,
                name,
                store,
                work,
                reported: false,
            },
        ));
    }
}

fn enqueue_package_installs(
    mut requests: PopulatedMessageReader<PackageInstallRequest>,
    mut commands: Commands,
) {
    for request in requests.read() {
        commands.spawn(PendingPackageInstall {
            target: request.target,
            name: request.name.clone(),
            automatic: request.automatic,
        });
    }
}

fn poll_install_jobs(
    mut jobs: Populated<(Entity, &mut PackageInstallJob)>,
    progress: Query<&install_runtime::Progress, Changed<install_runtime::Progress>>,
    completed: Query<&install_runtime::Completed>,
    released: Query<(), With<install_runtime::Released>>,
    views: Query<(), With<FileView>>,
    profiles: Query<ActiveProfileQuery>,
    mut commands: Commands,
) {
    let store = match profiles.single() {
        Ok(profile) => store::PackageStore::from(profile.directories.0.data.join("lsp")),
        Err(_) => store::PackageStore::from(vmux_profile::Paths::from(()).data.join("lsp")),
    };
    for (entity, mut job) in &mut jobs {
        let current = views.contains(job.target) && store == job.store;
        if !current {
            commands
                .entity(job.work)
                .try_insert(OperationState::Canceled);
        }
        if current && let Ok(progress) = progress.get(job.work) {
            commands.spawn(PackageProgressOutput {
                target: job.target,
                progress: progress.0.clone(),
            });
        }
        if current
            && !job.reported
            && let Ok(result) = completed.get(job.work)
        {
            match &result.0 {
                Ok(receipt) => {
                    commands.spawn(PackageStatusOutput {
                        target: job.target,
                        status: LspPackageStatus {
                            name: job.name.clone(),
                            status: LspPkgStatus::Installed,
                            version: receipt.version.clone(),
                        },
                    });
                }
                Err(error) => {
                    commands.spawn(PackageProgressOutput {
                        target: job.target,
                        progress: LspInstallProgress {
                            name: job.name.clone(),
                            phase: InstallPhase::Failed,
                            pct: None,
                            message: error.clone(),
                        },
                    });
                }
            }
            job.reported = true;
        }
        if released.contains(job.work) {
            commands.entity(job.work).despawn();
            commands.entity(entity).despawn();
        }
    }
}

fn deliver_progress_outputs(
    outputs: Populated<(Entity, &PackageProgressOutput)>,
    views: Query<(Entity, &FileView)>,
    registry: Single<&Registry>,
    mut commands: Commands,
) {
    for (output_entity, output) in &outputs {
        let mut targets = vec![output.target];
        for (entity, view) in &views {
            let uses_package = view
                .path
                .extension()
                .and_then(|extension| extension.to_str())
                .and_then(|extension| ResolvedPackage::from((*registry, extension)).0)
                == Some(output.progress.name.as_str());
            if uses_package && !targets.contains(&entity) {
                targets.push(entity);
            }
        }
        for target in targets {
            if views.contains(target) {
                let duration = match output.progress.phase {
                    InstallPhase::Done => Some(PackageNoticeExpiry::DONE),
                    InstallPhase::Failed => Some(PackageNoticeExpiry::FAILED),
                    _ => None,
                };
                commands.trigger(PublishNotice {
                    target,
                    progress: output.progress.clone(),
                    installed: false,
                    duration,
                });
            }
        }
        commands.entity(output_entity).despawn();
    }
}

fn deliver_status_outputs(
    outputs: Populated<(Entity, &PackageStatusOutput)>,
    views: Query<(Entity, &FileView)>,
    registry: Single<&Registry>,
    mut commands: Commands,
) {
    for (output_entity, output) in &outputs {
        let mut targets = vec![output.target];
        for (entity, view) in &views {
            let uses_package = view
                .path
                .extension()
                .and_then(|extension| extension.to_str())
                .and_then(|extension| ResolvedPackage::from((*registry, extension)).0)
                == Some(output.status.name.as_str());
            if uses_package && !targets.contains(&entity) {
                targets.push(entity);
            }
        }
        if output.status.status == LspPkgStatus::Installed {
            for target in targets.iter().copied() {
                let uses_package = views.get(target).is_ok_and(|(_, view)| {
                    view.path
                        .extension()
                        .and_then(|extension| extension.to_str())
                        .and_then(|extension| ResolvedPackage::from((*registry, extension)).0)
                        == Some(output.status.name.as_str())
                });
                if uses_package {
                    commands
                        .entity(target)
                        .remove::<LspOpened>()
                        .remove::<LspStatusSent>();
                }
            }
        }
        for target in targets {
            if views.contains(target) {
                commands.trigger(PublishNotice {
                    target,
                    progress: LspInstallProgress {
                        name: output.status.name.clone(),
                        phase: InstallPhase::Done,
                        pct: Some(100),
                        message: String::new(),
                    },
                    installed: true,
                    duration: Some(PackageNoticeExpiry::DONE),
                });
            }
        }
        commands.entity(output_entity).despawn();
    }
}

fn clear_notices(
    reached: On<DeadlineReached<PackageNoticeExpiry>>,
    notices: Query<&PackageNotice>,
    views: Query<(), With<FileView>>,
    mut commands: Commands,
) {
    let entity = reached.event_target();
    let Ok(notice) = notices.get(entity) else {
        return;
    };
    if views.contains(notice.target) {
        commands.trigger(FileUiStateWrite::from_event(
            notice.target,
            &LspInstallNotice::default(),
        ));
    }
    commands.entity(entity).despawn();
}
