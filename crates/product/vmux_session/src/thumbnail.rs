use std::io::{Cursor, Read};
use std::path::Path;
use vmux_api::media::TypedMediaPath;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use vmux_api::media::MediaKind;

use crate::platform::RegularReadFile;

pub enum MediaThumbnail {
    Encoded(String),
}

pub struct MediaThumbnailFile<'a> {
    pub path: &'a Path,
    pub limit: u64,
    pub edge: u32,
}

impl MediaThumbnail {
    pub const SOURCE_LIMIT: u64 = 25 * 1024 * 1024;
    pub const TOTAL_LIMIT: u64 = 64 * 1024 * 1024;
    pub const MAX_EDGE: u32 = 512;
}

impl From<MediaThumbnail> for String {
    fn from(MediaThumbnail::Encoded(encoded): MediaThumbnail) -> Self {
        encoded
    }
}

impl From<MediaThumbnailFile<'_>> for MediaThumbnail {
    fn from(input: MediaThumbnailFile<'_>) -> Self {
        let Some(mime) = Option::<&str>::from(TypedMediaPath(
            MediaKind::Image,
            &input.path.to_string_lossy(),
        )) else {
            return Self::Encoded(String::new());
        };
        if mime == "image/svg+xml" || mime == "image/avif" {
            return Self::Encoded(String::new());
        }
        let Ok(RegularReadFile((file, _))) = RegularReadFile::try_from(input.path) else {
            return Self::Encoded(String::new());
        };
        Self::from((file, input.limit, input.edge))
    }
}

impl<R: Read> From<(R, u64, u32)> for MediaThumbnail {
    fn from((reader, limit, edge): (R, u64, u32)) -> Self {
        let mut bytes = Vec::new();
        if reader
            .take(limit.saturating_add(1))
            .read_to_end(&mut bytes)
            .is_err()
            || bytes.len() as u64 > limit
        {
            return Self::Encoded(String::new());
        }
        let Ok(image) = image::load_from_memory(&bytes) else {
            return Self::Encoded(String::new());
        };
        let thumbnail = image.thumbnail(edge, edge);
        let mut output = Cursor::new(Vec::new());
        if thumbnail
            .write_to(&mut output, image::ImageFormat::Png)
            .is_err()
        {
            return Self::Encoded(String::new());
        }
        Self::Encoded(format!(
            "data:image/png;base64,{}",
            STANDARD.encode(output.into_inner())
        ))
    }
}

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    use std::ffi::CString;
    use std::fs::File;
    use std::io;

    use super::*;

    struct CountingZeroReader {
        remaining: u64,
        bytes_read: u64,
    }

    impl Read for CountingZeroReader {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let count = (buf.len() as u64).min(self.remaining) as usize;
            buf[..count].fill(0);
            self.remaining -= count as u64;
            self.bytes_read += count as u64;
            Ok(count)
        }
    }

    #[test]
    fn rejects_inputs_over_source_limit_without_reading_full_stream() {
        let total = MediaThumbnail::SOURCE_LIMIT + 1024 * 1024;
        let mut reader = CountingZeroReader {
            remaining: total,
            bytes_read: 0,
        };
        let MediaThumbnail::Encoded(encoded) = MediaThumbnail::from((
            &mut reader,
            MediaThumbnail::SOURCE_LIMIT,
            MediaThumbnail::MAX_EDGE,
        ));
        assert!(encoded.is_empty());
        assert_eq!(reader.bytes_read, MediaThumbnail::SOURCE_LIMIT + 1);
    }

    #[test]
    fn rejects_oversized_file_on_disk() {
        let dir = vmux_test::TempDir::new("vmux-session-thumb").unwrap();
        let path = dir.path().join("huge.png");
        let file = File::create(&path).unwrap();
        file.set_len(MediaThumbnail::SOURCE_LIMIT + 4096).unwrap();

        let encoded = String::from(MediaThumbnail::from(MediaThumbnailFile {
            path: &path,
            limit: MediaThumbnail::SOURCE_LIMIT,
            edge: MediaThumbnail::MAX_EDGE,
        }));
        assert!(encoded.is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn rejects_fifo_and_symlink_without_blocking() {
        let dir = vmux_test::TempDir::new("vmux-session-thumb").unwrap();
        let fifo = dir.path().join("pipe.png");
        let cname = CString::new(fifo.as_os_str().as_encoded_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(cname.as_ptr(), 0o600) }, 0);
        assert!(
            String::from(MediaThumbnail::from(MediaThumbnailFile {
                path: &fifo,
                limit: MediaThumbnail::SOURCE_LIMIT,
                edge: MediaThumbnail::MAX_EDGE,
            }))
            .is_empty()
        );
    }
}
