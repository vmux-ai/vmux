use crate::host::event::{
    AcpAgentInfo, AcpSessionConfigSelectionResult, AcpSessionConfigSnapshot, AcpSessionCreated,
    AcpSessionPlanUpdated, AcpSessionTitleUpdated, AcpTerminalCreated, AcpWorkspaceChanged,
    AgentApprovalResolved, AgentDelta, AgentMessagesSnapshot, AgentRequestInput,
    AgentRunStatusChanged, AgentToolCallRequest, CommandOrigin,
};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::protocol::{AgentRunStatus, ClientMessage, JsonValue};
use vmux_api::session::{AssistantBlock, Message};
use vmux_contract::agent::AgentCommandResponse;
use vmux_contract::session::{
    PromptQueue, RunState, Session, SessionId, SnapshotReceived, Transcripts,
};
use vmux_transport::{ServiceConnected, ServiceMessagePlugin, ServiceMessageSet, ServiceRequest};

#[vmux_api::service_message(AgentRequest)]
struct InboundAgentRequest {
    request_id: vmux_api::protocol::AgentRequestId,
    anchor: Option<vmux_api::ProcessId>,
    request: vmux_api::protocol::AgentRequest,
}

#[vmux_api::service_message(SharedEvent::AgentAwaitingApproval)]
struct InboundAgentAwaitingApproval {
    sid: String,
    call_id: String,
    name: String,
    args: JsonValue,
}

pub(super) struct IngressPlugin;

impl Plugin for IngressPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<ServiceRequest>()
            .add_message::<AgentCommandResponse>()
            .add_message::<AgentRequestInput>()
            .add_message::<SnapshotReceived>()
            .configure_sets(
                Update,
                (Phase::Route, Phase::Project)
                    .chain()
                    .in_set(ServiceMessageSet),
            )
            .add_systems(Update, subscribe_commands)
            .add_systems(
                Update,
                (
                    route_requests,
                    project_approvals,
                    bevy_ecs::schedule::ApplyDeferred,
                )
                    .chain()
                    .in_set(Phase::Route),
            )
            .add_systems(
                Update,
                (project_statuses, project_transcripts)
                    .chain()
                    .in_set(Phase::Project),
            )
            .add_systems(Last, forward_command_responses)
            .add_plugins((
                ServiceMessagePlugin::<InboundAgentRequest>::default(),
                ServiceMessagePlugin::<AgentToolCallRequest>::default(),
                ServiceMessagePlugin::<AgentDelta>::default(),
                ServiceMessagePlugin::<AgentRunStatusChanged>::default(),
                ServiceMessagePlugin::<InboundAgentAwaitingApproval>::default(),
                ServiceMessagePlugin::<AgentApprovalResolved>::default(),
                ServiceMessagePlugin::<AgentMessagesSnapshot>::default(),
                ServiceMessagePlugin::<AcpAgentInfo>::default(),
                ServiceMessagePlugin::<AcpWorkspaceChanged>::default(),
                ServiceMessagePlugin::<AcpSessionConfigSnapshot>::default(),
                ServiceMessagePlugin::<AcpSessionConfigSelectionResult>::default(),
                ServiceMessagePlugin::<AcpSessionCreated>::default(),
                ServiceMessagePlugin::<AcpSessionTitleUpdated>::default(),
                ServiceMessagePlugin::<AcpSessionPlanUpdated>::default(),
                ServiceMessagePlugin::<AcpTerminalCreated>::default(),
            ));
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Phase {
    Route,
    Project,
}

fn project_transcripts(
    mut snapshot_in: MessageReader<AgentMessagesSnapshot>,
    mut delta_in: MessageReader<AgentDelta>,
    mut snapshots: MessageWriter<SnapshotReceived>,
    sessions: Query<(Entity, &SessionId), With<Session>>,
    transcripts: Transcripts,
    mut commands: Commands,
) {
    let mut pending = std::collections::HashMap::<Entity, (SessionId, Vec<Message>)>::new();
    let mut snapshotted = std::collections::HashSet::<Entity>::new();
    for inbound in snapshot_in.read() {
        let Some((session, session_id)) = sessions
            .iter()
            .find(|(_, session_id)| session_id.0 == inbound.sid)
        else {
            continue;
        };
        commands.entity(session).remove::<vmux_ecs::Loading>();
        let has_existing = pending
            .get(&session)
            .is_some_and(|(_, messages)| !messages.is_empty())
            || !transcripts.get(session).messages.is_empty();
        if inbound.messages.is_empty() && has_existing {
            continue;
        }
        snapshotted.insert(session);
        pending.insert(session, (session_id.clone(), inbound.messages.clone()));
    }
    let mut deltas = std::collections::HashMap::<Entity, (SessionId, String)>::new();
    for inbound in delta_in.read() {
        let Some((session, session_id)) = sessions
            .iter()
            .find(|(_, session_id)| session_id.0 == inbound.sid)
        else {
            continue;
        };
        deltas
            .entry(session)
            .or_insert_with(|| (session_id.clone(), String::new()))
            .1
            .push_str(&inbound.text);
    }
    for (session, (session_id, delta_text)) in deltas {
        if delta_text.is_empty() {
            continue;
        }
        let (_, messages) = pending
            .entry(session)
            .or_insert_with(|| (session_id, transcripts.get(session).messages));
        if snapshotted.contains(&session)
            && let Some(Message::Assistant { blocks }) = messages.last()
            && let Some(AssistantBlock::Text(text)) = blocks.last()
            && text.ends_with(&delta_text)
        {
            continue;
        }
        match messages.last_mut() {
            Some(Message::Assistant { blocks }) => match blocks.last_mut() {
                Some(AssistantBlock::Text(text)) => text.push_str(&delta_text),
                _ => blocks.push(AssistantBlock::Text(delta_text)),
            },
            _ => messages.push(Message::Assistant {
                blocks: vec![AssistantBlock::Text(delta_text)],
            }),
        }
    }
    for (_, (session, messages)) in pending {
        snapshots.write(SnapshotReceived { session, messages });
    }
}

fn subscribe_commands(
    _connected: Populated<(), Added<ServiceConnected>>,
    mut requests: MessageWriter<ServiceRequest>,
) {
    requests.write(ServiceRequest(ClientMessage::SubscribeAgentCommands));
}

fn forward_command_responses(
    mut responses: PopulatedMessageReader<AgentCommandResponse>,
    mut requests: MessageWriter<ServiceRequest>,
) {
    for response in responses.read() {
        requests.write(ServiceRequest(ClientMessage::AgentCommandResponse {
            request_id: response.request_id,
            result: response.result.clone(),
        }));
    }
}

fn route_requests(
    mut inbound: PopulatedMessageReader<InboundAgentRequest>,
    mut requests: MessageWriter<AgentRequestInput>,
) {
    for inbound in inbound.read() {
        requests.write(AgentRequestInput {
            request_id: inbound.request_id,
            origin: CommandOrigin::Agent {
                sid: None,
                anchor: inbound.anchor,
            },
            request: inbound.request.clone(),
        });
    }
}

fn project_approvals(
    mut resolved_in: MessageReader<AgentApprovalResolved>,
    mut requested_in: MessageReader<InboundAgentAwaitingApproval>,
    mut sessions: Query<
        (
            Entity,
            &SessionId,
            &mut RunState,
            Option<&vmux_contract::session::RunApproval>,
        ),
        With<Session>,
    >,
    mut commands: Commands,
) {
    let mut resolved = std::collections::HashSet::<(String, String)>::new();
    for inbound in resolved_in.read() {
        resolved.insert((inbound.sid.clone(), inbound.call_id.clone()));
        for (session, session_id, mut state, approval) in &mut sessions {
            if session_id.0 == inbound.sid
                && matches!(*state, RunState::AwaitingApproval)
                && approval.is_some_and(|approval| approval.call_id == inbound.call_id)
            {
                *state = RunState::Streaming;
                commands
                    .entity(session)
                    .remove::<vmux_contract::session::RunApproval>();
            }
        }
    }
    for inbound in requested_in.read() {
        if resolved.contains(&(inbound.sid.clone(), inbound.call_id.clone())) {
            continue;
        }
        let args = serde_json::Value::try_from(&inbound.args)
            .unwrap_or_else(|_| serde_json::Value::Object(serde_json::Map::new()));
        for (session, session_id, mut state, _) in &mut sessions {
            if session_id.0 != inbound.sid {
                continue;
            }
            *state = RunState::AwaitingApproval;
            commands
                .entity(session)
                .insert(vmux_contract::session::RunApproval {
                    call_id: inbound.call_id.clone(),
                    name: inbound.name.clone(),
                    args: args.clone(),
                });
        }
    }
}

fn project_statuses(
    mut inbound: PopulatedMessageReader<AgentRunStatusChanged>,
    mut sessions: Query<
        (Entity, &SessionId, &mut RunState, &mut PromptQueue),
        (With<Session>, Without<super::page_opener::RetryRequested>),
    >,
    mut commands: Commands,
) {
    for inbound in inbound.read() {
        for (session, session_id, mut state, mut queue) in &mut sessions {
            if session_id.0 != inbound.sid {
                continue;
            }
            if !matches!(
                inbound.status,
                AgentRunStatus::AuthenticationRequired { .. }
            ) {
                commands.entity(session).insert((
                    vmux_contract::session::Authentication::default(),
                    vmux_contract::session::Preparation::default(),
                ));
            }
            match &inbound.status {
                AgentRunStatus::Starting => {
                    *state = RunState::Idle;
                    commands
                        .entity(session)
                        .insert(vmux_contract::session::Preparation {
                            phase: vmux_contract::session::PreparationPhase::Preparing,
                            ..Default::default()
                        })
                        .remove::<(
                            vmux_contract::session::RunApproval,
                            vmux_contract::session::RunError,
                        )>();
                }
                AgentRunStatus::Idle => {
                    *state = RunState::Idle;
                    commands.entity(session).remove::<(
                        vmux_contract::session::RunApproval,
                        vmux_contract::session::RunError,
                        vmux_contract::session::SetupPending,
                    )>();
                }
                AgentRunStatus::Streaming => {
                    if !matches!(*state, RunState::AwaitingApproval) {
                        *state = RunState::Streaming;
                    }
                    commands.entity(session).remove::<(
                        vmux_contract::session::RunError,
                        vmux_contract::session::SetupPending,
                    )>();
                }
                AgentRunStatus::AuthenticationRequired { methods, pending } => {
                    *state = RunState::Idle;
                    commands
                        .entity(session)
                        .insert((
                            vmux_contract::session::Preparation::default(),
                            vmux_contract::session::Authentication {
                                active: true,
                                methods: methods.clone(),
                                pending: *pending,
                            },
                        ))
                        .remove::<(
                            vmux_ecs::Loading,
                            vmux_contract::session::RunApproval,
                            vmux_contract::session::RunError,
                        )>();
                }
                AgentRunStatus::Interrupted => {
                    *state = RunState::Idle;
                    commands.entity(session).remove::<(
                        vmux_contract::session::RunApproval,
                        vmux_contract::session::RunError,
                    )>();
                    if !queue.flush_pending {
                        queue.paused = true;
                    }
                }
                AgentRunStatus::Errored(message) => {
                    commands
                        .entity(session)
                        .remove::<(vmux_ecs::Loading, vmux_contract::session::RunApproval)>();
                    if queue.flush_pending {
                        *state = RunState::Idle;
                        commands
                            .entity(session)
                            .remove::<vmux_contract::session::RunError>();
                    } else {
                        *state = RunState::Errored;
                        commands
                            .entity(session)
                            .insert(vmux_contract::session::RunError(message.clone()));
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_ecs::system::RunSystemOnce;
    use vmux_api::protocol::{
        AgentListAgents, AgentPayload, AgentRequest, AgentRequestId, ServiceMessage,
    };
    use vmux_transport::ServiceInbound;

    #[test]
    fn promptless_setup_retains_recovery_until_the_agent_is_ready() {
        let mut app = App::new();
        app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin));
        app.add_plugins(IngressPlugin);
        let session = app
            .world_mut()
            .spawn((
                Session,
                SessionId("setup".into()),
                RunState::Idle,
                PromptQueue::default(),
                vmux_contract::session::SetupPending,
            ))
            .id();
        for (status, preparing, authenticating) in [
            (AgentRunStatus::Starting, true, false),
            (
                AgentRunStatus::AuthenticationRequired {
                    methods: Vec::new(),
                    pending: false,
                },
                false,
                true,
            ),
            (AgentRunStatus::Errored("setup failed".into()), false, false),
        ] {
            app.world_mut().write_message(AgentRunStatusChanged {
                sid: "setup".into(),
                status,
            });
            app.update();
            assert_eq!(
                app.world()
                    .get::<vmux_contract::session::Preparation>(session)
                    .unwrap()
                    .phase
                    != vmux_contract::session::PreparationPhase::Inactive,
                preparing
            );
            assert_eq!(
                app.world()
                    .get::<vmux_contract::session::Authentication>(session)
                    .unwrap()
                    .active,
                authenticating
            );
            assert!(
                app.world()
                    .get::<vmux_contract::session::SetupPending>(session)
                    .is_some()
            );
        }
        assert_eq!(
            app.world().get::<RunState>(session),
            Some(&RunState::Errored)
        );
        assert_eq!(
            app.world()
                .get::<vmux_contract::session::RunError>(session)
                .map(|error| error.0.as_str()),
            Some("setup failed")
        );
        app.world_mut().write_message(AgentRunStatusChanged {
            sid: "setup".into(),
            status: AgentRunStatus::Idle,
        });
        app.update();
        assert!(matches!(
            app.world().get::<RunState>(session),
            Some(RunState::Idle)
        ));
        assert!(
            app.world()
                .get::<vmux_contract::session::SetupPending>(session)
                .is_none()
        );
        assert!(
            app.world_mut()
                .run_system_once(
                    move |queues: vmux_contract::session::QueuedPrompts| queues.empty(session)
                )
                .unwrap()
        );
    }

    #[test]
    fn cancelled_setup_rejects_late_status_until_explicit_reattachment() {
        let mut app = App::new();
        app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin));
        app.add_plugins(IngressPlugin);
        let session = app
            .world_mut()
            .spawn((
                Session,
                SessionId("cancelled".into()),
                RunState::Errored,
                vmux_contract::session::RunError("ACP setup cancelled".into()),
                PromptQueue::default(),
                super::super::page_opener::RetryRequested,
            ))
            .id();
        for status in [
            AgentRunStatus::Starting,
            AgentRunStatus::Idle,
            AgentRunStatus::AuthenticationRequired {
                methods: Vec::new(),
                pending: false,
            },
        ] {
            app.world_mut().write_message(AgentRunStatusChanged {
                sid: "cancelled".into(),
                status,
            });
            app.update();
            assert_eq!(
                app.world().get::<RunState>(session),
                Some(&RunState::Errored)
            );
            assert_eq!(
                app.world()
                    .get::<vmux_contract::session::RunError>(session)
                    .map(|error| error.0.as_str()),
                Some("ACP setup cancelled")
            );
        }
        app.world_mut()
            .entity_mut(session)
            .remove::<super::super::page_opener::RetryRequested>();
        app.world_mut().write_message(AgentRunStatusChanged {
            sid: "cancelled".into(),
            status: AgentRunStatus::Starting,
        });
        app.update();
        assert!(matches!(
            app.world().get::<RunState>(session),
            Some(RunState::Idle)
        ));
    }

    #[test]
    fn routes_agent_requests_without_terminal_ownership() {
        let mut app = App::new();
        app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin));
        app.add_plugins(super::IngressPlugin);
        let request_id = AgentRequestId([7; 16]);
        app.world_mut()
            .write_message(ServiceInbound(ServiceMessage::AgentRequest {
                request_id,
                anchor: None,
                request: AgentRequest::try_from(AgentPayload(&AgentListAgents)).unwrap(),
            }));
        app.update();

        let commands = app
            .world_mut()
            .resource_mut::<Messages<AgentRequestInput>>()
            .drain()
            .collect::<Vec<_>>();
        assert_eq!(commands.len(), 1);
        assert_eq!(commands[0].request_id, request_id);
    }

    #[test]
    fn message_snapshot_finishes_transcript_loading() {
        let mut app = App::new();
        app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin));
        app.add_plugins(super::IngressPlugin);
        let session = app
            .world_mut()
            .spawn((Session, SessionId("session-1".into()), vmux_ecs::Loading))
            .id();
        app.world_mut()
            .resource_mut::<Messages<AgentMessagesSnapshot>>()
            .write(AgentMessagesSnapshot {
                sid: "session-1".into(),
                messages: vec![Message::user("hello")],
            });

        app.update();

        assert!(!app.world().entity(session).contains::<vmux_ecs::Loading>());
        let snapshots = app
            .world_mut()
            .resource_mut::<Messages<SnapshotReceived>>()
            .drain()
            .collect::<Vec<_>>();
        assert_eq!(snapshots.len(), 1);
        assert_eq!(snapshots[0].session.0, "session-1");
    }

    #[test]
    fn empty_snapshot_preserves_persisted_transcript() {
        let mut app = App::new();
        app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin));
        app.add_plugins(super::IngressPlugin);
        let session_id = SessionId("session-1".into());
        let session = app
            .world_mut()
            .spawn((Session, session_id.clone(), vmux_ecs::Loading))
            .id();
        app.world_mut().spawn((
            vmux_contract::session::ConversationEvent,
            vmux_contract::session::EventIdentity {
                event_id: vmux_api::session::EventId::new("event-1"),
                actor_id: vmux_api::session::MemberId::local(&session_id),
                client_op_id: None,
                sequence: 1,
                reply_to: None,
            },
            vmux_contract::session::MessageContent(Message::user("persisted")),
            vmux_ecs::CreatedAt(1),
            ChildOf(session),
        ));
        app.world_mut()
            .resource_mut::<Messages<AgentMessagesSnapshot>>()
            .write(AgentMessagesSnapshot {
                sid: session_id.0,
                messages: Vec::new(),
            });

        app.update();

        let snapshots = app
            .world_mut()
            .resource_mut::<Messages<SnapshotReceived>>()
            .drain()
            .collect::<Vec<_>>();
        assert!(snapshots.is_empty());
        assert!(!app.world().entity(session).contains::<vmux_ecs::Loading>());
    }

    #[test]
    fn failed_resume_releases_loading_and_reports_the_error() {
        let mut app = App::new();
        app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin));
        app.add_plugins(super::IngressPlugin);
        let session = app
            .world_mut()
            .spawn((
                Session,
                SessionId("session-1".into()),
                RunState::Idle,
                PromptQueue::default(),
                vmux_ecs::Loading,
            ))
            .id();
        app.world_mut().write_message(AgentRunStatusChanged {
            sid: "session-1".into(),
            status: AgentRunStatus::Errored("history unavailable".into()),
        });
        app.update();
        assert!(!app.world().entity(session).contains::<vmux_ecs::Loading>());
        assert_eq!(
            app.world().get::<RunState>(session),
            Some(&RunState::Errored)
        );
        assert_eq!(
            app.world()
                .get::<vmux_contract::session::RunError>(session)
                .map(|error| error.0.as_str()),
            Some("history unavailable")
        );
    }
}
