use bevy_app::{App, Plugin, Update};
use bevy_cef::prelude::{UiEventPlugin, UiInput};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_api::command_bar::PromptRequest;
use vmux_command::{CommandBarDismiss, CommandBarWorkspaceSnapshot, ContributedPages};
use vmux_ecs::launcher::{HostsLauncher, InlineTransitionRequested};
use vmux_ecs::{
    EntityTarget, PageOpenRequest, PageOpenTarget, PendingPrompt, PendingPromptAttachments,
};
use vmux_session::{
    AgentConversationTitle, AgentId, CreateRequest, Created, QueuedPrompts, Route, Session,
    SessionId,
};

pub(super) struct StartPlugin;

impl Plugin for StartPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<StartRequest>()
            .add_message::<crate::mutation::Request>()
            .add_message::<crate::mutation::Rejected>()
            .add_message::<vmux_session::ConversationAppendReceived>()
            .add_plugins(UiEventPlugin::<(PromptRequest,)>::default())
            .add_observer(open)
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

#[derive(Component, Message, Clone, Debug)]
pub struct StartRequest {
    create: CreateRequest,
    target: PageOpenTarget,
    pub(crate) prompt: String,
    attachments: Vec<vmux_api::protocol::AgentAttachment>,
    background: bool,
    setup: bool,
}

impl StartRequest {
    pub fn for_setup(cwd: std::path::PathBuf, agent: AgentId, target: PageOpenTarget) -> Self {
        let mut request = Self::from_prompt(String::new(), cwd, agent, target, Vec::new());
        request.setup = true;
        request
    }

    pub fn from_prompt(
        prompt: impl Into<String>,
        cwd: std::path::PathBuf,
        agent: AgentId,
        target: PageOpenTarget,
        attachments: Vec<vmux_api::protocol::AgentAttachment>,
    ) -> Self {
        let prompt = prompt.into();
        let name = AgentConversationTitle::from_prompt(&prompt)
            .map(|title| title.0)
            .unwrap_or_else(|| vmux_ui::i18n::translate("sessions-new"));
        Self {
            create: CreateRequest::new(name, String::new(), cwd, Some(agent)),
            target,
            prompt,
            attachments,
            background: false,
            setup: false,
        }
    }

    pub fn from_prompt_background(
        prompt: impl Into<String>,
        cwd: std::path::PathBuf,
        agent: AgentId,
    ) -> Self {
        let prompt = prompt.into();
        let name = AgentConversationTitle::from_prompt(&prompt)
            .map(|title| title.0)
            .unwrap_or_else(|| vmux_ui::i18n::translate("sessions-new"));
        Self {
            create: CreateRequest::new(name, String::new(), cwd, Some(agent)),
            target: PageOpenTarget::NewStack,
            prompt,
            attachments: Vec::new(),
            background: true,
            setup: false,
        }
    }

    pub fn from_prompt_with_id(
        id: SessionId,
        prompt: impl Into<String>,
        cwd: std::path::PathBuf,
        agent: AgentId,
        target: PageOpenTarget,
        attachments: Vec<vmux_api::protocol::AgentAttachment>,
    ) -> Self {
        let prompt = prompt.into();
        let name = AgentConversationTitle::from_prompt(&prompt)
            .map(|title| title.0)
            .unwrap_or_else(|| vmux_ui::i18n::translate("sessions-new"));
        let operation_id = format!("session.create:{}", id.0);
        Self {
            create: CreateRequest::with_id(id, name, String::new(), cwd, Some(agent))
                .with_operation_id(operation_id),
            target,
            prompt,
            attachments,
            background: false,
            setup: false,
        }
    }
}

pub struct StartRequestOps<'a>(pub &'a StartRequest);

impl<'a> StartRequestOps<'a> {
    pub fn id(&self) -> &'a SessionId {
        &self.0.create.id
    }

    #[cfg(test)]
    pub(crate) fn target(&self) -> &'a PageOpenTarget {
        &self.0.target
    }
}

#[derive(SystemParam)]
struct SessionStarter<'w, 's> {
    page_opens: MessageWriter<'w, PageOpenRequest>,
    appended: MessageWriter<'w, vmux_session::ConversationAppendReceived>,
    queues: QueuedPrompts<'w, 's>,
    commands: Commands<'w, 's>,
}

impl SessionStarter<'_, '_> {
    fn submit_initial_prompt(&mut self, session: Entity, id: &SessionId, request: &StartRequest) {
        if request.setup {
            self.commands.entity(session).insert((
                vmux_session::RunState::default(),
                vmux_session::PromptQueue::default(),
                vmux_session::SetupPending,
            ));
            return;
        }
        self.queues.enqueue(
            session,
            request.prompt.clone(),
            request.attachments.clone(),
            true,
        );
        self.commands.entity(session).insert((
            vmux_session::RunState::default(),
            vmux_session::InitialPromptSubmitted,
        ));
        self.appended
            .write(vmux_session::ConversationAppendReceived {
                session: id.clone(),
                messages: vec![vmux_api::session::Message::user_with_attachments(
                    request.prompt.clone(),
                    request.attachments.clone(),
                )],
            });
        if request.background {
            self.commands
                .entity(session)
                .insert(vmux_session::BackgroundWorkflow);
        }
        if let Some(title) = AgentConversationTitle::from_prompt(&request.prompt) {
            self.commands
                .entity(session)
                .insert((title, vmux_session::TitlePending));
        }
    }

    fn open_target(
        &mut self,
        session: Entity,
        id: &SessionId,
        target: &PageOpenTarget,
        setup: bool,
    ) {
        if let PageOpenTarget::Stack(stack) = target {
            self.commands
                .entity(*stack)
                .insert(EntityTarget::<Session>::new(session));
            if setup {
                self.commands
                    .entity(*stack)
                    .insert(super::super::onboarding::SetupTarget);
            }
        }
        self.page_opens.write(PageOpenRequest {
            target: target.clone(),
            url: if setup {
                Route::Setup.url()
            } else {
                Route::Session(id.clone()).url()
            },
            request_id: None,
        });
    }
}

#[derive(Component)]
struct CreationOperation(String);

fn start(
    mut requests: MessageReader<StartRequest>,
    mut creates: MessageWriter<CreateRequest>,
    mut starter: SessionStarter,
    sessions: Query<
        (
            Entity,
            &SessionId,
            Has<vmux_session::InitialPromptSubmitted>,
        ),
        With<Session>,
    >,
    pending: Query<(Entity, &StartRequest, &vmux_ecs::OperationState)>,
) {
    let mut existing = std::collections::HashMap::new();
    for (entity, id, prompt_submitted) in &sessions {
        existing.insert(id.clone(), (entity, prompt_submitted));
    }
    let mut active = std::collections::HashMap::new();
    for (entity, request, state) in &pending {
        if matches!(
            state,
            vmux_ecs::OperationState::Pending | vmux_ecs::OperationState::Running
        ) {
            active.insert(request.create.id.clone(), entity);
        }
    }
    for request in requests.read() {
        if let Some(&(session, prompt_submitted)) = existing.get(&request.create.id) {
            if let Some(entity) = active.remove(&request.create.id) {
                starter
                    .commands
                    .entity(entity)
                    .insert((request.clone(), vmux_ecs::OperationState::Succeeded));
            } else {
                let entity = starter
                    .commands
                    .spawn((
                        vmux_ecs::Operation::bundle("session.start").unwrap(),
                        request.clone(),
                    ))
                    .id();
                starter
                    .commands
                    .entity(entity)
                    .insert(vmux_ecs::OperationState::Succeeded);
            }
            if !prompt_submitted {
                starter.submit_initial_prompt(session, &request.create.id, request);
                if !request.setup {
                    existing.insert(request.create.id.clone(), (session, true));
                }
            }
            if !request.background {
                starter.open_target(session, &request.create.id, &request.target, request.setup);
            }
            continue;
        }
        if let Some(entity) = active.get(&request.create.id) {
            starter.commands.entity(*entity).insert(request.clone());
        } else {
            let entity = starter
                .commands
                .spawn((
                    vmux_ecs::Operation::bundle("session.start")
                        .unwrap()
                        .running(),
                    request.clone(),
                ))
                .id();
            active.insert(request.create.id.clone(), entity);
        }
        creates.write(request.create.clone());
    }
}

fn track(
    mut requests: MessageReader<crate::mutation::Request>,
    pending: Query<(Entity, &StartRequest, &vmux_ecs::OperationState)>,
    mut commands: Commands,
) {
    for request in requests.read() {
        if request.mutation.kind != crate::mutation::MutationKind::Create {
            continue;
        }
        for (entity, start, state) in &pending {
            if StartRequestOps(start).id() == &request.session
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
    mut rejected: MessageReader<crate::mutation::Rejected>,
    mut pending: Query<(
        Entity,
        &StartRequest,
        &CreationOperation,
        &mut vmux_ecs::OperationState,
    )>,
    mut commands: Commands,
) {
    for rejection in rejected.read() {
        for (entity, start, operation, mut state) in &mut pending {
            if StartRequestOps(start).id() != &rejection.session
                || operation.0 != rejection.operation
                || !matches!(
                    *state,
                    vmux_ecs::OperationState::Pending | vmux_ecs::OperationState::Running
                )
            {
                continue;
            }
            *state = vmux_ecs::OperationState::Failed;
            commands
                .entity(entity)
                .insert(vmux_ecs::OperationError::new(format!("{:?}", rejection.reason)).unwrap());
        }
    }
}

fn open(
    trigger: On<Created>,
    sessions: Query<(&SessionId, Has<vmux_session::InitialPromptSubmitted>), With<Session>>,
    mut pending: Query<(&StartRequest, &mut vmux_ecs::OperationState)>,
    mut starter: SessionStarter,
) {
    let Ok((id, prompt_submitted)) = sessions.get(trigger.event().entity) else {
        return;
    };
    if *id != trigger.event().id {
        return;
    }
    let Some((created, mut state)) = pending.iter_mut().find(|(request, state)| {
        StartRequestOps(request).id() == id
            && matches!(
                **state,
                vmux_ecs::OperationState::Pending | vmux_ecs::OperationState::Running
            )
    }) else {
        return;
    };
    *state = vmux_ecs::OperationState::Succeeded;
    if !prompt_submitted {
        starter.submit_initial_prompt(trigger.event().entity, &trigger.event().id, created);
    }
    if !created.background {
        starter.open_target(
            trigger.event().entity,
            &trigger.event().id,
            &created.target,
            created.setup,
        );
    }
}

fn submit_from_command_bar(
    trigger: On<UiInput<PromptRequest>>,
    target: PromptTarget,
    manifests: Query<&vmux_feature::manifest::FeatureManifest>,
    mut submission: PromptSubmission,
) {
    let webview = trigger.event().webview;
    let mut request = trigger.event().payload.clone();
    if let Some(expanded) =
        crate::host::workflow::WorkflowPrompt::expand_slash(manifests.iter(), &request.text)
    {
        request.text = expanded;
    }
    submission.submit(webview, &request, &target);
}

#[derive(SystemParam)]
struct PromptSubmission<'w, 's> {
    session_starts: MessageWriter<'w, StartRequest>,
    page_open_requests: MessageWriter<'w, PageOpenRequest>,
    inline_transition: MessageWriter<'w, InlineTransitionRequested>,
    wake: Option<Res<'w, vmux_ecs::JobWake>>,
    commands: Commands<'w, 's>,
}

impl PromptSubmission<'_, '_> {
    fn submit(&mut self, webview: Entity, request: &PromptRequest, target: &PromptTarget) {
        if target.launcher_hosts.contains(webview)
            && target
                .selection_states
                .get(webview)
                .is_ok_and(|state| vmux_ecs::WorkspaceSelectionStateOps(*state).blocks())
        {
            return;
        }
        let prompt = request.text.trim();
        let attachments = request
            .attachments
            .iter()
            .filter(|attachment| !attachment.path.is_empty())
            .map(|attachment| vmux_api::protocol::AgentAttachment {
                path: attachment.path.clone(),
                name: attachment.name.clone(),
                mime_type: attachment.mime_type.clone(),
                size: attachment.size,
            })
            .collect::<Vec<_>>();
        let inline_stack = target
            .launcher_hosts
            .contains(webview)
            .then(|| target.child_of.get(webview).ok().map(|parent| parent.0))
            .flatten();
        let mut opened = false;
        if (!prompt.is_empty() || !attachments.is_empty())
            && let Some(stack) = inline_stack.or(target.workspace.stack)
            && let Some(url) = target
                .contributed_pages
                .prompt_url(request.target_url.as_deref())
        {
            let mut created = false;
            if let Some(agent) = Route::requested_agent(&url) {
                self.session_starts.write(StartRequest::from_prompt(
                    prompt,
                    target.cwd(webview, stack),
                    agent,
                    PageOpenTarget::Stack(stack),
                    attachments.clone(),
                ));
                created = true;
            }
            if inline_stack == Some(stack)
                && vmux_api::VmuxRoute::parse(&url)
                    .is_some_and(|route| route.supports_inline_transition())
            {
                self.inline_transition
                    .write(InlineTransitionRequested { stack, webview });
                vmux_ecs::JobWakeOps::wake_if(self.wake.as_deref());
            }
            if !created {
                self.commands
                    .entity(stack)
                    .insert(PendingPrompt(prompt.to_string()));
                if attachments.is_empty() {
                    self.commands
                        .entity(stack)
                        .remove::<PendingPromptAttachments>();
                } else {
                    self.commands
                        .entity(stack)
                        .insert(PendingPromptAttachments(attachments));
                }
                self.page_open_requests.write(PageOpenRequest {
                    target: PageOpenTarget::Stack(stack),
                    url,
                    request_id: None,
                });
            }
            opened = true;
        }
        self.commands
            .trigger(CommandBarDismiss::new(webview, !opened));
    }
}

#[derive(SystemParam)]
pub(super) struct PromptTarget<'w, 's> {
    launcher_hosts: Query<'w, 's, (), With<HostsLauncher>>,
    child_of: Query<'w, 's, &'static ChildOf>,
    contributed_pages: ContributedPages<'w, 's>,
    selection_states: Query<'w, 's, &'static vmux_ecs::launcher::WorkspaceSelectionState>,
    work_directories: Query<'w, 's, &'static vmux_command::CommandBarWorkDirectory>,
    workspace: Single<'w, 's, &'static CommandBarWorkspaceSnapshot>,
}

impl PromptTarget<'_, '_> {
    pub(super) fn cwd(&self, webview: Entity, stack: Entity) -> std::path::PathBuf {
        if self.launcher_hosts.contains(webview)
            && let Ok(cwd) = self.work_directories.get(webview)
        {
            return std::path::PathBuf::from(&cwd.0);
        }
        self.work_directories
            .get(stack)
            .map(|cwd| std::path::PathBuf::from(&cwd.0))
            .ok()
            .or_else(|| self.workspace.project_root.as_deref().map(Into::into))
            .unwrap_or_default()
    }
}
