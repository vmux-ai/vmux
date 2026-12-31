use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

use bevy_ecs::prelude::*;
use serde_json::{Value, json};
use vmux_api::protocol::AgentCommandResult;
use vmux_ecs::channel::{ChannelReceiver, ChannelSender};
use vmux_ecs::cli::CliWake;

pub type ToolExecutionFuture = Pin<Box<dyn Future<Output = Result<Value, String>> + Send>>;

#[derive(Component)]
pub struct ExecutionContext {
    pub run_block_timeout: Duration,
    pub profile: Option<String>,
}

#[derive(Component)]
pub struct AsyncToolExecution {
    pub task: vmux_ecs::AsyncTaskHandle,
    pub receiver: ChannelReceiver<Result<Value, String>>,
}

impl<F> TryFrom<(Option<&vmux_ecs::AsyncRuntime>, Option<&CliWake>, F)> for AsyncToolExecution
where
    F: Future<Output = Result<Value, String>> + Send + 'static,
{
    type Error = String;

    fn try_from(
        (runtime, wake, future): (Option<&vmux_ecs::AsyncRuntime>, Option<&CliWake>, F),
    ) -> Result<Self, Self::Error> {
        let Some(runtime) = runtime else {
            return Err("async runtime unavailable".into());
        };
        let (sender, receiver) = ChannelSender::unbounded();
        let wake = wake.cloned();
        let task = vmux_ecs::AsyncTaskHandle::from(runtime.spawn(async move {
            let result = future.await;
            let _ = sender.send(result);
            if let Some(wake) = wake {
                wake.0.unpark();
            }
        }));
        Ok(Self {
            task,
            receiver: receiver.0,
        })
    }
}

pub struct CommandOutput(pub AgentCommandResult);

impl TryFrom<CommandOutput> for Value {
    type Error = String;

    fn try_from(output: CommandOutput) -> Result<Self, Self::Error> {
        match output.0 {
            AgentCommandResult::Ok => Ok(json!({ "content": [{"type": "text", "text": "ok"}] })),
            AgentCommandResult::Text(text) => {
                Ok(json!({ "content": [{"type": "text", "text": text}] }))
            }
            AgentCommandResult::Error(message) => Err(message),
        }
    }
}
