use std::sync::Arc;

use bevy_ecs::prelude::{Bundle, Component};
use tokio::runtime::Handle;
use tokio::sync::{broadcast, mpsc};
use vmux_api::protocol::{
    AgentPayload, AgentProcessCommandExit, AgentProcessRunCompletion, AgentQueryResult,
    AgentReadProcessOutput, AgentReadProcessTranscript, AgentRequest, AgentRequestId,
    AgentResolveTarget, ProcessId, ResolvedTarget, ServiceMessage,
};
use vmux_api::target::TargetSpec;
use vmux_process::{CaptureOptions, ProcessRuntime};
use vmux_transport::service::{RemoteDriver, ServiceProtocolConnection, ServiceProtocolDriver};

use super::broker::AgentBroker;
use super::remote::AgentRemoteDriver;
use super::service_connection::AcpServiceConnection;
use crate::acp::AcpSessions;

#[derive(Clone, Component)]
pub(crate) struct AcpService {
    pub(super) sessions: AcpSessions,
    pub(super) broker: AgentBroker,
    pub(super) processes: ProcessRuntime,
    pub(super) outbound: broadcast::Sender<ServiceMessage>,
}

pub(crate) struct AcpServiceOps<'a>(pub(crate) &'a AcpService);

impl AcpService {
    pub(crate) fn new(
        runtime: Handle,
        wake: mpsc::UnboundedSender<()>,
        processes: ProcessRuntime,
    ) -> (Self, impl Bundle) {
        let (sessions, session_runtime) = AcpSessions::new(runtime, wake);
        let (outbound, _) = broadcast::channel(128);
        let broker = AgentBroker::new(
            outbound.clone(),
            Default::default(),
            Default::default(),
            Default::default(),
        );
        (
            Self {
                sessions,
                broker,
                processes,
                outbound,
            },
            session_runtime,
        )
    }
}

impl<'a> AcpServiceOps<'a> {
    fn connection(self, outbound: mpsc::UnboundedSender<ServiceMessage>) -> AcpServiceConnection {
        AcpServiceConnection::new(self.0.clone(), outbound)
    }

    pub(crate) fn remote_driver(
        self,
        wake: mpsc::UnboundedSender<()>,
    ) -> (Arc<dyn RemoteDriver>, crate::remote::Inbox) {
        let (driver, inbox) = AgentRemoteDriver::new(self.0.sessions.clone(), wake);
        (Arc::new(driver), inbox)
    }

    pub(crate) fn sessions(self) -> &'a AcpSessions {
        &self.0.sessions
    }

    pub(crate) fn broker(self) -> &'a AgentBroker {
        &self.0.broker
    }

    async fn resolve_target_process(&self, raw_target: &str) -> Result<ProcessId, String> {
        let spec = TargetSpec::parse(raw_target)?;
        if let Some(pid) = spec.bare_process_id() {
            return Ok(pid);
        }
        let resolve_query = AgentRequest::try_from(AgentPayload(&AgentResolveTarget {
            target: raw_target.to_string(),
        }))?;
        match self
            .0
            .broker
            .query(AgentRequestId::new(), resolve_query)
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
                    && let Ok(processes) = self.0.processes.list().await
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
    }

    pub(super) async fn process_response(
        self,
        request_id: AgentRequestId,
        request: &AgentRequest,
    ) -> Result<Option<ServiceMessage>, String> {
        if let Some(request) = AgentPayload::<Option<AgentReadProcessOutput>>::try_from(request)?.0
        {
            let process_id = match (request.process_id, request.target.as_deref()) {
                (Some(pid), _) => Ok(pid),
                (None, Some(raw_target)) => self.resolve_target_process(raw_target).await,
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
                        self.0
                            .processes
                            .capture(
                                process_id,
                                CaptureOptions {
                                    start_line: request.start_line,
                                    end_line: request.end_line,
                                    escape_sequences: request.escape_sequences,
                                    join_lines: request.join_lines,
                                    alternate_screen: request.alternate_screen,
                                },
                            )
                            .await
                    } else {
                        self.0.processes.output(process_id).await
                    }
                }
                Err(error) => Err(error),
            };
            return Ok(Some(ServiceMessage::AgentQueryResult(
                AgentQueryResult::text(request_id, content),
            )));
        }
        if let Some(request) =
            AgentPayload::<Option<AgentReadProcessTranscript>>::try_from(request)?.0
        {
            return Ok(Some(ServiceMessage::AgentQueryResult(
                AgentQueryResult::text(
                    request_id,
                    self.0.processes.transcript(request.process_id).await,
                ),
            )));
        }
        if let Some(request) = AgentPayload::<Option<AgentProcessCommandExit>>::try_from(request)?.0
        {
            let result = self
                .0
                .processes
                .command_exit(request.process_id)
                .await
                .map(|result| {
                    let exit = result
                        .exit
                        .map_or_else(|| "null".to_string(), |code| code.to_string());
                    format!("{{\"seq\":{},\"exit\":{exit}}}", result.sequence)
                });
            return Ok(Some(ServiceMessage::AgentQueryResult(
                AgentQueryResult::text(request_id, result),
            )));
        }
        if let Some(request) =
            AgentPayload::<Option<AgentProcessRunCompletion>>::try_from(request)?.0
        {
            let result = self
                .0
                .processes
                .run_completion(request.process_id)
                .await
                .map(|result| {
                    serde_json::json!({
                        "token": result.token,
                        "exit": result.exit,
                    })
                    .to_string()
                });
            return Ok(Some(ServiceMessage::AgentQueryResult(
                AgentQueryResult::text(request_id, result),
            )));
        }
        Ok(None)
    }
}

impl ServiceProtocolDriver for AcpService {
    fn connect(
        &self,
        outbound: mpsc::UnboundedSender<ServiceMessage>,
    ) -> Box<dyn ServiceProtocolConnection> {
        Box::new(AcpServiceOps(self).connection(outbound))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_app::{App, TaskPoolPlugin};
    use vmux_api::protocol::ClientMessage;

    #[tokio::test]
    async fn checked_rebind_reports_a_correlated_failure_from_the_native_runtime() {
        let (wake, _wake_receiver) = mpsc::unbounded_channel();
        let (processes, _process_runtime) = ProcessRuntime::new(wake.clone());
        let (service, native) = AcpService::new(Handle::current(), wake, processes);
        let mut app = App::new();
        app.add_plugins((TaskPoolPlugin::default(), crate::service::AcpServicePlugin));
        app.world_mut().spawn((service.clone(), native));
        let (outbound, mut received) = mpsc::unbounded_channel();
        let mut connection = AcpServiceOps(&service).connection(outbound);
        let request_id = AgentRequestId::new();
        let (mut client, mut server) = tokio::io::duplex(4096);
        vmux_transport::service::ServiceCodec::write_client(
            &mut client,
            &ClientMessage::RebindAcpWorkspaceWithReply {
                request_id,
                sid: "missing-session".into(),
                cwd: std::env::temp_dir().to_string_lossy().into_owned(),
            },
        )
        .await
        .unwrap();
        let request = vmux_transport::service::ServiceCodec::read_client(&mut server)
            .await
            .unwrap()
            .unwrap();
        let task = tokio::spawn(async move {
            ServiceProtocolConnection::dispatch(&mut connection, request)
                .await
                .unwrap();
        });
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            app.update();
            if let Ok(message) = received.try_recv() {
                vmux_transport::service::ServiceCodec::write_service(&mut server, &message)
                    .await
                    .unwrap();
                let message = vmux_transport::service::ServiceCodec::read_service(&mut client)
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
                std::time::Instant::now() < deadline,
                "native rebind did not return its failure"
            );
            tokio::task::yield_now().await;
        }
        task.await.unwrap();
    }
}
