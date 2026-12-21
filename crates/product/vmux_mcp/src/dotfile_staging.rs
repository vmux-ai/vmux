use std::path::PathBuf;
use std::time::Duration;

use bevy::prelude::*;
use vmux_ecs::{Operation, OperationRetained, OperationState, OperationTarget};

use crate::dotfiles::ImportDotfiles;
use vmux_artifact::temporary::{CloseTemporary, CreateTemporary, TemporaryDirectory};
use vmux_job::{Job, JobPlugin};
use vmux_tool::io::PathReceipt;
use vmux_tool::storage::{ReadRequest, ReadResult, StoreLease};
use vmux_tool::{
    ToolOperationFailed, ToolOperationFinished, ToolStore, ToolStoreOperation, ToolStoreTarget,
    ToolsManifest,
};

mod inspect;
mod publish;
mod recovery;
#[cfg(test)]
mod tests;
mod transfer;

#[derive(Clone)]
pub(super) struct CreateDotfileTemp(pub(super) CreateTemporary);

impl Job for CreateDotfileTemp {
    type Output = Result<(), String>;

    fn run(self) -> Self::Output {
        self.0.run()
    }
}

#[derive(Clone)]
pub(super) struct CloseDotfileTemp(pub(super) CloseTemporary);

impl Job for CloseDotfileTemp {
    type Output = Result<(), String>;

    fn run(self) -> Self::Output {
        self.0.run()
    }
}

pub(crate) struct DotfileImportPlugin;

impl Plugin for DotfileImportPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            JobPlugin::<CreateDotfileTemp>::default(),
            JobPlugin::<CloseDotfileTemp>::default(),
            inspect::InspectPlugin,
            transfer::TransferPlugin,
            publish::PublishPlugin,
            recovery::RecoveryPlugin,
        ))
        .configure_sets(
            Update,
            (
                Stage::Admit,
                Stage::Inspect,
                Stage::Transfer,
                Stage::Publish,
                Stage::Recovery,
            )
                .chain()
                .in_set(vmux_tool::ToolTaskSet::Start),
        )
        .add_systems(
            Update,
            (
                (accept, cancel, cancel_children).chain(),
                (begin, loaded).chain(),
            )
                .chain()
                .in_set(Stage::Admit),
        );
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Stage {
    Admit,
    Inspect,
    Transfer,
    Publish,
    Recovery,
}

#[derive(Component)]
struct Work {
    requester: Entity,
    source: Option<Entity>,
    path: PathBuf,
    retained: bool,
}

#[derive(bevy::ecs::system::SystemParam)]
pub(crate) struct ImportDrain<'w, 's> {
    work: Query<'w, 's, &'static Work>,
}

impl ImportDrain<'_, '_> {
    pub(crate) fn is_drained(&self, requester: Entity) -> bool {
        !self.work.iter().any(|work| work.requester == requester)
    }
}

#[derive(Component)]
struct Accepted;
#[derive(Component)]
struct Loading;
#[derive(Component)]
struct Before(ToolsManifest);
#[derive(Component)]
struct Failure(String);
#[derive(Component)]
struct Observing;
#[derive(Component)]
struct InputRoot;
#[derive(Component)]
struct OutputRoot;
#[derive(Component)]
struct Source(PathBuf);
#[derive(Component)]
struct Destination(PathBuf);
#[derive(Component)]
struct Enumerating;
#[derive(Component)]
struct Enumerated;
#[derive(Component)]
struct Package;
#[derive(Component)]
struct TargetChecked;
#[derive(Component)]
struct Directory(usize);
#[derive(Component)]
struct Relative(PathBuf);
#[derive(Component)]
struct Walked;
#[derive(Component)]
struct File;
#[derive(Component, Default)]
struct EntryCount(usize);
#[derive(Component)]
struct Preflight;
#[derive(Component)]
struct CreatingStaging;
#[derive(Component)]
struct Staging(TemporaryDirectory);
#[derive(Component)]
struct Copying;
#[derive(Component)]
struct CreatingDirectory;
#[derive(Component)]
struct Copied;
#[derive(Component)]
struct CopiesComplete;
#[derive(Component)]
struct ObservingStaged;
#[derive(Component)]
struct StagedPath(PathBuf);
#[derive(Component, Default)]
struct Receipt(PathReceipt);
#[derive(Component)]
struct Activating;
#[derive(Component)]
struct Activated;
#[derive(Component)]
struct Saving;
#[derive(Component)]
struct ConfigurationPublished;
#[derive(Component)]
struct Committed;
#[derive(Component)]
struct RefusedDelivery;
#[derive(Component)]
struct Rollback;
#[derive(Component)]
struct RestoringConfiguration;
#[derive(Component)]
struct ConfigurationRestored;
#[derive(Component)]
struct ConfigurationFailure(String);
#[derive(Component)]
struct Returning;
#[derive(Component)]
struct Returned;
#[derive(Component)]
struct Closing;
#[derive(Component)]
struct Done;
#[derive(Component)]
struct CleanupFailed(String);
#[derive(Component)]
struct RetryDelay(Duration);
#[derive(Component)]
struct RetryAlarm(bevy::tasks::Task<()>);

fn accept(
    requests: Query<
        (
            Entity,
            &ImportDotfiles,
            Option<&ToolStoreTarget>,
            Option<&ToolStore>,
            Option<&OperationState>,
            Has<OperationRetained>,
        ),
        (Without<Accepted>, Without<ToolOperationFinished>),
    >,
    stores: Query<&ToolStore>,
    mut commands: Commands,
) {
    for (entity, request, target, direct, state, retained) in &requests {
        if state.is_some_and(|state| {
            !matches!(state, OperationState::Pending | OperationState::Running)
        }) {
            continue;
        }
        let store = match target {
            Some(target) => stores.get(vmux_ecs::EntityTargetOps(*target).entity()).ok(),
            None => direct,
        };
        let Some(store) = store else {
            commands.entity(entity).insert((
                ToolOperationFailed("tool store is unavailable".into()),
                ToolOperationFinished,
            ));
            continue;
        };
        commands.spawn((
            Name::new("Import dotfile packages"),
            Operation::bundle("tool.dotfile.import").unwrap(),
            OperationRetained,
            OperationTarget::new(entity),
            Work {
                requester: entity,
                source: target.map(|target| vmux_ecs::EntityTargetOps(*target).entity()),
                path: request.path.clone(),
                retained,
            },
            store.clone(),
            EntryCount::default(),
        ));
        commands
            .entity(entity)
            .insert((Accepted, ToolStoreOperation, OperationRetained));
    }
}

fn cancel(
    work: Query<
        (Entity, &Work, &ToolStore, Has<Saving>, Has<Committed>),
        (Without<Failure>, Without<Rollback>),
    >,
    requests: Query<(
        Option<&ImportDotfiles>,
        Option<&ToolStoreTarget>,
        Option<&ToolStore>,
        Option<&OperationState>,
    )>,
    stores: Query<&ToolStore>,
    mut commands: Commands,
) {
    for (entity, work, store, saving, committed) in &work {
        let valid = requests
            .get(work.requester)
            .is_ok_and(|(request, target, direct, state)| {
                request.is_some_and(|request| request.path == work.path)
                    && state.is_none_or(|state| {
                        matches!(state, OperationState::Pending | OperationState::Running)
                    })
                    && match work.source {
                        Some(source) => {
                            target.is_some_and(|target| {
                                vmux_ecs::EntityTargetOps(*target).entity() == source
                            }) && stores.get(source).ok() == Some(store)
                        }
                        None => target.is_none() && direct == Some(store),
                    }
            });
        if valid {
            continue;
        }
        if committed {
            commands.entity(entity).insert(RefusedDelivery);
            continue;
        }
        let mut entity = commands.entity(entity);
        entity.insert(Failure("dotfile import source changed".into()));
        if !saving {
            entity.insert(OperationState::Canceled);
        }
    }
}

fn cancel_children(
    work: Query<(Entity, Has<Failure>, Has<Rollback>)>,
    mut children: Query<(&ChildOf, &mut OperationState), Without<Work>>,
) {
    for (entity, failed, rollback) in &work {
        if !failed || rollback {
            continue;
        }
        for (parent, mut state) in &mut children {
            if parent.parent() == entity {
                *state = OperationState::Canceled;
            }
        }
    }
}

fn begin(
    work: Query<
        (Entity, &Work, &ToolStore, &OperationState),
        (Without<Before>, Without<Loading>, Without<Failure>),
    >,
    wake: Option<Res<vmux_ecs::JobWake>>,
    mut commands: Commands,
) {
    for (entity, work, store, state) in &work {
        if *state != OperationState::Pending {
            continue;
        }
        if let Some(wake) = &wake {
            vmux_tool::ToolStoreOps(store).bind_waker(wake.0.clone());
        }
        let Some(lease) = vmux_tool::ToolStoreOps(store).lease() else {
            continue;
        };
        commands.entity(entity).insert((
            Loading,
            StoreLease { _lease: lease },
            ReadRequest { retain_lease: true },
            OperationState::Running,
        ));
        if let Ok(mut requester) = commands.get_entity(work.requester) {
            requester.insert(OperationState::Running);
        }
    }
}

fn loaded(work: Query<(Entity, &ReadResult), With<Loading>>, mut commands: Commands) {
    for (entity, result) in &work {
        commands.entity(entity).remove::<(Loading, ReadResult)>();
        match &result.0 {
            Ok(manifest) => {
                commands.entity(entity).insert(Before(manifest.clone()));
            }
            Err(error) => {
                commands.entity(entity).insert(Failure(error.clone()));
            }
        }
    }
}
