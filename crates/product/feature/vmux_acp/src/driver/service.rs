use std::sync::Arc;

use bevy_ecs::prelude::{Bundle, Component};
use tokio::runtime::Handle;
use tokio::sync::{broadcast, mpsc};
use vmux_api::protocol::{
    AgentProcessCommandExit, AgentProcessRunCompletion, AgentQueryResult, AgentReadProcessOutput,
    AgentReadProcessTranscript, AgentRequest, AgentRequestId, ServiceMessage,
};
use vmux_process::ProcessRuntime;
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

    pub(super) async fn process_response(
        self,
        request_id: AgentRequestId,
        request: &AgentRequest,
    ) -> Result<Option<ServiceMessage>, String> {
        if let Some(request) = request.decode::<AgentReadProcessOutput>()? {
            return Ok(Some(ServiceMessage::AgentQueryResult(
                AgentQueryResult::text(
                    request_id,
                    self.0.processes.output(request.process_id).await,
                ),
            )));
        }
        if let Some(request) = request.decode::<AgentReadProcessTranscript>()? {
            return Ok(Some(ServiceMessage::AgentQueryResult(
                AgentQueryResult::text(
                    request_id,
                    self.0.processes.transcript(request.process_id).await,
                ),
            )));
        }
        if let Some(request) = request.decode::<AgentProcessCommandExit>()? {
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
        if let Some(request) = request.decode::<AgentProcessRunCompletion>()? {
            let result = self
                .0
                .processes
                .run_completion(request.process_id)
                .await
                .map(|result| {
                    let token = result
                        .token
                        .map_or_else(|| "null".to_string(), |token| format!("\"{token}\""));
                    let exit = result
                        .exit
                        .map_or_else(|| "null".to_string(), |code| code.to_string());
                    format!("{{\"token\":{token},\"exit\":{exit}}}")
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
