use std::collections::HashMap;
use std::path::PathBuf;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_api::VmuxRoute;
use vmux_api::command_bar::PromptRequest;
use vmux_api::protocol::AgentAttachment;
use vmux_api::session::{self, SessionManagerFilter, SessionManagerRoute, SessionRouteUrl};
use vmux_contract::launcher::{HostsLauncher, InlineTransitionRequested, WorkspaceSelectionState};
pub use vmux_contract::session::surface::StartRequest;
use vmux_contract::{PendingPrompt, PendingPromptAttachments};
use vmux_ecs::{EntityTarget, PageOpenRequest, PageOpenTarget};
use vmux_manifest::command::{
    CommandBarDismiss, CommandBarWorkDirectory, CommandBarWorkspaceSnapshot, ContributedPage,
    ContributedPromptUrl,
};
use vmux_manifest::manifest::FeatureManifest;
use vmux_session::{
    AgentConversationTitle, AgentId, CreateRequest, Created, QueuedPrompts, Route, Session,
    SessionId,
};
use vmux_ui::i18n::translate;

use crate::host::workflow::WorkflowPrompt;

pub(super) struct StartPlugin;

impl Plugin for StartPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<StartRequest>()
            .add_message::<crate::mutation::Request>()
            .add_message::<crate::mutation::Rejected>()
            .add_message::<vmux_session::ConversationAppendReceived>()
            .add_plugins(vmux_ecs::UiIpcEventPlugin::<(PromptRequest,)>::default())
            .add_observer(open)
            .add_observer(activate_started)
            .add_observer(submit_from_command_bar)
            .add_systems(
                Update,
                (
                    start.before(crate::model::MutationSet),
                    track
                        .after(crate::mutation::ReceiveSet)
                        .before(crate::mutation::CommitSet),
                    reject.after(crate::model::MutationSet),
                ),
            );
    }
}

#[derive(Component, Clone, Debug)]
pub(crate) struct PendingStart(pub(crate) StartRequest);

#[derive(Component)]
struct CreationOperation(String);

#[derive(EntityEvent)]
struct ActivateStartedSession {
    #[event_target]
    session: Entity,
    id: SessionId,
    request: StartRequest,
    submit_prompt: bool,
}

fn activate_started(
    trigger: On<ActivateStartedSession>,
    mut queues: QueuedPrompts,
    mut commands: Commands,
) {
    let session = trigger.session;
    let id = &trigger.id;
    let request = &trigger.request;
    if trigger.submit_prompt {
        if request.setup {
            commands.entity(session).insert((
                vmux_session::RunState::default(),
                vmux_session::PromptQueue::default(),
                vmux_session::SetupPending,
            ));
        } else {
            queues.enqueue(
                session,
                request.prompt.clone(),
                request.attachments.clone(),
                true,
            );
            commands.entity(session).insert((
                vmux_session::RunState::default(),
                vmux_session::InitialPromptSubmitted,
            ));
            commands.write_message(vmux_session::ConversationAppendReceived {
                session: id.clone(),
                messages: vec![session::Message::from((
                    request.prompt.clone(),
                    request.attachments.clone(),
                ))],
            });
            if request.background {
                commands
                    .entity(session)
                    .insert(vmux_session::BackgroundWorkflow);
            }
            if let Ok(title) = AgentConversationTitle::try_from(request.prompt.as_str()) {
                commands
                    .entity(session)
                    .insert((title, vmux_session::TitlePending));
            }
        }
    }
    if !request.background {
        if let PageOpenTarget::Stack(stack) = &request.target {
            commands
                .entity(*stack)
                .insert(EntityTarget::<Session>::new(session));
            if request.setup {
                commands
                    .entity(*stack)
                    .insert(super::super::onboarding::SetupTarget);
            }
        }
        commands.write_message(PageOpenRequest {
            target: request.target.clone(),
            url: if request.setup {
                String::from(SessionRouteUrl(&Route::Setup, "vmux"))
            } else {
                String::from(SessionRouteUrl(&Route::Session(id.clone()), "vmux"))
            },
            request_id: None,
        });
    }
}

fn start(
    mut requests: PopulatedMessageReader<StartRequest>,
    mut creates: MessageWriter<CreateRequest>,
    sessions: Query<
        (
            Entity,
            &SessionId,
            Has<vmux_session::InitialPromptSubmitted>,
        ),
        With<Session>,
    >,
    pending: Query<(Entity, &PendingStart, &vmux_ecs::OperationState)>,
    mut commands: Commands,
) {
    let mut existing = HashMap::new();
    for (entity, id, prompt_submitted) in &sessions {
        existing.insert(id.clone(), (entity, prompt_submitted));
    }
    let mut active = HashMap::new();
    for (entity, request, state) in &pending {
        if matches!(
            state,
            vmux_ecs::OperationState::Pending | vmux_ecs::OperationState::Running
        ) {
            active.insert(request.0.create.id.clone(), entity);
        }
    }
    for request in requests.read() {
        if let Some(&(session, prompt_submitted)) = existing.get(&request.create.id) {
            if let Some(entity) = active.remove(&request.create.id) {
                commands.entity(entity).insert((
                    PendingStart(request.clone()),
                    vmux_ecs::OperationState::Succeeded,
                ));
            } else {
                let entity = commands
                    .spawn((
                        vmux_ecs::OperationBundle::named("session.start"),
                        PendingStart(request.clone()),
                    ))
                    .id();
                commands
                    .entity(entity)
                    .insert(vmux_ecs::OperationState::Succeeded);
            }
            if !prompt_submitted && !request.setup {
                existing.insert(request.create.id.clone(), (session, true));
            }
            commands.trigger(ActivateStartedSession {
                session,
                id: request.create.id.clone(),
                request: request.clone(),
                submit_prompt: !prompt_submitted,
            });
            continue;
        }
        if let Some(entity) = active.get(&request.create.id) {
            commands
                .entity(*entity)
                .insert(PendingStart(request.clone()));
        } else {
            let entity = commands
                .spawn((
                    vmux_ecs::OperationBundle::named("session.start").running(),
                    PendingStart(request.clone()),
                ))
                .id();
            active.insert(request.create.id.clone(), entity);
        }
        let mut create = request.create.clone();
        if create.name.is_empty() {
            create.name = translate("sessions-new");
        }
        creates.write(create);
    }
}

fn track(
    mut requests: PopulatedMessageReader<crate::mutation::Request>,
    pending: Query<(Entity, &PendingStart, &vmux_ecs::OperationState)>,
    mut commands: Commands,
) {
    for request in requests.read() {
        if request.mutation.kind != crate::mutation::MutationKind::Create {
            continue;
        }
        for (entity, start, state) in &pending {
            if start.0.create.id == request.session
                && matches!(
                    state,
                    vmux_ecs::OperationState::Pending | vmux_ecs::OperationState::Running
                )
            {
                commands
                    .entity(entity)
                    .insert(CreationOperation(request.operation.clone()));
            }
        }
    }
}

fn reject(
    mut rejected: PopulatedMessageReader<crate::mutation::Rejected>,
    mut pending: Query<(
        Entity,
        &PendingStart,
        &CreationOperation,
        &mut vmux_ecs::OperationState,
    )>,
    mut commands: Commands,
) {
    for rejection in rejected.read() {
        for (entity, start, operation, mut state) in &mut pending {
            if start.0.create.id != rejection.session
                || operation.0 != rejection.operation
                || !matches!(
                    *state,
                    vmux_ecs::OperationState::Pending | vmux_ecs::OperationState::Running
                )
            {
                continue;
            }
            *state = vmux_ecs::OperationState::Failed;
            if let Ok(error) = vmux_ecs::OperationError::try_from(format!("{:?}", rejection.reason))
            {
                commands.entity(entity).insert(error);
            }
        }
    }
}

fn open(
    trigger: On<Created>,
    sessions: Query<(&SessionId, Has<vmux_session::InitialPromptSubmitted>), With<Session>>,
    mut pending: Query<(&PendingStart, &mut vmux_ecs::OperationState)>,
    mut commands: Commands,
) {
    let Ok((id, prompt_submitted)) = sessions.get(trigger.event().entity) else {
        return;
    };
    if *id != trigger.event().id {
        return;
    }
    let Some((created, mut state)) = pending.iter_mut().find(|(request, state)| {
        request.0.create.id == *id
            && matches!(
                **state,
                vmux_ecs::OperationState::Pending | vmux_ecs::OperationState::Running
            )
    }) else {
        return;
    };
    *state = vmux_ecs::OperationState::Succeeded;
    commands.trigger(ActivateStartedSession {
        session: trigger.event().entity,
        id: trigger.event().id.clone(),
        request: created.0.clone(),
        submit_prompt: !prompt_submitted,
    });
}

fn submit_from_command_bar(
    trigger: On<vmux_ecs::UiEvent<PromptRequest>>,
    nodes: Query<(
        Has<HostsLauncher>,
        Option<&ChildOf>,
        Option<&WorkspaceSelectionState>,
        Option<&CommandBarWorkDirectory>,
    )>,
    contributed_pages: Query<&ContributedPage>,
    workspace: Single<&CommandBarWorkspaceSnapshot>,
    manifests: Query<&FeatureManifest>,
    wake: Option<Res<vmux_ecs::JobWake>>,
    mut commands: Commands,
) {
    let webview = trigger.event().page;
    let mut request = trigger.event().payload.clone();
    if let Ok(expanded) = String::try_from(WorkflowPrompt {
        manifests: manifests.iter(),
        raw: &request.text,
    }) {
        request.text = expanded;
    }
    let webview_node = nodes.get(webview).ok();
    let is_launcher = webview_node.is_some_and(|(launcher, ..)| launcher);
    if is_launcher
        && webview_node
            .and_then(|(_, _, state, _)| state)
            .is_some_and(|state| *state != WorkspaceSelectionState::Ready)
    {
        return;
    }
    let prompt = request.text.trim();
    let attachments = request
        .attachments
        .iter()
        .filter(|attachment| !attachment.path.is_empty())
        .map(|attachment| AgentAttachment {
            path: attachment.path.clone(),
            name: attachment.name.clone(),
            mime_type: attachment.mime_type.clone(),
            size: attachment.size,
        })
        .collect::<Vec<_>>();
    let inline_stack = is_launcher
        .then(|| webview_node.and_then(|(_, parent, ..)| parent.map(|p| p.0)))
        .flatten();
    let mut opened = false;
    if (!prompt.is_empty() || !attachments.is_empty())
        && let Some(stack) = inline_stack.or(workspace.stack)
        && let Some(url) =
            ContributedPromptUrl::from((contributed_pages.iter(), request.target_url.as_deref())).0
    {
        let mut created = false;
        if let Some(agent) =
            Option::<String>::from(SessionManagerFilter(SessionManagerRoute(&url), "agent"))
                .map(AgentId)
        {
            let cwd = if is_launcher && let Some(cwd) = webview_node.and_then(|(_, _, _, cwd)| cwd)
            {
                PathBuf::from(&cwd.0)
            } else {
                nodes
                    .get(stack)
                    .ok()
                    .and_then(|(_, _, _, cwd)| cwd)
                    .map(|cwd| PathBuf::from(&cwd.0))
                    .or_else(|| workspace.project_root.as_deref().map(Into::into))
                    .unwrap_or_default()
            };
            commands.write_message(StartRequest::from((
                prompt.to_string(),
                cwd,
                agent,
                PageOpenTarget::Stack(stack),
                attachments.clone(),
            )));
            created = true;
        }
        if inline_stack == Some(stack)
            && VmuxRoute::try_from(url.as_str()).ok().is_some_and(|route| {
                route.as_ref().host_str() == Some("sessions")
                    && Vec::<&str>::from(&route).get(1).is_none()
            })
        {
            commands.write_message(InlineTransitionRequested { stack, webview });
            if let Some(wake) = wake.as_deref() {
                wake.0.wake_by_ref();
            }
        }
        if !created {
            commands
                .entity(stack)
                .insert(PendingPrompt(prompt.to_string()));
            if attachments.is_empty() {
                commands.entity(stack).remove::<PendingPromptAttachments>();
            } else {
                commands
                    .entity(stack)
                    .insert(PendingPromptAttachments(attachments));
            }
            commands.write_message(PageOpenRequest {
                target: PageOpenTarget::Stack(stack),
                url,
                request_id: None,
            });
        }
        opened = true;
    }
    commands.trigger(CommandBarDismiss {
        webview,
        restore_keyboard: !opened,
    });
}
