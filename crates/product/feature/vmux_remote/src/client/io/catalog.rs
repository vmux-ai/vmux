use std::task::Poll;
use std::time::Duration;

use bevy_app::{App, Plugin as BevyPlugin, PreUpdate};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::schedule::IntoScheduleConfigs;
use bevy_ecs::system::{Commands, Populated, Res};
use rkyv::rancor;
use tokio::task::JoinHandle;
use tokio::time;
use vmux_api::protocol::{AgentNewChat, SharedMessage, SharedResponse};
use vmux_api::session::{ClientOpId, RemoteAgent, RemoteEvent, RemoteSession, SessionId};
use vmux_ecs::{JobWake, OperationRetained, OperationState, TokioRuntime};
use vmux_transport::framing::{Frame, FrameStream};
use vmux_transport::quic::MessageType;
use vmux_ui::i18n::translate;

use super::quic::{
    ConnectedFuture, NextFrameFuture, PairedCredentialsFuture, QuicError, StreamFrame, Subscription,
};
use super::rpc::{ApiError, CreatedChatParser, QuicRpc, RpcBrokerJsonFn, RpcRequestFn};
use super::{ConnectionHandle, StreamCancel, StreamHandle, StreamReadOutcome};
use crate::client::credentials::Credentials;
use crate::client::{CollectSet, SubmitSet};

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
    jobs: Populated<(Entity, &ReadSessionsJob)>,
    runtime: Res<TokioRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job) in &jobs {
        let handle = job.handle.clone();
        let task = StreamHandle::spawn_io(&runtime, wake.as_deref(), async move {
            let session = match handle.require_session() {
                Ok(session) => session,
                Err(error) => return (Err(error), None),
            };
            let rpc = QuicRpc(session.clone());
            let result = match RpcRequestFn::from(rpc)(SharedMessage::ListSessions).await {
                Ok(SharedResponse::Sessions(sessions)) => Ok(sessions),
                Ok(_) => Err(ApiError::Message(translate(
                    "mobile-error-unexpected-answer",
                ))),
                Err(error) => Err(error.into()),
            };
            let upgraded = if result.is_err() {
                PairedCredentialsFuture::from(&session).await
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
    mut tasks: Populated<(Entity, &mut ReadSessionsTask)>,
    mut commands: Commands,
) {
    for (entity, mut task) in &mut tasks {
        let (result, upgraded) = match StreamHandle::poll_task(&mut task.0) {
            Poll::Ready(Some(value)) => value,
            Poll::Ready(None) => {
                commands
                    .entity(entity)
                    .remove::<ReadSessionsTask>()
                    .remove::<OperationRetained>()
                    .insert(OperationState::Canceled);
                continue;
            }
            Poll::Pending => continue,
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
    jobs: Populated<(Entity, &ReadAgentsJob)>,
    runtime: Res<TokioRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job) in &jobs {
        let handle = job.handle.clone();
        let task = StreamHandle::spawn_io(&runtime, wake.as_deref(), async move {
            let json = RpcBrokerJsonFn::from(handle.require_rpc()?)(SharedMessage::AgentListAgents)
                .await?;
            serde_json::from_str(&json).map_err(|error| ApiError::Message(error.to_string()))
        });
        commands
            .entity(entity)
            .remove::<ReadAgentsJob>()
            .insert(ReadAgentsTask(task));
    }
}

fn collect_read_agents(
    mut tasks: Populated<(Entity, &mut ReadAgentsTask)>,
    mut commands: Commands,
) {
    for (entity, mut task) in &mut tasks {
        let result = match StreamHandle::poll_task(&mut task.0) {
            Poll::Ready(Some(value)) => value,
            Poll::Ready(None) => {
                commands
                    .entity(entity)
                    .remove::<ReadAgentsTask>()
                    .remove::<OperationRetained>()
                    .insert(OperationState::Canceled);
                continue;
            }
            Poll::Pending => continue,
        };
        commands
            .entity(entity)
            .remove::<ReadAgentsTask>()
            .insert(ReadAgentsReceipt(result));
    }
}

fn submit_read_upgraded(
    jobs: Populated<(Entity, &ReadUpgradedCredentialJob)>,
    runtime: Res<TokioRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job) in &jobs {
        let handle = job.handle.clone();
        let task = StreamHandle::spawn_io(&runtime, wake.as_deref(), async move {
            let session = handle.session?;
            PairedCredentialsFuture::from(&session).await
        });
        commands
            .entity(entity)
            .remove::<ReadUpgradedCredentialJob>()
            .insert(ReadUpgradedCredentialTask(task));
    }
}

fn collect_read_upgraded(
    mut tasks: Populated<(Entity, &mut ReadUpgradedCredentialTask)>,
    mut commands: Commands,
) {
    for (entity, mut task) in &mut tasks {
        let result = match StreamHandle::poll_task(&mut task.0) {
            Poll::Ready(Some(value)) => value,
            Poll::Ready(None) => {
                commands
                    .entity(entity)
                    .remove::<ReadUpgradedCredentialTask>()
                    .remove::<OperationRetained>()
                    .insert(OperationState::Canceled);
                continue;
            }
            Poll::Pending => continue,
        };
        commands
            .entity(entity)
            .remove::<ReadUpgradedCredentialTask>()
            .insert(ReadUpgradedCredentialReceipt(result));
    }
}

fn submit_open_stream(
    jobs: Populated<(Entity, &OpenStreamJob)>,
    runtime: Res<TokioRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job) in &jobs {
        let handle = job.handle.clone();
        let sid = job.sid.0.clone();
        let task = StreamHandle::spawn_io(&runtime, wake.as_deref(), async move {
            let session = handle.require_session()?;
            let connection = ConnectedFuture::from(&session).await?;
            let subscription = time::timeout(Duration::from_secs(15), async {
                let (mut send, recv) = connection
                    .open_bi()
                    .await
                    .map_err(|error| QuicError::Transport(error.to_string()))?;
                let request = SharedMessage::AgentAttach { sid };
                let body = rkyv::to_bytes::<rancor::Error>(&request)
                    .map_err(|error| QuicError::Transport(error.to_string()))?;
                let frame = Frame::new(MessageType::SESSION_EVENTS, body.to_vec());
                FrameStream::CONTROL
                    .open(&mut send, &frame)
                    .await
                    .map_err(|error| QuicError::Transport(error.to_string()))?;
                send.finish()
                    .map_err(|error| QuicError::Transport(error.to_string()))?;
                Ok::<_, QuicError>(Subscription {
                    connection,
                    recv,
                    opened: false,
                })
            })
            .await
            .map_err(|_| QuicError::Transport("remote subscribe timed out".to_string()))??;
            Ok(StreamHandle::live(subscription))
        });
        commands
            .entity(entity)
            .remove::<OpenStreamJob>()
            .insert(OpenStreamTask(task));
    }
}

fn collect_open_stream(
    mut tasks: Populated<(Entity, &mut OpenStreamTask)>,
    mut commands: Commands,
) {
    for (entity, mut task) in &mut tasks {
        let result = match StreamHandle::poll_task(&mut task.0) {
            Poll::Ready(Some(value)) => value,
            Poll::Ready(None) => {
                commands
                    .entity(entity)
                    .remove::<OpenStreamTask>()
                    .remove::<OperationRetained>()
                    .insert(OperationState::Canceled);
                continue;
            }
            Poll::Pending => continue,
        };
        commands
            .entity(entity)
            .remove::<OpenStreamTask>()
            .insert(OpenStreamReceipt(result));
    }
}

fn submit_read_stream_event(
    mut jobs: Populated<(Entity, &mut ReadStreamEventJob, &StreamCancel)>,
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
                frame = NextFrameFuture::from(subscription) => frame,
            };
            match frame {
                StreamFrame::Event(shared) => match RemoteEvent::from_shared(*shared) {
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
    mut tasks: Populated<(Entity, &mut ReadStreamEventTask)>,
    mut commands: Commands,
) {
    for (entity, mut task) in &mut tasks {
        let receipt = match StreamHandle::poll_task(&mut task.0) {
            Poll::Ready(Some(value)) => value,
            Poll::Ready(None) => {
                commands
                    .entity(entity)
                    .remove::<ReadStreamEventTask>()
                    .remove::<OperationRetained>()
                    .insert(OperationState::Canceled);
                continue;
            }
            Poll::Pending => continue,
        };
        commands
            .entity(entity)
            .remove::<ReadStreamEventTask>()
            .insert(receipt);
    }
}

fn submit_create_chat(
    jobs: Populated<(Entity, &CreateChatJob)>,
    runtime: Res<TokioRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job) in &jobs {
        let handle = job.handle.clone();
        let client_op_id = job.client_op_id.clone();
        let message = SharedMessage::AgentNewChat {
            request: AgentNewChat {
                client_op_id: client_op_id.clone(),
                prompt: job.text.clone(),
                agent_url: job.agent_url.clone(),
            },
        };
        let task = StreamHandle::spawn_io(&runtime, wake.as_deref(), async move {
            let rpc = handle.require_rpc()?;
            let session = rpc.0.clone();
            let outcome = RpcRequestFn::from(rpc)(message).await;
            CreatedChatParser::from(QuicRpc(session))(&client_op_id, outcome)
        });
        commands
            .entity(entity)
            .remove::<CreateChatJob>()
            .insert(CreateChatTask(task));
    }
}

fn collect_create_chat(
    mut tasks: Populated<(Entity, &mut CreateChatTask)>,
    mut commands: Commands,
) {
    for (entity, mut task) in &mut tasks {
        let result = match StreamHandle::poll_task(&mut task.0) {
            Poll::Ready(Some(value)) => value,
            Poll::Ready(None) => {
                commands
                    .entity(entity)
                    .remove::<CreateChatTask>()
                    .remove::<OperationRetained>()
                    .insert(OperationState::Canceled);
                continue;
            }
            Poll::Pending => continue,
        };
        commands
            .entity(entity)
            .remove::<CreateChatTask>()
            .insert(CreateChatReceipt(result));
    }
}
