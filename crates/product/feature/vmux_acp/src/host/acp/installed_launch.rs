use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_artifact::store::Receipt;
use vmux_ecs::{OperationState, OperationTarget};
use vmux_job::{Job, JobPlugin, JobRequest, JobResult};
use vmux_session::provider::Read as CatalogRead;
use vmux_tool::io::WriteFile;

use super::AcpLaunch;
use super::environment::AcpEnvironment;
use super::installed::{Checked, InstalledAgent, InstalledLaunch, InstalledSet};
use super::package::Lease;

pub(super) struct InstalledLaunchPlugin;

impl Plugin for InstalledLaunchPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(JobPlugin::<LoginEnvironment>::default())
            .add_systems(
                Update,
                (invalidate, start, written, environment, completed)
                    .chain()
                    .in_set(PreparationSet)
                    .after(InstalledSet)
                    .before(vmux_job::JobSet::Submit),
            )
            .add_systems(PostUpdate, release.after(vmux_job::JobSet::Cleanup));
    }
}

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(in crate::host) struct PreparationSet;

#[derive(Component)]
pub(in crate::host) struct Request {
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

#[derive(Clone)]
struct LoginEnvironment {
    shell: String,
}

impl Job for LoginEnvironment {
    type Output = Result<Vec<(String, String)>, String>;

    fn lane(&self) -> vmux_job::blocking::Lane {
        vmux_job::blocking::Lane::Process
    }

    fn run_with_cancel(self, cancel: &vmux_job::CancelToken) -> Self::Output {
        if cancel.is_canceled() {
            return Err("ACP catalog environment canceled".into());
        }
        Ok(vmux_process::LoginShellEnvironment::get_cancellable(&self.shell, cancel).to_vec())
    }
}

fn invalidate(
    requests: Query<(
        Entity,
        &Request,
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
        (Entity, &Request, &Checked, &OperationState),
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
        let mut scopes = vec![source.path.join("packages").join(receipt.name.as_str())];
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
                JobRequest(WriteFile {
                    path: path.clone(),
                    bytes: b"registry=https://registry.npmjs.org/\nignore-scripts=false\n".to_vec(),
                }),
            ));
        } else {
            entity.insert(Written);
        }
    }
}

fn written(
    requests: Query<(Entity, &OperationState, &JobResult<WriteFile>), With<Writing>>,
    mut commands: Commands,
) {
    for (entity, state, result) in &requests {
        if *state != OperationState::Running {
            continue;
        }
        commands
            .entity(entity)
            .remove::<(Writing, JobResult<WriteFile>)>();
        match &result.0 {
            Ok(Ok(())) => {
                commands.entity(entity).insert(Written);
            }
            Ok(Err(error)) | Err(error) => {
                commands
                    .entity(entity)
                    .insert((OperationState::Failed, Completed(Err(error.clone()))));
            }
        }
    }
}

fn environment(
    requests: Query<
        (Entity, &Request, &OperationState),
        (With<Written>, Without<Environment>, Without<Completed>),
    >,
    mut commands: Commands,
) {
    for (entity, request, state) in &requests {
        if *state == OperationState::Running {
            commands.entity(entity).insert((
                Environment,
                JobRequest(LoginEnvironment {
                    shell: request.shell.clone(),
                }),
            ));
        }
    }
}

fn completed(
    requests: Query<
        (
            Entity,
            &InstalledLaunch,
            &OperationState,
            &JobResult<LoginEnvironment>,
        ),
        (With<Prepared>, Without<Completed>),
    >,
    mut commands: Commands,
) {
    for (entity, prepared, state, result) in &requests {
        if *state != OperationState::Running {
            continue;
        }
        let launch = match &result.0 {
            Ok(Ok(environment)) => Ok(AcpLaunch {
                command: prepared.agent.command.clone(),
                args: prepared.agent.args.clone(),
                env: AcpEnvironment::catalog(
                    prepared.agent.env.clone(),
                    environment,
                    prepared.agent.path_prepend.clone(),
                )
                .into(),
            }),
            Ok(Err(error)) | Err(error) => Err(error.clone()),
        };
        let state = if launch.is_ok() {
            OperationState::Succeeded
        } else {
            OperationState::Failed
        };
        commands
            .entity(entity)
            .insert((state, Completed(launch)))
            .remove::<JobResult<LoginEnvironment>>();
    }
}

fn release(
    requests: Query<
        (
            Entity,
            &OperationState,
            Option<&OperationTarget>,
            Has<Lease>,
        ),
        With<Request>,
    >,
    captures: Query<&OperationTarget, With<vmux_job::JobCapture>>,
    reads: Query<&OperationState, With<CatalogRead>>,
    wake: Option<Res<vmux_ecs::JobWake>>,
    mut commands: Commands,
) {
    for (entity, state, target, leased) in &requests {
        if matches!(state, OperationState::Pending | OperationState::Running)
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
