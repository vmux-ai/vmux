use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_api::protocol::{AgentAttachment, ClientMessage, SharedMessage};
pub use vmux_contract::session::surface::RecoverPrompt;
use vmux_ecs::TextDraft;
use vmux_manifest::manifest::FeatureManifest;
use vmux_session::{AgentConversationTitle, QueuedPrompts, RunState, SessionId};
use vmux_transport::ServiceRequest;

use super::super::composer::{ComposerApply, ComposerState};
use super::super::session::{ChatAttachmentProjection, SessionView, SessionViews};
use super::super::workflow::WorkflowPrompt;
use crate::event::{
    ChatApproval, ChatCancel, ChatCancelQueuedPrompt, ChatChoiceSelected, ChatClearQueue,
    ChatEscape, ChatResume, ChatStop, ChatSubmit,
};

pub(crate) struct ChatPromptInputPlugin;

impl Plugin for ChatPromptInputPlugin {
    fn build(&self, app: &mut App) {
        app.register_required_components::<SessionView, super::ChatPromptFocusRevision>()
            .add_message::<ServiceRequest>()
            .add_message::<RecoverPrompt>()
            .add_plugins(vmux_ecs::UiIpcEventPlugin::<(
                ChatSubmit,
                ChatCancel,
                ChatStop,
                ChatEscape,
                ChatResume,
                ChatClearQueue,
                ChatCancelQueuedPrompt,
                ChatApproval,
                ChatChoiceSelected,
            )>::default())
            .add_observer(submit)
            .add_observer(cancel)
            .add_observer(stop)
            .add_observer(escape)
            .add_observer(resume)
            .add_observer(clear_queue)
            .add_observer(cancel_queued)
            .add_systems(
                Update,
                (recover, restore)
                    .chain()
                    .after(vmux_ecs::PageOpenSet::HandleKnownPages),
            );
    }
}

fn recover(
    mut requests: PopulatedMessageReader<RecoverPrompt>,
    sessions: Query<(Entity, &SessionId), With<vmux_session::Session>>,
    mut commands: Commands,
) {
    for request in requests.read() {
        if request.text.is_empty() {
            continue;
        }
        for (entity, session) in &sessions {
            if session == &request.session {
                commands
                    .entity(entity)
                    .insert(TextDraft(request.text.clone()));
            }
        }
    }
}

fn restore(
    targets: SessionViews,
    drafts: Populated<&TextDraft>,
    views: Query<(Entity, &ComposerState), With<SessionView>>,
    mut commands: Commands,
) {
    for (view, composer) in &views {
        let Some(session) = targets.session(view) else {
            continue;
        };
        let Ok(draft) = drafts.get(session) else {
            continue;
        };
        if draft.0.is_empty() {
            commands.entity(session).remove::<TextDraft>();
            continue;
        }
        if !composer.draft.is_empty() {
            continue;
        }
        commands.trigger(ComposerApply {
            target: view,
            draft: draft.0.clone(),
            focus: true,
            notify: true,
        });
    }
}

fn submit(
    trigger: On<vmux_ecs::UiEvent<ChatSubmit>>,
    targets: SessionViews,
    manifests: Query<&FeatureManifest>,
    mut views: Query<(&ChildOf, &mut ChatAttachmentProjection), With<SessionView>>,
    mut sessions: Query<(
        &mut RunState,
        Option<&vmux_session::RunError>,
        Option<&AgentConversationTitle>,
        Has<vmux_session::SetupPending>,
    )>,
    mut queues: QueuedPrompts,
    mut commands: Commands,
) {
    let webview = trigger.event().page;
    let raw_text = trigger.event().payload.text.clone();
    let text = String::try_from(WorkflowPrompt {
        manifests: manifests.iter(),
        raw: &raw_text,
    })
    .unwrap_or(raw_text);
    let Ok((_, mut selected)) = views.get_mut(webview) else {
        return;
    };
    let mut attachments = Vec::new();
    for attachment in &selected.selected {
        if attachment.path.is_empty() {
            continue;
        }
        attachments.push(AgentAttachment {
            path: attachment.path.clone(),
            name: attachment.name.clone(),
            mime_type: attachment.mime_type.clone(),
            size: attachment.size,
        });
    }
    if text.trim().is_empty() && attachments.is_empty() {
        return;
    }
    let Some(session) = targets.session(webview) else {
        return;
    };
    let Ok((mut state, error, title, setup)) = sessions.get_mut(session) else {
        return;
    };
    if setup {
        return;
    }
    if matches!(*state, RunState::Errored)
        && error.is_some_and(|error| {
            vmux_session::FailureKind::from(&vmux_session::Failure(&error.0))
                == vmux_session::FailureKind::Busy
        })
    {
        return;
    }
    if title.is_none()
        && let Ok(title) = AgentConversationTitle::try_from(text.as_str())
    {
        commands
            .entity(session)
            .insert((title, vmux_session::TitlePending));
    }
    queues.enqueue(session, text, attachments, false);
    commands.entity(session).remove::<TextDraft>();
    if matches!(*state, RunState::Errored) {
        *state = RunState::Idle;
        commands.entity(session).remove::<vmux_session::RunError>();
    }
    commands.trigger(ComposerApply {
        target: webview,
        draft: String::new(),
        focus: true,
        notify: true,
    });
    if !selected.selected.is_empty() {
        selected.selected.clear();
        commands.trigger(
            vmux_ecs::UiStateWrite::<crate::state::ChatUiState>::from_event(
                webview,
                &crate::event::ChatAttachments {
                    attachments: Vec::new(),
                },
            ),
        );
    }
}

fn stop(
    trigger: On<vmux_ecs::UiEvent<ChatStop>>,
    targets: SessionViews,
    mut sessions: Query<(
        &mut RunState,
        &SessionId,
        Option<&crate::Preparation>,
        Option<&crate::Authentication>,
    )>,
    mut queues: QueuedPrompts,
    mut service_requests: MessageWriter<ServiceRequest>,
    mut commands: Commands,
) {
    let Some(session_entity) = targets.session(trigger.event().page) else {
        return;
    };
    let Ok((mut state, session, preparation, authentication)) = sessions.get_mut(session_entity)
    else {
        return;
    };
    if preparation.is_some_and(|p| p.phase != crate::PreparationPhase::Inactive)
        || authentication.is_some_and(|authentication| authentication.active)
    {
        commands.trigger(vmux_ecs::UiEvent {
            page: trigger.event().page,
            payload: crate::onboarding::ChatCancelSetup,
        });
        return;
    }
    if queues.empty(session_entity) {
        if queues.flush_pending(session_entity) {
            queues.cancel_flush(session_entity);
        }
        service_requests.write(ServiceRequest(ClientMessage::Shared(
            SharedMessage::AgentCancel {
                sid: session.0.clone(),
            },
        )));
        return;
    }
    if queues.request_flush(session_entity) && matches!(*state, RunState::Errored) {
        *state = RunState::Idle;
        commands
            .entity(session_entity)
            .remove::<vmux_session::RunError>();
    }
    if matches!(*state, RunState::Streaming | RunState::AwaitingApproval) {
        service_requests.write(ServiceRequest(ClientMessage::Shared(
            SharedMessage::AgentCancel {
                sid: session.0.clone(),
            },
        )));
    }
}

fn cancel(
    trigger: On<vmux_ecs::UiEvent<ChatCancel>>,
    targets: SessionViews,
    sessions: Query<(
        &SessionId,
        Option<&crate::Preparation>,
        Option<&crate::Authentication>,
    )>,
    mut queues: QueuedPrompts,
    mut service_requests: MessageWriter<ServiceRequest>,
    mut commands: Commands,
) {
    let Some(session_entity) = targets.session(trigger.event().page) else {
        return;
    };
    let Ok((session, preparation, authentication)) = sessions.get(session_entity) else {
        return;
    };
    if preparation.is_some_and(|p| p.phase != crate::PreparationPhase::Inactive)
        || authentication.is_some_and(|authentication| authentication.active)
    {
        commands.trigger(vmux_ecs::UiEvent {
            page: trigger.event().page,
            payload: crate::onboarding::ChatCancelSetup,
        });
        return;
    }
    if queues.flush_pending(session_entity) {
        queues.cancel_flush(session_entity);
    }
    service_requests.write(ServiceRequest(ClientMessage::Shared(
        SharedMessage::AgentCancel {
            sid: session.0.clone(),
        },
    )));
}

fn escape(
    trigger: On<vmux_ecs::UiEvent<ChatEscape>>,
    targets: SessionViews,
    mut sessions: Query<(
        &mut RunState,
        &SessionId,
        Option<&crate::Preparation>,
        Option<&crate::Authentication>,
    )>,
    mut queues: QueuedPrompts,
    composers: Query<&ComposerState, With<SessionView>>,
    mut service_requests: MessageWriter<ServiceRequest>,
    mut commands: Commands,
) {
    let webview = trigger.event().page;
    let Some(session_entity) = targets.session(webview) else {
        return;
    };
    let Ok((mut state, session, preparation, authentication)) = sessions.get_mut(session_entity)
    else {
        return;
    };
    if preparation.is_some_and(|p| p.phase != crate::PreparationPhase::Inactive)
        || authentication.is_some_and(|authentication| authentication.active)
    {
        commands.trigger(vmux_ecs::UiEvent {
            page: webview,
            payload: crate::onboarding::ChatCancelSetup,
        });
        return;
    }
    let running = matches!(*state, RunState::Streaming | RunState::AwaitingApproval);
    let flush = if queues.empty(session_entity) {
        if queues.flush_pending(session_entity) {
            queues.cancel_flush(session_entity);
        }
        false
    } else {
        queues.request_flush(session_entity)
    };
    if flush && matches!(*state, RunState::Errored) {
        *state = RunState::Idle;
        commands
            .entity(session_entity)
            .remove::<vmux_session::RunError>();
    }
    if running {
        service_requests.write(ServiceRequest(ClientMessage::Shared(
            SharedMessage::AgentCancel {
                sid: session.0.clone(),
            },
        )));
    }
    let Ok(composer) = composers.get(webview) else {
        return;
    };
    if !running && queues.empty(session_entity) && !composer.draft.is_empty() {
        commands.entity(session_entity).remove::<TextDraft>();
        commands.trigger(ComposerApply {
            target: webview,
            draft: String::new(),
            focus: true,
            notify: true,
        });
    }
}

fn resume(
    trigger: On<vmux_ecs::UiEvent<ChatResume>>,
    targets: SessionViews,
    mut queues: QueuedPrompts,
) {
    let Some(session) = targets.session(trigger.event().page) else {
        return;
    };
    queues.resume(session);
}

fn clear_queue(
    trigger: On<vmux_ecs::UiEvent<ChatClearQueue>>,
    targets: SessionViews,
    mut queues: QueuedPrompts,
) {
    let Some(session) = targets.session(trigger.event().page) else {
        return;
    };
    queues.clear(session);
}

fn cancel_queued(
    trigger: On<vmux_ecs::UiEvent<ChatCancelQueuedPrompt>>,
    targets: SessionViews,
    mut queues: QueuedPrompts,
) {
    let Some(session) = targets.session(trigger.event().page) else {
        return;
    };
    queues.remove(session, trigger.event().payload.id);
}
