use std::error::Error;
use std::fmt;
use std::future::{Future, IntoFuture};
use std::path::PathBuf;
use std::pin::Pin;
use std::time::Duration;

use tokio::time;
use vmux_api::protocol::{
    AgentCommandResult, AgentQueryResult, AgentRequest, AgentRequestId, ClientMessage, ProcessId,
    ServiceMessage,
};

use crate::service::{
    ServiceConnect, ServiceConnection, ServiceConnectionRecv, ServiceConnectionSend,
};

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
    pub socket: PathBuf,
    pub timeout: Duration,
}

pub struct ServiceRpcCommand<'a> {
    pub rpc: &'a ServiceRpc,
    pub request: AgentRequest,
    pub anchor: Option<ProcessId>,
}

impl<'a> IntoFuture for ServiceRpcCommand<'a> {
    type Output = Result<AgentCommandResult, ServiceRpcError>;
    type IntoFuture = Pin<Box<dyn Future<Output = Self::Output> + Send + 'a>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            time::timeout(self.rpc.timeout, async {
                let conn = ServiceConnect(&self.rpc.socket)
                    .await
                    .map_err(|e| ServiceRpcError::Connect(e.to_string()))?;
                ServiceRpcConnectionCommand {
                    connection: &conn,
                    request: self.request,
                    anchor: self.anchor,
                    timeout: self.rpc.timeout,
                }
                .await
            })
            .await
            .map_err(|_| ServiceRpcError::CommandTimeout)?
        })
    }
}

pub struct ServiceRpcQuery<'a> {
    pub rpc: &'a ServiceRpc,
    pub query: AgentRequest,
}

impl<'a> IntoFuture for ServiceRpcQuery<'a> {
    type Output = Result<AgentQueryResult, ServiceRpcError>;
    type IntoFuture = Pin<Box<dyn Future<Output = Self::Output> + Send + 'a>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            time::timeout(self.rpc.timeout, async {
                let conn = ServiceConnect(&self.rpc.socket)
                    .await
                    .map_err(|e| ServiceRpcError::Connect(e.to_string()))?;
                ServiceRpcConnectionQuery {
                    connection: &conn,
                    query: self.query,
                    timeout: self.rpc.timeout,
                }
                .await
            })
            .await
            .map_err(|_| ServiceRpcError::QueryTimeout)?
        })
    }
}

pub struct ServiceRpcConnectionCommand<'a> {
    pub connection: &'a ServiceConnection,
    pub request: AgentRequest,
    pub anchor: Option<ProcessId>,
    pub timeout: Duration,
}

impl<'a> IntoFuture for ServiceRpcConnectionCommand<'a> {
    type Output = Result<AgentCommandResult, ServiceRpcError>;
    type IntoFuture = Pin<Box<dyn Future<Output = Self::Output> + Send + 'a>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let request_id = AgentRequestId::default();
            let msg = ClientMessage::AgentRequest {
                request_id,
                anchor: self.anchor,
                request: self.request,
            };
            time::timeout(self.timeout, async {
                ServiceConnectionSend {
                    connection: self.connection,
                    message: &msg,
                }
                .await
                .map_err(|e| ServiceRpcError::SendCommand(e.to_string()))?;
                loop {
                    let message = ServiceConnectionRecv(self.connection)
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
        })
    }
}

pub struct ServiceRpcConnectionQuery<'a> {
    pub connection: &'a ServiceConnection,
    pub query: AgentRequest,
    pub timeout: Duration,
}

impl<'a> IntoFuture for ServiceRpcConnectionQuery<'a> {
    type Output = Result<AgentQueryResult, ServiceRpcError>;
    type IntoFuture = Pin<Box<dyn Future<Output = Self::Output> + Send + 'a>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let request_id = AgentRequestId::default();
            let msg = ClientMessage::AgentQuery {
                request_id,
                query: self.query,
            };
            time::timeout(self.timeout, async {
                ServiceConnectionSend {
                    connection: self.connection,
                    message: &msg,
                }
                .await
                .map_err(|e| ServiceRpcError::SendQuery(e.to_string()))?;
                loop {
                    let message = ServiceConnectionRecv(self.connection)
                        .await
                        .map_err(|e| ServiceRpcError::RecvQuery(e.to_string()))?
                        .ok_or(ServiceRpcError::Disconnected)?;
                    match message {
                        ServiceMessage::AgentQueryResult(result)
                            if result.request_id == request_id =>
                        {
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
        })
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
    use crate::service::{ServiceClientRead, ServiceCodec, ServiceMessageWrite};
    use crate::service_peer::LocalPeer;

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

            let first = ServiceClientRead {
                codec: ServiceCodec::default(),
                reader: &mut reader,
            }
            .await
            .unwrap()
            .unwrap();
            let ClientMessage::AgentRequest { request_id, .. } = first else {
                panic!("expected AgentRequest");
            };
            ServiceMessageWrite {
                codec: ServiceCodec::default(),
                writer: &mut write_half,
                message: &ServiceMessage::AgentCommandResult {
                    request_id: AgentRequestId::default(),
                    result: AgentCommandResult::Text("stale".into()),
                },
            }
            .await
            .unwrap();
            ServiceMessageWrite {
                codec: ServiceCodec::default(),
                writer: &mut write_half,
                message: &ServiceMessage::AgentCommandResult {
                    request_id,
                    result: AgentCommandResult::Text("matched".into()),
                },
            }
            .await
            .unwrap();

            let second = ServiceClientRead {
                codec: ServiceCodec::default(),
                reader: &mut reader,
            }
            .await
            .unwrap()
            .unwrap();
            let ClientMessage::AgentQuery { request_id, .. } = second else {
                panic!("expected AgentQuery");
            };
            ServiceMessageWrite {
                codec: ServiceCodec::default(),
                writer: &mut write_half,
                message: &ServiceMessage::AgentQueryResult(AgentQueryResult {
                    request_id,
                    content: "query-ok".into(),
                    is_error: false,
                    image: None,
                }),
            }
            .await
            .unwrap();
        });

        let stream = SocketConnectFuture::from(sock.as_path()).0.await.unwrap();
        let peer = LocalPeer::try_from((&stream, None)).unwrap();
        let SplitLocalSocket(reader, writer) = SplitLocalSocket::from(stream);
        let connection = ServiceConnection::from_parts(peer, reader, writer);

        let timeout = Duration::from_secs(5);
        let cmd = ServiceRpcConnectionCommand {
            connection: &connection,
            request: AgentRequest::try_from(AgentPayload(&AgentListCommands)).unwrap(),
            anchor: None,
            timeout,
        }
        .await
        .unwrap();
        assert_eq!(cmd, AgentCommandResult::Text("matched".into()));

        let query = ServiceRpcConnectionQuery {
            connection: &connection,
            query: AgentRequest::try_from(AgentPayload(&AgentListCommands)).unwrap(),
            timeout,
        }
        .await
        .unwrap();
        assert_eq!(query.content, "query-ok");
        assert!(!query.is_error);

        server.await.unwrap();
        let _ = fs::remove_file(&sock);
        let _ = fs::remove_dir(&dir);
    }
}
