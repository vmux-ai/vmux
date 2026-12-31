use std::io::{self, BufRead, Read, Write};

use serde_json::Value;

#[derive(Debug)]
pub struct Frame(pub Value);

impl Frame {
    const MAX_HEADER_BYTES: usize = 16 * 1024;
    const MAX_MESSAGE_BYTES: usize = 64 * 1024 * 1024;
}

#[derive(Debug)]
pub struct ReadFrame(pub Option<Frame>);

impl TryFrom<&mut dyn BufRead> for ReadFrame {
    type Error = io::Error;

    fn try_from(mut reader: &mut dyn BufRead) -> io::Result<Self> {
        let mut content_len: Option<usize> = None;
        let mut header_bytes = 0usize;
        loop {
            let mut line = String::new();
            let remaining = Frame::MAX_HEADER_BYTES.saturating_sub(header_bytes);
            if remaining == 0 {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "LSP header is too large",
                ));
            }
            let n =
                Read::take(&mut reader, remaining.saturating_add(1) as u64).read_line(&mut line)?;
            if n == 0 {
                return Ok(Self(None));
            }
            if n > remaining {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "LSP header is too large",
                ));
            }
            header_bytes += n;
            let trimmed = line.trim_end_matches(['\r', '\n']);
            if trimmed.is_empty() {
                break;
            }
            let Some((name, value)) = trimmed.split_once(':') else {
                continue;
            };
            if name.eq_ignore_ascii_case("Content-Length") {
                if content_len.is_some() {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "duplicate Content-Length",
                    ));
                }
                content_len = Some(value.trim().parse::<usize>().map_err(|_| {
                    io::Error::new(io::ErrorKind::InvalidData, "invalid Content-Length")
                })?);
            }
        }
        let len = content_len
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "missing Content-Length"))?;
        if len > Frame::MAX_MESSAGE_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "LSP message is too large",
            ));
        }
        let mut body = vec![0u8; len];
        reader.read_exact(&mut body)?;
        let message = serde_json::from_slice(&body)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        Ok(Self(Some(Frame(message))))
    }
}

pub struct WrittenFrame;

impl<W: Write> TryFrom<(&Frame, &mut W)> for WrittenFrame {
    type Error = io::Error;

    fn try_from((frame, writer): (&Frame, &mut W)) -> io::Result<Self> {
        let body = serde_json::to_vec(&frame.0)?;
        write!(writer, "Content-Length: {}\r\n\r\n", body.len())?;
        writer.write_all(&body)?;
        writer.flush()?;
        Ok(Self)
    }
}

impl From<Frame> for Value {
    fn from(frame: Frame) -> Self {
        frame.0
    }
}

#[cfg(test)]
mod tests {
    use std::io::{BufReader, Cursor};

    use serde_json::json;

    use super::*;

    #[test]
    fn write_then_read_roundtrip() {
        let msg = json!({"jsonrpc": "2.0", "id": 1, "method": "initialize"});
        let mut buf = Vec::new();
        WrittenFrame::try_from((&Frame(msg.clone()), &mut buf)).unwrap();
        let header = String::from_utf8(buf[..20].to_vec()).unwrap();
        assert!(header.starts_with("Content-Length: "), "got: {header}");
        let mut cur = Cursor::new(buf);
        let back = Value::from(
            ReadFrame::try_from(&mut cur as &mut dyn BufRead)
                .unwrap()
                .0
                .unwrap(),
        );
        assert_eq!(back, msg);
    }

    #[test]
    fn reads_two_messages_from_one_stream() {
        let mut buf = Vec::new();
        WrittenFrame::try_from((&Frame(json!({"id": 1})), &mut buf)).unwrap();
        WrittenFrame::try_from((&Frame(json!({"id": 2})), &mut buf)).unwrap();
        let mut cur = Cursor::new(buf);
        assert_eq!(
            Value::from(
                ReadFrame::try_from(&mut cur as &mut dyn BufRead)
                    .unwrap()
                    .0
                    .unwrap()
            ),
            json!({"id": 1})
        );
        assert_eq!(
            Value::from(
                ReadFrame::try_from(&mut cur as &mut dyn BufRead)
                    .unwrap()
                    .0
                    .unwrap()
            ),
            json!({"id": 2})
        );
        assert!(
            ReadFrame::try_from(&mut cur as &mut dyn BufRead)
                .unwrap()
                .0
                .is_none()
        );
    }

    #[test]
    fn body_split_across_reads_is_reassembled() {
        let mut raw = Vec::new();
        WrittenFrame::try_from((&Frame(json!({"hello": "world", "n": 42})), &mut raw)).unwrap();
        let mut cur = BufReader::with_capacity(4, Cursor::new(raw));
        let back = Value::from(
            ReadFrame::try_from(&mut cur as &mut dyn BufRead)
                .unwrap()
                .0
                .unwrap(),
        );
        assert_eq!(back, json!({"hello": "world", "n": 42}));
    }

    #[test]
    fn missing_content_length_errors() {
        let mut cur = Cursor::new(b"\r\n{}".to_vec());
        assert!(ReadFrame::try_from(&mut cur as &mut dyn BufRead).is_err());
    }

    #[test]
    fn oversized_message_is_rejected_before_allocation() {
        let mut cur = Cursor::new(
            format!("Content-Length: {}\r\n\r\n", Frame::MAX_MESSAGE_BYTES + 1).into_bytes(),
        );
        assert_eq!(
            ReadFrame::try_from(&mut cur as &mut dyn BufRead)
                .unwrap_err()
                .to_string(),
            "LSP message is too large"
        );
    }

    #[test]
    fn oversized_or_ambiguous_headers_are_rejected() {
        let mut oversized = Cursor::new(vec![b'x'; Frame::MAX_HEADER_BYTES + 1]);
        assert_eq!(
            ReadFrame::try_from(&mut oversized as &mut dyn BufRead)
                .unwrap_err()
                .to_string(),
            "LSP header is too large"
        );

        let mut duplicate =
            Cursor::new(b"Content-Length: 2\r\ncontent-length: 2\r\n\r\n{}".to_vec());
        assert_eq!(
            ReadFrame::try_from(&mut duplicate as &mut dyn BufRead)
                .unwrap_err()
                .to_string(),
            "duplicate Content-Length"
        );
    }
}
