use bevy_app::{App, Plugin, Update};
use bevy_cef::prelude::{UiEventPlugin, UiInput};
use bevy_ecs::prelude::*;
use vmux_api::protocol::{AgentAttachment, ClientMessage, SharedMessage};
use vmux_ecs::service::ServiceRequest;
use vmux_session::{AgentConversationTitle, QueuedPrompts, RunState, SessionId};

use super::super::composer::{ComposerChanged, ComposerState};
use super::super::session::{ChatAttachmentProjection, SessionView, SessionViews};
use crate::event::{
    ChatApproval, ChatCancel, ChatCancelQueuedPrompt, ChatChoiceSelected, ChatClearQueue,
    ChatEscape, ChatResume, ChatStop, ChatSubmit,
};

pub(crate) struct ChatPromptInputPlugin;

#[derive(bevy_ecs::system::SystemParam)]
struct SessionControl<'w> {
    requests: MessageWriter<'w, ServiceRequest>,
}

impl SessionControl<'_> {
    fn cancel(&mut self, session: &SessionId) {
        self.requests.write(ServiceRequest(ClientMessage::Shared(
            SharedMessage::AgentCancel {
                sid: session.0.clone(),
            },
        )));
    }
}

impl Plugin for ChatPromptInputPlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<crate::QueuePlugin>() {
            app.add_plugins(crate::QueuePlugin);
        }
        app.add_message::<ServiceRequest>()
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
            )>::default())
            .add_plugins(UiEventPlugin::<(ChatChoiceSelected,)>::default())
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

#[derive(Message)]
pub struct RecoverPrompt {
    pub session: SessionId,
    pub text: String,
}

#[derive(Component)]
pub(crate) struct RecoveredDraft(pub(super) String);

fn recover(
    mut requests: MessageReader<RecoverPrompt>,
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
                    .insert(RecoveredDraft(request.text.clone()));
            }
        }
    }
}

fn restore(
    targets: SessionViews,
    drafts: Query<&RecoveredDraft>,
    mut views: Query<(Entity, &mut ComposerState), With<SessionView>>,
    mut commands: Commands,
) {
    for (view, mut composer) in &mut views {
        let Some(session) = targets.session(view) else {
            continue;
        };
        let Ok(draft) = drafts.get(session) else {
            continue;
        };
        if draft.0.is_empty() {
            commands.entity(session).remove::<RecoveredDraft>();
            continue;
        }
        if !super::super::composer::ComposerStateOps(&composer)
            .draft()
            .is_empty()
        {
            continue;
        }
        let effect =
            super::super::composer::ComposerStateMut(&mut composer).effect(draft.0.clone(), true);
        commands.trigger(
            vmux_ecs::UiStateWrite::<crate::state::ChatUiState>::from_event(view, &effect),
        );
        commands.trigger(ComposerChanged::new(view));
    }
}

fn submit(
    trigger: On<vmux_ecs::UiEvent<ChatSubmit>>,
    targets: SessionViews,
    manifests: Query<&vmux_feature::manifest::FeatureManifest>,
    mut views: Query<
        (&ChildOf, &mut ChatAttachmentProjection, &mut ComposerState),
        With<SessionView>,
    >,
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
    let text = crate::host::workflow::WorkflowPrompt::expand_slash(manifests.iter(), &raw_text)
        .unwrap_or(raw_text);
    let Ok((_, mut selected, mut composer)) = views.get_mut(webview) else {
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
        && error.is_some_and(|error| vmux_session::Failure(&error.0).in_use())
    {
        return;
    }
    if title.is_none()
        && let Some(title) = AgentConversationTitle::from_prompt(&text)
    {
        commands
            .entity(session)
            .insert((title, vmux_session::TitlePending));
    }
    queues.enqueue(session, text, attachments, false);
    commands.entity(session).remove::<RecoveredDraft>();
    if matches!(*state, RunState::Errored) {
        *state = RunState::Idle;
        commands.entity(session).remove::<vmux_session::RunError>();
    }
    let effect =
        super::super::composer::ComposerStateMut(&mut composer).effect(String::new(), true);
    commands
        .trigger(vmux_ecs::UiStateWrite::<crate::state::ChatUiState>::from_event(webview, &effect));
    commands.trigger(ComposerChanged::new(webview));
    if super::super::media::attachments::ChatAttachmentProjectionMut(&mut selected).clear_selected()
    {
        commands.trigger(
            vmux_ecs::UiStateWrite::<crate::state::ChatUiState>::from_event(
                webview,
                &super::super::media::attachments::ChatAttachmentProjectionMut(&mut selected)
                    .state(),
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
    mut control: SessionControl,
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
        commands.trigger(UiInput {
            webview: trigger.event().page,
            payload: crate::onboarding::ChatCancelSetup,
        });
        return;
    }
    if queues.empty(session_entity) {
        if queues.flush_pending(session_entity) {
            queues.cancel_flush(session_entity);
        }
        control.cancel(session);
        return;
    }
    if queues.request_flush(session_entity) && matches!(*state, RunState::Errored) {
        *state = RunState::Idle;
        commands
            .entity(session_entity)
            .remove::<vmux_session::RunError>();
    }
    if matches!(*state, RunState::Streaming | RunState::AwaitingApproval) {
        control.cancel(session);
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
    mut control: SessionControl,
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
        commands.trigger(UiInput {
            webview: trigger.event().page,
            payload: crate::onboarding::ChatCancelSetup,
        });
        return;
    }
    if queues.flush_pending(session_entity) {
        queues.cancel_flush(session_entity);
    }
    control.cancel(session);
}

fn escape(
    trigger: On<vmux_ecs::UiEvent<ChatEscape>>,
    targets: SessionViews,
    mut composers: Query<&mut ComposerState, With<SessionView>>,
    mut sessions: Query<(
        &mut RunState,
        &SessionId,
        Option<&crate::Preparation>,
        Option<&crate::Authentication>,
    )>,
    mut queues: QueuedPrompts,
    mut commands: Commands,
    mut control: SessionControl,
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
        commands.trigger(UiInput {
            webview,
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
        control.cancel(session);
    }
    let Ok(mut composer) = composers.get_mut(webview) else {
        return;
    };
    if !running
        && queues.empty(session_entity)
        && !super::super::composer::ComposerStateOps(&composer)
            .draft()
            .is_empty()
    {
        commands.entity(session_entity).remove::<RecoveredDraft>();
        let effect =
            super::super::composer::ComposerStateMut(&mut composer).effect(String::new(), true);
        commands.trigger(
            vmux_ecs::UiStateWrite::<crate::state::ChatUiState>::from_event(webview, &effect),
        );
        commands.trigger(ComposerChanged::new(webview));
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
