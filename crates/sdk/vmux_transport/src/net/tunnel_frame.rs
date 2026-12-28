use std::error::Error;
use std::fmt::{self, Display, Formatter};

pub const MAX_TCP443_FRAME_BYTES: usize = 1024 * 1024;

const FRAME_HEADER_LEN: usize = 5;
const KIND_DATA: u8 = 1;
const KIND_KEEP_ALIVE: u8 = 2;
const KIND_CLOSE: u8 = 3;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Tcp443Frame {
    Data(Vec<u8>),
    KeepAlive,
    Close,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Tcp443FrameError {
    Truncated,
    UnknownKind(u8),
    Oversize { len: usize, max: usize },
}

impl Display for Tcp443FrameError {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::Truncated => formatter.write_str("tcp443 frame is truncated"),
            Self::UnknownKind(kind) => write!(formatter, "unknown tcp443 frame kind {kind}"),
            Self::Oversize { len, max } => {
                write!(formatter, "tcp443 frame length {len} exceeds max {max}")
            }
        }
    }
}

impl Error for Tcp443FrameError {}

impl From<&Tcp443Frame> for Vec<u8> {
    fn from(frame: &Tcp443Frame) -> Self {
        match frame {
            Tcp443Frame::Data(payload) => {
                let len = u32::try_from(payload.len()).unwrap_or(u32::MAX);
                let mut bytes = Self::with_capacity(FRAME_HEADER_LEN.saturating_add(payload.len()));
                bytes.push(KIND_DATA);
                bytes.extend_from_slice(&len.to_be_bytes());
                bytes.extend_from_slice(payload);
                bytes
            }
            Tcp443Frame::KeepAlive => vec![KIND_KEEP_ALIVE, 0, 0, 0, 0],
            Tcp443Frame::Close => vec![KIND_CLOSE, 0, 0, 0, 0],
        }
    }
}

impl TryFrom<&[u8]> for Tcp443Frame {
    type Error = Tcp443FrameError;

    fn try_from(bytes: &[u8]) -> Result<Self, Self::Error> {
        if bytes.len() < FRAME_HEADER_LEN {
            return Err(Tcp443FrameError::Truncated);
        }
        let kind = bytes[0];
        let len = u32::from_be_bytes([bytes[1], bytes[2], bytes[3], bytes[4]]) as usize;
        match kind {
            KIND_DATA => {
                if len > MAX_TCP443_FRAME_BYTES {
                    return Err(Tcp443FrameError::Oversize {
                        len,
                        max: MAX_TCP443_FRAME_BYTES,
                    });
                }
                let Some(end) = FRAME_HEADER_LEN.checked_add(len) else {
                    return Err(Tcp443FrameError::Oversize {
                        len,
                        max: MAX_TCP443_FRAME_BYTES,
                    });
                };
                if bytes.len() < end {
                    return Err(Tcp443FrameError::Truncated);
                }
                Ok(Self::Data(bytes[FRAME_HEADER_LEN..end].to_vec()))
            }
            KIND_KEEP_ALIVE => {
                if len > 0 {
                    return Err(Tcp443FrameError::Oversize { len, max: 0 });
                }
                Ok(Self::KeepAlive)
            }
            KIND_CLOSE => {
                if len > 0 {
                    return Err(Tcp443FrameError::Oversize { len, max: 0 });
                }
                Ok(Self::Close)
            }
            other => Err(Tcp443FrameError::UnknownKind(other)),
        }
    }
}
