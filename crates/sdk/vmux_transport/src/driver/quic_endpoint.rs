use std::net::SocketAddr;
use std::sync::Arc;

use quinn::{Endpoint, ServerConfig};

pub(crate) struct QuicEndpointDriver;

impl QuicEndpointDriver {
    pub(crate) fn server(config: ServerConfig, address: SocketAddr) -> Result<Endpoint, String> {
        Endpoint::server(config, address).map_err(|error| format!("QUIC bind failed: {error}"))
    }

    pub(crate) fn client(local: SocketAddr) -> Result<Endpoint, String> {
        Endpoint::client(local).map_err(|error| format!("QUIC client bind failed: {error}"))
    }

    pub(crate) fn abstract_socket(
        server_config: Option<ServerConfig>,
        socket: Arc<dyn quinn::AsyncUdpSocket>,
        label: &str,
    ) -> Result<Endpoint, String> {
        Endpoint::new_with_abstract_socket(
            quinn::EndpointConfig::default(),
            server_config,
            socket,
            Arc::new(quinn::TokioRuntime),
        )
        .map_err(|error| format!("{label}: {error}"))
    }
}
