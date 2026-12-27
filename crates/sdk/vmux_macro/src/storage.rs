use std::fs::{File, OpenOptions};
use std::io;
use std::path::Path;

pub(crate) struct ReadOnlyFile(pub(crate) File);

impl TryFrom<&Path> for ReadOnlyFile {
    type Error = io::Error;

    fn try_from(path: &Path) -> io::Result<Self> {
        OpenOptions::new().read(true).open(path).map(Self)
    }
}
