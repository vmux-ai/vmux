use std::path::PathBuf;

use bevy_ecs::prelude::*;
use vmux_api::PageIcon;
use vmux_api::protocol::AgentAttachment;
use vmux_contract::session::{ProviderKind, ProviderSessionId, SessionId};

#[derive(Bundle)]
pub(super) struct AcpAgentAttachment {
    pending: PendingAcpAgentAttachment,
    operation_name: Name,
    session: SessionTarget,
    stack: StackTarget,
    session_name: SessionName,
    agent_name: AgentName,
    agent_id: AcpId,
    session_id: SessionId,
    working_directory: WorkingDirectory,
    icon: AcpAttachmentIcon,
    resume: AcpResume,
}

impl
    From<(
        (Entity, Entity),
        String,
        String,
        String,
        String,
        PathBuf,
        Option<String>,
        Option<String>,
    )> for AcpAgentAttachment
{
    fn from(
        ((session, stack), agent_id, session_name, agent_name, sid, cwd, icon, resume): (
            (Entity, Entity),
            String,
            String,
            String,
            String,
            PathBuf,
            Option<String>,
            Option<String>,
        ),
    ) -> Self {
        Self {
            pending: PendingAcpAgentAttachment,
            operation_name: Name::new("Attach ACP agent"),
            session: SessionTarget(session),
            stack: StackTarget(stack),
            session_name: SessionName(session_name),
            agent_name: AgentName(agent_name),
            agent_id: AcpId(agent_id),
            session_id: SessionId(sid),
            working_directory: WorkingDirectory(cwd),
            icon: AcpAttachmentIcon(PageIcon::from(icon.unwrap_or_default())),
            resume: AcpResume(resume),
        }
    }
}

#[derive(Component)]
pub(super) struct PendingAcpAgentAttachment;

#[derive(Component)]
pub(super) struct SessionTarget(pub(super) Entity);

#[derive(Component)]
pub(super) struct StackTarget(pub(super) Entity);

#[derive(Component)]
pub(super) struct SessionName(pub(super) String);

#[derive(Component)]
pub(super) struct AgentName(pub(super) String);

#[derive(Component)]
pub(super) struct WorkingDirectory(pub(super) PathBuf);

#[derive(Component)]
pub(super) struct AcpId(pub(super) String);

#[derive(Component)]
pub(super) struct AcpAttachmentIcon(pub(super) PageIcon);

#[derive(Component)]
pub(super) struct AcpResume(pub(super) Option<String>);

impl
    From<(
        &str,
        Option<String>,
        bool,
        Option<(&ProviderKind, &ProviderSessionId)>,
    )> for AcpResume
{
    fn from(
        (agent_id, fallback, has_history, provider): (
            &str,
            Option<String>,
            bool,
            Option<(&ProviderKind, &ProviderSessionId)>,
        ),
    ) -> Self {
        if has_history && fallback.is_some() {
            return Self(fallback);
        }
        if let Some((kind, sid)) = provider
            && kind.0 == format!("acp:{agent_id}")
        {
            return Self(Some(sid.0.clone()));
        }
        Self(fallback)
    }
}

#[derive(Component)]
pub(super) struct DeferredAttachmentPrompt {
    pub(super) text: Option<String>,
    pub(super) attachments: Vec<AgentAttachment>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resumes_the_catalog_owner_using_its_original_conversation_id() {
        let sid = vmux_contract::session::ProviderSessionId("original-conversation".into());
        for (owner, has_history, expected) in [
            ("acp:codex-acp", false, "original-conversation"),
            ("acp:codex-acp", true, "attached-conversation"),
            ("acp:claude-acp", false, "attached-conversation"),
            ("codex", false, "attached-conversation"),
        ] {
            let kind = vmux_contract::session::ProviderKind(owner.into());
            let resume = AcpResume::from((
                "codex-acp",
                Some("attached-conversation".into()),
                has_history,
                Some((&kind, &sid)),
            ));
            assert_eq!(resume.0.as_deref(), Some(expected));
        }
    }
}
