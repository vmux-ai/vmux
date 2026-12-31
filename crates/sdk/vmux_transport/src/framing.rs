use std::error::Error;
use std::fmt;
use std::future::{Future, IntoFuture};
use std::io::{self, ErrorKind};
use std::marker::PhantomData;
use std::pin::Pin;

use serde::de::DeserializeOwned;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use crate::quic::endpoint::RECEIVE_WINDOW;
use crate::quic::{FRAME_VERSION, MessageType};

const PEER_GONE: [ErrorKind; 4] = [
    ErrorKind::UnexpectedEof,
    ErrorKind::ConnectionReset,
    ErrorKind::ConnectionAborted,
    ErrorKind::BrokenPipe,
];

#[derive(Clone, Copy, Debug)]
pub struct LengthPrefixed {
    pub max_frame_bytes: usize,
}

#[derive(Clone, Copy, Debug)]
struct FrameLimit(usize);

struct FramePrefix([u8; 4]);

impl TryFrom<(FrameLimit, usize)> for FramePrefix {
    type Error = io::Error;

    fn try_from((limit, length): (FrameLimit, usize)) -> io::Result<Self> {
        if length > limit.0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("frame of {length} bytes over the {} byte limit", limit.0),
            ));
        }
        u32::try_from(length)
            .map(|value| Self(value.to_le_bytes()))
            .map_err(|_| {
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!("frame of {length} bytes exceeds u32 length prefix"),
                )
            })
    }
}

struct FrameLength(usize);

impl TryFrom<(FrameLimit, [u8; 4])> for FrameLength {
    type Error = io::Error;

    fn try_from((limit, prefix): (FrameLimit, [u8; 4])) -> io::Result<Self> {
        let length = u32::from_le_bytes(prefix) as usize;
        if length > limit.0 {
            return Err(io::Error::other(format!(
                "frame of {length} bytes over the {} byte limit",
                limit.0
            )));
        }
        Ok(Self(length))
    }
}

impl LengthPrefixed {
    const INITIAL_CAPACITY_CAP: usize = 64 * 1024;
}

impl From<usize> for LengthPrefixed {
    fn from(max_frame_bytes: usize) -> Self {
        Self { max_frame_bytes }
    }
}

pub struct LengthPrefixedWrite<'a, W> {
    pub codec: LengthPrefixed,
    pub writer: &'a mut W,
    pub body: &'a [u8],
}

impl<'a, W: AsyncWriteExt + Unpin + Send> IntoFuture for LengthPrefixedWrite<'a, W> {
    type Output = io::Result<()>;
    type IntoFuture = Pin<Box<dyn Future<Output = Self::Output> + Send + 'a>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let prefix =
                FramePrefix::try_from((FrameLimit(self.codec.max_frame_bytes), self.body.len()))?.0;
            for mut slice in [prefix.as_slice(), self.body] {
                while !slice.is_empty() {
                    match self.writer.write(slice).await {
                        Ok(0) => return Err(io::Error::new(ErrorKind::WriteZero, "short write")),
                        Ok(n) => slice = &slice[n..],
                        Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                        Err(e) => return Err(e),
                    }
                }
            }
            while let Err(e) = self.writer.flush().await {
                if e.kind() != ErrorKind::Interrupted {
                    return Err(e);
                }
            }
            Ok(())
        })
    }
}

pub struct LengthPrefixedRead<'a, R> {
    pub codec: LengthPrefixed,
    pub reader: &'a mut R,
}

impl<'a, R: AsyncReadExt + Unpin + Send> IntoFuture for LengthPrefixedRead<'a, R> {
    type Output = io::Result<Option<Vec<u8>>>;
    type IntoFuture = Pin<Box<dyn Future<Output = Self::Output> + Send + 'a>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let mut body = Vec::new();
            let got = LengthPrefixedReadInto {
                codec: self.codec,
                reader: self.reader,
                body: &mut body,
            }
            .await?;
            Ok(got.then_some(body))
        })
    }
}

pub struct LengthPrefixedReadInto<'a, R> {
    pub codec: LengthPrefixed,
    pub reader: &'a mut R,
    pub body: &'a mut Vec<u8>,
}

impl<'a, R: AsyncReadExt + Unpin + Send> IntoFuture for LengthPrefixedReadInto<'a, R> {
    type Output = io::Result<bool>;
    type IntoFuture = Pin<Box<dyn Future<Output = Self::Output> + Send + 'a>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let (mut length, mut offset) = ([0u8; 4], 0);
            while offset < 4 {
                match self.reader.read(&mut length[offset..]).await {
                    Ok(0) if offset == 0 => return Ok(false),
                    Ok(0) => return Err(io::Error::new(ErrorKind::UnexpectedEof, "truncated")),
                    Ok(n) => offset += n,
                    Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                    Err(e) if offset == 0 && PEER_GONE.contains(&e.kind()) => return Ok(false),
                    Err(e) => return Err(e),
                }
            }
            let expected =
                FrameLength::try_from((FrameLimit(self.codec.max_frame_bytes), length))?.0;
            self.body.clear();
            self.body
                .reserve(expected.min(LengthPrefixed::INITIAL_CAPACITY_CAP));
            let (mut chunk, mut remaining) = ([0u8; 8192], expected);
            while remaining > 0 {
                let want = remaining.min(chunk.len());
                match self.reader.read(&mut chunk[..want]).await {
                    Ok(0) => return Err(io::Error::new(ErrorKind::UnexpectedEof, "truncated")),
                    Ok(n) => {
                        self.body.extend_from_slice(&chunk[..n]);
                        remaining -= n;
                    }
                    Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                    Err(e) => return Err(e),
                }
            }
            Ok(true)
        })
    }
}

#[derive(Clone, Copy)]
pub struct LengthPrefixedBlockingWrite;

impl<W: io::Write> TryFrom<(LengthPrefixed, &mut W, &[u8])> for LengthPrefixedBlockingWrite {
    type Error = io::Error;

    fn try_from((codec, writer, body): (LengthPrefixed, &mut W, &[u8])) -> io::Result<Self> {
        let prefix = FramePrefix::try_from((FrameLimit(codec.max_frame_bytes), body.len()))?.0;
        writer.write_all(&prefix)?;
        writer.write_all(body)?;
        writer.flush()?;
        Ok(Self)
    }
}

pub struct LengthPrefixedBlockingRead(pub Option<Vec<u8>>);

impl<R: io::Read> TryFrom<(LengthPrefixed, &mut R)> for LengthPrefixedBlockingRead {
    type Error = io::Error;

    fn try_from((codec, reader): (LengthPrefixed, &mut R)) -> io::Result<Self> {
        let mut length = [0u8; 4];
        loop {
            match reader.read(&mut length[..1]) {
                Ok(0) => return Ok(Self(None)),
                Ok(_) => break,
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(e) if PEER_GONE.contains(&e.kind()) => return Ok(Self(None)),
                Err(e) => return Err(e),
            }
        }
        reader.read_exact(&mut length[1..])?;
        let expected = FrameLength::try_from((FrameLimit(codec.max_frame_bytes), length))?.0;
        let mut body = Vec::with_capacity(expected.min(LengthPrefixed::INITIAL_CAPACITY_CAP));
        io::Read::read_to_end(&mut io::Read::take(reader, expected as u64), &mut body)?;
        if body.len() != expected {
            return Err(io::Error::new(ErrorKind::UnexpectedEof, "truncated"));
        }
        Ok(Self(Some(body)))
    }
}

#[derive(Debug)]
pub enum FrameError {
    UnsupportedVersion(u8),
    UnexpectedType(MessageType),
    Truncated,
    Malformed,
    Io(io::Error),
}

impl From<io::Error> for FrameError {
    fn from(error: io::Error) -> Self {
        if error.kind() == io::ErrorKind::UnexpectedEof {
            return Self::Truncated;
        }
        Self::Io(error)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Frame {
    pub message_type: MessageType,
    pub body: Vec<u8>,
}

pub struct FrameBody<'a>(pub &'a [u8]);

impl<'a> TryFrom<(&'a Frame, MessageType)> for FrameBody<'a> {
    type Error = FrameError;

    fn try_from((frame, want): (&'a Frame, MessageType)) -> Result<Self, Self::Error> {
        if frame.message_type != want {
            return Err(FrameError::UnexpectedType(frame.message_type));
        }
        Ok(Self(&frame.body))
    }
}

impl<T: serde::Serialize> TryFrom<(MessageType, &T)> for Frame {
    type Error = serde_json::Error;

    fn try_from((message_type, value): (MessageType, &T)) -> Result<Self, Self::Error> {
        Ok(Self {
            message_type,
            body: serde_json::to_vec(value)?,
        })
    }
}

#[derive(Debug)]
pub struct JsonFrame<T>(pub T);

impl<T: DeserializeOwned> TryFrom<(&Frame, MessageType)> for JsonFrame<T> {
    type Error = FrameError;

    fn try_from((frame, want): (&Frame, MessageType)) -> Result<Self, Self::Error> {
        serde_json::from_slice(FrameBody::try_from((frame, want))?.0)
            .map(Self)
            .map_err(|_| FrameError::Malformed)
    }
}

#[derive(Debug)]
pub enum RoundTripError {
    OpenStream(quinn::ConnectionError),
    Encode(serde_json::Error),
    FrameTooLarge { len: usize, max: usize },
    Write(io::Error),
    Finish(quinn::ClosedStream),
    Receive(FrameError),
}

impl fmt::Display for RoundTripError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::OpenStream(error) => write!(formatter, "{error}"),
            Self::Encode(error) => write!(formatter, "{error}"),
            Self::FrameTooLarge { len, max } => {
                write!(formatter, "frame of {len} bytes over the {max} byte limit")
            }
            Self::Write(error) => write!(formatter, "{error}"),
            Self::Finish(error) => write!(formatter, "{error}"),
            Self::Receive(error) => write!(formatter, "{error:?}"),
        }
    }
}

impl Error for RoundTripError {}

impl From<quinn::ConnectionError> for RoundTripError {
    fn from(error: quinn::ConnectionError) -> Self {
        Self::OpenStream(error)
    }
}

impl From<serde_json::Error> for RoundTripError {
    fn from(error: serde_json::Error) -> Self {
        Self::Encode(error)
    }
}

impl From<io::Error> for RoundTripError {
    fn from(error: io::Error) -> Self {
        Self::Write(error)
    }
}

impl From<quinn::ClosedStream> for RoundTripError {
    fn from(error: quinn::ClosedStream) -> Self {
        Self::Finish(error)
    }
}

impl From<FrameError> for RoundTripError {
    fn from(error: FrameError) -> Self {
        Self::Receive(error)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct FrameStream {
    pub codec: LengthPrefixed,
}

impl From<usize> for FrameStream {
    fn from(max_body_bytes: usize) -> Self {
        Self {
            codec: LengthPrefixed {
                max_frame_bytes: max_body_bytes,
            },
        }
    }
}

pub struct FrameStreamRoundTrip<'a, Req, Resp> {
    pub stream: FrameStream,
    pub connection: &'a quinn::Connection,
    pub request_type: MessageType,
    pub request: &'a Req,
    pub response_type: MessageType,
    pub response: PhantomData<Resp>,
}

impl<'a, Req: serde::Serialize + Sync, Resp: DeserializeOwned + Send + 'static> IntoFuture
    for FrameStreamRoundTrip<'a, Req, Resp>
{
    type Output = Result<Resp, RoundTripError>;
    type IntoFuture = Pin<Box<dyn Future<Output = Self::Output> + Send + 'a>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let frame = Frame::try_from((self.request_type, self.request))?;
            let (len, max) = (frame.body.len(), self.stream.codec.max_frame_bytes);
            if len > max {
                return Err(RoundTripError::FrameTooLarge { len, max });
            }
            let (mut send, mut recv) = self.connection.open_bi().await?;
            FrameStreamOpen {
                stream: self.stream,
                writer: &mut send,
                frame: &frame,
            }
            .await?;
            send.finish()?;
            let response = FrameStreamAccept {
                stream: self.stream,
                reader: &mut recv,
            }
            .await?;
            Ok(JsonFrame::try_from((&response, self.response_type))?.0)
        })
    }
}

pub struct FrameStreamNext<'a, R> {
    pub stream: FrameStream,
    pub reader: &'a mut R,
}

impl<'a, R: AsyncReadExt + Unpin + Send> IntoFuture for FrameStreamNext<'a, R> {
    type Output = Result<Option<Frame>, FrameError>;
    type IntoFuture = Pin<Box<dyn Future<Output = Self::Output> + Send + 'a>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let (mut message_type, mut offset) = ([0u8; 2], 0);
            while offset < 2 {
                match self.reader.read(&mut message_type[offset..]).await {
                    Ok(0) if offset == 0 => return Ok(None),
                    Ok(0) => return Err(FrameError::Truncated),
                    Ok(n) => offset += n,
                    Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                    Err(e) if offset == 0 && PEER_GONE.contains(&e.kind()) => return Ok(None),
                    Err(e) => return Err(FrameError::from(e)),
                }
            }
            let body = LengthPrefixedRead {
                codec: self.stream.codec,
                reader: self.reader,
            }
            .await?
            .ok_or(FrameError::Truncated)?;
            Ok(Some(Frame {
                message_type: MessageType(u16::from_le_bytes(message_type)),
                body,
            }))
        })
    }
}

pub struct FrameStreamOpen<'a, W> {
    pub stream: FrameStream,
    pub writer: &'a mut W,
    pub frame: &'a Frame,
}

impl<'a, W: AsyncWriteExt + Unpin + Send> IntoFuture for FrameStreamOpen<'a, W> {
    type Output = io::Result<()>;
    type IntoFuture = Pin<Box<dyn Future<Output = Self::Output> + Send + 'a>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            FramePrefix::try_from((
                FrameLimit(self.stream.codec.max_frame_bytes),
                self.frame.body.len(),
            ))?;
            loop {
                match self.writer.write(&[FRAME_VERSION]).await {
                    Ok(0) => return Err(io::Error::new(ErrorKind::WriteZero, "short write")),
                    Ok(_) => break,
                    Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                    Err(e) => return Err(e),
                }
            }
            FrameStreamSend {
                stream: self.stream,
                writer: self.writer,
                frame: self.frame,
            }
            .await
        })
    }
}

pub struct FrameStreamSend<'a, W> {
    pub stream: FrameStream,
    pub writer: &'a mut W,
    pub frame: &'a Frame,
}

impl<'a, W: AsyncWriteExt + Unpin + Send> IntoFuture for FrameStreamSend<'a, W> {
    type Output = io::Result<()>;
    type IntoFuture = Pin<Box<dyn Future<Output = Self::Output> + Send + 'a>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            FramePrefix::try_from((
                FrameLimit(self.stream.codec.max_frame_bytes),
                self.frame.body.len(),
            ))?;
            let tag = self.frame.message_type.0.to_le_bytes();
            let mut slice = tag.as_slice();
            while !slice.is_empty() {
                match self.writer.write(slice).await {
                    Ok(0) => return Err(io::Error::new(ErrorKind::WriteZero, "short write")),
                    Ok(n) => slice = &slice[n..],
                    Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                    Err(e) => return Err(e),
                }
            }
            LengthPrefixedWrite {
                codec: self.stream.codec,
                writer: self.writer,
                body: &self.frame.body,
            }
            .await
        })
    }
}

pub struct FrameStreamAccept<'a, R> {
    pub stream: FrameStream,
    pub reader: &'a mut R,
}

impl<'a, R: AsyncReadExt + Unpin + Send> IntoFuture for FrameStreamAccept<'a, R> {
    type Output = Result<Frame, FrameError>;
    type IntoFuture = Pin<Box<dyn Future<Output = Self::Output> + Send + 'a>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let mut version = [0u8; 1];
            loop {
                match self.reader.read(&mut version).await {
                    Ok(0) => return Err(FrameError::Truncated),
                    Ok(_) => break,
                    Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                    Err(e) => return Err(FrameError::from(e)),
                }
            }
            if version[0] != FRAME_VERSION {
                return Err(FrameError::UnsupportedVersion(version[0]));
            }
            FrameStreamNext {
                stream: self.stream,
                reader: self.reader,
            }
            .await?
            .ok_or(FrameError::Truncated)
        })
    }
}

impl FrameStream {
    pub const SETUP: Self = Self {
        codec: LengthPrefixed {
            max_frame_bytes: 16 * 1024,
        },
    };
    pub const CONTROL: Self = Self {
        codec: LengthPrefixed {
            max_frame_bytes: RECEIVE_WINDOW as usize,
        },
    };
}

#[cfg(test)]
mod tests;
