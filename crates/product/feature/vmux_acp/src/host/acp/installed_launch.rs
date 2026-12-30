use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_contract::session::provider::Read as CatalogRead;
use vmux_ecs::{Operation, OperationState, OperationTarget};
use vmux_job::{
    BlockingRuntime, BlockingTaskFailed, BlockingTaskPlugin, BlockingTaskRunning,
    BlockingTaskSpawned, CancelToken, JobSet, JobWake, Lane,
};
use vmux_os::installer::store::Receipt;
use vmux_tool::io::{WriteFile, WriteFileOutcome};

use super::AcpLaunch;
use super::environment::AcpEnvironment;
use super::installed::{Checked, InstalledAgent, InstalledLaunch, InstalledSet};
use super::package::Lease;

pub(super) struct InstalledLaunchPlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum PreparationPhase {
    Setup,
    Finalize,
}

impl Plugin for InstalledLaunchPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(BlockingTaskPlugin::<LoginEnvironmentOutcome>::default())
            .configure_sets(
                Update,
                (PreparationPhase::Setup, PreparationPhase::Finalize)
                    .chain()
                    .in_set(PreparationSet)
                    .after(InstalledSet)
                    .before(JobSet::Submit),
            )
            .add_systems(
                Update,
                (invalidate, start, written)
                    .chain()
                    .in_set(PreparationPhase::Setup),
            )
            .add_systems(
                Update,
                (environment, completed)
                    .chain()
                    .in_set(PreparationPhase::Finalize),
            )
            .add_systems(Update, submit_environment.in_set(JobSet::Submit))
            .add_systems(PostUpdate, release.after(JobSet::Cleanup));
    }
}

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(in crate::host) struct PreparationSet;

#[derive(Component)]
pub(in crate::host) struct Preparation {
    pub(in crate::host) agent: Entity,
    pub(in crate::host) shell: String,
}

#[derive(Component)]
pub(in crate::host) struct Completed(pub(in crate::host) Result<AcpLaunch, String>);

#[derive(Component)]
#[component(storage = "SparseSet")]
struct Prepared;
#[derive(Component)]
#[component(storage = "SparseSet")]
struct Writing;
#[derive(Component)]
#[component(storage = "SparseSet")]
struct Written;
#[derive(Component)]
#[component(storage = "SparseSet")]
struct Environment;

#[derive(Component, Clone)]
struct PendingLoginEnvironment {
    shell: String,
}

#[derive(Component)]
struct LoginEnvironmentOutcome(Result<Vec<(String, String)>, String>);

fn submit_environment(
    pending: Populated<
        (Entity, &PendingLoginEnvironment, &OperationState),
        (
            With<Operation>,
            Without<BlockingTaskRunning<LoginEnvironmentOutcome>>,
        ),
    >,
    runtime: Res<BlockingRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, request, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let shell = request.shell.clone();
        if BlockingTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            Lane::Process,
            move |cancel: CancelToken| {
                let outcome = if cancel.is_canceled() {
                    Err("ACP catalog environment canceled".into())
                } else {
                    Ok(
                        vmux_process::LoginShellEnvironment::get_cancellable(&shell, &cancel)
                            .to_vec(),
                    )
                };
                LoginEnvironmentOutcome(outcome)
            },
        ))
        .0
        {
            commands
                .entity(entity)
                .try_remove::<PendingLoginEnvironment>()
                .try_insert(OperationState::Running);
        }
    }
}

fn invalidate(
    requests: Populated<(
        Entity,
        &Preparation,
        &Checked,
        Option<&OperationTarget>,
        &OperationState,
    )>,
    sources: Query<&Checked, With<InstalledAgent>>,
    reads: Query<&OperationState, With<CatalogRead>>,
    mut commands: Commands,
) {
    for (entity, request, source, target, state) in &requests {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let accepted = sources.get(request.agent).ok() == Some(source)
            && target.is_some_and(|target| {
                reads.get(target.entity()).is_ok_and(|state| {
                    matches!(state, OperationState::Pending | OperationState::Running)
                })
            });
        if !accepted {
            commands.entity(entity).insert((
                OperationState::Canceled,
                Completed(Err("ACP catalog source changed".into())),
            ));
        }
    }
}

fn start(
    requests: Query<
        (Entity, &Preparation, &Checked, &OperationState),
        (Without<Prepared>, Without<Completed>),
    >,
    sources: Query<(&InstalledLaunch, &Receipt), With<InstalledAgent>>,
    leases: Query<&Lease>,
    mut commands: Commands,
) {
    let mut occupied = Vec::new();
    for lease in &leases {
        occupied.extend(lease.0.iter().cloned());
    }
    for (entity, request, source, state) in &requests {
        if *state != OperationState::Pending {
            continue;
        }
        let Ok((launch, receipt)) = sources.get(request.agent) else {
            continue;
        };
        let mut scopes = vec![source.path.join("packages").join(receipt.name.as_ref())];
        let runtime = if launch.npmrc.is_some() {
            Some("node")
        } else if launch.agent.path_prepend.is_some() {
            Some("uv")
        } else {
            None
        };
        if let Some(runtime) = runtime {
            let path = source.path.join("packages").join(runtime);
            if !scopes.contains(&path) {
                scopes.push(path);
            }
        }
        if scopes.iter().any(|path| occupied.contains(path)) {
            continue;
        }
        occupied.extend(scopes.iter().cloned());
        let mut entity = commands.entity(entity);
        entity.insert((
            Prepared,
            launch.clone(),
            Lease(scopes),
            OperationState::Running,
        ));
        if let Some(path) = &launch.npmrc {
            entity.insert((
                Writing,
                WriteFile {
                    path: path.clone(),
                    bytes: b"registry=https://registry.npmjs.org/\nignore-scripts=false\n".to_vec(),
                },
            ));
        } else {
            entity.insert(Written);
        }
    }
}

fn written(
    requests: Populated<
        (
            Entity,
            &OperationState,
            Option<&WriteFileOutcome>,
            Option<&BlockingTaskFailed<WriteFileOutcome>>,
        ),
        (
            With<Writing>,
            Or<(
                With<WriteFileOutcome>,
                With<BlockingTaskFailed<WriteFileOutcome>>,
            )>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, state, outcome, failed) in &requests {
        if *state != OperationState::Running {
            continue;
        }
        commands.entity(entity).remove::<(
            Writing,
            WriteFileOutcome,
            BlockingTaskFailed<WriteFileOutcome>,
        )>();
        match (outcome, failed) {
            (Some(WriteFileOutcome(Ok(()))), _) => {
                commands.entity(entity).insert(Written);
            }
            (Some(WriteFileOutcome(Err(error))), _) => {
                commands
                    .entity(entity)
                    .insert((OperationState::Failed, Completed(Err(error.clone()))));
            }
            (None, Some(failed)) => {
                commands.entity(entity).insert((
                    OperationState::Failed,
                    Completed(Err(failed.error.to_string())),
                ));
            }
            (None, None) => {}
        }
    }
}

fn environment(
    requests: Populated<
        (Entity, &Preparation, &OperationState),
        (With<Written>, Without<Environment>, Without<Completed>),
    >,
    mut commands: Commands,
) {
    for (entity, request, state) in &requests {
        if *state == OperationState::Running {
            commands.entity(entity).insert((
                Environment,
                PendingLoginEnvironment {
                    shell: request.shell.clone(),
                },
            ));
        }
    }
}

fn completed(
    requests: Populated<
        (
            Entity,
            &InstalledLaunch,
            &OperationState,
            Option<&LoginEnvironmentOutcome>,
            Option<&BlockingTaskFailed<LoginEnvironmentOutcome>>,
        ),
        (
            With<Prepared>,
            Without<Completed>,
            Or<(
                With<LoginEnvironmentOutcome>,
                With<BlockingTaskFailed<LoginEnvironmentOutcome>>,
            )>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, prepared, state, outcome, failed) in &requests {
        if *state != OperationState::Running {
            continue;
        }
        let launch = match (outcome, failed) {
            (Some(LoginEnvironmentOutcome(Ok(environment))), _) => Ok(AcpLaunch {
                command: prepared.agent.command.clone(),
                args: prepared.agent.args.clone(),
                env: AcpEnvironment::catalog(
                    prepared.agent.env.clone(),
                    environment,
                    prepared.agent.path_prepend.clone(),
                )
                .into(),
            }),
            (Some(LoginEnvironmentOutcome(Err(error))), _) => Err(error.clone()),
            (None, Some(failed)) => Err(failed.error.to_string()),
            (None, None) => continue,
        };
        let state = if launch.is_ok() {
            OperationState::Succeeded
        } else {
            OperationState::Failed
        };
        commands
            .entity(entity)
            .insert((state, Completed(launch)))
            .remove::<(
                LoginEnvironmentOutcome,
                BlockingTaskFailed<LoginEnvironmentOutcome>,
            )>();
    }
}

fn release(
    requests: Populated<
        (
            Entity,
            &OperationState,
            Option<&OperationTarget>,
            Has<Lease>,
            Has<BlockingTaskRunning<LoginEnvironmentOutcome>>,
        ),
        With<Preparation>,
    >,
    captures: Query<&OperationTarget, With<vmux_job::Capture>>,
    reads: Query<&OperationState, With<CatalogRead>>,
    wake: Option<Res<vmux_ecs::JobWake>>,
    mut commands: Commands,
) {
    for (entity, state, target, leased, running_env) in &requests {
        if matches!(state, OperationState::Pending | OperationState::Running)
            || running_env
            || captures.iter().any(|target| target.entity() == entity)
        {
            continue;
        }
        if target.is_some_and(|target| {
            reads.get(target.entity()).is_ok_and(|state| {
                matches!(state, OperationState::Pending | OperationState::Running)
            })
        }) {
            if !leased {
                continue;
            }
            commands.entity(entity).remove::<Lease>();
        } else {
            commands.entity(entity).despawn();
        }
        if let Some(wake) = &wake {
            wake.0.wake_by_ref();
        }
    }
}
