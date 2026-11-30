use vmux_api::protocol::{AgentCommandResult, ServiceMessage};

pub(super) struct AgentContent {
    pub(super) content: String,
    pub(super) is_error: bool,
}

impl From<AgentCommandResult> for AgentContent {
    fn from(result: AgentCommandResult) -> Self {
        match result {
            AgentCommandResult::Ok => Self {
                content: "ok".to_string(),
                is_error: false,
            },
            AgentCommandResult::Text(content) => Self {
                content,
                is_error: false,
            },
            AgentCommandResult::Error(content) => Self {
                content,
                is_error: true,
            },
        }
    }
}

impl TryFrom<ServiceMessage> for AgentContent {
    type Error = ();

    fn try_from(message: ServiceMessage) -> Result<Self, Self::Error> {
        let ServiceMessage::AgentQueryResult(result) = message else {
            return Err(());
        };
        Ok(Self {
            content: result.content,
            is_error: result.is_error,
        })
    }
}
