use std::fmt::Write;
use std::future::{Future, IntoFuture};
use std::pin::Pin;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::time::{Instant as TokioInstant, sleep};
use vmux_api::protocol::{
    AgentCommandResult, AgentPayload, AgentProcessRunCompletion, AgentReadProcessTranscript,
    AgentRequest, AgentRequestId, AgentRunCompletion, ClientMessage, ProcessId, ServiceMessage,
};
use vmux_transport::service::{
    ServiceConnect, ServiceConnection, ServiceConnectionRecv, ServiceConnectionSend,
};

use super::{AgentRun, AgentRunWithPlacementOverride};

pub(super) struct BlockingRun {
    pub(super) run: AgentRun,
    pub(super) placement_override: bool,
    pub(super) run_block_timeout: Duration,
    pub(super) profile: Option<String>,
}

impl IntoFuture for BlockingRun {
    type Output = Result<Value, String>;
    type IntoFuture = Pin<Box<dyn Future<Output = Self::Output> + Send>>;

    fn into_future(mut self) -> Self::IntoFuture {
        Box::pin(async move {
            let socket = vmux_profile::ServicePaths::from(self.profile.as_deref()).socket();
            let connection = ServiceConnect(&socket)
                .await
                .map_err(|error| format!("cannot connect to vmux_service: {error}"))?;
            let request_id = AgentRequestId::default();
            let mut token = String::with_capacity(32);
            for byte in request_id.0 {
                let _ = write!(&mut token, "{byte:02x}");
            }
            self.run.done_marker = Some(token.clone());
            let request = if self.placement_override {
                AgentRequest::try_from(AgentPayload(&AgentRunWithPlacementOverride(self.run)))
            } else {
                AgentRequest::try_from(AgentPayload(&self.run))
            }?;
            ServiceConnectionSend {
                connection: &connection,
                message: &ClientMessage::AgentRequest {
                    request_id,
                    anchor: None,
                    request,
                },
            }
            .await
            .map_err(|error| format!("cannot send run command: {error}"))?;

            let process_id = loop {
                let Some(message) = ServiceConnectionRecv(&connection)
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

            let process_id = process_id.parse::<ProcessId>().map_err(|_| {
                format!("run: service returned an invalid terminal id: {process_id}")
            })?;
            let session = BlockingRunSession {
                connection,
                process_id,
                token,
                run_block_timeout: self.run_block_timeout,
            };
            let (exit, timed_out, output) = session.await?;
            let mut text = format!("terminal: {process_id}\n");
            match exit {
                Some(code) => text.push_str(&format!("exit: {code}\n")),
                None if timed_out => text.push_str(&format!(
                    "note: still running after {}s; call read({process_id}) to read more\n",
                    self.run_block_timeout.as_secs()
                )),
                None => {}
            }
            text.push_str("output:\n");
            text.push_str(&output);
            Ok(json!({ "content": [{"type": "text", "text": text}] }))
        })
    }
}

struct AgentQuery<'a> {
    connection: &'a ServiceConnection,
    query: AgentRequest,
}

impl<'a> IntoFuture for AgentQuery<'a> {
    type Output = Result<Result<String, String>, String>;
    type IntoFuture = Pin<Box<dyn Future<Output = Self::Output> + Send + 'a>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let request_id = AgentRequestId::default();
            ServiceConnectionSend {
                connection: self.connection,
                message: &ClientMessage::AgentQuery {
                    request_id,
                    query: self.query,
                },
            }
            .await
            .map_err(|error| format!("cannot send query: {error}"))?;
            loop {
                let Some(message) = ServiceConnectionRecv(self.connection)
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
        })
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
}

impl IntoFuture for BlockingRunSession {
    type Output = Result<(Option<i32>, bool, String), String>;
    type IntoFuture = Pin<Box<dyn Future<Output = Self::Output> + Send>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let start = TokioInstant::now();
            let baseline_text =
                match AgentRequest::try_from(AgentPayload(&AgentReadProcessTranscript {
                    process_id: self.process_id,
                })) {
                    Ok(query) => AgentQuery {
                        connection: &self.connection,
                        query,
                    }
                    .await
                    .ok()
                    .and_then(Result::ok)
                    .unwrap_or_default(),
                    Err(_) => String::new(),
                };
            let deadline = start.checked_add(self.run_block_timeout);
            let materialize_deadline = start + Self::PROCESS_MATERIALIZE_TIMEOUT;
            let mut process_materialized = false;
            loop {
                let completion_query =
                    AgentRequest::try_from(AgentPayload(&AgentProcessRunCompletion {
                        process_id: self.process_id,
                    }))?;
                let result = match (AgentQuery {
                    connection: &self.connection,
                    query: completion_query,
                })
                .await?
                {
                    Ok(content) => serde_json::from_str::<AgentRunCompletion>(&content)
                        .map(Ok)
                        .map_err(|error| format!("cannot decode process completion: {error}"))?,
                    Err(error) => Err(error),
                };
                let materialized_now = result.is_ok();
                let allow_missing =
                    !process_materialized && TokioInstant::now() < materialize_deadline;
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
                if exit.is_some()
                    || deadline.is_some_and(|deadline| TokioInstant::now() >= deadline)
                {
                    let final_text =
                        match AgentRequest::try_from(AgentPayload(&AgentReadProcessTranscript {
                            process_id: self.process_id,
                        })) {
                            Ok(query) => AgentQuery {
                                connection: &self.connection,
                                query,
                            }
                            .await
                            .ok()
                            .and_then(Result::ok)
                            .unwrap_or_default(),
                            Err(_) => String::new(),
                        };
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
        })
    }
}
