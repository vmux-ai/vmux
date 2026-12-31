pub use crate::composer::ModelOptionEntry;

use serde::{Deserialize, Serialize};

use super::{ClientOpId, ConversationEvent, ConversationHistory, SessionId};
use crate::protocol::{AgentAttachment, AgentRunStatus};

#[vmux_api::contract]
#[serde(rename_all = "snake_case")]
pub enum RemoteStatus {
    Idle,
    Streaming,
    Interrupted,
    Errored(String),
    Starting,
    AuthenticationRequired {
        pending: bool,
        methods: Vec<crate::protocol::AuthenticationMethod>,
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

impl TryFrom<crate::protocol::SharedEvent> for RemoteEvent {
    type Error = ();

    fn try_from(event: crate::protocol::SharedEvent) -> Result<Self, Self::Error> {
        match event {
            crate::protocol::SharedEvent::AgentDelta { sid, text } => Ok(Self::Delta {
                session_id: SessionId::from(sid),
                text,
            }),
            crate::protocol::SharedEvent::AgentRunStatusChanged { status, .. } => {
                Ok(Self::Status {
                    status: RemoteStatus::from(&status),
                })
            }
            crate::protocol::SharedEvent::AgentAwaitingApproval {
                call_id,
                name,
                args,
                ..
            } => Ok(Self::Approval {
                approval: Some(RemoteApproval {
                    call_id,
                    name,
                    args,
                }),
            }),
            crate::protocol::SharedEvent::AgentApprovalResolved { .. } => {
                Ok(Self::Approval { approval: None })
            }
            crate::protocol::SharedEvent::AgentMessagesSnapshot { sid, messages } => {
                let session_id = SessionId::from(sid);
                let events = Vec::<ConversationEvent>::from(ConversationHistory(
                    &session_id,
                    0,
                    messages.as_slice(),
                ));
                Ok(Self::Snapshot {
                    session_id,
                    through_seq: events.len() as u64,
                    events,
                })
            }
            crate::protocol::SharedEvent::Session { session } => Ok(Self::Session {
                session: Box::new(session),
            }),
            crate::protocol::SharedEvent::AcpAgentInfo { .. }
            | crate::protocol::SharedEvent::AcpWorkspaceChanged { .. } => Err(()),
        }
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct CreatedChatReceipt {
    pub client_op_id: ClientOpId,
    pub session_id: SessionId,
}

impl TryFrom<(&ClientOpId, &str)> for CreatedChatReceipt {
    type Error = ();

    fn try_from((expected_op_id, json): (&ClientOpId, &str)) -> Result<Self, Self::Error> {
        let receipt: Self = serde_json::from_str(json).map_err(|_| ())?;
        if receipt.client_op_id != *expected_op_id || receipt.session_id.as_str().trim().is_empty()
        {
            return Err(());
        }
        Ok(receipt)
    }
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

#[cfg(test)]
mod tests {
    use super::*;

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
    fn created_chat_receipt_validates_op_id_and_session_id() {
        let op = ClientOpId::new("mobile:1:1");
        assert_eq!(
            CreatedChatReceipt::try_from((
                &op,
                r#"{"client_op_id":"mobile:1:1","session_id":"sid-42"}"#
            ))
            .map(|receipt| receipt.session_id)
            .ok(),
            Some(SessionId::new("sid-42"))
        );
        assert!(
            CreatedChatReceipt::try_from((
                &op,
                r#"{"client_op_id":"mobile:1:2","session_id":"sid-42"}"#
            ))
            .is_err()
        );
        assert!(
            CreatedChatReceipt::try_from((
                &op,
                r#"{"client_op_id":"mobile:1:1","session_id":"   "}"#
            ))
            .is_err()
        );
    }

    #[test]
    fn remote_event_maps_shared_events() {
        assert_eq!(
            RemoteEvent::try_from(crate::protocol::SharedEvent::AgentDelta {
                sid: "sid-1".into(),
                text: "hi".into(),
            }),
            Ok(RemoteEvent::Delta {
                session_id: SessionId::new("sid-1"),
                text: "hi".into(),
            })
        );
        assert!(
            RemoteEvent::try_from(crate::protocol::SharedEvent::AcpWorkspaceChanged {
                sid: "sid-1".into(),
                name: "vmux".into(),
                branch: "main".into(),
                cwd: "/tmp".into(),
                workspace_cwd: "/tmp".into(),
            })
            .is_err()
        );
    }
}
