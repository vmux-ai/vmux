#[cfg(all(not(target_os = "ios"), feature = "service"))]
use std::future::Future;
#[cfg(all(not(target_os = "ios"), feature = "service"))]
use std::io;
use std::net::SocketAddr;
#[cfg(all(not(target_os = "ios"), feature = "service"))]
use std::path::Path;
use std::sync::Arc;

use quinn::{AsyncUdpSocket, Endpoint, EndpointConfig, ServerConfig, TokioRuntime};
#[cfg(all(not(target_os = "ios"), feature = "service"))]
use tokio::net::UnixStream;
#[cfg(all(not(target_os = "ios"), feature = "service"))]
use tokio::net::unix::{OwnedReadHalf, OwnedWriteHalf};

#[cfg(all(not(target_os = "ios"), feature = "service", not(target_os = "macos")))]
pub(crate) use fallback::Host;
#[cfg(all(not(target_os = "ios"), feature = "service", target_os = "macos"))]
pub(crate) use macos::Host;

#[cfg(all(not(target_os = "ios"), feature = "service", not(target_os = "macos")))]
mod fallback;
#[cfg(all(not(target_os = "ios"), feature = "service", target_os = "macos"))]
mod macos;
#[cfg(all(not(target_os = "ios"), feature = "service", unix))]
mod unix;

pub(crate) struct QuicHost;

pub(crate) trait QuicPlatform {
    fn server(config: ServerConfig, address: SocketAddr) -> Result<Endpoint, String>;

    fn client(local: SocketAddr) -> Result<Endpoint, String>;

    fn abstract_socket(
        server_config: Option<ServerConfig>,
        socket: Arc<dyn AsyncUdpSocket>,
        label: &str,
    ) -> Result<Endpoint, String>;
}

impl QuicPlatform for QuicHost {
    fn server(config: ServerConfig, address: SocketAddr) -> Result<Endpoint, String> {
        Endpoint::server(config, address).map_err(|error| format!("QUIC bind failed: {error}"))
    }

    fn client(local: SocketAddr) -> Result<Endpoint, String> {
        Endpoint::client(local).map_err(|error| format!("QUIC client bind failed: {error}"))
    }

    fn abstract_socket(
        server_config: Option<ServerConfig>,
        socket: Arc<dyn AsyncUdpSocket>,
        label: &str,
    ) -> Result<Endpoint, String> {
        Endpoint::new_with_abstract_socket(
            EndpointConfig::default(),
            server_config,
            socket,
            Arc::new(TokioRuntime),
        )
        .map_err(|error| format!("{label}: {error}"))
    }
}

#[cfg(all(not(target_os = "ios"), feature = "service"))]
pub(crate) trait TransportPlatform {
    fn code_requirement(path: &Path) -> io::Result<String>;

    fn verify_peer_code(stream: &UnixStream, requirement: &str) -> io::Result<bool>;

    fn current_euid() -> Option<u32>;

    fn connect_socket(path: &Path) -> impl Future<Output = io::Result<UnixStream>> + Send {
        UnixStream::connect(path)
    }

    fn split_socket(stream: UnixStream) -> (OwnedReadHalf, OwnedWriteHalf) {
        stream.into_split()
    }

    fn peer_cred(stream: &UnixStream) -> io::Result<(u32, Option<u32>)> {
        let credentials = stream.peer_cred()?;
        Ok((credentials.uid(), credentials.pid().map(|pid| pid as u32)))
    }
}
