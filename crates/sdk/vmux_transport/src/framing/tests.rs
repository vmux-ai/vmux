use std::io::ErrorKind;
use std::pin::Pin;
use std::task::{Context, Poll};

use tokio::io::{AsyncRead, ReadBuf};

use super::*;
use crate::DeviceId;
use crate::quic::{ClientSetup, PeerRole, RelaySetup};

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
    let codec = LengthPrefixed::from(64 * 1024);
    let mut wire = Vec::new();
    LengthPrefixedWrite {
        codec,
        writer: &mut wire,
        body: b"\x00opaque\xff",
    }
    .await
    .expect("write");

    let mut slice = wire.as_slice();
    let read = LengthPrefixedRead {
        codec,
        reader: &mut slice,
    }
    .await
    .expect("read");

    assert_eq!(read.as_deref(), Some(&b"\x00opaque\xff"[..]));
}

#[tokio::test]
async fn a_frame_cut_short_is_not_a_stream_that_ended() {
    let codec = LengthPrefixed::from(64 * 1024);
    let mut whole = Vec::new();
    LengthPrefixedWrite {
        codec,
        writer: &mut whole,
        body: b"twelve bytes",
    }
    .await
    .expect("write");

    let ended = LengthPrefixedRead {
        codec,
        reader: &mut &b""[..],
    }
    .await;
    let body_cut = LengthPrefixedRead {
        codec,
        reader: &mut &whole[..whole.len() - 1],
    }
    .await;
    let body_absent = LengthPrefixedRead {
        codec,
        reader: &mut &whole[..4],
    }
    .await;
    let prefix_cut = LengthPrefixedRead {
        codec,
        reader: &mut &whole[..3],
    }
    .await;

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
    let stream = FrameStream::from(64 * 1024);
    let mut wire = Vec::new();
    FrameStreamOpen {
        stream,
        writer: &mut wire,
        frame: &Frame {
            message_type: MessageType::SESSION_EVENT,
            body: b"first".to_vec(),
        },
    }
    .await
    .expect("open");
    wire.push(0x05);

    let mut reader = wire.as_slice();
    FrameStreamAccept {
        stream,
        reader: &mut reader,
    }
    .await
    .expect("first frame");
    let after = FrameStreamNext {
        stream,
        reader: &mut reader,
    }
    .await;

    assert!(
        matches!(after, Err(FrameError::Truncated)),
        "half a message type is a truncated frame, not the end of the stream, got {after:?}"
    );
}

#[tokio::test]
async fn a_peer_that_went_away_between_frames_ends_the_stream() {
    let codec = LengthPrefixed::from(64 * 1024);
    for kind in [
        ErrorKind::UnexpectedEof,
        ErrorKind::ConnectionReset,
        ErrorKind::ConnectionAborted,
        ErrorKind::BrokenPipe,
    ] {
        let read = LengthPrefixedRead {
            codec,
            reader: &mut FailsWith(Some(kind)),
        }
        .await;
        assert!(matches!(read, Ok(None)), "{kind:?} should end the stream");
    }

    let genuine = LengthPrefixedRead {
        codec,
        reader: &mut FailsWith(Some(ErrorKind::InvalidData)),
    }
    .await;
    assert_eq!(
        genuine.expect_err("a real I/O error must surface").kind(),
        ErrorKind::InvalidData
    );
}

#[tokio::test]
async fn a_frame_over_the_limit_is_refused_before_it_is_allocated() {
    let codec = LengthPrefixed::from(64 * 1024);
    let tiny = LengthPrefixed::from(16);
    let mut wire = Vec::new();
    LengthPrefixedWrite {
        codec,
        writer: &mut wire,
        body: &[0u8; 17],
    }
    .await
    .expect("write");

    let mut full = wire.as_slice();
    assert!(
        LengthPrefixedRead {
            codec: tiny,
            reader: &mut full
        }
        .await
        .is_err()
    );
    assert!(
        LengthPrefixedRead {
            codec: tiny,
            reader: &mut &wire[..4]
        }
        .await
        .is_err(),
        "the prefix alone is enough to refuse; the body need never arrive"
    );
}

#[tokio::test]
async fn one_legs_setup_is_refused_by_the_other_legs_reader() {
    let stream = FrameStream::from(64 * 1024);
    let relay_setup = RelaySetup {
        device_id: DeviceId::from("alpha"),
        role: PeerRole::Client,
        token: "a-relay-credential".into(),
    };
    let mut wire = Vec::new();
    let frame = Frame::try_from((MessageType::RELAY_SETUP, &relay_setup)).expect("encode");
    FrameStreamOpen {
        stream,
        writer: &mut wire,
        frame: &frame,
    }
    .await
    .expect("write");

    let mut reader = wire.as_slice();
    let frame = FrameStreamAccept {
        stream,
        reader: &mut reader,
    }
    .await
    .expect("read");
    let as_session = JsonFrame::<ClientSetup>::try_from((&frame, MessageType::CLIENT_SETUP));

    assert!(
        matches!(
            as_session,
            Err(FrameError::UnexpectedType(MessageType::RELAY_SETUP))
        ),
        "a relay setup must not satisfy a session reader, got {as_session:?}"
    );
    assert!(
        JsonFrame::<RelaySetup>::try_from((&frame, MessageType::RELAY_SETUP)).is_ok(),
        "and the reader it was addressed to must still accept it"
    );
}

#[tokio::test]
async fn a_stale_framing_is_refused_as_a_version_rather_than_as_rubbish() {
    let stream = FrameStream::from(64 * 1024);
    let mut wire = Vec::new();
    FrameStreamOpen {
        stream,
        writer: &mut wire,
        frame: &Frame {
            message_type: MessageType::CLIENT_SETUP,
            body: vec![],
        },
    }
    .await
    .expect("write");
    wire[0] = FRAME_VERSION - 1;

    let mut reader = wire.as_slice();
    let accepted = FrameStreamAccept {
        stream,
        reader: &mut reader,
    }
    .await;

    assert!(
        matches!(accepted, Err(FrameError::UnsupportedVersion(v)) if v == FRAME_VERSION - 1),
        "got {accepted:?}"
    );
}

#[tokio::test]
async fn a_stream_announces_itself_once_and_then_carries_many_frames() {
    let stream = FrameStream::from(64 * 1024);
    let mut wire = Vec::new();
    FrameStreamOpen {
        stream,
        writer: &mut wire,
        frame: &Frame {
            message_type: MessageType::SESSION_EVENTS,
            body: b"attach".to_vec(),
        },
    }
    .await
    .expect("open");
    for event in [b"first".as_slice(), b"second".as_slice()] {
        FrameStreamSend {
            stream,
            writer: &mut wire,
            frame: &Frame {
                message_type: MessageType::SESSION_EVENT,
                body: event.to_vec(),
            },
        }
        .await
        .expect("send");
    }

    let mut reader = wire.as_slice();
    let opened = FrameStreamAccept {
        stream,
        reader: &mut reader,
    }
    .await
    .expect("accept");
    let mut bodies = Vec::new();
    while let Some(frame) = (FrameStreamNext {
        stream,
        reader: &mut reader,
    })
    .await
    .expect("next")
    {
        bodies.push(
            FrameBody::try_from((&frame, MessageType::SESSION_EVENT))
                .expect("typed")
                .0
                .to_vec(),
        );
    }

    assert_eq!(opened.message_type, MessageType::SESSION_EVENTS);
    assert_eq!(bodies, vec![b"first".to_vec(), b"second".to_vec()]);
}

#[tokio::test]
async fn an_unknown_field_degrades_instead_of_failing() {
    let stream = FrameStream::from(64 * 1024);
    let mut wire = Vec::new();
    FrameStreamOpen {
        stream,
        writer: &mut wire,
        frame: &Frame {
            message_type: MessageType::CLIENT_SETUP,
            body: br#"{"client_id":"d","credential":{"kind":"device","token":"t"},"teleportation":true}"#.to_vec(),
        },
    }
    .await
    .expect("write");

    let mut reader = wire.as_slice();
    let frame = FrameStreamAccept {
        stream,
        reader: &mut reader,
    }
    .await
    .expect("read");
    let setup = JsonFrame::<ClientSetup>::try_from((&frame, MessageType::CLIENT_SETUP))
        .expect("an unknown field must not stop it parsing")
        .0;

    assert_eq!(setup.client_id, DeviceId::from("d"));
}

#[test]
fn the_blocking_twin_draws_the_same_line() {
    let codec = LengthPrefixed::from(64 * 1024);
    let mut whole = Vec::new();
    LengthPrefixedBlockingWrite::try_from((codec, &mut whole, b"twelve bytes".as_slice()))
        .expect("write");

    assert_eq!(
        LengthPrefixedBlockingRead::try_from((codec, &mut whole.as_slice()))
            .expect("read")
            .0
            .as_deref(),
        Some(&b"twelve bytes"[..])
    );
    assert!(matches!(
        LengthPrefixedBlockingRead::try_from((
            codec,
            &mut FailsWith(Some(ErrorKind::ConnectionReset))
        )),
        Ok(LengthPrefixedBlockingRead(None))
    ));
    assert!(
        LengthPrefixedBlockingRead::try_from((codec, &mut &whole[..whole.len() - 1])).is_err(),
        "a frame cut short must not read as a stream that ended"
    );
}

#[tokio::test]
async fn oversized_writes_fail_before_emitting_bytes() {
    let tiny = LengthPrefixed::from(16);
    let mut async_wire = Vec::new();
    let async_err = LengthPrefixedWrite {
        codec: tiny,
        writer: &mut async_wire,
        body: &[0u8; 17],
    }
    .await
    .expect_err("async write over limit");
    assert_eq!(async_err.kind(), ErrorKind::InvalidInput);
    assert!(async_wire.is_empty());

    let mut blocking_wire = Vec::new();
    let blocking_err =
        LengthPrefixedBlockingWrite::try_from((tiny, &mut blocking_wire, [0u8; 17].as_slice()))
            .err()
            .expect("blocking write over limit");
    assert_eq!(blocking_err.kind(), ErrorKind::InvalidInput);
    assert!(blocking_wire.is_empty());

    #[cfg(target_pointer_width = "64")]
    {
        let overflow_err = FramePrefix::try_from((FrameLimit(usize::MAX), (u32::MAX as usize) + 1))
            .err()
            .expect("length exceeding u32::MAX must fail");
        assert_eq!(overflow_err.kind(), ErrorKind::InvalidInput);
    }
}

#[tokio::test]
async fn truncated_large_frame_does_not_preallocate_full_declared_length() {
    let codec = LengthPrefixed::from(64 * 1024 * 1024);
    let declared = (64 * 1024 * 1024_u32).to_le_bytes();

    let err = LengthPrefixedRead {
        codec,
        reader: &mut declared.as_slice(),
    }
    .await
    .expect_err("truncated async frame");
    assert_eq!(err.kind(), ErrorKind::UnexpectedEof);

    let mut buf = Vec::new();
    let err = LengthPrefixedReadInto {
        codec,
        reader: &mut declared.as_slice(),
        body: &mut buf,
    }
    .await
    .expect_err("truncated read_into frame");
    assert_eq!(err.kind(), ErrorKind::UnexpectedEof);
    assert!(buf.capacity() <= LengthPrefixed::INITIAL_CAPACITY_CAP);

    let err = LengthPrefixedBlockingRead::try_from((codec, &mut declared.as_slice()))
        .err()
        .expect("truncated blocking frame");
    assert_eq!(err.kind(), ErrorKind::UnexpectedEof);
}
