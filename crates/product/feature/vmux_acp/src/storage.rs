use std::fs::{File, Metadata, OpenOptions};
use std::io;
use std::path::Path;
use std::process::{Child, Command, Stdio};

use vmux_path::ReadOnlyFile;

use crate::platform::RegularReadonlyFlags;

pub(crate) struct OpenedFileMetadata(pub(crate) File, pub(crate) Metadata);

impl TryFrom<&Path> for OpenedFileMetadata {
    type Error = String;

    fn try_from(path: &Path) -> Result<Self, Self::Error> {
        let file = ReadOnlyFile::try_from(path)
            .map_err(|error| error.to_string())?
            .0;
        let metadata = file.metadata().map_err(|error| error.to_string())?;
        Ok(Self(file, metadata))
    }
}

pub(crate) struct RegularReadonlyFile(pub(crate) Option<File>);

impl TryFrom<&Path> for RegularReadonlyFile {
    type Error = String;

    fn try_from(path: &Path) -> Result<Self, Self::Error> {
        let mut options = OpenOptions::new();
        options.read(true);
        let _ = RegularReadonlyFlags::from(&mut options);
        let file = match options.open(path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Self(None)),
            Err(error) => return Err(error.to_string()),
        };
        if !file
            .metadata()
            .map_err(|error| error.to_string())?
            .file_type()
            .is_file()
        {
            return Err("path must be a regular file".into());
        }
        Ok(Self(Some(file)))
    }
}

pub(crate) struct PipedChild(pub(crate) Child);

impl TryFrom<(&Path, &[&str])> for PipedChild {
    type Error = io::Error;

    fn try_from((program, args): (&Path, &[&str])) -> io::Result<Self> {
        Command::new(program)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map(Self)
    }
}
