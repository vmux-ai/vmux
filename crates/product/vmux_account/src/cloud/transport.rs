use std::marker::PhantomData;
use std::net::IpAddr;
use std::sync::Arc;
use std::task::Waker;
use std::time::Duration;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use tokio::task::JoinHandle;
use tokio::time::{sleep, timeout};
use vmux_ecs::time::DeadlinePlugin;
use vmux_ecs::{Operation, OperationState};
use vmux_job::{
    CancelToken, JobSet, JobWake, Lane, WorkerRuntime, WorkerTaskPlugin, WorkerTaskRunning,
    WorkerTaskSpawned,
};
use vmux_transport::SingleWorkerRuntime;
use vmux_transport::framing::{FrameStream, FrameStreamRoundTrip, RoundTripError};
use vmux_transport::quic::MessageType;
use vmux_transport::quic::endpoint::{QuicAddress, QuicClientEndpoint, Trust};

use crate::Server;
use crate::wire::{Request, Response};

mod apply;
mod dispatch;

pub(crate) struct TransportPlugin;

#[derive(Component, Default)]
pub(crate) struct NativePeer;

#[derive(Component, Clone, PartialEq, Eq)]
#[component(immutable)]
pub struct LocalCertificate {
    pub(super) authority: String,
    pub(super) fingerprint: String,
}

impl TryFrom<(&Server, String)> for LocalCertificate {
    type Error = String;

    fn try_from((server, fingerprint): (&Server, String)) -> Result<Self, Self::Error> {
        let local = server.host == "localhost"
            || server
                .host
                .parse::<IpAddr>()
                .is_ok_and(|host| host.is_loopback());
        if !local
            || !(matches!(vmux_profile::BUILD_PROFILE, "dev" | "local")
                || vmux_profile::SessionEnvironment::from(()).test)
            || fingerprint.len() != 64
            || !fingerprint.bytes().all(|byte| byte.is_ascii_hexdigit())
        {
            return Err(
                "local Account trust requires an explicit development/test loopback certificate"
                    .into(),
            );
        }
        Ok(Self {
            authority: server.to_string(),
            fingerprint,
        })
    }
}

#[derive(Message)]
pub(crate) struct CloseRequest {
    pub entity: Entity,
}

impl bevy_app::Plugin for TransportPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            WorkerTaskPlugin::<OpenOutcome>::default(),
            WorkerTaskPlugin::<RoundTripOutcome>::default(),
            DeadlinePlugin::<PollDelay>::default(),
            dispatch::DispatchPlugin,
            apply::ApplyPlugin,
        ))
        .add_message::<CloseRequest>()
        .add_systems(
            Update,
            (submit_open, submit_round_trip).in_set(JobSet::Submit),
        );
    }
}

#[derive(Component)]
pub(super) struct Transport {
    pub(super) runtime: Arc<SingleWorkerRuntime>,
    endpoint: quinn::Endpoint,
    pub(super) connection: quinn::Connection,
    watch: JoinHandle<()>,
}

impl Drop for Transport {
    fn drop(&mut self) {
        self.watch.abort();
        self.connection
            .close(0u32.into(), b"account connection closed");
        self.endpoint
            .close(0u32.into(), b"account connection closed");
    }
}

#[derive(Clone, Component)]
#[component(immutable)]
pub(super) struct Open {
    pub(super) host: String,
    pub(super) port: u16,
    pub(super) wake: Option<Waker>,
    pub(super) trust: Trust,
    pub(super) local_only: bool,
}

#[derive(Component)]
pub(super) struct OpenOwner(pub(super) Option<Entity>);

#[derive(Component)]
pub(super) struct OpenOutcome(pub(super) Option<Result<Transport, String>>);

#[derive(Clone, Component)]
#[component(immutable)]
pub(super) struct RoundTrip {
    pub(super) runtime: Arc<SingleWorkerRuntime>,
    pub(super) connection: quinn::Connection,
    pub(super) request: Request,
}

#[derive(Component)]
pub(super) struct RoundTripOwner(pub(super) Option<Entity>);

#[derive(Component)]
pub(super) struct RoundTripOutcome(pub(super) Option<Result<Response, String>>);

fn submit_open(
    pending: Populated<
        (Entity, &Open, Option<&ChildOf>, &OperationState),
        (With<Operation>, Without<WorkerTaskRunning<OpenOutcome>>),
    >,
    runtime: Res<WorkerRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job, parent, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            commands.entity(entity).try_remove::<Open>();
            continue;
        }
        let job = job.clone();
        if WorkerTaskSpawned::from((&*runtime, wake.as_deref(), &mut commands, entity, Lane::Long, move |cancel: CancelToken| {
            let result = (|| -> Result<Transport, String> {
                let runtime = Arc::new(SingleWorkerRuntime::default());
                let opened = runtime.block_on(async {
                    let canceled = async {
                        while !cancel.is_canceled() {
                            sleep(Duration::from_millis(10)).await;
                        }
                    };
                    tokio::select! {
                        _ = canceled => Err("account connection canceled".to_string()),
                        result = timeout(Duration::from_secs(10), async {
                            let address = QuicAddress { host: &job.host, port: job.port }.await.map_err(|error| error.to_string())?;
                            if job.local_only && !address.ip().is_loopback() { return Err("local Account trust requires a loopback address".into()); }
                            let endpoint = QuicClientEndpoint::try_from((&job.trust, address)).map_err(|error| error.to_string())?.0;
                            let connection = endpoint.connect(address, &job.host).map_err(|error| error.to_string())?.await.map_err(|error| error.to_string())?;
                            Ok::<_, String>((endpoint, connection))
                        }) => result.map_err(|_| "account connection timed out".to_string())?,
                    }
                })?;
                let (endpoint, connection) = opened;
                let watched = connection.clone();
                let watch = runtime.spawn(async move {
                    watched.closed().await;
                    if let Some(wake) = job.wake {
                        wake.wake();
                    }
                });
                Ok(Transport {
                    runtime,
                    endpoint,
                    connection,
                    watch,
                })
            })();
            OpenOutcome(Some(result))
        })).0 {
            commands
                .entity(entity)
                .try_remove::<Open>()
                .try_insert((
                    OperationState::Running,
                    OpenOwner(parent.map(ChildOf::parent)),
                ));
        }
    }
}

fn submit_round_trip(
    pending: Populated<
        (Entity, &RoundTrip, Option<&ChildOf>, &OperationState),
        (
            With<Operation>,
            Without<WorkerTaskRunning<RoundTripOutcome>>,
        ),
    >,
    runtime: Res<WorkerRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job, parent, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            commands.entity(entity).try_remove::<RoundTrip>();
            continue;
        }
        let job = job.clone();
        if WorkerTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            Lane::Long,
            move |cancel: CancelToken| {
                let result = job.runtime.block_on(async {
                    let canceled = async {
                        while !cancel.is_canceled() {
                            sleep(Duration::from_millis(10)).await;
                        }
                    };
                    tokio::select! {
                        _ = canceled => Err("account request canceled".to_string()),
                        result = timeout(Duration::from_secs(10), async {
                            let response: Response = FrameStreamRoundTrip {
                                stream: FrameStream::SETUP,
                                connection: &job.connection,
                                request_type: MessageType::ACCOUNT_REQUEST,
                                request: &job.request,
                                response_type: MessageType::ACCOUNT_RESPONSE,
                                response: PhantomData,
                            }
                            .await
                                .map_err(|error| match error {
                                    RoundTripError::FrameTooLarge { .. } => {
                                        "account request exceeds frame limit".to_string()
                                    }
                                    RoundTripError::Receive(inner) => {
                                        format!("invalid account frame: {inner:?}")
                                    }
                                    other => other.to_string(),
                                })?;
                            Response::try_from((&job.request, response)).map_err(str::to_string)
                        }) => result.map_err(|_| "account request timed out".to_string())?,
                    }
                });
                RoundTripOutcome(Some(result))
            },
        ))
        .0
        {
            commands
                .entity(entity)
                .try_remove::<RoundTrip>()
                .try_insert((
                    OperationState::Running,
                    RoundTripOwner(parent.map(ChildOf::parent)),
                ));
        }
    }
}

pub(super) struct PollDelay;

#[derive(Component)]
pub(crate) struct Reply(pub(crate) Option<Result<Response, String>>);
