use std::fmt::Write;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::time::{Instant as TokioInstant, sleep};
use vmux_api::protocol::{
    AgentCommandResult, AgentPayload, AgentProcessRunCompletion, AgentReadProcessTranscript,
    AgentRequest, AgentRequestId, AgentRunCompletion, ClientMessage, ProcessId, ServiceMessage,
};
use vmux_transport::service::ServiceConnection;

use super::{AgentRun, AgentRunWithPlacementOverride};

pub(super) struct BlockingRun {
    pub(super) run: AgentRun,
    pub(super) placement_override: bool,
    pub(super) run_block_timeout: Duration,
    pub(super) profile: Option<String>,
}

impl BlockingRun {
    pub(super) async fn execute(mut self) -> Result<Value, String> {
        let socket = vmux_profile::ServicePaths::from(self.profile.as_deref()).socket();
        let connection = ServiceConnection::connect(&socket)
            .await
            .map_err(|error| format!("cannot connect to vmux_service: {error}"))?;
        let request_id = AgentRequestId::new();
        let token = Self::done_token(request_id);
        self.run.done_marker = Some(token.clone());
        let request = if self.placement_override {
            AgentRequest::try_from(AgentPayload(&AgentRunWithPlacementOverride(self.run)))
        } else {
            AgentRequest::try_from(AgentPayload(&self.run))
        }?;
        connection
            .send(&ClientMessage::AgentRequest {
                request_id,
                anchor: None,
                request,
            })
            .await
            .map_err(|error| format!("cannot send run command: {error}"))?;

        let process_id = loop {
            let Some(message) = connection
                .recv()
                .await
                .map_err(|error| format!("cannot read service response: {error}"))?
            else {
                return Err("vmux_service disconnected".to_string());
            };
            match message {
                ServiceMessage::AgentCommandResult {
                    request_id: received,
                    result,
                } if received == request_id => match result {
                    AgentCommandResult::Text(process_id) => break process_id,
                    AgentCommandResult::Error(message) => return Err(message),
                    other => return Err(format!("run: unexpected result: {other:?}")),
                },
                ServiceMessage::Error { message } => return Err(message),
                _ => {}
            }
        };

        let process_id = process_id
            .parse::<ProcessId>()
            .map_err(|_| format!("run: service returned an invalid terminal id: {process_id}"))?;
        let session = BlockingRunSession {
            connection,
            process_id,
            token,
            run_block_timeout: self.run_block_timeout,
        };
        let (exit, timed_out, output) = session.wait().await?;
        Ok(Self::result_json(
            &process_id.to_string(),
            exit,
            &output,
            timed_out,
            self.run_block_timeout,
        ))
    }

    fn done_token(request_id: AgentRequestId) -> String {
        let mut token = String::with_capacity(32);
        for byte in request_id.0 {
            let _ = write!(&mut token, "{byte:02x}");
        }
        token
    }

    fn result_json(
        process_id: &str,
        exit: Option<i32>,
        output: &str,
        timed_out: bool,
        run_block_timeout: Duration,
    ) -> Value {
        let mut text = format!("terminal: {process_id}\n");
        match exit {
            Some(code) => text.push_str(&format!("exit: {code}\n")),
            None if timed_out => text.push_str(&format!(
                "note: still running after {}s; call read({process_id}) to read more\n",
                run_block_timeout.as_secs()
            )),
            None => {}
        }
        text.push_str("output:\n");
        text.push_str(output);
        json!({ "content": [{"type": "text", "text": text}] })
    }
}

struct BlockingRunSession {
    connection: ServiceConnection,
    process_id: ProcessId,
    token: String,
    run_block_timeout: Duration,
}

impl BlockingRunSession {
    const PROCESS_MATERIALIZE_TIMEOUT: Duration = Duration::from_secs(2);
    const POLL_INTERVAL: Duration = Duration::from_millis(200);

    async fn wait(&self) -> Result<(Option<i32>, bool, String), String> {
        let start = TokioInstant::now();
        let baseline_text = self.read_full_text().await;
        let deadline = start.checked_add(self.run_block_timeout);
        let materialize_deadline = start + Self::PROCESS_MATERIALIZE_TIMEOUT;
        let mut process_materialized = false;
        loop {
            let result = self.completion().await?;
            let materialized_now = result.is_ok();
            let allow_missing = !process_materialized && TokioInstant::now() < materialize_deadline;
            let exit = match result {
                Ok(AgentRunCompletion {
                    token: Some(done_token),
                    exit: Some(exit),
                }) if done_token == self.token => Some(exit),
                Ok(_) => None,
                Err(message)
                    if allow_missing
                        && message == format!("process not found: {}", self.process_id) =>
                {
                    None
                }
                Err(message) => return Err(message),
            };
            process_materialized |= materialized_now;
            if exit.is_some() || deadline.is_some_and(|deadline| TokioInstant::now() >= deadline) {
                let final_text = self.read_full_text().await;
                let output = final_text
                    .strip_prefix(&baseline_text)
                    .unwrap_or(&final_text)
                    .trim_matches('\n')
                    .trim_end()
                    .to_string();
                return Ok((exit, exit.is_none(), output));
            }
            sleep(Self::POLL_INTERVAL).await;
        }
    }

    async fn agent_query(&self, query: AgentRequest) -> Result<Result<String, String>, String> {
        let request_id = AgentRequestId::new();
        self.connection
            .send(&ClientMessage::AgentQuery { request_id, query })
            .await
            .map_err(|error| format!("cannot send query: {error}"))?;
        loop {
            let Some(message) = self
                .connection
                .recv()
                .await
                .map_err(|error| format!("cannot read query response: {error}"))?
            else {
                return Err("vmux_service disconnected".to_string());
            };
            match message {
                ServiceMessage::AgentQueryResult(result) if result.request_id == request_id => {
                    return if result.is_error {
                        Ok(Err(result.content))
                    } else {
                        Ok(Ok(result.content))
                    };
                }
                ServiceMessage::Error { message } => return Err(message),
                _ => {}
            }
        }
    }

    async fn completion(&self) -> Result<Result<AgentRunCompletion, String>, String> {
        let query = AgentRequest::try_from(AgentPayload(&AgentProcessRunCompletion {
            process_id: self.process_id,
        }))?;
        match self.agent_query(query).await? {
            Ok(content) => serde_json::from_str(&content)
                .map(Ok)
                .map_err(|error| format!("cannot decode process completion: {error}")),
            Err(error) => Ok(Err(error)),
        }
    }

    async fn read_full_text(&self) -> String {
        let Ok(query) = AgentRequest::try_from(AgentPayload(&AgentReadProcessTranscript {
            process_id: self.process_id,
        })) else {
            return String::new();
        };
        self.agent_query(query)
            .await
            .ok()
            .and_then(Result::ok)
            .unwrap_or_default()
    }
}
