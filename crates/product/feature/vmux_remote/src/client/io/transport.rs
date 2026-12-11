use std::path::PathBuf;

use bevy_app::{App, Plugin as BevyPlugin, PreUpdate};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::schedule::IntoScheduleConfigs;
use bevy_ecs::system::{Commands, Query, Res};
use tokio::task::JoinHandle;
use vmux_ecs::{JobWake, TokioRuntime};

use super::{ConnectionHandle, StreamHandle};
use crate::client::credentials::{Credentials, CredentialsPath};
use crate::client::{CollectSet, SubmitSet};
use crate::driver::remote::{Api, ApiError};

pub(super) struct IoTransportPlugin;

impl BevyPlugin for IoTransportPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            PreUpdate,
            (
                collect_load_credentials,
                collect_persist_credentials,
                collect_remove_credentials,
                collect_open_connection,
                collect_close_connection,
                collect_reset_connection,
            )
                .in_set(CollectSet),
        )
        .add_systems(
            PreUpdate,
            (
                submit_load_credentials,
                submit_persist_credentials,
                submit_remove_credentials,
                submit_open_connection,
                submit_close_connection,
                submit_reset_connection,
            )
                .in_set(SubmitSet),
        );
    }
}

#[derive(Component)]
pub(crate) struct LoadCredentialsJob {
    pub(crate) path: Option<PathBuf>,
}

#[derive(Component)]
pub(crate) struct LoadCredentialsReceipt(pub(crate) Result<Option<Credentials>, String>);

#[derive(Component)]
struct LoadCredentialsTask(JoinHandle<Result<Option<Credentials>, String>>);

#[derive(Component)]
pub(crate) struct PersistCredentialsJob {
    pub(crate) path: Option<PathBuf>,
    pub(crate) credentials: Credentials,
}

#[derive(Component)]
pub(crate) struct PersistCredentialsReceipt(pub(crate) Result<(), String>);

#[derive(Component)]
struct PersistCredentialsTask(JoinHandle<Result<(), String>>);

#[derive(Component)]
pub(crate) struct RemoveCredentialsJob {
    pub(crate) path: Option<PathBuf>,
}

#[derive(Component)]
pub(crate) struct RemoveCredentialsReceipt(pub(crate) Result<(), String>);

#[derive(Component)]
struct RemoveCredentialsTask(JoinHandle<Result<(), String>>);

#[derive(Component)]
pub(crate) struct OpenConnectionJob {
    pub(crate) credentials: Credentials,
}

#[derive(Component)]
pub(crate) struct OpenConnectionReceipt(pub(crate) Result<ConnectionHandle, ApiError>);

#[derive(Component)]
struct OpenConnectionTask(JoinHandle<Result<ConnectionHandle, ApiError>>);

#[derive(Component)]
pub(crate) struct CloseConnectionJob {
    pub(crate) handle: ConnectionHandle,
}

#[derive(Component)]
pub(crate) struct CloseConnectionReceipt;

#[derive(Component)]
struct CloseConnectionTask(JoinHandle<()>);

#[derive(Component)]
pub(crate) struct ResetConnectionJob {
    pub(crate) handle: ConnectionHandle,
}

#[derive(Component)]
pub(crate) struct ResetConnectionReceipt;

#[derive(Component)]
struct ResetConnectionTask(JoinHandle<()>);

fn submit_load_credentials(
    jobs: Query<(Entity, &LoadCredentialsJob)>,
    runtime: Res<TokioRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job) in &jobs {
        let path = CredentialsPath(job.path.clone());
        let task = StreamHandle::spawn_blocking_io(&runtime, wake.as_deref(), move || {
            Credentials::load(&path)
        });
        commands
            .entity(entity)
            .remove::<LoadCredentialsJob>()
            .insert(LoadCredentialsTask(task));
    }
}

fn collect_load_credentials(
    mut tasks: Query<(Entity, &mut LoadCredentialsTask)>,
    mut commands: Commands,
) {
    for (entity, mut task) in &mut tasks {
        let result = match StreamHandle::poll_task(&mut task.0) {
            std::task::Poll::Ready(Some(value)) => value,
            std::task::Poll::Ready(None) => {
                commands
                    .entity(entity)
                    .remove::<LoadCredentialsTask>()
                    .remove::<vmux_ecs::OperationRetained>()
                    .insert(vmux_ecs::OperationState::Canceled);
                continue;
            }
            std::task::Poll::Pending => continue,
        };
        commands
            .entity(entity)
            .remove::<LoadCredentialsTask>()
            .insert(LoadCredentialsReceipt(result));
    }
}

fn submit_persist_credentials(
    jobs: Query<(Entity, &PersistCredentialsJob)>,
    runtime: Res<TokioRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job) in &jobs {
        let path = CredentialsPath(job.path.clone());
        let credentials = job.credentials.clone();
        let task = StreamHandle::spawn_blocking_io(&runtime, wake.as_deref(), move || {
            Credentials::save(&path, &credentials)
        });
        commands
            .entity(entity)
            .remove::<PersistCredentialsJob>()
            .insert(PersistCredentialsTask(task));
    }
}

fn collect_persist_credentials(
    mut tasks: Query<(Entity, &mut PersistCredentialsTask)>,
    mut commands: Commands,
) {
    for (entity, mut task) in &mut tasks {
        let result = match StreamHandle::poll_task(&mut task.0) {
            std::task::Poll::Ready(Some(value)) => value,
            std::task::Poll::Ready(None) => {
                commands
                    .entity(entity)
                    .remove::<PersistCredentialsTask>()
                    .remove::<vmux_ecs::OperationRetained>()
                    .insert(vmux_ecs::OperationState::Canceled);
                continue;
            }
            std::task::Poll::Pending => continue,
        };
        commands
            .entity(entity)
            .remove::<PersistCredentialsTask>()
            .insert(PersistCredentialsReceipt(result));
    }
}

fn submit_remove_credentials(
    jobs: Query<(Entity, &RemoveCredentialsJob)>,
    runtime: Res<TokioRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job) in &jobs {
        let path = CredentialsPath(job.path.clone());
        let task = StreamHandle::spawn_blocking_io(&runtime, wake.as_deref(), move || {
            Credentials::remove(&path)
        });
        commands
            .entity(entity)
            .remove::<RemoveCredentialsJob>()
            .insert(RemoveCredentialsTask(task));
    }
}

fn collect_remove_credentials(
    mut tasks: Query<(Entity, &mut RemoveCredentialsTask)>,
    mut commands: Commands,
) {
    for (entity, mut task) in &mut tasks {
        let result = match StreamHandle::poll_task(&mut task.0) {
            std::task::Poll::Ready(Some(value)) => value,
            std::task::Poll::Ready(None) => {
                commands
                    .entity(entity)
                    .remove::<RemoveCredentialsTask>()
                    .remove::<vmux_ecs::OperationRetained>()
                    .insert(vmux_ecs::OperationState::Canceled);
                continue;
            }
            std::task::Poll::Pending => continue,
        };
        commands
            .entity(entity)
            .remove::<RemoveCredentialsTask>()
            .insert(RemoveCredentialsReceipt(result));
    }
}

fn submit_open_connection(
    jobs: Query<(Entity, &OpenConnectionJob)>,
    runtime: Res<TokioRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job) in &jobs {
        let credentials = job.credentials.clone();
        let task = StreamHandle::spawn_io(&runtime, wake.as_deref(), async move {
            let api = Api::new(credentials)?;
            Ok(ConnectionHandle::live(api))
        });
        commands
            .entity(entity)
            .remove::<OpenConnectionJob>()
            .insert(OpenConnectionTask(task));
    }
}

fn collect_open_connection(
    mut tasks: Query<(Entity, &mut OpenConnectionTask)>,
    mut commands: Commands,
) {
    for (entity, mut task) in &mut tasks {
        let result = match StreamHandle::poll_task(&mut task.0) {
            std::task::Poll::Ready(Some(value)) => value,
            std::task::Poll::Ready(None) => {
                commands
                    .entity(entity)
                    .remove::<OpenConnectionTask>()
                    .remove::<vmux_ecs::OperationRetained>()
                    .insert(vmux_ecs::OperationState::Canceled);
                continue;
            }
            std::task::Poll::Pending => continue,
        };
        commands
            .entity(entity)
            .remove::<OpenConnectionTask>()
            .insert(OpenConnectionReceipt(result));
    }
}

fn submit_close_connection(
    jobs: Query<(Entity, &CloseConnectionJob)>,
    runtime: Res<TokioRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job) in &jobs {
        let handle = job.handle.clone();
        handle.seal();
        let task = StreamHandle::spawn_io(&runtime, wake.as_deref(), async move {
            if let Some(api) = handle.api {
                api.close_and_drain().await;
            }
        });
        commands
            .entity(entity)
            .remove::<CloseConnectionJob>()
            .insert(CloseConnectionTask(task));
    }
}

fn collect_close_connection(
    mut tasks: Query<(Entity, &mut CloseConnectionTask)>,
    mut commands: Commands,
) {
    for (entity, mut task) in &mut tasks {
        match StreamHandle::poll_task(&mut task.0) {
            std::task::Poll::Ready(Some(())) => {}
            std::task::Poll::Ready(None) => {
                commands
                    .entity(entity)
                    .remove::<CloseConnectionTask>()
                    .remove::<vmux_ecs::OperationRetained>()
                    .insert(vmux_ecs::OperationState::Canceled);
                continue;
            }
            std::task::Poll::Pending => continue,
        }
        commands
            .entity(entity)
            .remove::<CloseConnectionTask>()
            .insert(CloseConnectionReceipt);
    }
}

fn submit_reset_connection(
    jobs: Query<(Entity, &ResetConnectionJob)>,
    runtime: Res<TokioRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job) in &jobs {
        let handle = job.handle.clone();
        let task = StreamHandle::spawn_io(&runtime, wake.as_deref(), async move {
            if let Some(api) = handle.api {
                api.reset_transport().await;
            }
        });
        commands
            .entity(entity)
            .remove::<ResetConnectionJob>()
            .insert(ResetConnectionTask(task));
    }
}

fn collect_reset_connection(
    mut tasks: Query<(Entity, &mut ResetConnectionTask)>,
    mut commands: Commands,
) {
    for (entity, mut task) in &mut tasks {
        match StreamHandle::poll_task(&mut task.0) {
            std::task::Poll::Ready(Some(())) => {}
            std::task::Poll::Ready(None) => {
                commands
                    .entity(entity)
                    .remove::<ResetConnectionTask>()
                    .remove::<vmux_ecs::OperationRetained>()
                    .insert(vmux_ecs::OperationState::Canceled);
                continue;
            }
            std::task::Poll::Pending => continue,
        }
        commands
            .entity(entity)
            .remove::<ResetConnectionTask>()
            .insert(ResetConnectionReceipt);
    }
}
