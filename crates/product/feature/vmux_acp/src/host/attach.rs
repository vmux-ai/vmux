use std::path::Path;

use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_api::protocol::ProcessId;
use vmux_contract::agent::AgentSessionRoot;
use vmux_contract::layout::tab::{Tab, TabWorkspace};
use vmux_contract::session::{
    AgentConversationTitle, AgentId, Authentication, Preparation, PreparationPhase, PromptQueue,
    QueuedPrompts, RunState, Session, SessionId, TitlePending, Transcripts, mutation,
};
use vmux_contract::{PageNavigation, PendingPrompt, PendingPromptAttachments, team};
use vmux_ecs::ProcessAnchor;

pub(super) use super::attachment::AcpAgentAttachment;
use super::attachment::DeferredAttachmentPrompt;
use crate::AcpSessionId;

#[derive(SystemParam)]
pub(super) struct AttachWorld<'w, 's> {
    pub(super) entities: Query<'w, 's, ()>,
    pub(super) sessions: Query<'w, 's, (), With<Session>>,
    titles: Query<'w, 's, (), With<AgentConversationTitle>>,
    transcripts: Transcripts<'w, 's>,
    pub(super) navigations: Query<'w, 's, &'static PageNavigation>,
    pub(super) open_tasks: Query<'w, 's, &'static vmux_contract::PageOpenTask>,
    child_of: Query<'w, 's, &'static ChildOf>,
    tabs: Query<'w, 's, &'static mut Tab>,
    workspaces: Query<'w, 's, &'static mut TabWorkspace>,
    queues: QueuedPrompts<'w, 's>,
    pub(super) commands: Commands<'w, 's>,
}

impl AttachWorld<'_, '_> {
    pub(super) fn sync_tab_workspace(&mut self, stack: Entity, cwd: &Path) {
        let mut ancestor = stack;
        loop {
            if let Ok(mut tab) = self.tabs.get_mut(ancestor) {
                let cwd = cwd.to_string_lossy().into_owned();
                tab.startup_dir = Some(cwd.clone());
                if let Ok(mut workspace) = self.workspaces.get_mut(ancestor) {
                    workspace.project_dir.clone_from(&cwd);
                } else {
                    self.commands
                        .entity(ancestor)
                        .insert(TabWorkspace { project_dir: cwd });
                }
                break;
            }
            let Ok(parent) = self.child_of.get(ancestor) else {
                break;
            };
            ancestor = parent.parent();
        }
    }

    pub(super) fn attach_session(
        &mut self,
        (session_entity, stack): (Entity, Entity),
        (session_name, agent_name, agent_id, sid): (&str, &str, &str, &str),
        cwd: &Path,
        (profile_icon, resume): (Option<String>, Option<String>),
        prompt: Option<&DeferredAttachmentPrompt>,
    ) -> ProcessId {
        let mut prompt_title_inserted = false;
        if let Some(prompt) = prompt {
            let text = prompt.text.clone().unwrap_or_default();
            if !text.trim().is_empty() || !prompt.attachments.is_empty() {
                if let Some(title) = AgentConversationTitle::from_prompt(&text) {
                    self.commands
                        .entity(session_entity)
                        .insert((title, TitlePending));
                    prompt_title_inserted = true;
                }
                self.queues
                    .enqueue(session_entity, text, prompt.attachments.clone(), false);
                self.commands
                    .entity(stack)
                    .remove::<(PendingPrompt, PendingPromptAttachments)>();
            }
        }
        let anchor = ProcessId::default();
        self.commands
            .entity(session_entity)
            .remove::<super::page_opener::RetryRequested>();
        self.commands.entity(session_entity).insert((
            AgentSessionRoot,
            ProcessAnchor(anchor),
            RunState::Idle,
            Preparation {
                phase: PreparationPhase::Preparing,
                ..Default::default()
            },
            Authentication::default(),
            team::Profile::registry(agent_name, agent_id).with_icon(profile_icon),
            team::Agent {
                sid: sid.to_string(),
            },
        ));
        self.commands.queue(mutation::Request::local(
            SessionId(sid.to_string()),
            mutation::Mutation::bind_agent(AgentId(agent_id.to_string()), cwd.to_path_buf()),
        ));
        self.commands
            .entity(session_entity)
            .entry::<PromptQueue>()
            .or_default();
        if let Some(resume) = resume {
            let mut session = self.commands.entity(session_entity);
            session.insert(AcpSessionId(resume));
            if self
                .transcripts
                .read(session_entity, |transcript| transcript.messages.is_empty())
            {
                session.insert(vmux_ecs::Loading);
            } else {
                session.remove::<vmux_ecs::Loading>();
            }
            if !prompt_title_inserted && !self.titles.contains(session_entity) {
                session.insert((
                    AgentConversationTitle(session_name.to_string()),
                    TitlePending,
                ));
            }
        } else {
            self.commands
                .entity(session_entity)
                .remove::<(AcpSessionId, vmux_ecs::Loading)>();
        }
        anchor
    }
}
