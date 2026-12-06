#[cfg(feature = "bevy")]
use bevy_ecs::reflect::ReflectComponent;
#[cfg(feature = "bevy")]
use bevy_reflect::std_traits::ReflectDefault;
use serde::{Deserialize, Serialize};

pub use crate::prompt_media::InlineMediaQuery;
pub use crate::protocol::AgentAttachment;
use crate::protocol::AgentRunStatus;

use vmux_macro::string_id;

#[derive(Default)]
#[cfg_attr(
    feature = "bevy",
    derive(bevy_ecs::prelude::Component, bevy_reflect::Reflect)
)]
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

#[vmux_api::contract(Copy, Default, Eq)]
#[cfg_attr(
    feature = "bevy",
    derive(bevy_ecs::prelude::Component, bevy_reflect::Reflect)
)]
#[cfg_attr(feature = "bevy", reflect(Component))]
#[cfg_attr(feature = "bevy", type_path = "vmux_api")]
#[serde(rename_all = "snake_case")]
pub enum PlanItemStatus {
    #[default]
    Pending,
    InProgress,
    Completed,
    Cancelled,
}

#[vmux_api::contract(Copy, Eq)]
#[cfg_attr(
    feature = "bevy",
    derive(bevy_ecs::prelude::Component, bevy_reflect::Reflect)
)]
#[cfg_attr(feature = "bevy", reflect(Component))]
#[cfg_attr(feature = "bevy", type_path = "vmux_api")]
#[serde(rename_all = "snake_case")]
pub enum PlanItemPriority {
    High,
    Medium,
    Low,
}

#[vmux_api::contract(Default, Eq)]
pub struct PlanEntryUpdate {
    pub content: String,
    #[serde(default)]
    pub status: PlanItemStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub priority: Option<PlanItemPriority>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_item_id: Option<String>,
}

#[vmux_api::contract(Default, Eq)]
pub struct PlanItemSnapshot {
    pub id: String,
    pub content: String,
    pub order: u32,
    #[serde(default)]
    pub status: PlanItemStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub priority: Option<PlanItemPriority>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_item_id: Option<String>,
}

#[vmux_api::contract(Default, Eq)]
pub struct PlanSnapshot {
    pub id: String,
    pub revision: u64,
    pub updated_at: i64,
    #[serde(default)]
    pub provider: String,
    #[serde(default)]
    pub items: Vec<PlanItemSnapshot>,
}

#[vmux_api::contract(Default, Eq)]
#[cfg_attr(
    feature = "bevy",
    derive(bevy_ecs::prelude::Component, bevy_reflect::Reflect)
)]
#[cfg_attr(feature = "bevy", reflect(Component))]
#[cfg_attr(feature = "bevy", type_path = "vmux_api")]
pub struct PlanSummary {
    pub revision: u64,
    pub completed: u32,
    pub total: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current_item: Option<String>,
}

#[vmux_api::contract]
#[serde(rename_all = "snake_case")]
pub enum RemoteStatus {
    Idle,
    Streaming,
    Interrupted,
    Errored(String),
    Starting,
    AuthenticationRequired {
        #[allow(clippy::box_collection)]
        methods: Box<Vec<crate::protocol::AuthenticationMethod>>,
        pending: bool,
    },
}

impl From<&AgentRunStatus> for RemoteStatus {
    fn from(status: &AgentRunStatus) -> Self {
        match status {
            AgentRunStatus::Starting => Self::Starting,
            AgentRunStatus::AuthenticationRequired { methods, pending } => {
                Self::AuthenticationRequired {
                    methods: methods.clone(),
                    pending: *pending,
                }
            }
            AgentRunStatus::Idle => Self::Idle,
            AgentRunStatus::Streaming => Self::Streaming,
            AgentRunStatus::Interrupted => Self::Interrupted,
            AgentRunStatus::Errored(message) => Self::Errored(message.clone()),
        }
    }
}

#[vmux_api::contract]
pub struct RemoteApproval {
    pub call_id: String,
    pub name: String,
    pub args: crate::json::JsonValue,
}

#[vmux_api::contract]
pub struct RemoteMediaEntry {
    pub path: String,
    pub name: String,
    pub parent: String,
    pub mime_type: String,
    pub size: u64,
    pub is_dir: bool,
    pub preview_data_url: String,
}

#[vmux_api::contract]
pub struct RemoteSession {
    pub id: SessionId,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub title: String,
    pub name: String,
    pub runtime: String,
    pub model: Option<String>,
    pub cwd: String,
    pub status: RemoteStatus,
    pub approval: Option<RemoteApproval>,
    pub created_at_ms: u64,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum RemoteEvent {
    Session {
        session: Box<RemoteSession>,
    },
    Snapshot {
        session_id: SessionId,
        through_seq: u64,
        events: Vec<ConversationEvent>,
    },
    Delta {
        session_id: SessionId,
        text: String,
    },
    Status {
        status: RemoteStatus,
    },
    Approval {
        approval: Option<RemoteApproval>,
    },
}

impl RemoteEvent {
    pub fn from_shared(event: crate::protocol::SharedEvent) -> Option<Self> {
        match event {
            crate::protocol::SharedEvent::AgentDelta { sid, text } => Some(Self::Delta {
                session_id: SessionId::from(sid),
                text,
            }),
            crate::protocol::SharedEvent::AgentRunStatusChanged { status, .. } => {
                Some(Self::Status {
                    status: RemoteStatus::from(&status),
                })
            }
            crate::protocol::SharedEvent::AgentAwaitingApproval {
                call_id,
                name,
                args,
                ..
            } => Some(Self::Approval {
                approval: Some(RemoteApproval {
                    call_id,
                    name,
                    args,
                }),
            }),
            crate::protocol::SharedEvent::AgentApprovalResolved { .. } => {
                Some(Self::Approval { approval: None })
            }
            crate::protocol::SharedEvent::AgentMessagesSnapshot { sid, messages } => {
                let session_id = SessionId::from(sid);
                let events = ConversationEvent::from_messages(&session_id, 0, &messages);
                Some(Self::Snapshot {
                    session_id,
                    through_seq: events.len() as u64,
                    events,
                })
            }
            crate::protocol::SharedEvent::Session { session } => Some(Self::Session {
                session: Box::new(session),
            }),
            crate::protocol::SharedEvent::AcpAgentInfo { .. }
            | crate::protocol::SharedEvent::AcpWorkspaceChanged { .. } => None,
        }
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct CreatedChatReceipt {
    pub client_op_id: ClientOpId,
    pub session_id: SessionId,
}

impl CreatedChatReceipt {
    pub fn parse(expected_op_id: &ClientOpId, json: &str) -> Option<SessionId> {
        let receipt: Self = serde_json::from_str(json).ok()?;
        if receipt.client_op_id != *expected_op_id || receipt.session_id.as_str().trim().is_empty()
        {
            return None;
        }
        Some(receipt.session_id)
    }
}

#[vmux_api::contract(Default, Eq)]
pub struct ModelOptionEntry {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
pub struct RemoteModelState {
    pub models: Vec<ModelOptionEntry>,
    pub selected_id: String,
    pub effort_levels: Vec<String>,
    pub effort: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct PromptRequest {
    pub client_op_id: ClientOpId,
    pub text: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<AgentAttachment>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct NewChatRequest {
    pub client_op_id: ClientOpId,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_url: Option<String>,
}

#[vmux_api::contract]
pub struct RemoteAgent {
    pub id: String,
    pub name: String,
    pub url: String,
    #[serde(default)]
    pub icon: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ApprovalRequest {
    pub call_id: String,
    pub decision: crate::protocol::ApprovalDecision,
}

#[crate::ui_state(Default, Eq)]
pub struct SetupReadinessUiState {
    pub pending: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentSetupRoute(pub String);

impl AgentSetupRoute {
    pub fn parse(value: &str) -> Option<Self> {
        let route = crate::VmuxRoute::parse(value)?;
        if !route.is_host("start")
            || route.path_segments().collect::<Vec<_>>() != ["onboarding", "agent"]
            || route.fragment().is_some()
        {
            return None;
        }
        let mut fields = url::form_urlencoded::parse(route.query()?.as_bytes());
        let (name, agent) = fields.next()?;
        if name != "agent"
            || fields.next().is_some()
            || agent.is_empty()
            || agent.len() > 256
            || agent.chars().any(char::is_control)
        {
            return None;
        }
        Some(Self(agent.into_owned()))
    }

    pub fn url(&self) -> String {
        let mut url = url::Url::parse("vmux://start/onboarding/agent").expect("static setup URL");
        url.query_pairs_mut().append_pair("agent", &self.0);
        url.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agent_setup_urls_keep_agent_identifiers_inside_one_query_value() {
        let id = "agent/with?query&setup=0#fragment";
        let value = super::AgentSetupRoute(id.into()).url();
        let url = url::Url::parse(&value).unwrap();
        assert_eq!(url.scheme(), "vmux");
        assert_eq!(url.host_str(), Some("start"));
        assert_eq!(url.path(), "/onboarding/agent");
        assert_eq!(
            url.query_pairs().collect::<Vec<_>>(),
            [("agent".into(), id.into())]
        );
        assert!(url.fragment().is_none());
        assert_eq!(
            super::AgentSetupRoute::parse(&value),
            Some(super::AgentSetupRoute(id.into()))
        );
    }

    #[test]
    fn agent_setup_routes_reject_ambiguous_or_unbounded_selection() {
        for value in [
            "https://start/onboarding/agent?agent=codex",
            "vmux://sessions/inbox?agent=codex",
            "vmux://start/onboarding/agent",
            "vmux://start/onboarding/agent?agent=",
            "vmux://start/onboarding/agent?agent=codex&agent=claude",
            "vmux://start/onboarding/agent?agent=codex&other=value",
            "vmux://start/onboarding/agent?agent=codex#other",
            "vmux://start/onboarding/agent?agent=%00",
        ] {
            assert!(super::AgentSetupRoute::parse(value).is_none(), "{value}");
        }
        let value = super::AgentSetupRoute("a".repeat(257)).url();
        assert!(super::AgentSetupRoute::parse(&value).is_none());
    }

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
    fn new_chat_request_roundtrips() {
        let request = NewChatRequest {
            client_op_id: ClientOpId::new("op-1"),
            text: "start here".to_string(),
            agent_url: Some("vmux://sessions/?agent=claude".to_string()),
        };
        let json = serde_json::to_string(&request).unwrap();
        let back: NewChatRequest = serde_json::from_str(&json).unwrap();
        assert_eq!(back.text, request.text);
        assert_eq!(back.agent_url, request.agent_url);
    }

    #[test]
    fn prompt_request_deserializes_without_attachments() {
        let request: PromptRequest =
            serde_json::from_str(r#"{"client_op_id":"op-1","text":"hello"}"#).unwrap();
        assert_eq!(request.text, "hello");
        assert!(request.attachments.is_empty());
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

    #[test]
    fn created_chat_receipt_validates_op_id_and_session_id() {
        let op = ClientOpId::new("mobile:1:1");
        assert_eq!(
            CreatedChatReceipt::parse(
                &op,
                r#"{"client_op_id":"mobile:1:1","session_id":"sid-42"}"#
            ),
            Some(SessionId::new("sid-42"))
        );
        assert_eq!(
            CreatedChatReceipt::parse(
                &op,
                r#"{"client_op_id":"mobile:1:2","session_id":"sid-42"}"#
            ),
            None
        );
        assert_eq!(
            CreatedChatReceipt::parse(&op, r#"{"client_op_id":"mobile:1:1","session_id":"   "}"#),
            None
        );
    }

    #[test]
    fn remote_event_maps_shared_events() {
        assert_eq!(
            RemoteEvent::from_shared(crate::protocol::SharedEvent::AgentDelta {
                sid: "sid-1".into(),
                text: "hi".into(),
            }),
            Some(RemoteEvent::Delta {
                session_id: SessionId::new("sid-1"),
                text: "hi".into(),
            })
        );
        assert_eq!(
            RemoteEvent::from_shared(crate::protocol::SharedEvent::AcpWorkspaceChanged {
                sid: "sid-1".into(),
                name: "vmux".into(),
                branch: "main".into(),
                cwd: "/tmp".into(),
                workspace_cwd: "/tmp".into(),
            }),
            None
        );
    }
}
