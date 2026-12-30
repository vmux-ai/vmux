#[cfg(feature = "host")]
use std::future::{Future, IntoFuture};
#[cfg(feature = "host")]
use std::io::{self, ErrorKind, Read, Write};
#[cfg(feature = "host")]
use std::net::{TcpListener, TcpStream};
#[cfg(feature = "conformance")]
use std::path::PathBuf;
#[cfg(feature = "host")]
use std::pin::Pin;

#[cfg(feature = "host")]
use tokio::net::{TcpListener as TokioTcpListener, TcpStream as TokioTcpStream};

#[cfg(all(
    feature = "host",
    feature = "conformance",
    not(any(target_os = "macos", target_os = "linux"))
))]
pub use fallback::SUPPORTS_PROCESS_SIGNALS;
#[cfg(all(feature = "host", not(any(target_os = "macos", target_os = "linux"))))]
pub use fallback::{PLATFORM_NAME, SUPPORTS_MANAGER_PAGE, SUPPORTS_NATIVE_POPUPS};
#[cfg(all(feature = "host", feature = "conformance", target_os = "linux"))]
pub use linux::SUPPORTS_PROCESS_SIGNALS;
#[cfg(all(feature = "host", target_os = "linux"))]
pub use linux::{PLATFORM_NAME, SUPPORTS_MANAGER_PAGE, SUPPORTS_NATIVE_POPUPS};
#[cfg(all(feature = "host", feature = "conformance", target_os = "macos"))]
pub use macos::SUPPORTS_PROCESS_SIGNALS;
#[cfg(all(feature = "host", target_os = "macos"))]
pub use macos::{PLATFORM_NAME, SUPPORTS_MANAGER_PAGE, SUPPORTS_NATIVE_POPUPS};

#[cfg(all(feature = "host", not(any(target_os = "macos", target_os = "linux"))))]
mod fallback;
#[cfg(all(feature = "host", target_os = "linux"))]
mod linux;
#[cfg(all(feature = "host", target_os = "macos"))]
mod macos;
#[cfg(all(feature = "host", unix, feature = "conformance"))]
mod unix;

#[cfg(feature = "host")]
pub(crate) struct BridgeListener {
    listener: TokioTcpListener,
    pub(crate) endpoint: String,
}

#[cfg(feature = "host")]
impl TryFrom<()> for BridgeListener {
    type Error = String;

    fn try_from((): ()) -> Result<Self, Self::Error> {
        let listener = TcpListener::bind("127.0.0.1:0").map_err(|error| error.to_string())?;
        let endpoint = format!(
            "ws://{}",
            listener.local_addr().map_err(|error| error.to_string())?
        );
        listener
            .set_nonblocking(true)
            .map_err(|error| error.to_string())?;
        let listener = TokioTcpListener::from_std(listener).map_err(|error| error.to_string())?;
        Ok(Self { listener, endpoint })
    }
}

#[cfg(feature = "host")]
impl<'a> IntoFuture for &'a BridgeListener {
    type Output = io::Result<BridgeStream>;
    type IntoFuture = Pin<Box<dyn Future<Output = Self::Output> + Send + 'a>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let (stream, _) = self.listener.accept().await?;
            Ok(BridgeStream::from(stream))
        })
    }
}

#[cfg(feature = "host")]
pub(crate) struct BridgeStream {
    stream: TokioTcpStream,
    need_write: bool,
}

#[cfg(feature = "host")]
pub(crate) struct BridgeStreamReady<'a>(pub(crate) &'a BridgeStream, pub(crate) Option<bool>);

#[cfg(feature = "host")]
impl<'a> IntoFuture for BridgeStreamReady<'a> {
    type Output = io::Result<()>;
    type IntoFuture = Pin<Box<dyn Future<Output = Self::Output> + Send + 'a>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let write = self.1.unwrap_or(self.0.need_write);
            if write {
                self.0.stream.writable().await
            } else {
                self.0.stream.readable().await
            }
        })
    }
}

#[cfg(feature = "host")]
impl From<TokioTcpStream> for BridgeStream {
    fn from(stream: TokioTcpStream) -> Self {
        Self {
            stream,
            need_write: false,
        }
    }
}

#[cfg(feature = "host")]
impl TryFrom<TcpStream> for BridgeStream {
    type Error = io::Error;

    fn try_from(stream: TcpStream) -> io::Result<Self> {
        stream.set_nonblocking(true)?;
        TokioTcpStream::from_std(stream).map(Self::from)
    }
}

#[cfg(feature = "host")]
impl Read for BridgeStream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.need_write = false;
        self.stream.try_read(buf)
    }
}

#[cfg(feature = "host")]
impl Write for BridgeStream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let result = self.stream.try_write(buf);
        if matches!(&result, Err(error) if error.kind() == ErrorKind::WouldBlock) {
            self.need_write = true;
        }
        result
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(all(feature = "host", feature = "conformance"))]
pub struct VmuxDataDir(pub PathBuf);

#[cfg(all(feature = "host", feature = "conformance"))]
pub struct DebugCefFrameworkLinked(pub ());

#[cfg(all(feature = "host", feature = "conformance"))]
pub struct ProcessTerminated(pub ());

#[cfg(all(feature = "host", feature = "conformance"))]
pub struct ProcessKilled(pub ());

#[cfg(all(feature = "host", feature = "conformance"))]
pub struct ProcessExists(pub bool);
