use std::time::Duration;

use vmux_api::protocol::{
    AgentCommandResult, AgentQueryResult, AgentRequest, AgentRequestId, ClientMessage, ProcessId,
    ServiceMessage,
};

use crate::service::ServiceConnection;

pub struct ServiceRpc {
    profile: Option<String>,
    timeout: Duration,
}

impl ServiceRpc {
    pub fn new(profile: Option<String>, timeout: Duration) -> Self {
        Self { profile, timeout }
    }

    pub async fn command(
        &self,
        request: AgentRequest,
        anchor: Option<ProcessId>,
    ) -> Result<AgentCommandResult, String> {
        let profile = self.profile.as_deref();
        let timeout = self.timeout;
        tokio::time::timeout(timeout, async {
            let connection = ServiceConnection::connect_for_profile(profile)
                .await
                .map_err(|error| format!("cannot connect to vmux_service: {error}"))?;
            Self::command_on(&connection, request, anchor, timeout).await
        })
        .await
        .map_err(|_| "timed out waiting for vmux_service response".to_string())?
    }

    pub async fn query(&self, query: AgentRequest) -> Result<AgentQueryResult, String> {
        let profile = self.profile.as_deref();
        let timeout = self.timeout;
        tokio::time::timeout(timeout, async {
            let connection = ServiceConnection::connect_for_profile(profile)
                .await
                .map_err(|error| format!("cannot connect to vmux_service: {error}"))?;
            Self::query_on(&connection, query, timeout).await
        })
        .await
        .map_err(|_| "timed out waiting for vmux_service query response".to_string())?
    }

    pub async fn command_on(
        connection: &ServiceConnection,
        request: AgentRequest,
        anchor: Option<ProcessId>,
        timeout: Duration,
    ) -> Result<AgentCommandResult, String> {
        let request_id = AgentRequestId::new();
        tokio::time::timeout(timeout, async {
            connection
                .send(&ClientMessage::AgentRequest {
                    request_id,
                    anchor,
                    request,
                })
                .await
                .map_err(|error| format!("cannot send agent command: {error}"))?;
            loop {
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
                    } if received == request_id => return Ok(result),
                    ServiceMessage::Error { message } => return Err(message),
                    _ => {}
                }
            }
        })
        .await
        .map_err(|_| "timed out waiting for vmux_service response".to_string())?
    }

    pub async fn query_on(
        connection: &ServiceConnection,
        query: AgentRequest,
        timeout: Duration,
    ) -> Result<AgentQueryResult, String> {
        let request_id = AgentRequestId::new();
        tokio::time::timeout(timeout, async {
            connection
                .send(&ClientMessage::AgentQuery { request_id, query })
                .await
                .map_err(|error| format!("cannot send query: {error}"))?;
            loop {
                let Some(message) = connection
                    .recv()
                    .await
                    .map_err(|error| format!("cannot read query response: {error}"))?
                else {
                    return Err("vmux_service disconnected".to_string());
                };
                match message {
                    ServiceMessage::AgentQueryResult(result) if result.request_id == request_id => {
                        return Ok(result);
                    }
                    ServiceMessage::Error { message } => return Err(message),
                    _ => {}
                }
            }
        })
        .await
        .map_err(|_| "timed out waiting for vmux_service query response".to_string())?
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::service::ServiceCodec;
    use tokio::io::BufReader;
    use vmux_api::protocol::{AgentListCommands, AgentPayload};

    #[tokio::test]
    async fn command_on_and_query_on_skip_unrelated_frames_and_return_matching_responses() {
        let dir = std::env::temp_dir().join(format!("vmx945-rpc-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let sock = dir.join("service.sock");
        let _ = std::fs::remove_file(&sock);
        let listener = tokio::net::UnixListener::bind(&sock).unwrap();

        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let (read_half, mut write_half) = stream.into_split();
            let mut reader = BufReader::new(read_half);

            let first = ServiceCodec::read_client(&mut reader)
                .await
                .unwrap()
                .unwrap();
            let ClientMessage::AgentRequest { request_id, .. } = first else {
                panic!("expected AgentRequest");
            };
            ServiceCodec::write_service(
                &mut write_half,
                &ServiceMessage::AgentCommandResult {
                    request_id: AgentRequestId::new(),
                    result: AgentCommandResult::Text("stale".into()),
                },
            )
            .await
            .unwrap();
            ServiceCodec::write_service(
                &mut write_half,
                &ServiceMessage::AgentCommandResult {
                    request_id,
                    result: AgentCommandResult::Text("matched".into()),
                },
            )
            .await
            .unwrap();

            let second = ServiceCodec::read_client(&mut reader)
                .await
                .unwrap()
                .unwrap();
            let ClientMessage::AgentQuery { request_id, .. } = second else {
                panic!("expected AgentQuery");
            };
            ServiceCodec::write_service(
                &mut write_half,
                &ServiceMessage::AgentQueryResult(AgentQueryResult {
                    request_id,
                    content: "query-ok".into(),
                    is_error: false,
                    image: None,
                }),
            )
            .await
            .unwrap();
        });

        let stream = crate::driver::service_socket::ServiceSocketDriver::connect(&sock)
            .await
            .unwrap();
        let peer = crate::service_peer::LocalPeer::inspect(&stream, None).unwrap();
        let (reader, writer) =
            crate::driver::service_socket::ServiceSocketDriver::into_split(stream);
        let connection = ServiceConnection::from_parts(peer, reader, writer);

        let timeout = Duration::from_secs(5);
        let cmd = ServiceRpc::command_on(
            &connection,
            AgentRequest::try_from(AgentPayload(&AgentListCommands)).unwrap(),
            None,
            timeout,
        )
        .await
        .unwrap();
        assert_eq!(cmd, AgentCommandResult::Text("matched".into()));

        let query = ServiceRpc::query_on(
            &connection,
            AgentRequest::try_from(AgentPayload(&AgentListCommands)).unwrap(),
            timeout,
        )
        .await
        .unwrap();
        assert_eq!(query.content, "query-ok");
        assert!(!query.is_error);

        server.await.unwrap();
        let _ = std::fs::remove_file(&sock);
        let _ = std::fs::remove_dir(&dir);
    }
}
