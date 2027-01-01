use std::future::{Future, IntoFuture};
use std::pin::Pin;
use std::sync::Arc;

use bevy_ecs::prelude::Component;
use tokio::sync::{broadcast, mpsc, oneshot};
use vmux_api::protocol::{
    AgentCommandExit, AgentPayload, AgentProcessCommandExit, AgentProcessRunCompletion,
    AgentQueryResult, AgentReadProcessOutput, AgentReadProcessTranscript, AgentRequest,
    AgentRequestId, AgentResolveTarget, AgentRunCompletion, ClientMessage, ProcessId, ProcessInfo,
    ResolvedTarget, ServiceMessage,
};
use vmux_api::target::TargetSpec;
use vmux_process::{CaptureOptions, OutputText, Runtime, RuntimeCall, TranscriptText};
use vmux_transport::service::{
    ServiceProtocolConnection, ServiceProtocolHandle, StatelessProtocol,
};

use super::broker::{AgentBroker, DispatchQuery};
use super::connection::{AcpServiceConnection, DispatchServiceMessage};
use crate::acp::AcpSessions;

#[derive(Clone, Component)]
pub(crate) struct AcpService {
    pub(crate) sessions: AcpSessions,
    pub(crate) broker: AgentBroker,
    pub(crate) processes: Runtime,
    pub(crate) outbound: broadcast::Sender<ServiceMessage>,
}

impl From<AcpService> for ServiceProtocolHandle {
    fn from(service: AcpService) -> Self {
        Self(Arc::new(move |_local, outbound| {
            let (tx, mut rx) = mpsc::unbounded_channel::<(
                ClientMessage,
                oneshot::Sender<Result<(), ClientMessage>>,
            )>();
            let mut connection = AcpServiceConnection::from((service.clone(), outbound));
            tokio::spawn(async move {
                while let Some((message, reply)) = rx.recv().await {
                    let outcome = DispatchServiceMessage {
                        connection: &mut connection,
                        message,
                    }
                    .await;
                    let _ = reply.send(outcome);
                }
            });
            ServiceProtocolConnection::from(StatelessProtocol(move |message| {
                let tx = tx.clone();
                Box::pin(async move {
                    let (reply_tx, reply_rx) = oneshot::channel();
                    match tx.send((message, reply_tx)) {
                        Ok(()) => reply_rx.await.unwrap_or(Ok(())),
                        Err(send_err) => Err(send_err.0.0),
                    }
                })
            }))
        }))
    }
}

struct TargetResolver {
    broker: AgentBroker,
    processes: Runtime,
    raw_target: String,
}

impl IntoFuture for TargetResolver {
    type Output = Result<ProcessId, String>;
    type IntoFuture = Pin<Box<dyn Future<Output = Self::Output> + Send>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let raw_target = self.raw_target.as_str();
            let spec = TargetSpec::try_from(raw_target).map_err(|error| error.to_string())?;
            if let Some(pid) = Option::<ProcessId>::from(&spec) {
                return Ok(pid);
            }
            let resolve_query = AgentRequest::try_from(AgentPayload(&AgentResolveTarget {
                target: raw_target.to_string(),
            }))?;
            match (DispatchQuery {
                broker: self.broker,
                request_id: AgentRequestId::default(),
                query: resolve_query,
            })
            .await
            {
                Ok(ServiceMessage::AgentQueryResult(result)) => {
                    if result.is_error {
                        return Err(result.content);
                    }
                    let resolved: ResolvedTarget = serde_json::from_str(&result.content)
                        .map_err(|error| format!("invalid target resolution response: {error}"))?;
                    resolved
                        .process_id
                        .ok_or_else(|| format!("target '{raw_target}' has no terminal process"))
                }
                Ok(_) => Err("unexpected target resolution response".to_string()),
                Err(desktop_err) => {
                    if spec.window.is_none()
                        && spec.pane.is_none()
                        && let Some(key) = spec.session.as_deref()
                        && let Ok(processes) =
                            RuntimeCall::<Vec<ProcessInfo>>::from(&self.processes).await
                    {
                        if let Ok(pid) = key.parse::<u32>()
                            && let Some(found) = processes.iter().find(|proc| proc.pid == pid)
                        {
                            return Ok(found.id);
                        }
                        let matches: Vec<_> = processes
                            .iter()
                            .filter(|proc| proc.id.to_string().starts_with(key))
                            .collect();
                        if let [single] = matches.as_slice() {
                            return Ok(single.id);
                        }
                    }
                    Err(desktop_err)
                }
            }
        })
    }
}

pub(super) struct ProcessQuery<'a> {
    pub(super) broker: AgentBroker,
    pub(super) processes: Runtime,
    pub(super) request_id: AgentRequestId,
    pub(super) request: &'a AgentRequest,
}

impl<'a> IntoFuture for ProcessQuery<'a> {
    type Output = Result<Option<ServiceMessage>, String>;
    type IntoFuture = Pin<Box<dyn Future<Output = Self::Output> + Send + 'a>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let request_id = self.request_id;
            let request = self.request;
            if let Some(request) =
                AgentPayload::<Option<AgentReadProcessOutput>>::try_from(request)?.0
            {
                let process_id = match (request.process_id, request.target.as_deref()) {
                    (Some(pid), _) => Ok(pid),
                    (None, Some(raw_target)) => {
                        TargetResolver {
                            broker: self.broker,
                            processes: self.processes.clone(),
                            raw_target: raw_target.to_string(),
                        }
                        .await
                    }
                    (None, None) => Err("read_terminal requires process_id or target".to_string()),
                };
                let content = match process_id {
                    Ok(process_id) => {
                        let has_capture_options = request.start_line.is_some()
                            || request.end_line.is_some()
                            || request.escape_sequences
                            || request.join_lines
                            || request.alternate_screen;
                        if has_capture_options {
                            let opts = CaptureOptions {
                                start_line: request.start_line,
                                end_line: request.end_line,
                                escape_sequences: request.escape_sequences,
                                join_lines: request.join_lines,
                                alternate_screen: request.alternate_screen,
                            };
                            RuntimeCall::<String>::from((&self.processes, process_id, opts))
                                .await
                                .map_err(|e| e.to_string())
                        } else {
                            RuntimeCall::<String>::from((&self.processes, OutputText(process_id)))
                                .await
                                .map_err(|e| e.to_string())
                        }
                    }
                    Err(error) => Err(error),
                };
                return Ok(Some(ServiceMessage::AgentQueryResult(
                    AgentQueryResult::from((request_id, content)),
                )));
            }
            if let Some(request) =
                AgentPayload::<Option<AgentReadProcessTranscript>>::try_from(request)?.0
            {
                let res = RuntimeCall::<String>::from((
                    &self.processes,
                    TranscriptText(request.process_id),
                ))
                .await
                .map_err(|e| e.to_string());
                return Ok(Some(ServiceMessage::AgentQueryResult(
                    AgentQueryResult::from((request_id, res)),
                )));
            }
            if let Some(request) =
                AgentPayload::<Option<AgentProcessCommandExit>>::try_from(request)?.0
            {
                let result =
                    RuntimeCall::<AgentCommandExit>::from((&self.processes, request.process_id))
                        .await
                        .map(|r| {
                            let exit = r.exit.map_or_else(|| "null".to_string(), |c| c.to_string());
                            format!("{{\"seq\":{},\"exit\":{exit}}}", r.sequence)
                        })
                        .map_err(|e| e.to_string());
                return Ok(Some(ServiceMessage::AgentQueryResult(
                    AgentQueryResult::from((request_id, result)),
                )));
            }
            if let Some(request) =
                AgentPayload::<Option<AgentProcessRunCompletion>>::try_from(request)?.0
            {
                let result =
                    RuntimeCall::<AgentRunCompletion>::from((&self.processes, request.process_id))
                        .await
                        .map(|r| serde_json::json!({"token": r.token, "exit": r.exit}).to_string())
                        .map_err(|e| e.to_string());
                return Ok(Some(ServiceMessage::AgentQueryResult(
                    AgentQueryResult::from((request_id, result)),
                )));
            }
            Ok(None)
        })
    }
}

#[cfg(test)]
mod tests {
    use std::env;
    use std::task::Waker;
    use std::time::{Duration, Instant};

    use super::*;
    use crate::acp::{AcpSessionRuntime, AcpSessionWake, AcpWake};
    use bevy_app::{App, TaskPoolPlugin};
    use tokio::io;
    use tokio::runtime::Handle;
    use tokio::task;
    use vmux_process::RuntimeBundle;
    use vmux_transport::service::{
        ServiceClientRead, ServiceClientWrite, ServiceCodec, ServiceMessageRead,
        ServiceMessageWrite,
    };

    #[tokio::test]
    async fn checked_rebind_reports_a_correlated_failure_from_the_native_runtime() {
        let (wake, _wake_receiver) = mpsc::unbounded_channel();
        let _process_runtime = RuntimeBundle::from(wake.clone());
        let processes = _process_runtime.handle.0.clone();
        let waker = Waker::from(AcpWake(wake));
        let (sessions, receivers) = AcpSessions::open_with_waker(waker.clone());
        let native = (
            AcpSessionRuntime(Handle::current()),
            AcpSessionWake(waker),
            receivers,
        );
        let (outbound_tx, _) = broadcast::channel(128);
        let broker = AgentBroker::from((
            outbound_tx.clone(),
            Default::default(),
            Default::default(),
            Default::default(),
        ));
        let service = AcpService {
            sessions,
            broker,
            processes,
            outbound: outbound_tx,
        };
        let mut app = App::new();
        app.add_plugins((TaskPoolPlugin::default(), crate::service::AcpServicePlugin));
        app.world_mut().spawn((service.clone(), native));
        let (outbound, mut received) = mpsc::unbounded_channel();
        let mut connection = AcpServiceConnection::from((service, outbound));
        let request_id = AgentRequestId::default();
        let (mut client, mut server) = io::duplex(4096);
        ServiceClientWrite {
            codec: ServiceCodec::default(),
            writer: &mut client,
            message: &ClientMessage::RebindAcpWorkspaceWithReply {
                request_id,
                sid: "missing-session".into(),
                cwd: env::temp_dir().to_string_lossy().into_owned(),
            },
        }
        .await
        .unwrap();
        let request = ServiceClientRead {
            codec: ServiceCodec::default(),
            reader: &mut server,
        }
        .await
        .unwrap()
        .unwrap();
        let task = tokio::spawn(async move {
            DispatchServiceMessage {
                connection: &mut connection,
                message: request,
            }
            .await
            .unwrap();
        });
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            app.update();
            if let Ok(message) = received.try_recv() {
                ServiceMessageWrite {
                    codec: ServiceCodec::default(),
                    writer: &mut server,
                    message: &message,
                }
                .await
                .unwrap();
                let message = ServiceMessageRead {
                    codec: ServiceCodec::default(),
                    reader: &mut client,
                }
                .await
                .unwrap()
                .unwrap();
                let ServiceMessage::AcpWorkspaceRebindResult {
                    request_id: actual,
                    sid,
                    error,
                    ..
                } = message
                else {
                    panic!("checked rebind returned an uncorrelated response");
                };
                assert_eq!(actual, request_id);
                assert_eq!(sid, "missing-session");
                assert!(error.is_some_and(|error| error.contains("not found")));
                break;
            }
            assert!(
                Instant::now() < deadline,
                "native rebind did not return its failure"
            );
            task::yield_now().await;
        }
        task.await.unwrap();
    }
}
