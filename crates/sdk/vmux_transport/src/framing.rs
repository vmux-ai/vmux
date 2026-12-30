use std::error::Error;
use std::fmt;
use std::io::{self, ErrorKind};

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
    max_frame_bytes: usize,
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

    pub const fn new(max_frame_bytes: usize) -> Self {
        Self { max_frame_bytes }
    }

    pub async fn write<W: AsyncWriteExt + Unpin>(
        self,
        writer: &mut W,
        body: &[u8],
    ) -> io::Result<()> {
        let prefix = FramePrefix::try_from((FrameLimit(self.max_frame_bytes), body.len()))?.0;
        for mut slice in [prefix.as_slice(), body] {
            while !slice.is_empty() {
                match writer.write(slice).await {
                    Ok(0) => return Err(io::Error::new(ErrorKind::WriteZero, "short write")),
                    Ok(n) => slice = &slice[n..],
                    Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                    Err(e) => return Err(e),
                }
            }
        }
        while let Err(e) = writer.flush().await {
            if e.kind() != ErrorKind::Interrupted {
                return Err(e);
            }
        }
        Ok(())
    }

    pub async fn read<R: AsyncReadExt + Unpin>(
        self,
        reader: &mut R,
    ) -> io::Result<Option<Vec<u8>>> {
        let mut body = Vec::new();
        Ok(self.read_into(reader, &mut body).await?.then_some(body))
    }

    pub async fn read_into<R: AsyncReadExt + Unpin>(
        self,
        reader: &mut R,
        body: &mut Vec<u8>,
    ) -> io::Result<bool> {
        let (mut length, mut offset) = ([0u8; 4], 0);
        while offset < 4 {
            match reader.read(&mut length[offset..]).await {
                Ok(0) if offset == 0 => return Ok(false),
                Ok(0) => return Err(io::Error::new(ErrorKind::UnexpectedEof, "truncated")),
                Ok(n) => offset += n,
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(e) if offset == 0 && PEER_GONE.contains(&e.kind()) => return Ok(false),
                Err(e) => return Err(e),
            }
        }
        let expected = FrameLength::try_from((FrameLimit(self.max_frame_bytes), length))?.0;
        body.clear();
        body.reserve(expected.min(Self::INITIAL_CAPACITY_CAP));
        let (mut chunk, mut remaining) = ([0u8; 8192], expected);
        while remaining > 0 {
            let want = remaining.min(chunk.len());
            match reader.read(&mut chunk[..want]).await {
                Ok(0) => return Err(io::Error::new(ErrorKind::UnexpectedEof, "truncated")),
                Ok(n) => {
                    body.extend_from_slice(&chunk[..n]);
                    remaining -= n;
                }
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            }
        }
        Ok(true)
    }

    pub fn write_blocking<W: io::Write>(self, writer: &mut W, body: &[u8]) -> io::Result<()> {
        let prefix = FramePrefix::try_from((FrameLimit(self.max_frame_bytes), body.len()))?.0;
        writer.write_all(&prefix)?;
        writer.write_all(body)?;
        writer.flush()
    }

    pub fn read_blocking<R: io::Read>(self, reader: &mut R) -> io::Result<Option<Vec<u8>>> {
        let mut length = [0u8; 4];
        loop {
            match reader.read(&mut length[..1]) {
                Ok(0) => return Ok(None),
                Ok(_) => break,
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(e) if PEER_GONE.contains(&e.kind()) => return Ok(None),
                Err(e) => return Err(e),
            }
        }
        reader.read_exact(&mut length[1..])?;
        let expected = FrameLength::try_from((FrameLimit(self.max_frame_bytes), length))?.0;
        let mut body = Vec::with_capacity(expected.min(Self::INITIAL_CAPACITY_CAP));
        io::Read::read_to_end(&mut io::Read::take(reader, expected as u64), &mut body)?;
        if body.len() != expected {
            return Err(io::Error::new(ErrorKind::UnexpectedEof, "truncated"));
        }
        Ok(Some(body))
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

impl Frame {
    pub fn new(message_type: MessageType, body: Vec<u8>) -> Self {
        Self { message_type, body }
    }

    pub fn json<T: serde::Serialize>(
        message_type: MessageType,
        value: &T,
    ) -> Result<Self, serde_json::Error> {
        Ok(Self::new(message_type, serde_json::to_vec(value)?))
    }

    pub fn body_of(&self, want: MessageType) -> Result<&[u8], FrameError> {
        if self.message_type != want {
            return Err(FrameError::UnexpectedType(self.message_type));
        }
        Ok(&self.body)
    }

    pub fn read_json<T: DeserializeOwned>(&self, want: MessageType) -> Result<T, FrameError> {
        serde_json::from_slice(self.body_of(want)?).map_err(|_| FrameError::Malformed)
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
    codec: LengthPrefixed,
}

impl FrameStream {
    pub const SETUP: Self = Self::new(16 * 1024);
    pub const CONTROL: Self = Self::new(RECEIVE_WINDOW as usize);

    pub const fn new(max_body_bytes: usize) -> Self {
        Self {
            codec: LengthPrefixed::new(max_body_bytes),
        }
    }

    pub async fn round_trip_json<Req: serde::Serialize, Resp: DeserializeOwned>(
        self,
        connection: &quinn::Connection,
        request_type: MessageType,
        request: &Req,
        response_type: MessageType,
    ) -> Result<Resp, RoundTripError> {
        let frame = Frame::json(request_type, request)?;
        let (len, max) = (frame.body.len(), self.codec.max_frame_bytes);
        if len > max {
            return Err(RoundTripError::FrameTooLarge { len, max });
        }
        let (mut send, mut recv) = connection.open_bi().await?;
        self.open(&mut send, &frame).await?;
        send.finish()?;
        Ok(self.accept(&mut recv).await?.read_json(response_type)?)
    }

    pub async fn open<W: AsyncWriteExt + Unpin>(
        self,
        writer: &mut W,
        frame: &Frame,
    ) -> io::Result<()> {
        FramePrefix::try_from((FrameLimit(self.codec.max_frame_bytes), frame.body.len()))?;
        loop {
            match writer.write(&[FRAME_VERSION]).await {
                Ok(0) => return Err(io::Error::new(ErrorKind::WriteZero, "short write")),
                Ok(_) => break,
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            }
        }
        self.send(writer, frame).await
    }

    pub async fn send<W: AsyncWriteExt + Unpin>(
        self,
        writer: &mut W,
        frame: &Frame,
    ) -> io::Result<()> {
        FramePrefix::try_from((FrameLimit(self.codec.max_frame_bytes), frame.body.len()))?;
        let tag = frame.message_type.0.to_le_bytes();
        let mut slice = tag.as_slice();
        while !slice.is_empty() {
            match writer.write(slice).await {
                Ok(0) => return Err(io::Error::new(ErrorKind::WriteZero, "short write")),
                Ok(n) => slice = &slice[n..],
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            }
        }
        self.codec.write(writer, &frame.body).await
    }

    pub async fn accept<R: AsyncReadExt + Unpin>(
        self,
        reader: &mut R,
    ) -> Result<Frame, FrameError> {
        let mut version = [0u8; 1];
        loop {
            match reader.read(&mut version).await {
                Ok(0) => return Err(FrameError::Truncated),
                Ok(_) => break,
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(e) => return Err(FrameError::from(e)),
            }
        }
        if version[0] != FRAME_VERSION {
            return Err(FrameError::UnsupportedVersion(version[0]));
        }
        self.next(reader).await?.ok_or(FrameError::Truncated)
    }

    pub async fn next<R: AsyncReadExt + Unpin>(
        self,
        reader: &mut R,
    ) -> Result<Option<Frame>, FrameError> {
        let (mut message_type, mut offset) = ([0u8; 2], 0);
        while offset < 2 {
            match reader.read(&mut message_type[offset..]).await {
                Ok(0) if offset == 0 => return Ok(None),
                Ok(0) => return Err(FrameError::Truncated),
                Ok(n) => offset += n,
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(e) if offset == 0 && PEER_GONE.contains(&e.kind()) => return Ok(None),
                Err(e) => return Err(FrameError::from(e)),
            }
        }
        let body = self
            .codec
            .read(reader)
            .await?
            .ok_or(FrameError::Truncated)?;
        Ok(Some(Frame::new(
            MessageType(u16::from_le_bytes(message_type)),
            body,
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::ErrorKind;
    use std::pin::Pin;
    use std::task::{Context, Poll};
    use tokio::io::{AsyncRead, ReadBuf};

    use crate::quic::{PeerRole, RelaySetup};

    struct FailsWith(Option<ErrorKind>);

    impl AsyncRead for FailsWith {
        fn poll_read(
            mut self: Pin<&mut Self>,
            _cx: &mut Context<'_>,
            _buf: &mut ReadBuf<'_>,
        ) -> Poll<io::Result<()>> {
            let kind = self.0.take().expect("reader polled again after error");
            Poll::Ready(Err(io::Error::from(kind)))
        }
    }

    impl io::Read for FailsWith {
        fn read(&mut self, _buf: &mut [u8]) -> io::Result<usize> {
            let kind = self.0.take().expect("reader read again after error");
            Err(io::Error::from(kind))
        }
    }

    #[tokio::test]
    async fn a_frame_survives_the_round_trip() {
        let codec = LengthPrefixed::new(64 * 1024);
        let mut wire = Vec::new();
        codec
            .write(&mut wire, b"\x00opaque\xff")
            .await
            .expect("write");

        let read = codec.read(&mut wire.as_slice()).await.expect("read");

        assert_eq!(read.as_deref(), Some(&b"\x00opaque\xff"[..]));
    }

    #[tokio::test]
    async fn a_frame_cut_short_is_not_a_stream_that_ended() {
        let codec = LengthPrefixed::new(64 * 1024);
        let mut whole = Vec::new();
        codec
            .write(&mut whole, b"twelve bytes")
            .await
            .expect("write");

        let ended = codec.read(&mut &b""[..]).await;
        let body_cut = codec.read(&mut &whole[..whole.len() - 1]).await;
        let body_absent = codec.read(&mut &whole[..4]).await;
        let prefix_cut = codec.read(&mut &whole[..3]).await;

        assert!(
            matches!(ended, Ok(None)),
            "nothing at all is a stream that ended, got {ended:?}"
        );
        assert!(
            body_cut.is_err() && body_absent.is_err(),
            "a promised body that did not arrive must not read as a stream that ended, \
             got {body_cut:?} and {body_absent:?}"
        );
        assert!(
            prefix_cut.is_err(),
            "a length prefix cut mid-way lost bytes too — `read_exact` reports an empty prefix \
             and a half-written one alike, and folding them together is how a peer that vanished \
             comes back as a clean end. Got {prefix_cut:?}"
        );
    }

    #[tokio::test]
    async fn a_message_type_cut_in_half_is_not_a_stream_that_ended() {
        let stream = FrameStream::new(64 * 1024);
        let mut wire = Vec::new();
        stream
            .open(
                &mut wire,
                &Frame::new(MessageType::SESSION_EVENT, b"first".to_vec()),
            )
            .await
            .expect("open");
        wire.push(0x05);

        let mut reader = wire.as_slice();
        stream.accept(&mut reader).await.expect("first frame");
        let after = stream.next(&mut reader).await;

        assert!(
            matches!(after, Err(FrameError::Truncated)),
            "half a message type is a truncated frame, not the end of the stream, got {after:?}"
        );
    }

    #[tokio::test]
    async fn a_peer_that_went_away_between_frames_ends_the_stream() {
        let codec = LengthPrefixed::new(64 * 1024);
        for kind in [
            ErrorKind::UnexpectedEof,
            ErrorKind::ConnectionReset,
            ErrorKind::ConnectionAborted,
            ErrorKind::BrokenPipe,
        ] {
            let read = codec.read(&mut FailsWith(Some(kind))).await;
            assert!(matches!(read, Ok(None)), "{kind:?} should end the stream");
        }

        let genuine = codec
            .read(&mut FailsWith(Some(ErrorKind::InvalidData)))
            .await;
        assert_eq!(
            genuine.expect_err("a real I/O error must surface").kind(),
            ErrorKind::InvalidData
        );
    }

    #[tokio::test]
    async fn a_frame_over_the_limit_is_refused_before_it_is_allocated() {
        let codec = LengthPrefixed::new(64 * 1024);
        let tiny = LengthPrefixed::new(16);
        let mut wire = Vec::new();
        codec.write(&mut wire, &[0u8; 17]).await.expect("write");

        assert!(tiny.read(&mut wire.as_slice()).await.is_err());
        assert!(
            tiny.read(&mut &wire[..4]).await.is_err(),
            "the prefix alone is enough to refuse; the body need never arrive"
        );
    }

    #[tokio::test]
    async fn one_legs_setup_is_refused_by_the_other_legs_reader() {
        let stream = FrameStream::new(64 * 1024);
        let relay_setup = RelaySetup {
            device_id: crate::DeviceId::new("alpha"),
            role: PeerRole::Client,
            token: "a-relay-credential".into(),
        };
        let mut wire = Vec::new();
        stream
            .open(
                &mut wire,
                &Frame::json(MessageType::RELAY_SETUP, &relay_setup).expect("encode"),
            )
            .await
            .expect("write");

        let frame = stream.accept(&mut wire.as_slice()).await.expect("read");
        let as_session = frame.read_json::<crate::quic::ClientSetup>(MessageType::CLIENT_SETUP);

        assert!(
            matches!(
                as_session,
                Err(FrameError::UnexpectedType(MessageType::RELAY_SETUP))
            ),
            "a relay setup must not satisfy a session reader, got {as_session:?}"
        );
        assert!(
            frame
                .read_json::<RelaySetup>(MessageType::RELAY_SETUP)
                .is_ok(),
            "and the reader it was addressed to must still accept it"
        );
    }

    #[tokio::test]
    async fn a_stale_framing_is_refused_as_a_version_rather_than_as_rubbish() {
        let stream = FrameStream::new(64 * 1024);
        let mut wire = Vec::new();
        stream
            .open(&mut wire, &Frame::new(MessageType::CLIENT_SETUP, vec![]))
            .await
            .expect("write");
        wire[0] = FRAME_VERSION - 1;

        let accepted = stream.accept(&mut wire.as_slice()).await;

        assert!(
            matches!(accepted, Err(FrameError::UnsupportedVersion(v)) if v == FRAME_VERSION - 1),
            "got {accepted:?}"
        );
    }

    #[tokio::test]
    async fn a_stream_announces_itself_once_and_then_carries_many_frames() {
        let stream = FrameStream::new(64 * 1024);
        let mut wire = Vec::new();
        stream
            .open(
                &mut wire,
                &Frame::new(MessageType::SESSION_EVENTS, b"attach".to_vec()),
            )
            .await
            .expect("open");
        for event in [b"first".as_slice(), b"second".as_slice()] {
            stream
                .send(
                    &mut wire,
                    &Frame::new(MessageType::SESSION_EVENT, event.to_vec()),
                )
                .await
                .expect("send");
        }

        let mut reader = wire.as_slice();
        let opened = stream.accept(&mut reader).await.expect("accept");
        let mut bodies = Vec::new();
        while let Some(frame) = stream.next(&mut reader).await.expect("next") {
            bodies.push(
                frame
                    .body_of(MessageType::SESSION_EVENT)
                    .expect("typed")
                    .to_vec(),
            );
        }

        assert_eq!(opened.message_type, MessageType::SESSION_EVENTS);
        assert_eq!(bodies, vec![b"first".to_vec(), b"second".to_vec()]);
    }

    #[tokio::test]
    async fn an_unknown_field_degrades_instead_of_failing() {
        let stream = FrameStream::new(64 * 1024);
        let mut wire = Vec::new();
        stream
            .open(
                &mut wire,
                &Frame::new(
                    MessageType::CLIENT_SETUP,
                    br#"{"client_id":"d","credential":{"kind":"device","token":"t"},"teleportation":true}"#.to_vec(),
                ),
            )
            .await
            .expect("write");

        let setup = stream
            .accept(&mut wire.as_slice())
            .await
            .expect("read")
            .read_json::<crate::quic::ClientSetup>(MessageType::CLIENT_SETUP)
            .expect("an unknown field must not stop it parsing");

        assert_eq!(setup.client_id, crate::DeviceId::new("d"));
    }

    #[test]
    fn the_blocking_twin_draws_the_same_line() {
        let codec = LengthPrefixed::new(64 * 1024);
        let mut whole = Vec::new();
        codec
            .write_blocking(&mut whole, b"twelve bytes")
            .expect("write");

        assert_eq!(
            codec
                .read_blocking(&mut whole.as_slice())
                .expect("read")
                .as_deref(),
            Some(&b"twelve bytes"[..])
        );
        assert!(matches!(
            codec.read_blocking(&mut FailsWith(Some(ErrorKind::ConnectionReset))),
            Ok(None)
        ));
        assert!(
            codec.read_blocking(&mut &whole[..whole.len() - 1]).is_err(),
            "a frame cut short must not read as a stream that ended"
        );
    }

    #[tokio::test]
    async fn oversized_writes_fail_before_emitting_bytes() {
        let tiny = LengthPrefixed::new(16);
        let mut async_wire = Vec::new();
        let async_err = tiny
            .write(&mut async_wire, &[0u8; 17])
            .await
            .expect_err("async write over limit");
        assert_eq!(async_err.kind(), ErrorKind::InvalidInput);
        assert!(async_wire.is_empty());

        let mut blocking_wire = Vec::new();
        let blocking_err = tiny
            .write_blocking(&mut blocking_wire, &[0u8; 17])
            .expect_err("blocking write over limit");
        assert_eq!(blocking_err.kind(), ErrorKind::InvalidInput);
        assert!(blocking_wire.is_empty());

        #[cfg(target_pointer_width = "64")]
        {
            let overflow_err =
                FramePrefix::try_from((FrameLimit(usize::MAX), (u32::MAX as usize) + 1))
                    .err()
                    .expect("length exceeding u32::MAX must fail");
            assert_eq!(overflow_err.kind(), ErrorKind::InvalidInput);
        }
    }

    #[tokio::test]
    async fn truncated_large_frame_does_not_preallocate_full_declared_length() {
        let codec = LengthPrefixed::new(64 * 1024 * 1024);
        let declared = (64 * 1024 * 1024_u32).to_le_bytes();

        let err = codec
            .read(&mut declared.as_slice())
            .await
            .expect_err("truncated async frame");
        assert_eq!(err.kind(), ErrorKind::UnexpectedEof);

        let mut buf = Vec::new();
        let err = codec
            .read_into(&mut declared.as_slice(), &mut buf)
            .await
            .expect_err("truncated read_into frame");
        assert_eq!(err.kind(), ErrorKind::UnexpectedEof);
        assert!(buf.capacity() <= LengthPrefixed::INITIAL_CAPACITY_CAP);

        let err = codec
            .read_blocking(&mut declared.as_slice())
            .expect_err("truncated blocking frame");
        assert_eq!(err.kind(), ErrorKind::UnexpectedEof);
    }
}
