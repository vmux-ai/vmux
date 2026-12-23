use std::path::PathBuf;

pub(crate) use vmux_artifact::install_io::{
    Download, Extract, MakeExecutable, Remove, Transferred, Unlink, WriteReceipt,
};
pub(crate) use vmux_artifact::temporary::{
    CloseTemporary as CloseStaging, CreateTemporary as CreateStaging,
    TemporaryDirectory as Staging, TemporaryTransfer as StagingTransfer,
};
use vmux_job::{CancelToken, Job};

#[derive(Clone)]
pub(crate) struct Exists {
    pub(crate) path: PathBuf,
}

impl Job for Exists {
    type Output = Result<FileExists, String>;

    fn run_with_cancel(self, cancel: &CancelToken) -> Self::Output {
        if cancel.is_canceled() {
            return Err("ACP file observation canceled".into());
        }
        match std::fs::metadata(self.path) {
            Ok(metadata) => Ok(FileExists(metadata.is_file())),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(FileExists(false)),
            Err(error) => Err(error.to_string()),
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct FileExists(pub(crate) bool);
