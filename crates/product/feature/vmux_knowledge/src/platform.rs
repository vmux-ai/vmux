use std::io;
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
    #[cfg(feature = "host")]
    fn supports_symlinks() -> bool;

    #[cfg(feature = "host")]
    fn create_symlink(original: &Path, link: &Path) -> io::Result<()>;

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
        let mut text = vmux_path::BoundedFile::read_regular_to_string(source, 16 * 1024 * 1024)?;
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
