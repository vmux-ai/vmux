use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::lifecycle::HookContext;
use bevy_ecs::prelude::*;
use bevy_ecs::world::DeferredWorld;
use tokio::time;
use vmux_api::control::{
    ControlHello, ControlReady, CredentialOffer, CredentialReply, CredentialWithdraw,
};
use vmux_api::protocol::{ClientMessage, ServiceMessage};
use vmux_ecs::{JobWake, Operation, OperationState};
use vmux_job::{
    JobSet, Lane, WorkerRuntime, WorkerTaskPlugin, WorkerTaskRunning, WorkerTaskSpawned,
};
use vmux_transport::SingleWorkerRuntime;
use vmux_transport::service::{
    CheckedServiceConnect, ServiceConnection, ServiceConnectionRecv, ServiceConnectionSend,
};
use vmux_transport::service_peer::CodeRequirement;

pub(super) struct ControlDeliveryJobsPlugin;

impl Plugin for ControlDeliveryJobsPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            WorkerTaskPlugin::<ConnectOutcome>::default(),
            WorkerTaskPlugin::<HelloOutcome>::default(),
            WorkerTaskPlugin::<OfferOutcome>::default(),
            WorkerTaskPlugin::<WithdrawOutcome>::default(),
        ))
        .add_systems(
            Update,
            (submit_connect, submit_hello, submit_offer, submit_withdraw).in_set(JobSet::Submit),
        );
    }
}

fn wake_request(world: DeferredWorld, _context: HookContext) {
    if let Some(wake) = world.get_resource::<JobWake>() {
        wake.0.wake_by_ref();
    }
}

pub(super) struct Connection {
    service: ServiceConnection,
    runtime: SingleWorkerRuntime,
}

#[derive(Clone, Component)]
#[component(immutable, on_insert = wake_request)]
pub(super) struct Connect {
    pub(super) socket: PathBuf,
    pub(super) requirement: CodeRequirement,
    pub(super) uid: u32,
    pub(super) timeout: Duration,
}

#[derive(Component)]
pub(super) struct ConnectOutcome(pub(super) Result<Arc<Connection>, String>);

#[derive(Clone, Component)]
#[component(immutable, on_insert = wake_request)]
pub(super) struct Hello {
    pub(super) connection: Arc<Connection>,
    pub(super) request: ControlHello,
    pub(super) timeout: Duration,
}

#[derive(Component)]
pub(super) struct HelloOutcome(pub(super) Result<ControlReady, String>);

#[derive(Clone, Component)]
#[component(immutable, on_insert = wake_request)]
pub(super) struct Offer {
    pub(super) connection: Arc<Connection>,
    pub(super) request: CredentialOffer,
    pub(super) timeout: Duration,
}

#[derive(Component)]
pub(super) struct OfferOutcome(pub(super) Result<CredentialReply, String>);

#[derive(Clone, Component)]
#[component(immutable, on_insert = wake_request)]
pub(super) struct Withdraw {
    pub(super) connection: Arc<Connection>,
    pub(super) request: CredentialWithdraw,
    pub(super) timeout: Duration,
}

#[derive(Component)]
pub(super) struct WithdrawOutcome(pub(super) Result<CredentialReply, String>);

fn submit_connect(
    pending: Populated<
        (Entity, &Connect, &OperationState),
        (With<Operation>, Without<WorkerTaskRunning<ConnectOutcome>>),
    >,
    runtime: Res<WorkerRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let job = job.clone();
        if WorkerTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            Lane::Long,
            move |_| {
                let result = (|| -> Result<Arc<Connection>, String> {
                    let runtime = SingleWorkerRuntime::default();
                    let service = runtime.block_on(async {
                        time::timeout(
                            job.timeout,
                            CheckedServiceConnect {
                                path: &job.socket,
                                requirement: &job.requirement,
                                uid: job.uid,
                            },
                        )
                        .await
                        .map_err(|_| "Control connect timed out".to_string())?
                        .map_err(|error| error.to_string())
                    })?;
                    Ok(Arc::new(Connection { service, runtime }))
                })();
                ConnectOutcome(result)
            },
        ))
        .0
        {
            commands
                .entity(entity)
                .try_remove::<Connect>()
                .try_insert(OperationState::Running);
        }
    }
}

fn submit_hello(
    pending: Populated<
        (Entity, &Hello, &OperationState),
        (With<Operation>, Without<WorkerTaskRunning<HelloOutcome>>),
    >,
    runtime: Res<WorkerRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let job = job.clone();
        if WorkerTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            Lane::Long,
            move |_| {
                let message = ClientMessage::ControlHello(Box::new(job.request));
                let response = job.connection.runtime.block_on(async {
                    time::timeout(job.timeout, async {
                        ServiceConnectionSend {
                            connection: &job.connection.service,
                            message: &message,
                        }
                        .await?;
                        ServiceConnectionRecv(&job.connection.service)
                            .await?
                            .ok_or_else(|| io::Error::other("Control service disconnected"))
                    })
                    .await
                    .map_err(|_| "Control exchange timed out".to_string())?
                    .map_err(|error| error.to_string())
                });
                let result = match response {
                    Ok(ServiceMessage::ControlReady(reply)) => Ok(reply),
                    Ok(_) => Err("unexpected Control hello response".into()),
                    Err(error) => Err(error),
                };
                HelloOutcome(result)
            },
        ))
        .0
        {
            commands
                .entity(entity)
                .try_remove::<Hello>()
                .try_insert(OperationState::Running);
        }
    }
}

fn submit_offer(
    pending: Populated<
        (Entity, &Offer, &OperationState),
        (With<Operation>, Without<WorkerTaskRunning<OfferOutcome>>),
    >,
    runtime: Res<WorkerRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let job = job.clone();
        if WorkerTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            Lane::Long,
            move |_| {
                let message = ClientMessage::CredentialOffer(Box::new(job.request));
                let response = job.connection.runtime.block_on(async {
                    time::timeout(job.timeout, async {
                        ServiceConnectionSend {
                            connection: &job.connection.service,
                            message: &message,
                        }
                        .await?;
                        ServiceConnectionRecv(&job.connection.service)
                            .await?
                            .ok_or_else(|| io::Error::other("Control service disconnected"))
                    })
                    .await
                    .map_err(|_| "Control exchange timed out".to_string())?
                    .map_err(|error| error.to_string())
                });
                let result = match response {
                    Ok(ServiceMessage::CredentialReply(reply)) => Ok(reply),
                    Ok(_) => Err("unexpected Control credential response".into()),
                    Err(error) => Err(error),
                };
                OfferOutcome(result)
            },
        ))
        .0
        {
            commands
                .entity(entity)
                .try_remove::<Offer>()
                .try_insert(OperationState::Running);
        }
    }
}

fn submit_withdraw(
    pending: Populated<
        (Entity, &Withdraw, &OperationState),
        (With<Operation>, Without<WorkerTaskRunning<WithdrawOutcome>>),
    >,
    runtime: Res<WorkerRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let job = job.clone();
        if WorkerTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            Lane::Long,
            move |_| {
                let message = ClientMessage::CredentialWithdraw(Box::new(job.request));
                let response = job.connection.runtime.block_on(async {
                    time::timeout(job.timeout, async {
                        ServiceConnectionSend {
                            connection: &job.connection.service,
                            message: &message,
                        }
                        .await?;
                        ServiceConnectionRecv(&job.connection.service)
                            .await?
                            .ok_or_else(|| io::Error::other("Control service disconnected"))
                    })
                    .await
                    .map_err(|_| "Control exchange timed out".to_string())?
                    .map_err(|error| error.to_string())
                });
                let result = match response {
                    Ok(ServiceMessage::CredentialReply(reply)) => Ok(reply),
                    Ok(_) => Err("unexpected Control withdrawal response".into()),
                    Err(error) => Err(error),
                };
                WithdrawOutcome(result)
            },
        ))
        .0
        {
            commands
                .entity(entity)
                .try_remove::<Withdraw>()
                .try_insert(OperationState::Running);
        }
    }
}
