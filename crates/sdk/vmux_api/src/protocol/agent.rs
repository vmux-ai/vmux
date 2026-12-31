use std::fmt;
use std::time::Duration;

use serde::de::DeserializeOwned;

use crate::ProcessId;
use crate::session::ClientOpId;

#[vmux_api::contract(Eq)]
pub struct AgentRequest {
    pub id: String,
    pub body: Vec<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AgentPayload<T>(pub T);

impl AgentRequest {
    pub const REQUEST_TIMEOUT: Duration = AGENT_REQUEST_TIMEOUT;
    pub const QUERY_TIMEOUT: Duration = AGENT_QUERY_TIMEOUT;
}

impl<T> TryFrom<AgentPayload<&T>> for AgentRequest
where
    T: crate::AgentRequestContract + serde::Serialize,
{
    type Error = String;

    fn try_from(payload: AgentPayload<&T>) -> Result<Self, Self::Error> {
        let body = serde_json::to_vec(payload.0).map_err(|error| error.to_string())?;
        Ok(Self {
            id: T::AGENT_ID.to_string(),
            body,
        })
    }
}

impl<T> TryFrom<&AgentRequest> for AgentPayload<Option<T>>
where
    T: crate::AgentRequestContract + DeserializeOwned,
{
    type Error = String;

    fn try_from(request: &AgentRequest) -> Result<Self, Self::Error> {
        if request.id != T::AGENT_ID {
            return Ok(Self(None));
        }
        serde_json::from_slice(&request.body)
            .map(|payload| Self(Some(payload)))
            .map_err(|error| error.to_string())
    }
}

#[cfg(test)]
mod request_tests {
    use super::*;
    use crate::bookmark::{BookmarkAddRequest, BookmarkRemoveRequest};

    #[test]
    fn bookmark_ui_payloads_keep_the_existing_agent_envelopes() {
        let legacy = AgentRequest {
            id: "remove@1".into(),
            body: br#"{"uuid":"saved-page"}"#.to_vec(),
        };
        let request = AgentPayload::<Option<BookmarkRemoveRequest>>::try_from(&legacy)
            .unwrap()
            .0
            .unwrap();
        assert_eq!(request.uuid, "saved-page");
        let encoded = AgentRequest::try_from(AgentPayload(&request)).unwrap();
        assert_eq!(encoded, legacy);
        assert!(
            AgentPayload::<Option<BookmarkAddRequest>>::try_from(&legacy)
                .unwrap()
                .0
                .is_none()
        );
        let add_envelope = AgentRequest {
            id: "add@1".into(),
            body: br#"{"metadata":{"title":"Saved","url":"https://saved.test","icon":"None","bg_color":null},"folder":null}"#.to_vec(),
        };
        let add = AgentPayload::<Option<BookmarkAddRequest>>::try_from(&add_envelope)
            .unwrap()
            .0
            .unwrap();
        assert_eq!(
            AgentRequest::try_from(AgentPayload(&add)).unwrap(),
            add_envelope
        );
        assert!(
            AgentPayload::<Option<BookmarkRemoveRequest>>::try_from(&add_envelope)
                .unwrap()
                .0
                .is_none()
        );
    }

    #[test]
    fn existing_agent_contracts_keep_their_selector_and_payload() {
        let request = AgentSelectModel {
            sid: "session".into(),
            model_id: "model".into(),
        };
        let encoded = AgentRequest::try_from(AgentPayload(&request)).unwrap();
        assert_eq!(encoded.id, "agent_select_model@1");
        assert_eq!(
            encoded.body,
            br#"{"sid":"session","model_id":"model"}"#.to_vec()
        );
        assert_eq!(
            AgentPayload::<Option<AgentSelectModel>>::try_from(&encoded)
                .unwrap()
                .0
                .unwrap(),
            request
        );
    }
}

#[vmux_api::contract(Copy, Eq, Hash)]
pub struct AgentRequestId(pub [u8; 16]);

impl Default for AgentRequestId {
    fn default() -> Self {
        Self(*uuid::Uuid::new_v4().as_bytes())
    }
}

impl fmt::Display for AgentRequestId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&uuid::Uuid::from_bytes(self.0), formatter)
    }
}

#[vmux_api::contract(Copy, Eq)]
pub enum FileTouchKind {
    Read,
    Edit,
}

#[vmux_api::contract(Eq)]
pub struct FileSearchMatch {
    pub path: String,
    pub line: u32,
    pub col: u32,
    pub end_col: u32,
    pub preview: String,
}

#[vmux_api::agent]
pub struct AgentNotify {
    pub title: Option<String>,
    pub body: Option<String>,
}

#[vmux_api::agent]
pub struct AgentFileTouched {
    pub anchor: ProcessId,
    pub path: String,
    pub line: Option<u32>,
    pub col: Option<u32>,
    pub end_col: Option<u32>,
    pub kind: FileTouchKind,
}

#[vmux_api::agent(Copy, Eq)]
pub struct AgentTurnEnded {
    pub anchor: ProcessId,
}

#[vmux_api::agent(Copy, Eq)]
pub struct AgentResumeInAcp {
    pub anchor: ProcessId,
}

#[vmux_api::agent]
pub struct AgentFileSearch {
    pub anchor: ProcessId,
    pub root: String,
    pub query: String,
    pub matches: Vec<FileSearchMatch>,
}

#[vmux_api::agent]
pub struct AgentNewChat {
    pub client_op_id: ClientOpId,
    pub prompt: String,
    pub agent_url: Option<String>,
}

#[vmux_api::agent(Copy, Eq)]
pub struct AgentListAgents;

#[vmux_api::agent(Copy, Eq)]
pub struct AgentListTeam;

#[vmux_api::agent]
pub struct AgentListModels {
    pub sid: String,
}

#[vmux_api::agent]
pub struct AgentSelectModel {
    pub sid: String,
    pub model_id: String,
}

#[vmux_api::agent]
pub struct AgentSetEffort {
    pub sid: String,
    pub level: String,
}

pub const AGENT_QUERY_TIMEOUT: Duration = Duration::from_secs(30);

pub const AGENT_REQUEST_TIMEOUT: Duration = Duration::from_secs(15);

#[vmux_api::contract]
pub enum AgentCommandResult {
    Ok,
    Text(String),
    Error(String),
}

#[vmux_api::contract(Copy, Eq, Default)]
pub enum ApprovalDecision {
    Allow,
    #[default]
    Deny,
    AllowAlways,
}

#[vmux_api::contract]
pub enum AgentRunStatus {
    Streaming,
    Idle,
    Interrupted,
    Errored(String),
    Starting,
    AuthenticationRequired {
        pending: bool,
        methods: Vec<AuthenticationMethod>,
    },
}

#[vmux_api::contract(Eq)]
pub struct AuthenticationMethod {
    pub id: String,
    pub name: String,
    pub description: String,
}

#[vmux_api::contract(Default, Eq)]
pub struct AgentAttachment {
    pub path: String,
    pub name: String,
    pub mime_type: String,
    pub size: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AgentPromptEnvelope<'a>(pub &'a str);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AgentDelegationEnvelope<'a>(pub &'a str);

impl<'a> From<AgentDelegationEnvelope<'a>> for Option<&'a str> {
    fn from(envelope: AgentDelegationEnvelope<'a>) -> Self {
        let body = envelope
            .0
            .trim()
            .strip_prefix("<codex_delegation>")?
            .strip_suffix("</codex_delegation>")?
            .trim();
        let (source, body) = body.split_once("</source_thread_id>")?;
        if source.strip_prefix("<source_thread_id>")?.trim().is_empty() {
            return None;
        }
        let input = body
            .trim()
            .strip_prefix("<input>")?
            .strip_suffix("</input>")?;
        if input.trim().is_empty() {
            return None;
        }
        Some(input)
    }
}

impl AgentPromptEnvelope<'_> {
    const PRIVATE_CONTEXT_PREFIX: &'static str = "<vmux_handoff_context>";
    const PRIVATE_CONTEXT_PROMPT_MARKER: &'static str = "\n\nCurrent user prompt:\n";
    const PRIVATE_CONTEXT_LENGTH_PREFIX: &'static str = "Context bytes: ";
    const PRIVATE_CONTEXT_CLOSING_TAG: &'static str = "\n</vmux_handoff_context>";
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AgentPromptComposition<'a>(pub &'a str, pub Option<&'a str>);

impl From<AgentPromptComposition<'_>> for String {
    fn from(input: AgentPromptComposition<'_>) -> Self {
        let AgentPromptComposition(display, context) = input;
        match context {
            Some(context) => format!(
                "{}\n{}{}\n{}{}{}{}",
                AgentPromptEnvelope::PRIVATE_CONTEXT_PREFIX,
                AgentPromptEnvelope::PRIVATE_CONTEXT_LENGTH_PREFIX,
                context.len(),
                context,
                AgentPromptEnvelope::PRIVATE_CONTEXT_CLOSING_TAG,
                AgentPromptEnvelope::PRIVATE_CONTEXT_PROMPT_MARKER,
                display,
            ),
            None => display.to_string(),
        }
    }
}

impl<'a> From<AgentPromptEnvelope<'a>> for Option<(&'a str, &'a str)> {
    fn from(envelope: AgentPromptEnvelope<'a>) -> Self {
        let body = Option::<&'a str>::from(PrivateContextBody(envelope.0))?;
        if let Some((length, rest)) = body.split_once('\n')
            && let Some(context_len) = length
                .strip_prefix(AgentPromptEnvelope::PRIVATE_CONTEXT_LENGTH_PREFIX)
                .and_then(|value| value.parse::<usize>().ok())
            && let Some(context) = rest.get(..context_len)
            && let Some(display) = rest
                .get(context_len..)?
                .strip_prefix(AgentPromptEnvelope::PRIVATE_CONTEXT_CLOSING_TAG)
                .and_then(|after| {
                    after.strip_prefix(AgentPromptEnvelope::PRIVATE_CONTEXT_PROMPT_MARKER)
                })
        {
            return Some((context, display));
        }
        let separator = format!(
            "{}{}",
            AgentPromptEnvelope::PRIVATE_CONTEXT_CLOSING_TAG,
            AgentPromptEnvelope::PRIVATE_CONTEXT_PROMPT_MARKER
        );
        body.rsplit_once(&separator)
    }
}

impl<'a> From<AgentPromptEnvelope<'a>> for Option<&'a str> {
    fn from(envelope: AgentPromptEnvelope<'a>) -> Self {
        Option::<(&'a str, &'a str)>::from(envelope).map(|(_, display)| display)
    }
}

impl From<AgentPromptEnvelope<'_>> for bool {
    fn from(envelope: AgentPromptEnvelope<'_>) -> Self {
        Option::<&str>::from(PrivateContextBody(envelope.0))
            .is_some_and(|body| body.contains(AgentPromptEnvelope::PRIVATE_CONTEXT_CLOSING_TAG))
    }
}

struct PrivateContextBody<'a>(&'a str);

impl<'a> From<PrivateContextBody<'a>> for Option<&'a str> {
    fn from(input: PrivateContextBody<'a>) -> Self {
        let start = input.0.find(AgentPromptEnvelope::PRIVATE_CONTEXT_PREFIX)?;
        input
            .0
            .get(start + AgentPromptEnvelope::PRIVATE_CONTEXT_PREFIX.len()..)?
            .strip_prefix('\n')
    }
}
