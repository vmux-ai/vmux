use std::sync::atomic::Ordering;

use bevy_app::{App, Plugin as BevyPlugin, PreUpdate};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::schedule::IntoScheduleConfigs;
use bevy_ecs::system::{Commands, Populated, Res};
use vmux_ecs::{AsyncRuntime, JobWake, OperationRetained, OperationState};
use vmux_transport::quic::CloseCode;

use super::quic::QuicSession;
use super::rpc::ApiError;
use super::{ConnectionHandle, PendingIoTask};
use crate::client::credentials::Credentials;
use crate::client::{CollectSet, SubmitSet};

pub(super) struct IoTransportPlugin;

impl BevyPlugin for IoTransportPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            PreUpdate,
            (
                collect_open_connection,
                collect_close_connection,
                collect_reset_connection,
            )
                .in_set(CollectSet),
        )
        .add_systems(
            PreUpdate,
            (
                submit_open_connection,
                submit_close_connection,
                submit_reset_connection,
            )
                .in_set(SubmitSet),
        );
    }
}

#[derive(Component)]
pub(crate) struct OpenConnectionJob {
    pub(crate) credentials: Credentials,
}

#[derive(Component)]
pub(crate) struct OpenConnectionReceipt(pub(crate) Result<ConnectionHandle, ApiError>);

type OpenConnectionTask = PendingIoTask<OpenConnectionJob, Result<ConnectionHandle, ApiError>>;

#[derive(Component)]
pub(crate) struct CloseConnectionJob {
    pub(crate) handle: ConnectionHandle,
}

#[derive(Component)]
pub(crate) struct CloseConnectionReceipt;

type CloseConnectionTask = PendingIoTask<CloseConnectionJob, ()>;

#[derive(Component)]
pub(crate) struct ResetConnectionJob {
    pub(crate) handle: ConnectionHandle,
}

#[derive(Component)]
pub(crate) struct ResetConnectionReceipt;

type ResetConnectionTask = PendingIoTask<ResetConnectionJob, ()>;

fn submit_open_connection(
    jobs: Populated<(Entity, &OpenConnectionJob)>,
    runtime: Res<AsyncRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job) in &jobs {
        let credentials = job.credentials.clone();
        let task = OpenConnectionTask::from((&*runtime, wake.as_deref(), async move {
            let session = QuicSession::try_from(credentials)?;
            Ok(ConnectionHandle::from(session))
        }));
        commands
            .entity(entity)
            .remove::<OpenConnectionJob>()
            .insert(task);
    }
}

fn collect_open_connection(
    mut tasks: Populated<(Entity, &mut OpenConnectionTask)>,
    mut commands: Commands,
) {
    for (entity, mut task) in &mut tasks {
        let result = match task.next() {
            Some(Some(value)) => value,
            Some(None) => {
                commands
                    .entity(entity)
                    .remove::<OpenConnectionTask>()
                    .remove::<OperationRetained>()
                    .insert(OperationState::Canceled);
                continue;
            }
            None => continue,
        };
        commands
            .entity(entity)
            .remove::<OpenConnectionTask>()
            .insert(OpenConnectionReceipt(result));
    }
}

fn submit_close_connection(
    jobs: Populated<(Entity, &CloseConnectionJob)>,
    runtime: Res<AsyncRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job) in &jobs {
        let handle = job.handle.clone();
        let _ = bool::from(&handle);
        let task = CloseConnectionTask::from((&*runtime, wake.as_deref(), async move {
            if let Some(session) = handle.session {
                session.sealed.store(true, Ordering::Release);
                if let Some(dialled) = session.connection.lock().await.take() {
                    dialled
                        .connection
                        .close(u32::from(CloseCode::Normal).into(), b"replaced");
                    dialled
                        .control
                        .close(u32::from(CloseCode::Normal).into(), b"replaced");
                }
            }
        }));
        commands
            .entity(entity)
            .remove::<CloseConnectionJob>()
            .insert(task);
    }
}

fn collect_close_connection(
    mut tasks: Populated<(Entity, &mut CloseConnectionTask)>,
    mut commands: Commands,
) {
    for (entity, mut task) in &mut tasks {
        match task.next() {
            Some(Some(())) => {}
            Some(None) => {
                commands
                    .entity(entity)
                    .remove::<CloseConnectionTask>()
                    .remove::<OperationRetained>()
                    .insert(OperationState::Canceled);
                continue;
            }
            None => continue,
        }
        commands
            .entity(entity)
            .remove::<CloseConnectionTask>()
            .insert(CloseConnectionReceipt);
    }
}

fn submit_reset_connection(
    jobs: Populated<(Entity, &ResetConnectionJob)>,
    runtime: Res<AsyncRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job) in &jobs {
        let handle = job.handle.clone();
        let task = ResetConnectionTask::from((&*runtime, wake.as_deref(), async move {
            if let Some(session) = handle.session
                && let Some(dialled) = session.connection.lock().await.take()
            {
                dialled
                    .connection
                    .close(u32::from(CloseCode::Normal).into(), b"suspended");
                dialled
                    .control
                    .close(u32::from(CloseCode::Normal).into(), b"suspended");
            }
        }));
        commands
            .entity(entity)
            .remove::<ResetConnectionJob>()
            .insert(task);
    }
}

fn collect_reset_connection(
    mut tasks: Populated<(Entity, &mut ResetConnectionTask)>,
    mut commands: Commands,
) {
    for (entity, mut task) in &mut tasks {
        match task.next() {
            Some(Some(())) => {}
            Some(None) => {
                commands
                    .entity(entity)
                    .remove::<ResetConnectionTask>()
                    .remove::<OperationRetained>()
                    .insert(OperationState::Canceled);
                continue;
            }
            None => continue,
        }
        commands
            .entity(entity)
            .remove::<ResetConnectionTask>()
            .insert(ResetConnectionReceipt);
    }
}
