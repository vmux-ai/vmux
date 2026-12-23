use std::path::PathBuf;

use vmux_job::Job;

use crate::ShellError;
use crate::platform::{Host, ShellPlatform};

#[derive(Clone, Debug)]
pub(crate) struct OpenExternalJob {
    pub(crate) url: String,
    pub(crate) dry_run: bool,
    pub(crate) forced_error: Option<ShellError>,
}

impl Job for OpenExternalJob {
    type Output = Result<(), ShellError>;

    fn run(self) -> Self::Output {
        if self.dry_run {
            return match self.forced_error {
                Some(error) => Err(error),
                None => Ok(()),
            };
        }
        Host::open_external(&self.url)
    }
}

#[derive(Clone, Debug)]
pub(crate) struct RevealPathJob {
    pub(crate) path: PathBuf,
    pub(crate) dry_run: bool,
    pub(crate) forced_error: Option<ShellError>,
}

impl Job for RevealPathJob {
    type Output = Result<(), ShellError>;

    fn run(self) -> Self::Output {
        if self.dry_run {
            return match self.forced_error {
                Some(error) => Err(error),
                None => Ok(()),
            };
        }
        Host::reveal_path(&self.path)
    }
}

#[derive(Clone, Debug)]
pub(crate) struct TrashPathJob {
    pub(crate) path: PathBuf,
    pub(crate) dry_run: bool,
    pub(crate) forced_error: Option<ShellError>,
}

impl Job for TrashPathJob {
    type Output = Result<(), ShellError>;

    fn run(self) -> Self::Output {
        if self.dry_run {
            return match self.forced_error {
                Some(error) => Err(error),
                None => Ok(()),
            };
        }
        Host::trash_path(&self.path)
    }
}
