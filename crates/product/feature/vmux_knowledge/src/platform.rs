use std::fs::OpenOptions;
use std::io::{self, Read};
use std::path::Path;

#[cfg(not(unix))]
mod fallback;
#[cfg(unix)]
mod unix;

#[cfg(not(unix))]
pub(crate) type Host = fallback::Platform;
#[cfg(unix)]
pub(crate) type Host = unix::Platform;

pub(crate) trait KnowledgePlatform {
    fn apply_regular_read_flags(options: &mut OpenOptions);

    fn apply_import_read_flags(options: &mut OpenOptions);

    fn apply_privacy(path: &Path, mode: u32) -> io::Result<()>;

    #[cfg(feature = "host")]
    fn supports_symlinks() -> bool;

    #[cfg(feature = "host")]
    fn create_symlink(original: &Path, link: &Path) -> io::Result<()>;

    fn read_regular_text(path: &Path, max_bytes: u64) -> io::Result<String> {
        let mut options = OpenOptions::new();
        options.read(true);
        Self::apply_regular_read_flags(&mut options);
        let file = options.open(path)?;
        let opened = file.metadata()?;
        if !opened.file_type().is_file() || opened.len() > max_bytes {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "knowledge file is not a regular file within size limit",
            ));
        }
        let mut bytes = Vec::with_capacity(opened.len() as usize);
        file.take(max_bytes.saturating_add(1))
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 > max_bytes {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "knowledge file exceeds size limit",
            ));
        }
        String::from_utf8(bytes).map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
    }

    #[cfg(feature = "host")]
    fn apply_note_rewrite(
        source: &Path,
        replacements: &[(usize, usize, &str, &str)],
    ) -> io::Result<()> {
        if std::fs::symlink_metadata(source)?.file_type().is_symlink() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "knowledge note cannot be a symlink",
            ));
        }
        let mut text = Self::read_regular_text(source, 16 * 1024 * 1024)?;
        let mut ordered: Vec<(usize, usize, &str, &str)> = replacements.to_vec();
        ordered.sort_by_key(|replacement| std::cmp::Reverse(replacement.0));
        for (start, end, expected, replacement) in ordered {
            if text.get(start..end) != Some(expected) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "Knowledge note changed before its link rewrite",
                ));
            }
            text.replace_range(start..end, replacement);
        }
        vmux_path::AtomicFile::write(source, text.as_bytes())
    }
}
