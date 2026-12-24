use std::io;

#[derive(Debug, thiserror::Error)]
pub enum FileCodecError<E> {
    #[error("file I/O failed: {0}")]
    Io(#[from] io::Error),
    #[error("file encoding failed: {0}")]
    Encode(#[source] E),
    #[error("file decoding failed: {0}")]
    Decode(#[source] E),
}
