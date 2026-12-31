use std::future::{Future, IntoFuture};
use std::io::{self, Read, Write};
use std::path::Path;
use std::pin::Pin;
use std::sync::Arc;

use rkyv::api::high::{self, HighDeserializer, HighValidator};
use rkyv::bytecheck::CheckBytes;
use rkyv::rancor;
use rkyv::ser::{Positional, Writer};
use rkyv::util::AlignedVec;
use tokio::io::{AsyncRead, AsyncWrite, BufReader};
use tokio::sync::{Mutex, broadcast, mpsc};
use vmux_api::protocol::{
    ClientMessage, ServiceMessage, SharedEvent, SharedMessage, SharedResponse,
};
use vmux_api::session::ClientOpId;
use zeroize::{Zeroize, Zeroizing};

use crate::framing::{
    LengthPrefixed, LengthPrefixedBlockingRead, LengthPrefixedBlockingWrite,
    LengthPrefixedReadInto, LengthPrefixedWrite,
};
use crate::platform::{
    CurrentEuid, LocalReadHalf, LocalWriteHalf, PlatformQuery, SocketConnectFuture,
    SplitLocalSocket,
};
use crate::service_peer::{CodeRequirement, LocalPeer};
pub use crate::service_rpc::{
    ServiceRpc, ServiceRpcCommand, ServiceRpcConnectionCommand, ServiceRpcConnectionQuery,
    ServiceRpcError, ServiceRpcQuery,
};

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
    pub dispatch: Box<DispatchProtocolFn>,
    pub disconnect: Box<DisconnectProtocolFn>,
}

impl<D, FD, X, FX> From<(D, X)> for ServiceProtocolConnection
where
    D: Fn(ClientMessage) -> FD + Send + Sync + 'static,
    FD: Future<Output = Result<(), ClientMessage>> + Send + 'static,
    X: Fn() -> FX + Send + Sync + 'static,
    FX: Future<Output = ()> + Send + 'static,
{
    fn from((dispatch, disconnect): (D, X)) -> Self {
        Self {
            dispatch: Box::new(move |message| Box::pin(dispatch(message))),
            disconnect: Box::new(move || Box::pin(disconnect())),
        }
    }
}

pub struct StatelessProtocol<D>(pub D);

impl<D, FD> From<StatelessProtocol<D>> for ServiceProtocolConnection
where
    D: Fn(ClientMessage) -> FD + Send + Sync + 'static,
    FD: Future<Output = Result<(), ClientMessage>> + Send + 'static,
{
    fn from(StatelessProtocol(dispatch): StatelessProtocol<D>) -> Self {
        Self {
            dispatch: Box::new(move |message| Box::pin(dispatch(message))),
            disconnect: Box::new(|| Box::pin(async {})),
        }
    }
}

#[derive(Clone)]
pub struct ServiceProtocolHandle(pub Arc<ConnectProtocolFn>);

pub struct BoundLocalProtocol<'a> {
    pub handle: &'a ServiceProtocolHandle,
    pub local: LocalConnection,
}

impl From<BoundLocalProtocol<'_>> for ServiceProtocolHandle {
    fn from(bound: BoundLocalProtocol<'_>) -> Self {
        let inner = Arc::clone(&bound.handle.0);
        let local = bound.local;
        Self(Arc::new(move |_, outbound| inner(Some(local), outbound)))
    }
}

#[derive(Clone)]
pub struct RemoteDriverHandle {
    pub dispatch: Arc<DispatchRemoteFn>,
    pub subscribe: Arc<SubscribeRemoteFn>,
    pub resolve: Arc<ResolveRemoteFn>,
    pub snapshot: Arc<SnapshotRemoteFn>,
}

impl<D, FD, S, FS, R, FR, P, FP> From<(D, S, R, P)> for RemoteDriverHandle
where
    D: Fn(SharedMessage) -> FD + Send + Sync + 'static,
    FD: Future<Output = SharedResponse> + Send + 'static,
    S: Fn(String) -> FS + Send + Sync + 'static,
    FS: Future<Output = Option<broadcast::Receiver<ServiceMessage>>> + Send + 'static,
    R: Fn(String, SharedEvent) -> FR + Send + Sync + 'static,
    FR: Future<Output = Option<SharedEvent>> + Send + 'static,
    P: Fn(String) -> FP + Send + Sync + 'static,
    FP: Future<Output = Option<SharedEvent>> + Send + 'static,
{
    fn from((dispatch, subscribe, resolve, snapshot): (D, S, R, P)) -> Self {
        Self {
            dispatch: Arc::new(move |request| Box::pin(dispatch(request))),
            subscribe: Arc::new(move |sid| Box::pin(subscribe(sid))),
            resolve: Arc::new(move |sid, event| Box::pin(resolve(sid, event))),
            snapshot: Arc::new(move |sid| Box::pin(snapshot(sid))),
        }
    }
}

#[derive(Clone)]
pub struct RemoteOperationHandle {
    pub claim: Arc<ClaimOpFn>,
    pub release: Arc<ReleaseOpFn>,
}

impl<C, FC, R, FR> From<(C, R)> for RemoteOperationHandle
where
    C: Fn(ClientOpId) -> FC + Send + Sync + 'static,
    FC: Future<Output = bool> + Send + 'static,
    R: Fn(ClientOpId) -> FR + Send + Sync + 'static,
    FR: Future<Output = ()> + Send + 'static,
{
    fn from((claim, release): (C, R)) -> Self {
        Self {
            claim: Arc::new(move |id| Box::pin(claim(id))),
            release: Arc::new(move |id| Box::pin(release(id))),
        }
    }
}

pub struct ServiceConnection {
    pub peer: LocalPeer,
    reader: Mutex<BufReader<LocalReadHalf>>,
    writer: Mutex<LocalWriteHalf>,
}

pub struct CheckedServiceConnect<'a> {
    pub path: &'a Path,
    pub requirement: &'a CodeRequirement,
    pub uid: u32,
}

impl<'a> IntoFuture for CheckedServiceConnect<'a> {
    type Output = io::Result<ServiceConnection>;
    type IntoFuture = Pin<Box<dyn Future<Output = Self::Output> + Send + 'a>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let stream = SocketConnectFuture::from(self.path).0.await?;
            let peer = LocalPeer::try_from((&stream, Some(self.requirement)))?;
            if peer.uid != self.uid || !peer.verified_code {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "local service signing identity does not match",
                ));
            }
            let SplitLocalSocket(reader, writer) = SplitLocalSocket::from(stream);
            Ok(ServiceConnection {
                peer,
                reader: Mutex::new(BufReader::new(reader)),
                writer: Mutex::new(writer),
            })
        })
    }
}

pub struct ServiceConnect<'a>(pub &'a Path);

impl<'a> IntoFuture for ServiceConnect<'a> {
    type Output = io::Result<ServiceConnection>;
    type IntoFuture = Pin<Box<dyn Future<Output = Self::Output> + Send + 'a>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let stream = SocketConnectFuture::from(self.0).0.await?;
            let peer = LocalPeer::try_from((&stream, None))?;
            if CurrentEuid::from(PlatformQuery(()))
                .0
                .is_some_and(|euid| peer.uid != euid)
            {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "local service peer UID mismatch",
                ));
            }
            let SplitLocalSocket(reader, writer) = SplitLocalSocket::from(stream);
            Ok(ServiceConnection {
                peer,
                reader: Mutex::new(BufReader::new(reader)),
                writer: Mutex::new(writer),
            })
        })
    }
}

pub struct ServiceConnectionSend<'a> {
    pub connection: &'a ServiceConnection,
    pub message: &'a ClientMessage,
}

impl<'a> IntoFuture for ServiceConnectionSend<'a> {
    type Output = io::Result<()>;
    type IntoFuture = Pin<Box<dyn Future<Output = Self::Output> + Send + 'a>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let mut writer = self.connection.writer.lock().await;
            ServiceClientWrite {
                codec: ServiceCodec::default(),
                writer: &mut *writer,
                message: self.message,
            }
            .await
        })
    }
}

pub struct ServiceConnectionRecv<'a>(pub &'a ServiceConnection);

impl<'a> IntoFuture for ServiceConnectionRecv<'a> {
    type Output = io::Result<Option<ServiceMessage>>;
    type IntoFuture = Pin<Box<dyn Future<Output = Self::Output> + Send + 'a>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let mut reader = self.0.reader.lock().await;
            ServiceMessageRead {
                codec: ServiceCodec::default(),
                reader: &mut *reader,
            }
            .await
        })
    }
}

#[cfg(test)]
impl ServiceConnection {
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
}

#[cfg(all(test, any(target_os = "macos", target_os = "linux")))]
mod peer_tests {
    use std::env;
    use std::fs;
    use std::process;
    use std::time::Duration;

    use tokio::net::UnixListener;
    use tokio::sync::oneshot;
    use tokio::time;

    use super::*;
    use crate::service_peer::CodeRequirement;

    #[tokio::test]
    async fn checked_connection_authenticates_the_actual_server_before_any_client_payload() {
        let directory = env::temp_dir().join(format!("vmx235-checked-peer-{}", process::id()));
        fs::create_dir_all(&directory).unwrap();
        let path = directory.join("service.sock");
        let _ = fs::remove_file(&path);
        let listener = UnixListener::bind(&path).unwrap();
        let expected = CodeRequirement::try_from(env::current_exe().unwrap().as_path()).unwrap();
        let (release, held) = oneshot::channel();
        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let _ = held.await;
            drop(stream);
        });
        let connection = CheckedServiceConnect {
            path: &path,
            requirement: &expected,
            uid: unsafe { libc::geteuid() },
        }
        .await
        .unwrap();
        drop(connection);
        release.send(()).unwrap();
        server.await.unwrap();
        fs::remove_file(&path).unwrap();
        let listener = UnixListener::bind(&path).unwrap();
        let foreign_path = if cfg!(target_os = "macos") {
            "/bin/ls"
        } else {
            "/bin/sh"
        };
        let foreign = CodeRequirement::try_from(Path::new(foreign_path)).unwrap();
        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            time::sleep(Duration::from_millis(20)).await;
            drop(stream);
        });
        let refused = CheckedServiceConnect {
            path: &path,
            requirement: &foreign,
            uid: unsafe { libc::geteuid() },
        }
        .await
        .err()
        .unwrap();
        assert_eq!(refused.kind(), io::ErrorKind::PermissionDenied);
        server.await.unwrap();
        fs::remove_file(&path).unwrap();
        fs::remove_dir(directory).unwrap();
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ServiceCodec {
    pub framing: LengthPrefixed,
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
    T::Archived: for<'a> CheckBytes<HighValidator<'a, rancor::Error>>
        + rkyv::Deserialize<T, HighDeserializer<rancor::Error>>,
{
    type Error = io::Error;

    fn try_from(input: AlignedDecode<'_>) -> io::Result<Self> {
        let mut aligned = AlignedVec::<16>::with_capacity(input.0.len());
        aligned.extend_from_slice(input.0);
        let decoded = rkyv::from_bytes::<T, rancor::Error>(&aligned)
            .map(Self)
            .map_err(|error| io::Error::other(error.to_string()));
        aligned.fill(0);
        decoded
    }
}

pub struct ServiceClientWrite<'a, W> {
    pub codec: ServiceCodec,
    pub writer: &'a mut W,
    pub message: &'a ClientMessage,
}

impl<'a, W: AsyncWrite + Unpin + Send> IntoFuture for ServiceClientWrite<'a, W> {
    type Output = io::Result<()>;
    type IntoFuture = Pin<Box<dyn Future<Output = Self::Output> + Send + 'a>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let mut bytes = EncodedFrame::default();
            high::to_bytes_in::<_, rancor::Error>(self.message, &mut bytes)
                .map_err(|error| io::Error::other(error.to_string()))?;
            LengthPrefixedWrite {
                codec: self.codec.framing,
                writer: self.writer,
                body: &bytes.0,
            }
            .await
        })
    }
}

pub struct ServiceMessageWrite<'a, W> {
    pub codec: ServiceCodec,
    pub writer: &'a mut W,
    pub message: &'a ServiceMessage,
}

impl<'a, W: AsyncWrite + Unpin + Send> IntoFuture for ServiceMessageWrite<'a, W> {
    type Output = io::Result<()>;
    type IntoFuture = Pin<Box<dyn Future<Output = Self::Output> + Send + 'a>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let mut bytes = EncodedFrame::default();
            high::to_bytes_in::<_, rancor::Error>(self.message, &mut bytes)
                .map_err(|error| io::Error::other(error.to_string()))?;
            LengthPrefixedWrite {
                codec: self.codec.framing,
                writer: self.writer,
                body: &bytes.0,
            }
            .await
        })
    }
}

pub struct ServiceClientRead<'a, R> {
    pub codec: ServiceCodec,
    pub reader: &'a mut R,
}

impl<'a, R: AsyncRead + Unpin + Send> IntoFuture for ServiceClientRead<'a, R> {
    type Output = io::Result<Option<ClientMessage>>;
    type IntoFuture = Pin<Box<dyn Future<Output = Self::Output> + Send + 'a>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let mut bytes = Zeroizing::new(Vec::new());
            if !((LengthPrefixedReadInto {
                codec: self.codec.framing,
                reader: self.reader,
                body: &mut bytes,
            })
            .await?)
            {
                return Ok(None);
            }
            DecodedMessage::try_from(AlignedDecode(&bytes)).map(|decoded| Some(decoded.0))
        })
    }
}

pub struct ServiceMessageRead<'a, R> {
    pub codec: ServiceCodec,
    pub reader: &'a mut R,
}

impl<'a, R: AsyncRead + Unpin + Send> IntoFuture for ServiceMessageRead<'a, R> {
    type Output = io::Result<Option<ServiceMessage>>;
    type IntoFuture = Pin<Box<dyn Future<Output = Self::Output> + Send + 'a>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let mut bytes = Zeroizing::new(Vec::new());
            if !((LengthPrefixedReadInto {
                codec: self.codec.framing,
                reader: self.reader,
                body: &mut bytes,
            })
            .await?)
            {
                return Ok(None);
            }
            DecodedMessage::try_from(AlignedDecode(&bytes)).map(|decoded| Some(decoded.0))
        })
    }
}

#[derive(Clone, Copy)]
pub struct ServiceClientBlockingWrite;

impl<W: Write> TryFrom<(ServiceCodec, &mut W, &ClientMessage)> for ServiceClientBlockingWrite {
    type Error = io::Error;

    fn try_from(
        (codec, writer, message): (ServiceCodec, &mut W, &ClientMessage),
    ) -> io::Result<Self> {
        let mut bytes = EncodedFrame::default();
        high::to_bytes_in::<_, rancor::Error>(message, &mut bytes)
            .map_err(|error| io::Error::other(error.to_string()))?;
        let _ = LengthPrefixedBlockingWrite::try_from((codec.framing, writer, bytes.0.as_slice()))?;
        Ok(Self)
    }
}

pub struct ServiceMessageBlockingRead(pub Option<ServiceMessage>);

impl<R: Read> TryFrom<(ServiceCodec, &mut R)> for ServiceMessageBlockingRead {
    type Error = io::Error;

    fn try_from((codec, reader): (ServiceCodec, &mut R)) -> io::Result<Self> {
        let Some(bytes) = LengthPrefixedBlockingRead::try_from((codec.framing, reader))?.0 else {
            return Ok(Self(None));
        };
        DecodedMessage::try_from(AlignedDecode(&bytes)).map(|decoded| Self(Some(decoded.0)))
    }
}

impl ServiceCodec {
    const MAX_FRAME_BYTES: usize = 64 * 1024 * 1024;
    pub const DEFAULT: Self = Self {
        framing: LengthPrefixed {
            max_frame_bytes: Self::MAX_FRAME_BYTES,
        },
    };
}

#[derive(Default)]
struct EncodedFrame(AlignedVec);

impl Positional for EncodedFrame {
    fn pos(&self) -> usize {
        self.0.len()
    }
}

impl<E: rancor::Source> Writer<E> for EncodedFrame {
    fn write(&mut self, bytes: &[u8]) -> Result<(), E> {
        let maximum = ServiceCodec::MAX_FRAME_BYTES;
        let Some(required) = self.0.len().checked_add(bytes.len()) else {
            return Err(E::new(io::Error::other("service frame length overflow")));
        };
        if required > maximum {
            return Err(E::new(io::Error::other("service frame exceeds byte limit")));
        }
        if required > self.0.capacity() {
            let capacity = required
                .max(self.0.capacity().saturating_mul(2))
                .min(maximum);
            let mut replacement = AlignedVec::with_capacity(capacity);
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
        let id = ProcessId::default();
        let data: Vec<u8> = (0..=255).cycle().take(8193).collect();
        let message = ClientMessage::ProcessInput {
            process_id: id,
            data: data.clone(),
        };
        let mut stream = Vec::new();
        ServiceClientWrite {
            codec: ServiceCodec::default(),
            writer: &mut stream,
            message: &message,
        }
        .await
        .unwrap();
        let length = u32::from_le_bytes(stream[..4].try_into().unwrap()) as usize;
        assert_eq!(length, stream.len() - 4);
        let mut reader = stream.as_slice();
        let decoded = ServiceClientRead {
            codec: ServiceCodec::default(),
            reader: &mut reader,
        }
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
            process_id: ProcessId::default(),
            data: vec![1; 64 * 1024 * 1024],
        };
        let mut stream = Vec::new();
        let result = ServiceClientWrite {
            codec: ServiceCodec::default(),
            writer: &mut stream,
            message: &message,
        }
        .await;
        assert!(result.is_err());
        assert!(stream.is_empty());
    }
}
