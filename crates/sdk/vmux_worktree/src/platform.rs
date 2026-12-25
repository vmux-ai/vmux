use std::fs::{File, Metadata, OpenOptions};
use std::io;

#[cfg(not(unix))]
pub(crate) use fallback::Host;
#[cfg(unix)]
pub(crate) use unix::Host;

#[cfg(not(unix))]
mod fallback;
#[cfg(unix)]
mod unix;

pub(crate) trait WorktreePlatform {
    fn metadata_identity(metadata: &Metadata) -> Option<(u64, u64)>;

    fn apply_regular_read_flags(options: &mut OpenOptions);

    fn try_lock_exclusive(file: &File) -> io::Result<bool>;

    fn file_descriptor_id(file: &File) -> Option<String>;
}
