use std::fs::{self, OpenOptions};
use std::io::Read;
use std::path::Path;

#[cfg(not(unix))]
pub(crate) use fallback::Host;
#[cfg(unix)]
pub(crate) use unix::Host;

#[cfg(not(unix))]
mod fallback;
#[cfg(unix)]
mod unix;

pub(crate) trait TasksPlatform {
    fn apply_read_flags(options: &mut OpenOptions);
    fn apply_create_flags(options: &mut OpenOptions);

    fn read_regular_text(path: &Path, max_bytes: u64) -> Option<String> {
        let meta = fs::symlink_metadata(path).ok()?;
        if meta.file_type().is_symlink() || !meta.file_type().is_file() || meta.len() > max_bytes {
            return None;
        }
        let mut options = OpenOptions::new();
        options.read(true);
        Self::apply_read_flags(&mut options);
        let file = options.open(path).ok()?;
        let opened = file.metadata().ok()?;
        if !opened.file_type().is_file() || opened.len() > max_bytes {
            return None;
        }
        let mut bytes = Vec::with_capacity(opened.len() as usize);
        file.take(max_bytes + 1).read_to_end(&mut bytes).ok()?;
        (bytes.len() as u64 <= max_bytes)
            .then(|| String::from_utf8(bytes).ok())
            .flatten()
    }
}
