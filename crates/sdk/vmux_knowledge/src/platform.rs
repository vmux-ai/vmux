use std::cmp::Reverse;
use std::fs;
use std::io;
use std::path::Path;

use vmux_path::{AtomicPublication, BoundedRegular};

#[cfg(not(unix))]
pub(crate) use fallback::SUPPORTS_SYMLINKS;
#[cfg(unix)]
pub(crate) use unix::SUPPORTS_SYMLINKS;

#[cfg(not(unix))]
mod fallback;
#[cfg(unix)]
mod unix;

pub(crate) struct CreatedSymlink(pub(crate) ());

pub(crate) struct NoteRewriteApplied(pub(crate) ());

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
        let mut text = String::try_from(BoundedRegular(source, 16 * 1024 * 1024))?;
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
        AtomicPublication::from((source, text.as_bytes())).result?;
        Ok(Self(()))
    }
}
