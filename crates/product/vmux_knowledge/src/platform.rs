#[cfg(feature = "host")]
use std::cmp::Reverse;
#[cfg(feature = "host")]
use std::fs;
#[cfg(feature = "host")]
use std::io;
#[cfg(feature = "host")]
use std::path::Path;

#[cfg(feature = "host")]
use vmux_path::{AtomicFile, BoundedFile};

#[cfg(all(not(unix), feature = "host"))]
pub(crate) use fallback::SUPPORTS_SYMLINKS;
#[cfg(all(unix, feature = "host"))]
pub(crate) use unix::SUPPORTS_SYMLINKS;

#[cfg(not(unix))]
mod fallback;
#[cfg(unix)]
mod unix;

#[cfg(feature = "host")]
pub(crate) struct CreatedSymlink(pub(crate) ());

#[cfg(feature = "host")]
pub(crate) struct NoteRewriteApplied(pub(crate) ());

#[cfg(feature = "host")]
impl TryFrom<(&Path, &[(usize, usize, &str, &str)])> for NoteRewriteApplied {
    type Error = io::Error;

    fn try_from(
        (source, replacements): (&Path, &[(usize, usize, &str, &str)]),
    ) -> io::Result<Self> {
        if fs::symlink_metadata(source)?.file_type().is_symlink() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "knowledge note cannot be a symlink",
            ));
        }
        let mut text = BoundedFile::read_regular_to_string(source, 16 * 1024 * 1024)?;
        let mut ordered: Vec<(usize, usize, &str, &str)> = replacements.to_vec();
        ordered.sort_by_key(|replacement| Reverse(replacement.0));
        for (start, end, expected, replacement) in ordered {
            if text.get(start..end) != Some(expected) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "Knowledge note changed before its link rewrite",
                ));
            }
            text.replace_range(start..end, replacement);
        }
        AtomicFile::write(source, text.as_bytes())?;
        Ok(Self(()))
    }
}
