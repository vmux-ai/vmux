use std::future::Future;
use std::pin::Pin;

use tokio::io::{AsyncRead, AsyncWrite, BufReader};
use tokio::sync::{Mutex, broadcast, mpsc};
use vmux_api::protocol::{
    ClientMessage, ServiceMessage, SharedEvent, SharedMessage, SharedResponse,
};
use vmux_api::session::ClientOpId;
use vmux_profile::ServicePaths;
use zeroize::{Zeroize, Zeroizing};

use crate::framing::LengthPrefixed;
use crate::platform::{
    CurrentEuid, LocalReadHalf, LocalWriteHalf, PlatformQuery, SocketConnectFuture,
    SplitLocalSocket,
};
use crate::service_peer::LocalPeer;
pub use crate::service_rpc::{ServiceRpc, ServiceRpcError};

pub type RemoteFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

#[derive(Clone, Copy)]
pub struct LocalConnection {
    pub client: u64,
    pub peer: LocalPeer,
    pub admitted: bool,
}

type DispatchProtocolFn =
    dyn Fn(ClientMessage) -> RemoteFuture<'static, Result<(), ClientMessage>> + Send + Sync;
type DisconnectProtocolFn = dyn Fn() -> RemoteFuture<'static, ()> + Send + Sync;
type ConnectProtocolFn = dyn Fn(Option<LocalConnection>, mpsc::UnboundedSender<ServiceMessage>) -> ServiceProtocolConnection
    + Send
    + Sync;
type DispatchRemoteFn =
    dyn Fn(SharedMessage) -> RemoteFuture<'static, SharedResponse> + Send + Sync;
type SubscribeRemoteFn = dyn Fn(String) -> RemoteFuture<'static, Option<broadcast::Receiver<ServiceMessage>>>
    + Send
    + Sync;
type ResolveRemoteFn =
    dyn Fn(String, SharedEvent) -> RemoteFuture<'static, Option<SharedEvent>> + Send + Sync;
type SnapshotRemoteFn = dyn Fn(String) -> RemoteFuture<'static, Option<SharedEvent>> + Send + Sync;
type ClaimOpFn = dyn Fn(ClientOpId) -> RemoteFuture<'static, bool> + Send + Sync;
type ReleaseOpFn = dyn Fn(ClientOpId) -> RemoteFuture<'static, ()> + Send + Sync;

pub struct ServiceProtocolConnection {
    dispatch: Box<DispatchProtocolFn>,
    disconnect: Box<DisconnectProtocolFn>,
}

impl ServiceProtocolConnection {
    pub fn new(
        dispatch: impl Fn(ClientMessage) -> RemoteFuture<'static, Result<(), ClientMessage>>
        + Send
        + Sync
        + 'static,
        disconnect: impl Fn() -> RemoteFuture<'static, ()> + Send + Sync + 'static,
    ) -> Self {
        Self {
            dispatch: Box::new(dispatch),
            disconnect: Box::new(disconnect),
        }
    }

    pub fn stateless(
        dispatch: impl Fn(ClientMessage) -> RemoteFuture<'static, Result<(), ClientMessage>>
        + Send
        + Sync
        + 'static,
    ) -> Self {
        Self::new(dispatch, || Box::pin(async {}))
    }

    pub async fn dispatch(&mut self, message: ClientMessage) -> Result<(), ClientMessage> {
        (self.dispatch)(message).await
    }

    pub async fn disconnect(&mut self) {
        (self.disconnect)().await;
    }
}

#[derive(Clone)]
pub struct ServiceProtocolHandle(std::sync::Arc<ConnectProtocolFn>);

impl ServiceProtocolHandle {
    pub fn new(
        connect: impl Fn(
            Option<LocalConnection>,
            mpsc::UnboundedSender<ServiceMessage>,
        ) -> ServiceProtocolConnection
        + Send
        + Sync
        + 'static,
    ) -> Self {
        Self(std::sync::Arc::new(connect))
    }

    pub fn connect(
        &self,
        outbound: mpsc::UnboundedSender<ServiceMessage>,
    ) -> ServiceProtocolConnection {
        (self.0)(None, outbound)
    }

    pub fn connect_local(
        &self,
        client: u64,
        peer: LocalPeer,
        admitted: bool,
        outbound: mpsc::UnboundedSender<ServiceMessage>,
    ) -> ServiceProtocolConnection {
        (self.0)(
            Some(LocalConnection {
                client,
                peer,
                admitted,
            }),
            outbound,
        )
    }

    pub fn bind_local(&self, client: u64, peer: LocalPeer, admitted: bool) -> Self {
        let inner = std::sync::Arc::clone(&self.0);
        let local = LocalConnection {
            client,
            peer,
            admitted,
        };
        Self(std::sync::Arc::new(move |_, outbound| {
            inner(Some(local), outbound)
        }))
    }
}

struct RemoteDriverInner {
    dispatch: Box<DispatchRemoteFn>,
    subscribe: Box<SubscribeRemoteFn>,
    resolve: Box<ResolveRemoteFn>,
    snapshot: Box<SnapshotRemoteFn>,
}

#[derive(Clone)]
pub struct RemoteDriverHandle(std::sync::Arc<RemoteDriverInner>);

impl RemoteDriverHandle {
    pub fn new(
        dispatch: impl Fn(SharedMessage) -> RemoteFuture<'static, SharedResponse>
        + Send
        + Sync
        + 'static,
        subscribe: impl Fn(String) -> RemoteFuture<'static, Option<broadcast::Receiver<ServiceMessage>>>
        + Send
        + Sync
        + 'static,
        resolve: impl Fn(String, SharedEvent) -> RemoteFuture<'static, Option<SharedEvent>>
        + Send
        + Sync
        + 'static,
        snapshot: impl Fn(String) -> RemoteFuture<'static, Option<SharedEvent>> + Send + Sync + 'static,
    ) -> Self {
        Self(std::sync::Arc::new(RemoteDriverInner {
            dispatch: Box::new(dispatch),
            subscribe: Box::new(subscribe),
            resolve: Box::new(resolve),
            snapshot: Box::new(snapshot),
        }))
    }

    pub async fn dispatch(&self, request: SharedMessage) -> SharedResponse {
        (self.0.dispatch)(request).await
    }

    pub fn subscription(&self, request: &SharedMessage) -> Option<String> {
        let SharedMessage::AgentAttach { sid } = request else {
            return None;
        };
        Some(sid.clone())
    }

    pub async fn subscribe(&self, sid: String) -> Option<broadcast::Receiver<ServiceMessage>> {
        (self.0.subscribe)(sid).await
    }

    pub async fn resolve(&self, sid: String, event: SharedEvent) -> Option<SharedEvent> {
        (self.0.resolve)(sid, event).await
    }

    pub async fn snapshot(&self, sid: String) -> Option<SharedEvent> {
        (self.0.snapshot)(sid).await
    }
}

#[derive(Clone)]
pub struct RemoteOperationHandle {
    claim: std::sync::Arc<ClaimOpFn>,
    release: std::sync::Arc<ReleaseOpFn>,
}

impl RemoteOperationHandle {
    pub fn new(
        claim: impl Fn(ClientOpId) -> RemoteFuture<'static, bool> + Send + Sync + 'static,
        release: impl Fn(ClientOpId) -> RemoteFuture<'static, ()> + Send + Sync + 'static,
    ) -> Self {
        Self {
            claim: std::sync::Arc::new(claim),
            release: std::sync::Arc::new(release),
        }
    }

    pub async fn claim(&self, id: ClientOpId) -> bool {
        (self.claim)(id).await
    }

    pub async fn release(&self, id: ClientOpId) {
        (self.release)(id).await;
    }
}

pub struct ServiceConnection {
    peer: LocalPeer,
    reader: Mutex<BufReader<LocalReadHalf>>,
    writer: Mutex<LocalWriteHalf>,
}

impl ServiceConnection {
    pub async fn connect_checked(
        path: &std::path::Path,
        requirement: &crate::service_peer::CodeRequirement,
        uid: u32,
    ) -> std::io::Result<Self> {
        let stream = SocketConnectFuture::from(path).0.await?;
        let peer = LocalPeer::inspect(&stream, Some(requirement))?;
        if peer.uid() != uid || !peer.verified_code() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "local service signing identity does not match",
            ));
        }
        let SplitLocalSocket(reader, writer) = SplitLocalSocket::from(stream);
        Ok(Self {
            peer,
            reader: Mutex::new(BufReader::new(reader)),
            writer: Mutex::new(writer),
        })
    }

    pub async fn connect() -> std::io::Result<Self> {
        Self::connect_for_profile(None).await
    }

    pub async fn connect_for_profile(profile: Option<&str>) -> std::io::Result<Self> {
        let paths = match profile.map(str::trim).filter(|value| !value.is_empty()) {
            Some(name) => ServicePaths::for_profile(vmux_profile::Profile::named(name)),
            None => ServicePaths::current(),
        };
        let stream = SocketConnectFuture::from(paths.socket().as_path())
            .0
            .await?;
        let peer = LocalPeer::inspect(&stream, None)?;
        if CurrentEuid::from(PlatformQuery(()))
            .0
            .is_some_and(|euid| peer.uid() != euid)
        {
            return Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "local service peer UID mismatch",
            ));
        }
        let SplitLocalSocket(reader, writer) = SplitLocalSocket::from(stream);
        Ok(Self {
            peer,
            reader: Mutex::new(BufReader::new(reader)),
            writer: Mutex::new(writer),
        })
    }

    pub fn peer(&self) -> &LocalPeer {
        &self.peer
    }

    #[cfg(test)]
    pub(crate) fn from_parts(
        peer: LocalPeer,
        reader: LocalReadHalf,
        writer: LocalWriteHalf,
    ) -> Self {
        Self {
            peer,
            reader: Mutex::new(BufReader::new(reader)),
            writer: Mutex::new(writer),
        }
    }

    pub async fn send(&self, message: &ClientMessage) -> std::io::Result<()> {
        let mut writer = self.writer.lock().await;
        ServiceCodec::default()
            .write_client(&mut *writer, message)
            .await
    }

    pub async fn recv(&self) -> std::io::Result<Option<ServiceMessage>> {
        let mut reader = self.reader.lock().await;
        ServiceCodec::default().read_service(&mut *reader).await
    }
}

#[cfg(all(test, any(target_os = "macos", target_os = "linux")))]
mod peer_tests {
    use super::*;
    use crate::service_peer::CodeRequirement;

    #[tokio::test]
    async fn checked_connection_authenticates_the_actual_server_before_any_client_payload() {
        let directory =
            std::env::temp_dir().join(format!("vmx235-checked-peer-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let path = directory.join("service.sock");
        let _ = std::fs::remove_file(&path);
        let listener = tokio::net::UnixListener::bind(&path).unwrap();
        let expected = CodeRequirement::for_binary(&std::env::current_exe().unwrap()).unwrap();
        let (release, held) = tokio::sync::oneshot::channel();
        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let _ = held.await;
            drop(stream);
        });
        let connection =
            ServiceConnection::connect_checked(&path, &expected, unsafe { libc::geteuid() })
                .await
                .unwrap();
        drop(connection);
        release.send(()).unwrap();
        server.await.unwrap();
        std::fs::remove_file(&path).unwrap();
        let listener = tokio::net::UnixListener::bind(&path).unwrap();
        let foreign_path = if cfg!(target_os = "macos") {
            "/bin/ls"
        } else {
            "/bin/sh"
        };
        let foreign = CodeRequirement::for_binary(std::path::Path::new(foreign_path)).unwrap();
        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            drop(stream);
        });
        let refused =
            ServiceConnection::connect_checked(&path, &foreign, unsafe { libc::geteuid() })
                .await
                .err()
                .unwrap();
        assert_eq!(refused.kind(), std::io::ErrorKind::PermissionDenied);
        server.await.unwrap();
        std::fs::remove_file(&path).unwrap();
        std::fs::remove_dir(directory).unwrap();
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ServiceCodec {
    framing: LengthPrefixed,
}

impl Default for ServiceCodec {
    fn default() -> Self {
        Self::DEFAULT
    }
}

struct AlignedDecode<'a>(&'a [u8]);

struct DecodedMessage<T>(T);

impl<T> TryFrom<AlignedDecode<'_>> for DecodedMessage<T>
where
    T: rkyv::Archive,
    T::Archived: for<'a> rkyv::bytecheck::CheckBytes<rkyv::api::high::HighValidator<'a, rkyv::rancor::Error>>
        + rkyv::Deserialize<T, rkyv::api::high::HighDeserializer<rkyv::rancor::Error>>,
{
    type Error = std::io::Error;

    fn try_from(input: AlignedDecode<'_>) -> std::io::Result<Self> {
        let mut aligned = rkyv::util::AlignedVec::<16>::with_capacity(input.0.len());
        aligned.extend_from_slice(input.0);
        let decoded = rkyv::from_bytes::<T, rkyv::rancor::Error>(&aligned)
            .map(Self)
            .map_err(|error| std::io::Error::other(error.to_string()));
        aligned.fill(0);
        decoded
    }
}

impl ServiceCodec {
    const MAX_FRAME_BYTES: usize = 64 * 1024 * 1024;
    pub const DEFAULT: Self = Self {
        framing: LengthPrefixed::new(Self::MAX_FRAME_BYTES),
    };

    pub async fn write_raw<W>(&self, writer: &mut W, data: &[u8]) -> std::io::Result<()>
    where
        W: AsyncWrite + Unpin,
    {
        self.framing.write(writer, data).await
    }

    pub async fn read_raw<R: AsyncRead + Unpin>(
        &self,
        reader: &mut R,
    ) -> std::io::Result<Option<Vec<u8>>> {
        self.framing.read(reader).await
    }

    pub fn write_raw_blocking<W: std::io::Write>(
        &self,
        writer: &mut W,
        data: &[u8],
    ) -> std::io::Result<()> {
        self.framing.write_blocking(writer, data)
    }

    pub fn read_raw_blocking<R: std::io::Read>(
        &self,
        reader: &mut R,
    ) -> std::io::Result<Option<Vec<u8>>> {
        self.framing.read_blocking(reader)
    }

    pub async fn write_client<W>(
        &self,
        writer: &mut W,
        message: &ClientMessage,
    ) -> std::io::Result<()>
    where
        W: AsyncWrite + Unpin,
    {
        let mut bytes = EncodedFrame::default();
        rkyv::api::high::to_bytes_in::<_, rkyv::rancor::Error>(message, &mut bytes)
            .map_err(|error| std::io::Error::other(error.to_string()))?;
        self.write_raw(writer, &bytes.0).await
    }

    pub async fn write_service<W>(
        &self,
        writer: &mut W,
        message: &ServiceMessage,
    ) -> std::io::Result<()>
    where
        W: AsyncWrite + Unpin,
    {
        let mut bytes = EncodedFrame::default();
        rkyv::api::high::to_bytes_in::<_, rkyv::rancor::Error>(message, &mut bytes)
            .map_err(|error| std::io::Error::other(error.to_string()))?;
        self.write_raw(writer, &bytes.0).await
    }

    pub async fn read_client<R>(&self, reader: &mut R) -> std::io::Result<Option<ClientMessage>>
    where
        R: AsyncRead + Unpin,
    {
        let mut bytes = Zeroizing::new(Vec::new());
        if !self.framing.read_into(reader, &mut bytes).await? {
            return Ok(None);
        }
        DecodedMessage::try_from(AlignedDecode(&bytes)).map(|decoded| Some(decoded.0))
    }

    pub async fn read_service<R>(&self, reader: &mut R) -> std::io::Result<Option<ServiceMessage>>
    where
        R: AsyncRead + Unpin,
    {
        let mut bytes = Zeroizing::new(Vec::new());
        if !self.framing.read_into(reader, &mut bytes).await? {
            return Ok(None);
        }
        DecodedMessage::try_from(AlignedDecode(&bytes)).map(|decoded| Some(decoded.0))
    }

    pub fn write_client_blocking<W: std::io::Write>(
        &self,
        writer: &mut W,
        message: &ClientMessage,
    ) -> std::io::Result<()> {
        let mut bytes = EncodedFrame::default();
        rkyv::api::high::to_bytes_in::<_, rkyv::rancor::Error>(message, &mut bytes)
            .map_err(|error| std::io::Error::other(error.to_string()))?;
        self.write_raw_blocking(writer, &bytes.0)
    }

    pub fn read_service_blocking<R: std::io::Read>(
        &self,
        reader: &mut R,
    ) -> std::io::Result<Option<ServiceMessage>> {
        let Some(bytes) = self.read_raw_blocking(reader)? else {
            return Ok(None);
        };
        DecodedMessage::try_from(AlignedDecode(&bytes)).map(|decoded| Some(decoded.0))
    }
}

#[derive(Default)]
struct EncodedFrame(rkyv::util::AlignedVec);

impl rkyv::ser::Positional for EncodedFrame {
    fn pos(&self) -> usize {
        self.0.len()
    }
}

impl<E: rkyv::rancor::Source> rkyv::ser::Writer<E> for EncodedFrame {
    fn write(&mut self, bytes: &[u8]) -> Result<(), E> {
        let maximum = ServiceCodec::MAX_FRAME_BYTES;
        let Some(required) = self.0.len().checked_add(bytes.len()) else {
            return Err(E::new(std::io::Error::other(
                "service frame length overflow",
            )));
        };
        if required > maximum {
            return Err(E::new(std::io::Error::other(
                "service frame exceeds byte limit",
            )));
        }
        if required > self.0.capacity() {
            let capacity = required
                .max(self.0.capacity().saturating_mul(2))
                .min(maximum);
            let mut replacement = rkyv::util::AlignedVec::with_capacity(capacity);
            replacement.extend_from_slice(&self.0);
            self.0.as_mut_slice().zeroize();
            self.0 = replacement;
        }
        self.0.extend_from_slice(bytes);
        Ok(())
    }
}

impl Drop for EncodedFrame {
    fn drop(&mut self) {
        self.0.as_mut_slice().zeroize();
    }
}

#[cfg(test)]
mod buffer_tests {
    use super::*;
    use vmux_api::ProcessId;

    #[tokio::test]
    async fn serialized_payload_survives_aligned_buffer_growth_and_service_decode() {
        let id = ProcessId::new();
        let data: Vec<u8> = (0..=255).cycle().take(8193).collect();
        let message = ClientMessage::ProcessInput {
            process_id: id,
            data: data.clone(),
        };
        let mut stream = Vec::new();
        ServiceCodec::default()
            .write_client(&mut stream, &message)
            .await
            .unwrap();
        let length = u32::from_le_bytes(stream[..4].try_into().unwrap()) as usize;
        assert_eq!(length, stream.len() - 4);
        let mut reader = stream.as_slice();
        let decoded = ServiceCodec::default()
            .read_client(&mut reader)
            .await
            .unwrap()
            .unwrap();
        match decoded {
            ClientMessage::ProcessInput {
                process_id,
                data: actual,
            } => {
                assert_eq!(process_id, id);
                assert_eq!(actual, data);
            }
            other => panic!("unexpected service input: {other:?}"),
        }
        assert!(reader.is_empty());
    }

    #[tokio::test]
    async fn a_serialized_message_over_the_wire_limit_emits_no_partial_frame() {
        let message = ClientMessage::ProcessInput {
            process_id: ProcessId::new(),
            data: vec![1; 64 * 1024 * 1024],
        };
        let mut stream = Vec::new();
        let result = ServiceCodec::default()
            .write_client(&mut stream, &message)
            .await;
        assert!(result.is_err());
        assert!(stream.is_empty());
    }
}
