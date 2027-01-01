use std::ffi::OsString;
use std::fs;
use std::io::{self, IsTerminal, Write};
use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;

use bevy_ecs::prelude::Component;
use vmux_job::CancelToken;

use crate::execution::Failure;
use crate::source::Source;
use crate::storage_runtime::jobs::Payload;
use crate::target_lock::TargetLock;

#[derive(Component, Clone)]
pub(crate) struct SourceKey(pub PathBuf);

impl TryFrom<(SourceKey, CancelToken)> for Payload<String> {
    type Error = Failure;

    fn try_from((job, cancel): (SourceKey, CancelToken)) -> Result<Self, Failure> {
        let is_canceled = move || bool::from(&cancel);
        Source::try_from((job.0.as_path(), is_canceled))
            .map(|source| Self(source.0))
            .map_err(|error| Failure::from(error.to_string()))
    }
}

#[derive(Component, Clone)]
pub(crate) struct Fingerprint(pub String);

impl From<String> for Fingerprint {
    fn from(value: String) -> Self {
        Self(value)
    }
}

#[derive(Component, Clone)]
pub struct CreateDirectory(pub PathBuf);

impl TryFrom<(CreateDirectory, CancelToken)> for Payload<()> {
    type Error = Failure;

    fn try_from((job, _cancel): (CreateDirectory, CancelToken)) -> Result<Self, Failure> {
        fs::create_dir_all(job.0)
            .map(Self)
            .map_err(|error| Failure::from(error.to_string()))
    }
}

#[derive(Component, Clone)]
pub(crate) struct Acquire {
    pub root: PathBuf,
    pub target: PathBuf,
}

impl TryFrom<(Acquire, CancelToken)> for Payload<Arc<TargetLock>> {
    type Error = Failure;

    fn try_from((job, cancel): (Acquire, CancelToken)) -> Result<Self, Failure> {
        TargetLock::try_from((&job.root, &job.target, &cancel))
            .map(|lock| Self(Arc::new(lock)))
            .map_err(Failure::from)
    }
}

#[derive(Component, Clone)]
pub(crate) struct Lock(pub Arc<TargetLock>);

impl From<Arc<TargetLock>> for Lock {
    fn from(value: Arc<TargetLock>) -> Self {
        Self(value)
    }
}

#[derive(Component, Clone)]
pub(crate) struct Handoff {
    pub binary: PathBuf,
    pub arguments: Vec<OsString>,
    pub header_shown: bool,
    pub expanded: bool,
}

impl TryFrom<(Handoff, CancelToken)> for Payload<()> {
    type Error = Failure;

    fn try_from((job, _cancel): (Handoff, CancelToken)) -> Result<Self, Failure> {
        if io::stderr().is_terminal() {
            let mut stderr = io::stderr().lock();
            let _ = stderr.write_all(b"\r\x1b[2K\x1b[?25h");
            let _ = stderr.flush();
        }
        let mut command = Command::new(job.binary);
        command.args(job.arguments).env("VMUX_DX_HANDOFF", "1");
        if job.header_shown {
            command.env("VMUX_DX_HUD_HEADER", "1");
        }
        if job.expanded {
            command.env("VMUX_DX_TUI_EXPANDED", "1");
        }
        let error = crate::platform::ExecReplaced::from(&mut command).0;
        Err(Failure::from(error.to_string()))
    }
}
