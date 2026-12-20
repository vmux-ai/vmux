use bevy_ecs::prelude::{Component, Resource};
use std::time::Duration;

#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RunPlacementOverride(pub bool);

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[require(AgentTurnMeta)]
pub enum RunState {
    #[default]
    Idle,
    Streaming,
    AwaitingApproval,
    Errored,
}

#[derive(Component, Clone, Default)]
pub struct Preparation {
    pub phase: PreparationPhase,
    pub detail: String,
    pub percent: Option<u8>,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum PreparationPhase {
    #[default]
    Inactive,
    Preparing,
    Installing,
}

#[derive(Component, Clone, Default)]
pub struct Authentication {
    pub active: bool,
    pub methods: Vec<vmux_api::protocol::AuthenticationMethod>,
    pub pending: bool,
}

pub struct RunStateOps<'a>(pub &'a RunState);

impl RunStateOps<'_> {
    pub fn status(self) -> &'static str {
        match self.0 {
            RunState::Idle => "idle",
            RunState::Streaming => "streaming",
            RunState::AwaitingApproval => "awaiting",
            RunState::Errored => "errored",
        }
    }
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct RunApproval {
    pub call_id: String,
    pub name: String,
    pub args: serde_json::Value,
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct RunError(pub String);

pub struct Failure<'a>(pub &'a str);

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum FailureKind {
    Busy,
    MissingHistory,
    Connection,
    Setup,
    Other,
}

impl Failure<'_> {
    pub fn is_model_error(&self) -> bool {
        let message = self.0.to_ascii_lowercase();
        message.contains("invalid_model")
            || message.contains("invalid model")
            || message.contains("team_model_access_denied")
            || message.contains("model_not_found")
            || message.contains("model not found")
            || message.contains("not available for this api key")
    }

    pub fn provider_message(&self) -> Option<String> {
        let start = self.0.find('{')?;
        let end = self.0.rfind('}')?;
        if end <= start {
            return None;
        }
        let slice = self.0.get(start..=end)?;
        let parsed = serde_json::from_str::<serde_json::Value>(slice).ok()?;
        let text = parsed
            .get("error")
            .and_then(|error| error.get("message"))
            .or_else(|| parsed.get("message"))
            .and_then(serde_json::Value::as_str)?
            .trim();
        (!text.is_empty()).then(|| text.to_string())
    }

    pub fn needs_credentials(&self) -> bool {
        if self.is_model_error() {
            return false;
        }
        let message = self.0.to_ascii_lowercase();
        message.contains("authentication")
            || message.contains("api key")
            || message.contains("unauthorized")
            || message.contains("401")
    }

    pub fn kind(&self) -> FailureKind {
        if self.in_use() {
            return FailureKind::Busy;
        }
        if self.is_model_error() {
            return FailureKind::Other;
        }
        let message = self.0.to_ascii_lowercase();
        if message.contains("no rollout found") || message.contains("thread not found") {
            return FailureKind::MissingHistory;
        }
        if message.contains("timed out")
            || message.contains("timeout")
            || message.contains("connection refused")
            || message.contains("connection closed")
        {
            return FailureKind::Connection;
        }
        if message.contains("command not found")
            || message.contains("acp installation failed")
            || message.contains("acp setup cancelled")
            || message.contains("authentication")
            || message.contains("api key")
            || message.contains("unauthorized")
            || message.contains("401")
            || message.contains("not installed")
            || message.contains("unsupported version")
            || message.contains("package version")
        {
            return FailureKind::Setup;
        }
        FailureKind::Other
    }

    pub fn in_use(&self) -> bool {
        let message = self.0.to_ascii_lowercase();
        message.contains("thread_active_writer")
            || message.contains("already has an active writer")
            || message.contains("session is in use")
            || message.contains("session_busy")
            || message.contains("session is already open")
    }
}

#[derive(Component, Default)]
pub struct AgentTurnMeta {
    pub durations: Vec<u32>,
    pub turn_start: Option<Duration>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn active_writer_refusals_are_distinct_from_other_failures() {
        for (message, expected) in [
            (
                "Invalid request: {\"reason\":\"thread_active_writer\"}",
                true,
            ),
            ("thread abc already has an active writer", true),
            ("This Codex session is in use by another Codex client", true),
            ("session/load timed out", false),
            ("Session is already open: session-1", true),
            ("Invalid request: session_busy", true),
            ("Invalid request: unknown session", false),
        ] {
            assert_eq!(Failure(message).in_use(), expected, "{message}");
        }
    }

    #[test]
    fn failures_distinguish_recoverable_connections_from_missing_history() {
        for (message, kind) in [
            (
                "session/load failed: no rollout found for thread id abc",
                FailureKind::MissingHistory,
            ),
            ("session/load timed out", FailureKind::Connection),
            ("agent command not found", FailureKind::Setup),
            ("operation failed unexpectedly", FailureKind::Other),
        ] {
            assert!(Failure(message).kind() == kind, "{message}");
        }
    }

    #[test]
    fn default_is_idle() {
        assert!(matches!(RunState::default(), RunState::Idle));
    }

    #[test]
    fn errored_holds_message() {
        let error = RunError("oops".into());
        assert_eq!(error.0, "oops");
    }

    #[test]
    fn model_errors_extract_provider_message_without_misclassifying_as_setup() {
        let vibe = r#"API error occurred: Status 400. Body: {"object":"error","message":"Invalid model: glm-5-2","type":"invalid_model","code":"1500"}"#;
        assert!(Failure(vibe).kind() == FailureKind::Other);
        assert!(!Failure(vibe).needs_credentials());
        assert_eq!(
            Failure(vibe).provider_message().as_deref(),
            Some("Invalid model: glm-5-2")
        );

        let gemini = r#"{"error":{"message":"The requested model 'gemini-2.5-pro' is not available for this API key.","type":"team_model_access_denied","code":"403"}}"#;
        assert!(Failure(gemini).kind() == FailureKind::Other);
        assert!(!Failure(gemini).needs_credentials());
        assert_eq!(
            Failure(gemini).provider_message().as_deref(),
            Some("The requested model 'gemini-2.5-pro' is not available for this API key.")
        );
    }
}
