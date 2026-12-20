use tokio::io::{AsyncReadExt, AsyncWriteExt};

use crate::quic::endpoint::RECEIVE_WINDOW;
use crate::quic::{FRAME_VERSION, MessageType};

#[derive(Clone, Copy, Debug)]
pub struct LengthPrefixed {
    max_frame_bytes: usize,
}

#[derive(Clone, Copy, Debug)]
struct FrameLimit(usize);

struct RetryIo<'a, T>(&'a mut T);

impl<R: AsyncReadExt + Unpin> RetryIo<'_, R> {
    async fn read_exact(&mut self, buf: &mut [u8]) -> std::io::Result<()> {
        let mut offset = 0;
        while offset < buf.len() {
            match self.0.read(&mut buf[offset..]).await {
                Ok(0) => {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::UnexpectedEof,
                        "truncated frame",
                    ));
                }
                Ok(n) => offset += n,
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }

    async fn read_exact_into(
        &mut self,
        body: &mut Vec<u8>,
        expected: usize,
    ) -> std::io::Result<()> {
        let mut chunk = [0u8; 8192];
        let mut remaining = expected;
        while remaining > 0 {
            let want = remaining.min(chunk.len());
            match self.0.read(&mut chunk[..want]).await {
                Ok(0) => {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::UnexpectedEof,
                        "truncated frame",
                    ));
                }
                Ok(n) => {
                    body.extend_from_slice(&chunk[..n]);
                    remaining -= n;
                }
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }
}

impl<W: AsyncWriteExt + Unpin> RetryIo<'_, W> {
    async fn write_all(&mut self, mut buf: &[u8]) -> std::io::Result<()> {
        while !buf.is_empty() {
            match self.0.write(buf).await {
                Ok(0) => {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::WriteZero,
                        "failed to write whole buffer",
                    ));
                }
                Ok(n) => buf = &buf[n..],
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }

    async fn flush(&mut self) -> std::io::Result<()> {
        loop {
            match self.0.flush().await {
                Ok(()) => return Ok(()),
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(error),
            }
        }
    }
}

struct FramePrefix([u8; 4]);

impl TryFrom<(FrameLimit, usize)> for FramePrefix {
    type Error = std::io::Error;

    fn try_from((limit, length): (FrameLimit, usize)) -> std::io::Result<Self> {
        if length > limit.0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                format!("frame of {length} bytes over the {} byte limit", limit.0),
            ));
        }
        u32::try_from(length)
            .map(|value| Self(value.to_le_bytes()))
            .map_err(|_| {
                std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    format!("frame of {length} bytes exceeds u32 length prefix"),
                )
            })
    }
}

struct FrameLength(usize);

impl TryFrom<(FrameLimit, [u8; 4])> for FrameLength {
    type Error = std::io::Error;

    fn try_from((limit, prefix): (FrameLimit, [u8; 4])) -> std::io::Result<Self> {
        let length = u32::from_le_bytes(prefix) as usize;
        if length > limit.0 {
            return Err(std::io::Error::other(format!(
                "frame of {length} bytes over the {} byte limit",
                limit.0
            )));
        }
        Ok(Self(length))
    }
}

impl FrameLimit {
    fn is_peer_gone(error: &std::io::Error) -> bool {
        matches!(
            error.kind(),
            std::io::ErrorKind::UnexpectedEof
                | std::io::ErrorKind::ConnectionReset
                | std::io::ErrorKind::ConnectionAborted
                | std::io::ErrorKind::BrokenPipe
        )
    }

    async fn fill_or_end<R: AsyncReadExt + Unpin>(
        reader: &mut R,
        buffer: &mut [u8],
    ) -> std::io::Result<bool> {
        loop {
            match reader.read(&mut buffer[..1]).await {
                Ok(0) => return Ok(false),
                Ok(_) => break,
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(error) if Self::is_peer_gone(&error) => return Ok(false),
                Err(error) => return Err(error),
            }
        }
        RetryIo(reader).read_exact(&mut buffer[1..]).await?;
        Ok(true)
    }

    fn fill_or_end_blocking<R: std::io::Read>(
        reader: &mut R,
        buffer: &mut [u8],
    ) -> std::io::Result<bool> {
        loop {
            match reader.read(&mut buffer[..1]) {
                Ok(0) => return Ok(false),
                Ok(_) => break,
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(error) if Self::is_peer_gone(&error) => return Ok(false),
                Err(error) => return Err(error),
            }
        }
        reader.read_exact(&mut buffer[1..])?;
        Ok(true)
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
    ) -> std::io::Result<()> {
        let prefix = FramePrefix::try_from((FrameLimit(self.max_frame_bytes), body.len()))?.0;
        let mut writer = RetryIo(writer);
        writer.write_all(&prefix).await?;
        writer.write_all(body).await?;
        writer.flush().await
    }

    pub async fn read<R: AsyncReadExt + Unpin>(
        self,
        reader: &mut R,
    ) -> std::io::Result<Option<Vec<u8>>> {
        let mut length = [0u8; 4];
        if !FrameLimit::fill_or_end(reader, &mut length).await? {
            return Ok(None);
        }
        let expected = FrameLength::try_from((FrameLimit(self.max_frame_bytes), length))?.0;
        let mut body = Vec::with_capacity(expected.min(Self::INITIAL_CAPACITY_CAP));
        RetryIo(reader).read_exact_into(&mut body, expected).await?;
        Ok(Some(body))
    }

    pub async fn read_into<R: AsyncReadExt + Unpin>(
        self,
        reader: &mut R,
        body: &mut Vec<u8>,
    ) -> std::io::Result<bool> {
        let mut length = [0u8; 4];
        if !FrameLimit::fill_or_end(reader, &mut length).await? {
            return Ok(false);
        }
        let expected = FrameLength::try_from((FrameLimit(self.max_frame_bytes), length))?.0;
        body.clear();
        body.reserve(expected.min(Self::INITIAL_CAPACITY_CAP));
        RetryIo(reader).read_exact_into(body, expected).await?;
        Ok(true)
    }

    pub fn write_blocking<W: std::io::Write>(
        self,
        writer: &mut W,
        body: &[u8],
    ) -> std::io::Result<()> {
        let prefix = FramePrefix::try_from((FrameLimit(self.max_frame_bytes), body.len()))?.0;
        writer.write_all(&prefix)?;
        writer.write_all(body)?;
        writer.flush()
    }

    pub fn read_blocking<R: std::io::Read>(
        self,
        reader: &mut R,
    ) -> std::io::Result<Option<Vec<u8>>> {
        let mut length = [0u8; 4];
        if !FrameLimit::fill_or_end_blocking(reader, &mut length)? {
            return Ok(None);
        }
        let expected = FrameLength::try_from((FrameLimit(self.max_frame_bytes), length))?.0;
        let mut body = Vec::with_capacity(expected.min(Self::INITIAL_CAPACITY_CAP));
        std::io::Read::read_to_end(&mut std::io::Read::take(reader, expected as u64), &mut body)?;
        if body.len() != expected {
            return Err(std::io::Error::new(
                std::io::ErrorKind::UnexpectedEof,
                "truncated frame",
            ));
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
    Io(std::io::Error),
}

impl From<std::io::Error> for FrameError {
    fn from(error: std::io::Error) -> Self {
        if error.kind() == std::io::ErrorKind::UnexpectedEof {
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

    pub fn read_json<T: serde::de::DeserializeOwned>(
        &self,
        want: MessageType,
    ) -> Result<T, FrameError> {
        serde_json::from_slice(self.body_of(want)?).map_err(|_| FrameError::Malformed)
    }
}

#[derive(Debug)]
pub enum RoundTripError {
    OpenStream(quinn::ConnectionError),
    Encode(serde_json::Error),
    FrameTooLarge { len: usize, max: usize },
    Write(std::io::Error),
    Finish(quinn::ClosedStream),
    Receive(FrameError),
}

impl std::fmt::Display for RoundTripError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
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

impl std::error::Error for RoundTripError {}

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

    pub async fn round_trip_json<Req, Resp>(
        self,
        connection: &quinn::Connection,
        request_type: MessageType,
        request: &Req,
        response_type: MessageType,
    ) -> Result<Resp, RoundTripError>
    where
        Req: serde::Serialize,
        Resp: serde::de::DeserializeOwned,
    {
        let frame = Frame::json(request_type, request).map_err(RoundTripError::Encode)?;
        if frame.body.len() > self.codec.max_frame_bytes {
            return Err(RoundTripError::FrameTooLarge {
                len: frame.body.len(),
                max: self.codec.max_frame_bytes,
            });
        }
        let (mut send, mut recv) = connection
            .open_bi()
            .await
            .map_err(RoundTripError::OpenStream)?;
        self.open(&mut send, &frame)
            .await
            .map_err(RoundTripError::Write)?;
        send.finish().map_err(RoundTripError::Finish)?;
        self.accept(&mut recv)
            .await
            .map_err(RoundTripError::Receive)?
            .read_json(response_type)
            .map_err(RoundTripError::Receive)
    }

    pub async fn open<W>(self, writer: &mut W, frame: &Frame) -> std::io::Result<()>
    where
        W: AsyncWriteExt + Unpin,
    {
        FramePrefix::try_from((FrameLimit(self.codec.max_frame_bytes), frame.body.len()))?;
        RetryIo(writer).write_all(&[FRAME_VERSION]).await?;
        self.send(writer, frame).await
    }

    pub async fn send<W>(self, writer: &mut W, frame: &Frame) -> std::io::Result<()>
    where
        W: AsyncWriteExt + Unpin,
    {
        FramePrefix::try_from((FrameLimit(self.codec.max_frame_bytes), frame.body.len()))?;
        RetryIo(writer)
            .write_all(&frame.message_type.0.to_le_bytes())
            .await?;
        self.codec.write(writer, &frame.body).await
    }

    pub async fn accept<R>(self, reader: &mut R) -> Result<Frame, FrameError>
    where
        R: AsyncReadExt + Unpin,
    {
        let mut version = [0u8; 1];
        RetryIo(reader).read_exact(&mut version).await?;
        if version[0] != FRAME_VERSION {
            return Err(FrameError::UnsupportedVersion(version[0]));
        }
        match self.next(reader).await? {
            Some(frame) => Ok(frame),
            None => Err(FrameError::Truncated),
        }
    }

    pub async fn next<R>(self, reader: &mut R) -> Result<Option<Frame>, FrameError>
    where
        R: AsyncReadExt + Unpin,
    {
        let mut message_type = [0u8; 2];
        if !FrameLimit::fill_or_end(reader, &mut message_type).await? {
            return Ok(None);
        }
        let Some(body) = self.codec.read(reader).await? else {
            return Err(FrameError::Truncated);
        };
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
        ) -> Poll<std::io::Result<()>> {
            let kind = self.0.take().expect("reader polled again after error");
            Poll::Ready(Err(std::io::Error::from(kind)))
        }
    }

    impl std::io::Read for FailsWith {
        fn read(&mut self, _buf: &mut [u8]) -> std::io::Result<usize> {
            let kind = self.0.take().expect("reader read again after error");
            Err(std::io::Error::from(kind))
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
