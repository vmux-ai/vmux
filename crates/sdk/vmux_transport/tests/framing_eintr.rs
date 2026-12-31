use std::io;
use std::pin::Pin;
use std::task::{Context, Poll};

use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::runtime::Builder;
use vmux_transport::framing::{
    Frame, FrameError, FrameStream, FrameStreamAccept, FrameStreamNext, FrameStreamOpen,
    FrameStreamSend, LengthPrefixed, LengthPrefixedRead, LengthPrefixedReadInto,
    LengthPrefixedWrite,
};
use vmux_transport::quic::{FRAME_VERSION, MessageType};

struct InterruptingReader {
    data: Vec<u8>,
    pos: usize,
    interrupt_next: bool,
}

impl InterruptingReader {
    fn new(data: Vec<u8>) -> Self {
        Self {
            data,
            pos: 0,
            interrupt_next: true,
        }
    }
}

impl AsyncRead for InterruptingReader {
    fn poll_read(
        mut self: Pin<&mut Self>,
        _cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        if self.interrupt_next {
            self.interrupt_next = false;
            return Poll::Ready(Err(io::Error::from(io::ErrorKind::Interrupted)));
        }
        self.interrupt_next = true;
        if self.pos >= self.data.len() {
            return Poll::Ready(Ok(()));
        }
        let end = (self.pos + 1).min(self.data.len());
        buf.put_slice(&self.data[self.pos..end]);
        self.pos = end;
        Poll::Ready(Ok(()))
    }
}

struct InterruptingWriter {
    data: Vec<u8>,
    interrupt_next: bool,
}

impl InterruptingWriter {
    fn new() -> Self {
        Self {
            data: Vec::new(),
            interrupt_next: true,
        }
    }
}

impl AsyncWrite for InterruptingWriter {
    fn poll_write(
        mut self: Pin<&mut Self>,
        _cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        if self.interrupt_next {
            self.interrupt_next = false;
            return Poll::Ready(Err(io::Error::from(io::ErrorKind::Interrupted)));
        }
        self.interrupt_next = true;
        let take = buf.len().min(1);
        self.data.extend_from_slice(&buf[..take]);
        Poll::Ready(Ok(take))
    }

    fn poll_flush(mut self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        if self.interrupt_next {
            self.interrupt_next = false;
            return Poll::Ready(Err(io::Error::from(io::ErrorKind::Interrupted)));
        }
        Poll::Ready(Ok(()))
    }

    fn poll_shutdown(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }
}

#[test]
fn length_prefixed_and_frame_stream_retry_eintr_across_headers_bodies_and_writes() {
    let runtime = Builder::new_current_thread().enable_all().build().unwrap();
    runtime.block_on(async {
        let codec = LengthPrefixed::from(1024);
        let mut writer = InterruptingWriter::new();
        LengthPrefixedWrite {
            codec,
            writer: &mut writer,
            body: b"hello world",
        }
        .await
        .unwrap();

        let mut reader = InterruptingReader::new(writer.data.clone());
        assert_eq!(
            LengthPrefixedRead {
                codec,
                reader: &mut reader,
            }
            .await
            .unwrap()
            .as_deref(),
            Some(b"hello world".as_slice())
        );

        let mut reuse = Vec::new();
        let mut reader2 = InterruptingReader::new(writer.data);
        assert!(
            LengthPrefixedReadInto {
                codec,
                reader: &mut reader2,
                body: &mut reuse,
            }
            .await
            .unwrap()
        );
        assert_eq!(reuse, b"hello world");

        let stream = FrameStream::SETUP;
        let first = Frame {
            message_type: MessageType(7),
            body: b"alpha".to_vec(),
        };
        let second = Frame {
            message_type: MessageType(9),
            body: b"beta".to_vec(),
        };
        let mut frame_writer = InterruptingWriter::new();
        FrameStreamOpen {
            stream,
            writer: &mut frame_writer,
            frame: &first,
        }
        .await
        .unwrap();
        FrameStreamSend {
            stream,
            writer: &mut frame_writer,
            frame: &second,
        }
        .await
        .unwrap();

        let mut frame_reader = InterruptingReader::new(frame_writer.data);
        assert_eq!(
            FrameStreamAccept {
                stream,
                reader: &mut frame_reader,
            }
            .await
            .unwrap(),
            first
        );
        assert_eq!(
            FrameStreamNext {
                stream,
                reader: &mut frame_reader,
            }
            .await
            .unwrap(),
            Some(second)
        );
        assert_eq!(
            FrameStreamNext {
                stream,
                reader: &mut frame_reader,
            }
            .await
            .unwrap(),
            None
        );

        let mut truncated_data = (64_u32 * 1024 * 1024).to_le_bytes().to_vec();
        truncated_data.extend_from_slice(b"short");
        let mut truncated = InterruptingReader::new(truncated_data);
        let err = LengthPrefixedRead {
            codec: LengthPrefixed::from(64 * 1024 * 1024),
            reader: &mut truncated,
        }
        .await
        .unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::UnexpectedEof);

        let mut bad_stream = InterruptingReader::new(vec![FRAME_VERSION, 7]);
        assert!(matches!(
            FrameStreamAccept {
                stream,
                reader: &mut bad_stream,
            }
            .await,
            Err(FrameError::Truncated)
        ));
    });
}
