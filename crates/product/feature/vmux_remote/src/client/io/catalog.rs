use bevy_app::{App, Plugin as BevyPlugin, PreUpdate};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::schedule::IntoScheduleConfigs;
use bevy_ecs::system::{Commands, Query, Res};
use tokio::task::JoinHandle;
use vmux_api::session::{ClientOpId, NewChatRequest, RemoteAgent, RemoteSession, SessionId};
use vmux_ecs::{JobWake, TokioRuntime};

use super::{ConnectionHandle, StreamCancel, StreamHandle, StreamReadOutcome};
use crate::client::credentials::Credentials;
use crate::client::{CollectSet, SubmitSet};
use crate::driver::quic::StreamFrame;
use crate::driver::remote::{Api, ApiError};

pub(super) struct IoCatalogPlugin;

impl BevyPlugin for IoCatalogPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            PreUpdate,
            (
                collect_read_sessions,
                collect_read_agents,
                collect_read_upgraded,
                collect_open_stream,
                collect_read_stream_event,
                collect_create_chat,
            )
                .in_set(CollectSet),
        )
        .add_systems(
            PreUpdate,
            (
                submit_read_sessions,
                submit_read_agents,
                submit_read_upgraded,
                submit_open_stream,
                submit_read_stream_event,
                submit_create_chat,
            )
                .in_set(SubmitSet),
        );
    }
}

#[derive(Component)]
pub(crate) struct ReadSessionsJob {
    pub(crate) handle: ConnectionHandle,
}

#[derive(Component)]
pub(crate) struct ReadSessionsReceipt(pub(crate) Result<Vec<RemoteSession>, ApiError>);

#[derive(Component)]
pub(crate) struct UpgradedPairCredentials(pub(crate) Credentials);

type SessionsFetchOutput = (Result<Vec<RemoteSession>, ApiError>, Option<Credentials>);

#[derive(Component)]
struct ReadSessionsTask(JoinHandle<SessionsFetchOutput>);

#[derive(Component)]
pub(crate) struct ReadAgentsJob {
    pub(crate) handle: ConnectionHandle,
}

#[derive(Component)]
pub(crate) struct ReadAgentsReceipt(pub(crate) Result<Vec<RemoteAgent>, ApiError>);

#[derive(Component)]
struct ReadAgentsTask(JoinHandle<Result<Vec<RemoteAgent>, ApiError>>);

#[derive(Component)]
pub(crate) struct ReadUpgradedCredentialJob {
    pub(crate) handle: ConnectionHandle,
}

#[derive(Component)]
pub(crate) struct ReadUpgradedCredentialReceipt(pub(crate) Option<Credentials>);

#[derive(Component)]
struct ReadUpgradedCredentialTask(JoinHandle<Option<Credentials>>);

#[derive(Component)]
pub(crate) struct OpenStreamJob {
    pub(crate) handle: ConnectionHandle,
    pub(crate) sid: SessionId,
}

#[derive(Component)]
pub(crate) struct OpenStreamReceipt(pub(crate) Result<StreamHandle, ApiError>);

#[derive(Component)]
struct OpenStreamTask(JoinHandle<Result<StreamHandle, ApiError>>);

#[derive(Component)]
pub(crate) struct ReadStreamEventJob {
    pub(crate) stream: Option<StreamHandle>,
}

#[derive(Component)]
pub(crate) struct ReadStreamEventReceipt {
    pub(crate) outcome: StreamReadOutcome,
    pub(crate) stream: Option<StreamHandle>,
}

#[derive(Component)]
struct ReadStreamEventTask(JoinHandle<ReadStreamEventReceipt>);

#[derive(Component)]
pub(crate) struct CreateChatJob {
    pub(crate) handle: ConnectionHandle,
    pub(crate) client_op_id: ClientOpId,
    pub(crate) text: String,
    pub(crate) agent_url: Option<String>,
}

#[derive(Component)]
pub(crate) struct CreateChatReceipt(pub(crate) Result<SessionId, ApiError>);

#[derive(Component)]
struct CreateChatTask(JoinHandle<Result<SessionId, ApiError>>);

fn submit_read_sessions(
    jobs: Query<(Entity, &ReadSessionsJob)>,
    runtime: Res<TokioRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job) in &jobs {
        let handle = job.handle.clone();
        let task = StreamHandle::spawn_io(&runtime, wake.as_deref(), async move {
            let api = match handle.require_api() {
                Ok(api) => api,
                Err(error) => return (Err(error), None),
            };
            let result = api.sessions().await;
            let upgraded = if result.is_err() {
                api.paired_credentials().await
            } else {
                None
            };
            (result, upgraded)
        });
        commands
            .entity(entity)
            .remove::<ReadSessionsJob>()
            .insert(ReadSessionsTask(task));
    }
}

fn collect_read_sessions(
    mut tasks: Query<(Entity, &mut ReadSessionsTask)>,
    mut commands: Commands,
) {
    for (entity, mut task) in &mut tasks {
        let (result, upgraded) = match StreamHandle::poll_task(&mut task.0) {
            std::task::Poll::Ready(Some(value)) => value,
            std::task::Poll::Ready(None) => {
                commands
                    .entity(entity)
                    .remove::<ReadSessionsTask>()
                    .remove::<vmux_ecs::OperationRetained>()
                    .insert(vmux_ecs::OperationState::Canceled);
                continue;
            }
            std::task::Poll::Pending => continue,
        };
        let mut target = commands.entity(entity);
        target
            .remove::<ReadSessionsTask>()
            .insert(ReadSessionsReceipt(result));
        if let Some(credentials) = upgraded {
            target.insert(UpgradedPairCredentials(credentials));
        }
    }
}

fn submit_read_agents(
    jobs: Query<(Entity, &ReadAgentsJob)>,
    runtime: Res<TokioRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job) in &jobs {
        let handle = job.handle.clone();
        let task = StreamHandle::spawn_io(&runtime, wake.as_deref(), async move {
            handle.require_api()?.agents().await
        });
        commands
            .entity(entity)
            .remove::<ReadAgentsJob>()
            .insert(ReadAgentsTask(task));
    }
}

fn collect_read_agents(mut tasks: Query<(Entity, &mut ReadAgentsTask)>, mut commands: Commands) {
    for (entity, mut task) in &mut tasks {
        let result = match StreamHandle::poll_task(&mut task.0) {
            std::task::Poll::Ready(Some(value)) => value,
            std::task::Poll::Ready(None) => {
                commands
                    .entity(entity)
                    .remove::<ReadAgentsTask>()
                    .remove::<vmux_ecs::OperationRetained>()
                    .insert(vmux_ecs::OperationState::Canceled);
                continue;
            }
            std::task::Poll::Pending => continue,
        };
        commands
            .entity(entity)
            .remove::<ReadAgentsTask>()
            .insert(ReadAgentsReceipt(result));
    }
}

fn submit_read_upgraded(
    jobs: Query<(Entity, &ReadUpgradedCredentialJob)>,
    runtime: Res<TokioRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job) in &jobs {
        let handle = job.handle.clone();
        let task = StreamHandle::spawn_io(&runtime, wake.as_deref(), async move {
            let api = handle.api?;
            api.paired_credentials().await
        });
        commands
            .entity(entity)
            .remove::<ReadUpgradedCredentialJob>()
            .insert(ReadUpgradedCredentialTask(task));
    }
}

fn collect_read_upgraded(
    mut tasks: Query<(Entity, &mut ReadUpgradedCredentialTask)>,
    mut commands: Commands,
) {
    for (entity, mut task) in &mut tasks {
        let result = match StreamHandle::poll_task(&mut task.0) {
            std::task::Poll::Ready(Some(value)) => value,
            std::task::Poll::Ready(None) => {
                commands
                    .entity(entity)
                    .remove::<ReadUpgradedCredentialTask>()
                    .remove::<vmux_ecs::OperationRetained>()
                    .insert(vmux_ecs::OperationState::Canceled);
                continue;
            }
            std::task::Poll::Pending => continue,
        };
        commands
            .entity(entity)
            .remove::<ReadUpgradedCredentialTask>()
            .insert(ReadUpgradedCredentialReceipt(result));
    }
}

fn submit_open_stream(
    jobs: Query<(Entity, &OpenStreamJob)>,
    runtime: Res<TokioRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job) in &jobs {
        let handle = job.handle.clone();
        let sid = job.sid.0.clone();
        let task = StreamHandle::spawn_io(&runtime, wake.as_deref(), async move {
            let subscription = handle.require_api()?.subscribe(&sid).await?;
            Ok(StreamHandle::live(subscription))
        });
        commands
            .entity(entity)
            .remove::<OpenStreamJob>()
            .insert(OpenStreamTask(task));
    }
}

fn collect_open_stream(mut tasks: Query<(Entity, &mut OpenStreamTask)>, mut commands: Commands) {
    for (entity, mut task) in &mut tasks {
        let result = match StreamHandle::poll_task(&mut task.0) {
            std::task::Poll::Ready(Some(value)) => value,
            std::task::Poll::Ready(None) => {
                commands
                    .entity(entity)
                    .remove::<OpenStreamTask>()
                    .remove::<vmux_ecs::OperationRetained>()
                    .insert(vmux_ecs::OperationState::Canceled);
                continue;
            }
            std::task::Poll::Pending => continue,
        };
        commands
            .entity(entity)
            .remove::<OpenStreamTask>()
            .insert(OpenStreamReceipt(result));
    }
}

fn submit_read_stream_event(
    mut jobs: Query<(Entity, &mut ReadStreamEventJob, &StreamCancel)>,
    runtime: Res<TokioRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, mut job, cancel) in &mut jobs {
        let mut stream = job.stream.take();
        let cancel = cancel.clone();
        let task = StreamHandle::spawn_io(&runtime, wake.as_deref(), async move {
            let Some(mut handle) = stream.take() else {
                return ReadStreamEventReceipt {
                    outcome: StreamReadOutcome::Ended,
                    stream: None,
                };
            };
            let Some(subscription) = handle.subscription.as_mut() else {
                return ReadStreamEventReceipt {
                    outcome: StreamReadOutcome::Ended,
                    stream: None,
                };
            };
            let frame = tokio::select! {
                biased;
                _ = StreamHandle::wait_stream_cancel(&cancel) => {
                    handle.stop();
                    return ReadStreamEventReceipt {
                        outcome: StreamReadOutcome::Canceled,
                        stream: None,
                    };
                }
                frame = crate::driver::quic::QuicApi::next_subscription_frame(subscription) => frame,
            };
            match frame {
                StreamFrame::Event(shared) => match Api::event(*shared) {
                    Some(event) => ReadStreamEventReceipt {
                        outcome: StreamReadOutcome::Event(event),
                        stream: Some(handle),
                    },
                    None => ReadStreamEventReceipt {
                        outcome: StreamReadOutcome::Malformed,
                        stream: Some(handle),
                    },
                },
                StreamFrame::Malformed => ReadStreamEventReceipt {
                    outcome: StreamReadOutcome::Malformed,
                    stream: Some(handle),
                },
                StreamFrame::Ended => {
                    handle.stop();
                    ReadStreamEventReceipt {
                        outcome: StreamReadOutcome::Ended,
                        stream: None,
                    }
                }
                StreamFrame::Refused(error) => {
                    handle.stop();
                    ReadStreamEventReceipt {
                        outcome: StreamReadOutcome::Refused(error.into()),
                        stream: None,
                    }
                }
            }
        });
        commands
            .entity(entity)
            .remove::<ReadStreamEventJob>()
            .insert(ReadStreamEventTask(task));
    }
}

fn collect_read_stream_event(
    mut tasks: Query<(Entity, &mut ReadStreamEventTask)>,
    mut commands: Commands,
) {
    for (entity, mut task) in &mut tasks {
        let receipt = match StreamHandle::poll_task(&mut task.0) {
            std::task::Poll::Ready(Some(value)) => value,
            std::task::Poll::Ready(None) => {
                commands
                    .entity(entity)
                    .remove::<ReadStreamEventTask>()
                    .remove::<vmux_ecs::OperationRetained>()
                    .insert(vmux_ecs::OperationState::Canceled);
                continue;
            }
            std::task::Poll::Pending => continue,
        };
        commands
            .entity(entity)
            .remove::<ReadStreamEventTask>()
            .insert(receipt);
    }
}

fn submit_create_chat(
    jobs: Query<(Entity, &CreateChatJob)>,
    runtime: Res<TokioRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job) in &jobs {
        let handle = job.handle.clone();
        let request = NewChatRequest {
            client_op_id: job.client_op_id.clone(),
            text: job.text.clone(),
            agent_url: job.agent_url.clone(),
        };
        let task = StreamHandle::spawn_io(&runtime, wake.as_deref(), async move {
            handle.require_api()?.create_chat(&request).await
        });
        commands
            .entity(entity)
            .remove::<CreateChatJob>()
            .insert(CreateChatTask(task));
    }
}

fn collect_create_chat(mut tasks: Query<(Entity, &mut CreateChatTask)>, mut commands: Commands) {
    for (entity, mut task) in &mut tasks {
        let result = match StreamHandle::poll_task(&mut task.0) {
            std::task::Poll::Ready(Some(value)) => value,
            std::task::Poll::Ready(None) => {
                commands
                    .entity(entity)
                    .remove::<CreateChatTask>()
                    .remove::<vmux_ecs::OperationRetained>()
                    .insert(vmux_ecs::OperationState::Canceled);
                continue;
            }
            std::task::Poll::Pending => continue,
        };
        commands
            .entity(entity)
            .remove::<CreateChatTask>()
            .insert(CreateChatReceipt(result));
    }
}
