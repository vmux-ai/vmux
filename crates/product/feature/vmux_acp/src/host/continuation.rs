use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
#[cfg(test)]
use vmux_api::protocol::ClientMessage;
use vmux_api::protocol::SharedMessage;
use vmux_ecs::agent::AgentContinuationRequest;
use vmux_ecs::service::{ServiceConnected, ServiceMessageSet, ServiceRequest};
use vmux_ecs::session::{RunState, SessionId};
use vmux_ecs::{DomainSet, PipelinePlugin};

pub(super) struct ContinuationPlugin;

impl Plugin for ContinuationPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(PipelinePlugin)
            .add_message::<AgentContinuationRequest>()
            .add_message::<ServiceRequest>()
            .add_systems(
                Update,
                (queue_continuations, send_continuations)
                    .chain()
                    .in_set(DomainSet::Command)
                    .after(ServiceMessageSet),
            );
    }
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
#[component(storage = "SparseSet")]
struct PendingAgentContinuation(String);

fn queue_continuations(
    mut requests: MessageReader<AgentContinuationRequest>,
    mut commands: Commands,
) {
    for request in requests.read() {
        commands
            .entity(request.session)
            .try_insert(PendingAgentContinuation(request.context.clone()));
    }
}

fn send_continuations(
    mut sessions: Query<(
        Entity,
        &PendingAgentContinuation,
        Option<&SessionId>,
        Option<&mut RunState>,
    )>,
    connected: Option<Single<(), With<ServiceConnected>>>,
    mut commands: Commands,
    mut service_requests: MessageWriter<ServiceRequest>,
) {
    for (entity, continuation, acp, state) in &mut sessions {
        if connected.is_none() {
            continue;
        }
        let (Some(session_id), Some(mut state)) = (acp, state) else {
            continue;
        };
        if !matches!(*state, RunState::Idle | RunState::Errored) {
            continue;
        }
        service_requests.write(ServiceRequest(
            SharedMessage::AgentInput {
                sid: session_id.0.clone(),
                text: String::new(),
                context: Some(continuation.0.clone()),
                attachments: Vec::new(),
                preferred_mode: None,
            }
            .into(),
        ));
        *state = RunState::Streaming;
        commands.entity(entity).remove::<PendingAgentContinuation>();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chat_workspace_continuation_is_private_same_session_input() {
        let message: ClientMessage = SharedMessage::AgentInput {
            sid: "sid-1".to_string(),
            text: String::new(),
            context: Some("continue original request".to_string()),
            attachments: Vec::new(),
            preferred_mode: None,
        }
        .into();

        assert!(matches!(
            message,
            ClientMessage::Shared(SharedMessage::AgentInput {
                sid,
                text,
                context,
                ..
            }) if sid == "sid-1"
                && text.is_empty()
                && context.as_deref() == Some("continue original request")
        ));
    }

    #[test]
    fn queue_continuations_ignores_despawned_session_without_panicking() {
        let mut app = App::new();
        app.add_plugins(ContinuationPlugin);
        let session = app.world_mut().spawn_empty().id();
        app.world_mut().entity_mut(session).despawn();
        app.world_mut().write_message(AgentContinuationRequest {
            session,
            context: "continue".into(),
        });
        app.update();
    }
}
