use std::fs::{File, Metadata, OpenOptions};
use std::io::{self, ErrorKind};

use super::WorktreePlatform;

pub(crate) struct Host;

impl WorktreePlatform for Host {
    fn metadata_identity(_metadata: &Metadata) -> Option<(u64, u64)> {
        None
    }

    fn apply_regular_read_flags(_options: &mut OpenOptions) {}

    fn try_lock_exclusive(_file: &File) -> io::Result<bool> {
        Err(io::Error::new(
            ErrorKind::Unsupported,
            "file locking unsupported on this platform",
        ))
    }

    fn file_descriptor_id(_file: &File) -> Option<String> {
        None
    }
}
