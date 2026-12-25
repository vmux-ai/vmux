pub use crate::prompt_media::InlineMediaQuery;
pub use crate::protocol::AgentAttachment;
pub use crate::session_plan::{
    PlanEntryUpdate, PlanItemPriority, PlanItemSnapshot, PlanItemStatus, PlanSnapshot, PlanSummary,
};
#[cfg(feature = "bevy")]
use bevy_ecs::reflect::ReflectComponent;
#[cfg(feature = "bevy")]
use bevy_reflect::std_traits::ReflectDefault;
pub use remote::{
    ApprovalRequest, CreatedChatReceipt, ModelOptionEntry, NewChatRequest, PromptRequest,
    RemoteAgent, RemoteApproval, RemoteEvent, RemoteMediaEntry, RemoteModelState, RemoteSession,
    RemoteStatus, SetupReadinessUiState,
};
pub use route::{ActiveTask, AgentSetupRoute, SessionManagerRoute, SessionRoute};

use vmux_macro::string_id;

mod remote;
mod route;

#[derive(Default)]
#[cfg_attr(
    feature = "bevy",
    derive(bevy_ecs::prelude::Component, bevy_reflect::Reflect)
)]
#[cfg_attr(feature = "bevy", component(immutable))]
#[cfg_attr(feature = "bevy", reflect(Component, Default))]
#[cfg_attr(feature = "bevy", type_path = "vmux_ecs")]
#[string_id]
pub struct SessionId(pub String);

#[cfg_attr(
    feature = "bevy",
    derive(bevy_ecs::prelude::Component, bevy_reflect::Reflect)
)]
#[cfg_attr(feature = "bevy", reflect(Component))]
#[cfg_attr(feature = "bevy", type_path = "vmux_api")]
#[string_id]
pub struct MemberId(pub String);

impl MemberId {
    pub fn local(session_id: &SessionId) -> Self {
        Self::new(format!("session:{}:member:local", session_id.as_str()))
    }

    pub fn agent(session_id: &SessionId) -> Self {
        Self::new(format!("session:{}:member:agent", session_id.as_str()))
    }
}

#[string_id]
pub struct EventId(pub String);

#[string_id]
pub struct ClientOpId(pub String);
#[vmux_api::contract(Copy, Eq)]
#[cfg_attr(
    feature = "bevy",
    derive(bevy_ecs::prelude::Component, bevy_reflect::Reflect)
)]
#[cfg_attr(feature = "bevy", reflect(Component))]
#[cfg_attr(feature = "bevy", type_path = "vmux_api")]
#[serde(rename_all = "snake_case")]
pub enum MemberRole {
    Owner,
    Participant,
    Observer,
}

#[vmux_api::contract(Copy, Eq)]
#[cfg_attr(
    feature = "bevy",
    derive(bevy_ecs::prelude::Component, bevy_reflect::Reflect)
)]
#[cfg_attr(feature = "bevy", reflect(Component))]
#[cfg_attr(feature = "bevy", type_path = "vmux_api")]
#[serde(rename_all = "snake_case")]
pub enum MemberKind {
    Human,
    Agent,
    System,
}

#[vmux_api::contract(Eq)]
pub struct Member {
    pub session_id: SessionId,
    pub member_id: MemberId,
    pub display_name: String,
    pub role: MemberRole,
    pub kind: MemberKind,
}

#[vmux_api::contract]
pub enum Message {
    User {
        text: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        attachments: Vec<AgentAttachment>,
    },
    Assistant {
        blocks: Vec<AssistantBlock>,
    },
    ToolResult {
        call_id: String,
        content: String,
        is_error: bool,
    },
}

#[vmux_api::contract]
pub struct ConversationEvent {
    pub event_id: EventId,
    pub session_id: SessionId,
    pub actor_id: MemberId,
    pub client_op_id: Option<ClientOpId>,
    pub server_seq: u64,
    pub created_at_ms: u64,
    pub reply_to: Option<EventId>,
    pub message: Message,
}

impl ConversationEvent {
    pub fn from_messages(
        session_id: &SessionId,
        created_at_ms: u64,
        messages: &[Message],
    ) -> Vec<Self> {
        Self::from_owned_messages(session_id, created_at_ms, messages.to_vec())
    }

    pub fn from_owned_messages(
        session_id: &SessionId,
        created_at_ms: u64,
        messages: Vec<Message>,
    ) -> Vec<Self> {
        let local_member = MemberId::local(session_id);
        let agent_member = MemberId::agent(session_id);
        let mut events = Vec::with_capacity(messages.len());
        let mut reply_to = None;
        for (index, message) in messages.into_iter().enumerate() {
            let server_seq = index as u64 + 1;
            let event_id = EventId::new(format!(
                "session:{}:event:{server_seq}",
                session_id.as_str()
            ));
            let is_user = matches!(message, Message::User { .. });
            events.push(Self {
                event_id: event_id.clone(),
                session_id: session_id.clone(),
                actor_id: if is_user {
                    local_member.clone()
                } else {
                    agent_member.clone()
                },
                client_op_id: None,
                server_seq,
                created_at_ms: created_at_ms.saturating_add(index as u64),
                reply_to: if is_user { None } else { reply_to.clone() },
                message,
            });
            if is_user {
                reply_to = Some(event_id);
            }
        }
        events
    }
}

impl Message {
    pub fn user(text: impl Into<String>) -> Self {
        Self::User {
            text: text.into(),
            attachments: Vec::new(),
        }
    }

    pub fn user_with_attachments(
        text: impl Into<String>,
        attachments: Vec<AgentAttachment>,
    ) -> Self {
        Self::User {
            text: text.into(),
            attachments,
        }
    }
}

#[vmux_api::contract(Copy, Eq)]
pub enum ToolKind {
    Read,
    Edit,
    Delete,
    Move,
    Search,
    Execute,
    Think,
    Fetch,
    SwitchMode,
    Other,
}

#[vmux_api::contract]
pub enum AssistantBlock {
    Text(String),
    Thinking(String),
    ToolUse {
        call_id: String,
        name: String,
        args: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        kind: Option<ToolKind>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        parent_call_id: Option<String>,
    },
    Subagent(Box<SubagentBlock>),
    Diff {
        call_id: String,
        path: String,
        old_text: Option<String>,
        new_text: String,
    },
    Plan {
        steps: Vec<PlanStep>,
    },
}

#[vmux_api::contract(Eq)]
pub struct SubagentBlock {
    pub call_id: String,
    pub provider: String,
    pub title: String,
    pub status: String,
    pub activity: String,
    pub agent_name: Option<String>,
    pub thread_id: Option<String>,
    pub parent_thread_id: Option<String>,
    pub child_thread_ids: Vec<String>,
    pub parent_call_id: Option<String>,
    pub prompt: Option<String>,
    pub model: Option<String>,
    pub reasoning_effort: Option<String>,
    pub raw_input: String,
}

#[vmux_api::contract(Eq)]
pub struct PlanStep {
    pub content: String,
    pub status: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_roundtrip() {
        let message = Message::user("hi");
        let json = serde_json::to_string(&message).unwrap();
        let back: Message = serde_json::from_str(&json).unwrap();
        assert_eq!(message, back);
        assert!(!json.contains("attachments"));
    }

    #[test]
    fn user_deserializes_legacy_message_without_attachments() {
        let message: Message = serde_json::from_str(r#"{"User":{"text":"hi"}}"#).unwrap();
        assert_eq!(message, Message::user("hi"));
    }

    #[test]
    fn assistant_blocks_roundtrip() {
        let message = Message::Assistant {
            blocks: vec![
                AssistantBlock::Text("hello".into()),
                AssistantBlock::ToolUse {
                    call_id: "abc".into(),
                    name: "list_spaces".into(),
                    args: "{}".to_string(),
                    parent_call_id: None,

                    kind: None,
                },
            ],
        };
        let json = serde_json::to_string(&message).unwrap();
        let back: Message = serde_json::from_str(&json).unwrap();
        assert_eq!(message, back);
    }

    #[test]
    fn tool_use_deserializes_without_parent_call_id() {
        let block: AssistantBlock =
            serde_json::from_str(r#"{"ToolUse":{"call_id":"abc","name":"run","args":"{}"}}"#)
                .unwrap();
        assert!(matches!(
            block,
            AssistantBlock::ToolUse {
                parent_call_id: None,
                ..
            }
        ));
    }

    #[test]
    fn inline_media_query_requires_an_open_token() {
        assert_eq!(
            InlineMediaQuery::parse("inspect @Pictures/scr"),
            Some(InlineMediaQuery {
                start: 8,
                query: "Pictures/scr",
            })
        );
        assert_eq!(InlineMediaQuery::parse("mail@example.com"), None);
        assert_eq!(InlineMediaQuery::parse("inspect @image.png next"), None);
    }
}
