use std::error::Error;
use std::fmt;
use std::path::PathBuf;
use std::time::Duration;

use tokio::time;
use vmux_api::protocol::{
    AgentCommandResult, AgentQueryResult, AgentRequest, AgentRequestId, ClientMessage, ProcessId,
    ServiceMessage,
};

use crate::service::ServiceConnection;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ServiceRpcError {
    Connect(String),
    SendCommand(String),
    SendQuery(String),
    RecvCommand(String),
    RecvQuery(String),
    Disconnected,
    CommandTimeout,
    QueryTimeout,
    Service(String),
}

impl fmt::Display for ServiceRpcError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Connect(detail) => write!(formatter, "cannot connect to vmux_service: {detail}"),
            Self::SendCommand(detail) => write!(formatter, "cannot send agent command: {detail}"),
            Self::SendQuery(detail) => write!(formatter, "cannot send query: {detail}"),
            Self::RecvCommand(detail) => {
                write!(formatter, "cannot read service response: {detail}")
            }
            Self::RecvQuery(detail) => write!(formatter, "cannot read query response: {detail}"),
            Self::Disconnected => formatter.write_str("vmux_service disconnected"),
            Self::CommandTimeout => {
                formatter.write_str("timed out waiting for vmux_service response")
            }
            Self::QueryTimeout => {
                formatter.write_str("timed out waiting for vmux_service query response")
            }
            Self::Service(message) => formatter.write_str(message),
        }
    }
}

impl Error for ServiceRpcError {}

pub struct ServiceRpc {
    socket: PathBuf,
    timeout: Duration,
}

impl ServiceRpc {
    pub fn new(socket: PathBuf, timeout: Duration) -> Self {
        Self { socket, timeout }
    }

    pub async fn command(
        &self,
        request: AgentRequest,
        anchor: Option<ProcessId>,
    ) -> Result<AgentCommandResult, ServiceRpcError> {
        time::timeout(self.timeout, async {
            let conn = ServiceConnection::connect(&self.socket)
                .await
                .map_err(|e| ServiceRpcError::Connect(e.to_string()))?;
            Self::command_on(&conn, request, anchor, self.timeout).await
        })
        .await
        .map_err(|_| ServiceRpcError::CommandTimeout)?
    }

    pub async fn query(&self, query: AgentRequest) -> Result<AgentQueryResult, ServiceRpcError> {
        time::timeout(self.timeout, async {
            let conn = ServiceConnection::connect(&self.socket)
                .await
                .map_err(|e| ServiceRpcError::Connect(e.to_string()))?;
            Self::query_on(&conn, query, self.timeout).await
        })
        .await
        .map_err(|_| ServiceRpcError::QueryTimeout)?
    }

    pub async fn command_on(
        connection: &ServiceConnection,
        request: AgentRequest,
        anchor: Option<ProcessId>,
        timeout: Duration,
    ) -> Result<AgentCommandResult, ServiceRpcError> {
        let request_id = AgentRequestId::new();
        let msg = ClientMessage::AgentRequest {
            request_id,
            anchor,
            request,
        };
        time::timeout(timeout, async {
            connection
                .send(&msg)
                .await
                .map_err(|e| ServiceRpcError::SendCommand(e.to_string()))?;
            loop {
                let message = connection
                    .recv()
                    .await
                    .map_err(|e| ServiceRpcError::RecvCommand(e.to_string()))?
                    .ok_or(ServiceRpcError::Disconnected)?;
                match message {
                    ServiceMessage::AgentCommandResult {
                        request_id: id,
                        result,
                    } if id == request_id => return Ok(result),
                    ServiceMessage::Error { message } => {
                        return Err(ServiceRpcError::Service(message));
                    }
                    _ => {}
                }
            }
        })
        .await
        .map_err(|_| ServiceRpcError::CommandTimeout)?
    }

    pub async fn query_on(
        connection: &ServiceConnection,
        query: AgentRequest,
        timeout: Duration,
    ) -> Result<AgentQueryResult, ServiceRpcError> {
        let request_id = AgentRequestId::new();
        let msg = ClientMessage::AgentQuery { request_id, query };
        time::timeout(timeout, async {
            connection
                .send(&msg)
                .await
                .map_err(|e| ServiceRpcError::SendQuery(e.to_string()))?;
            loop {
                let message = connection
                    .recv()
                    .await
                    .map_err(|e| ServiceRpcError::RecvQuery(e.to_string()))?
                    .ok_or(ServiceRpcError::Disconnected)?;
                match message {
                    ServiceMessage::AgentQueryResult(result) if result.request_id == request_id => {
                        return Ok(result);
                    }
                    ServiceMessage::Error { message } => {
                        return Err(ServiceRpcError::Service(message));
                    }
                    _ => {}
                }
            }
        })
        .await
        .map_err(|_| ServiceRpcError::QueryTimeout)?
    }
}

#[cfg(all(test, unix))]
mod tests {
    use std::env;
    use std::fs;
    use std::process;

    use tokio::io::BufReader;
    use tokio::net::UnixListener;
    use vmux_api::protocol::{AgentListCommands, AgentPayload};

    use super::*;
    use crate::platform::{SocketConnectFuture, SplitLocalSocket};
    use crate::service::ServiceCodec;

    #[tokio::test]
    async fn command_on_and_query_on_skip_unrelated_frames_and_return_matching_responses() {
        let dir = env::temp_dir().join(format!("vmx945-rpc-{}", process::id()));
        fs::create_dir_all(&dir).unwrap();
        let sock = dir.join("service.sock");
        let _ = fs::remove_file(&sock);
        let listener = UnixListener::bind(&sock).unwrap();

        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let (read_half, mut write_half) = stream.into_split();
            let mut reader = BufReader::new(read_half);

            let first = ServiceCodec::default()
                .read_client(&mut reader)
                .await
                .unwrap()
                .unwrap();
            let ClientMessage::AgentRequest { request_id, .. } = first else {
                panic!("expected AgentRequest");
            };
            ServiceCodec::default()
                .write_service(
                    &mut write_half,
                    &ServiceMessage::AgentCommandResult {
                        request_id: AgentRequestId::new(),
                        result: AgentCommandResult::Text("stale".into()),
                    },
                )
                .await
                .unwrap();
            ServiceCodec::default()
                .write_service(
                    &mut write_half,
                    &ServiceMessage::AgentCommandResult {
                        request_id,
                        result: AgentCommandResult::Text("matched".into()),
                    },
                )
                .await
                .unwrap();

            let second = ServiceCodec::default()
                .read_client(&mut reader)
                .await
                .unwrap()
                .unwrap();
            let ClientMessage::AgentQuery { request_id, .. } = second else {
                panic!("expected AgentQuery");
            };
            ServiceCodec::default()
                .write_service(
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

        let stream = SocketConnectFuture::from(sock.as_path()).0.await.unwrap();
        let peer = crate::service_peer::LocalPeer::inspect(&stream, None).unwrap();
        let SplitLocalSocket(reader, writer) = SplitLocalSocket::from(stream);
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
        let _ = fs::remove_file(&sock);
        let _ = fs::remove_dir(&dir);
    }
}
