pub use vmux_contract::session::run_state::{
    AgentTurnMeta, Authentication, Failure, FailureKind, Preparation, PreparationPhase,
    RunApproval, RunError, RunState,
};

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
