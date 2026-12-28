use crate::{AcpSessionId, AgentSettings};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_contract::session::surface::SetupTarget;
use vmux_contract::session::{
    AgentConversationTitle, AgentId, ProviderKind, ProviderSessionId, QueuedPrompts, Route,
    Session, SessionId, TitlePending, Transcripts,
};
use vmux_contract::{PageOpenTask, PendingPrompt, PendingPromptAttachments};
use vmux_ecs::{Cwd, EntityTarget, ProcessAnchor};

use super::RetryRequested;
use super::catalog::AcpCatalog;
use crate::host::attachment::{AcpResume, DeferredAttachmentPrompt};

#[derive(SystemParam)]
pub(in crate::host) struct SessionOpener<'w, 's> {
    pub(in crate::host) sessions: Query<
        'w,
        's,
        (
            Entity,
            &'static SessionId,
            &'static Name,
            &'static Cwd,
            Option<&'static AgentId>,
            Option<&'static AcpSessionId>,
            Option<&'static ProcessAnchor>,
            Option<&'static ProviderKind>,
            Option<&'static ProviderSessionId>,
            Has<RetryRequested>,
        ),
        With<Session>,
    >,
    setup_targets: Query<'w, 's, &'static EntityTarget<Session>, With<SetupTarget>>,
    pending: Query<
        'w,
        's,
        (
            &'static PendingPrompt,
            Option<&'static PendingPromptAttachments>,
        ),
    >,
    queues: QueuedPrompts<'w, 's>,
    transcripts: Transcripts<'w, 's>,
    settings: Query<'w, 's, &'static AgentSettings>,
    catalog: AcpCatalog<'w, 's>,
}

impl SessionOpener<'_, '_> {
    pub(in crate::host) fn target_session(
        &self,
        task: &PageOpenTask,
        route: &Route,
    ) -> Option<SessionId> {
        let waiting = self.settings.iter().next().is_none_or(|s| s.acp.is_empty())
            && self.catalog.pending()
            && matches!(route, Route::Session(id) if self.sessions.iter().any(|(_, c, _, _, a, ..)| c == id && a.is_none()));
        if waiting {
            return None;
        }
        match route {
            Route::Session(id) => Some(id.clone()),
            Route::Setup => {
                let target = self.setup_targets.get(task.stack).ok()?;
                let id = self
                    .sessions
                    .get(vmux_ecs::EntityTargetOps(*target).entity())
                    .ok()?
                    .1;
                Some(id.clone())
            }
            Route::Manager | Route::Provider { .. } => None,
        }
    }

    pub(in crate::host) fn resolve_agent_and_resume(
        &self,
        session: Entity,
        selected: Option<&AgentId>,
        resume: Option<&AcpSessionId>,
        provider: Option<(&ProviderKind, &ProviderSessionId)>,
    ) -> Result<(String, String, Option<String>, Option<String>, bool), String> {
        let settings = self.settings.iter().next();
        let agent_id = selected
            .map(|a| a.0.clone())
            .or_else(|| settings.and_then(|s| s.acp.first().map(|c| c.id.clone())))
            .or_else(|| self.catalog.installed_id())
            .ok_or_else(|| "no ACP agent is configured or installed".to_string())?;
        let config = settings.and_then(|s| s.acp.iter().find(|c| c.id == agent_id));
        if config.is_none() && self.catalog.agent(&agent_id).is_none() {
            return Err(format!("ACP agent unavailable for '{agent_id}'"));
        }
        let has_history = self.transcripts.read(session, |t| !t.messages.is_empty());
        let resume = AcpResume::for_agent(
            &agent_id,
            resume.map(|v| v.0.clone()),
            has_history,
            provider,
        )
        .0;
        let name = self.catalog.profile_name(&agent_id, config);
        let icon = self.catalog.icon(&agent_id);
        Ok((agent_id, name, icon, resume, has_history))
    }

    pub(in crate::host) fn enqueue_initial_prompt(
        &mut self,
        session: Entity,
        stack: Entity,
        commands: &mut Commands,
    ) {
        let Ok((prompt, attachments)) = self.pending.get(stack) else {
            return;
        };
        let attachments = attachments.map(|a| a.0.clone()).unwrap_or_default();
        if prompt.0.trim().is_empty() && attachments.is_empty() {
            return;
        }
        if let Some(title) = AgentConversationTitle::from_prompt(&prompt.0) {
            commands.entity(session).insert((title, TitlePending));
        }
        self.queues
            .enqueue(session, prompt.0.clone(), attachments, false);
        commands
            .entity(stack)
            .remove::<(PendingPrompt, PendingPromptAttachments)>();
    }

    pub(in crate::host) fn take_deferred_prompt(
        &self,
        stack: Entity,
        commands: &mut Commands,
    ) -> DeferredAttachmentPrompt {
        let (text, attachments) = match self.pending.get(stack) {
            Ok((p, a)) => (
                Some(p.0.clone()),
                a.map(|a| a.0.clone()).unwrap_or_default(),
            ),
            Err(_) => (None, Vec::new()),
        };
        commands
            .entity(stack)
            .remove::<(PendingPrompt, PendingPromptAttachments)>();
        DeferredAttachmentPrompt { text, attachments }
    }
}
