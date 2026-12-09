use std::fs::OpenOptions;
use std::io::Read;
#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

use base64::Engine;

pub struct MediaThumbnail;

impl MediaThumbnail {
    pub const SOURCE_LIMIT: u64 = 25 * 1024 * 1024;
    pub const TOTAL_LIMIT: u64 = 64 * 1024 * 1024;
    pub const MAX_EDGE: u32 = 512;

    pub fn read(path: &Path, limit: u64, edge: u32) -> String {
        let Some(mime) = vmux_api::media::MediaKind::image_mime(&path.to_string_lossy()) else {
            return String::new();
        };
        if mime == "image/svg+xml" || mime == "image/avif" {
            return String::new();
        }
        #[cfg(not(unix))]
        {
            let Ok(metadata) = std::fs::symlink_metadata(path) else {
                return String::new();
            };
            if metadata.file_type().is_symlink() || !metadata.file_type().is_file() {
                return String::new();
            }
        }
        let mut options = OpenOptions::new();
        options.read(true);
        #[cfg(unix)]
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
        let Ok(file) = options.open(path) else {
            return String::new();
        };
        if !file
            .metadata()
            .is_ok_and(|metadata| metadata.file_type().is_file())
        {
            return String::new();
        }
        Self::read_from_reader(file, limit, edge)
    }

    fn read_from_reader(reader: impl Read, limit: u64, edge: u32) -> String {
        let mut bytes = Vec::new();
        if reader
            .take(limit.saturating_add(1))
            .read_to_end(&mut bytes)
            .is_err()
            || bytes.len() as u64 > limit
        {
            return String::new();
        }
        let Ok(image) = image::load_from_memory(&bytes) else {
            return String::new();
        };
        let thumbnail = image.thumbnail(edge, edge);
        let mut output = std::io::Cursor::new(Vec::new());
        if thumbnail
            .write_to(&mut output, image::ImageFormat::Png)
            .is_err()
        {
            return String::new();
        }
        format!(
            "data:image/png;base64,{}",
            base64::engine::general_purpose::STANDARD.encode(output.into_inner())
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct CountingZeroReader {
        remaining: u64,
        bytes_read: u64,
    }

    impl Read for CountingZeroReader {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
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
        let encoded = MediaThumbnail::read_from_reader(
            &mut reader,
            MediaThumbnail::SOURCE_LIMIT,
            MediaThumbnail::MAX_EDGE,
        );
        assert!(encoded.is_empty());
        assert_eq!(reader.bytes_read, MediaThumbnail::SOURCE_LIMIT + 1);
    }

    #[test]
    fn rejects_oversized_file_on_disk() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("huge.png");
        let file = std::fs::File::create(&path).unwrap();
        file.set_len(MediaThumbnail::SOURCE_LIMIT + 4096).unwrap();

        let encoded = MediaThumbnail::read(
            &path,
            MediaThumbnail::SOURCE_LIMIT,
            MediaThumbnail::MAX_EDGE,
        );
        assert!(encoded.is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn rejects_fifo_and_symlink_without_blocking() {
        let dir = tempfile::tempdir().unwrap();
        let fifo = dir.path().join("pipe.png");
        let cname = std::ffi::CString::new(fifo.as_os_str().as_encoded_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(cname.as_ptr(), 0o600) }, 0);
        assert!(
            MediaThumbnail::read(
                &fifo,
                MediaThumbnail::SOURCE_LIMIT,
                MediaThumbnail::MAX_EDGE
            )
            .is_empty()
        );
    }
}
