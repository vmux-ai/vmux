use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use serde_json::{Value, json};
use vmux_api::protocol::AgentCommandResult;

pub type ToolExecutionFuture = Pin<Box<dyn Future<Output = Result<Value, String>> + Send>>;

#[derive(Component)]
pub struct ExecutionContext {
    pub run_block_timeout: Duration,
    pub profile: Option<String>,
}

impl ExecutionContext {
    pub fn new(run_block_timeout: Duration) -> Self {
        Self {
            run_block_timeout,
            profile: None,
        }
    }
}

#[derive(Component)]
pub struct AsyncToolExecution {
    pub task: vmux_ecs::TokioTask,
    pub receiver: vmux_ecs::channel::ChannelReceiver<Result<Value, String>>,
}

#[derive(SystemParam)]
pub struct Executor<'w> {
    runtime: Option<Res<'w, vmux_ecs::TokioRuntime>>,
    wake: Option<Res<'w, vmux_ecs::cli::CliWake>>,
}

impl Executor<'_> {
    pub fn spawn(
        &self,
        future: impl Future<Output = Result<Value, String>> + Send + 'static,
    ) -> AsyncToolExecution {
        let runtime = self
            .runtime
            .as_deref()
            .expect("TokioRuntime resource is required for AsyncToolExecution");
        let (sender, receiver) = vmux_ecs::channel::ChannelSender::unbounded();
        let wake = self.wake.as_deref().cloned();
        let task = vmux_ecs::TokioTask::spawn(runtime.as_ref(), async move {
            let result = future.await;
            let _ = sender.send(result);
            if let Some(wake) = wake {
                wake.0.unpark();
            }
        });
        AsyncToolExecution {
            task,
            receiver: receiver.0,
        }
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
