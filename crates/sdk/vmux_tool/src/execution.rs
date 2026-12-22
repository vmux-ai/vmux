use std::future::Future;
use std::pin::Pin;
use std::sync::Mutex;
use std::time::Duration;

use bevy_ecs::prelude::*;
use serde_json::{Value, json};
use vmux_api::protocol::AgentCommandResult;

pub type ToolExecutionFuture = Pin<Box<dyn Future<Output = Result<Value, String>> + Send>>;

#[derive(Component)]
pub struct ToolExecutionContext {
    pub run_block_timeout: Duration,
    pub profile: Option<String>,
}

impl ToolExecutionContext {
    pub fn new(run_block_timeout: Duration) -> Self {
        Self {
            run_block_timeout,
            profile: None,
        }
    }
}

#[derive(Component)]
#[allow(unknown_lints, vmux_ecs_ownership)]
pub struct AsyncToolExecution(pub Mutex<Option<ToolExecutionFuture>>);

impl AsyncToolExecution {
    pub fn new(future: impl Future<Output = Result<Value, String>> + Send + 'static) -> Self {
        Self(Mutex::new(Some(Box::pin(future))))
    }
}

pub struct ToolCommandOutput(pub AgentCommandResult);

impl TryFrom<ToolCommandOutput> for Value {
    type Error = String;

    fn try_from(output: ToolCommandOutput) -> Result<Self, Self::Error> {
        match output.0 {
            AgentCommandResult::Ok => Ok(json!({ "content": [{"type": "text", "text": "ok"}] })),
            AgentCommandResult::Text(text) => {
                Ok(json!({ "content": [{"type": "text", "text": text}] }))
            }
            AgentCommandResult::Error(message) => Err(message),
        }
    }
}
