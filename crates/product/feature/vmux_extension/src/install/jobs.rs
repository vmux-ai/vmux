use std::task::Waker;

use bevy::prelude::*;
use crossbeam_channel::{Receiver, Sender};
use vmux_job::Job;
use vmux_path::BoundedFile;

use crate::InstallRequest;

use super::package::{DownloadedInstall, InstallOutput, PackageInstaller, ResolvedInstall};

#[derive(Component)]
pub(super) struct DownloadProgressChannel(pub(super) Receiver<DownloadProgress>);

#[derive(Clone, Copy)]
pub(super) struct DownloadProgress {
    pub(super) received: u64,
    pub(super) total: Option<u64>,
}

#[derive(Clone)]
pub(super) struct DownloadJob {
    install: ResolvedInstall,
    progress: Sender<DownloadProgress>,
    wake: Option<Waker>,
}

impl DownloadJob {
    pub(super) fn pair(
        install: ResolvedInstall,
        wake: Option<Waker>,
    ) -> (Self, DownloadProgressChannel) {
        let (progress, receiver) = crossbeam_channel::bounded(16);
        (
            Self {
                install,
                progress,
                wake,
            },
            DownloadProgressChannel(receiver),
        )
    }
}

impl Job for DownloadJob {
    type Output = Result<DownloadedInstall, String>;

    fn run_with_cancel(self, cancel: &vmux_job::CancelToken) -> Self::Output {
        self.install.download(
            |received, total| {
                if self
                    .progress
                    .try_send(DownloadProgress { received, total })
                    .is_ok()
                    && let Some(wake) = &self.wake
                {
                    wake.wake_by_ref();
                }
            },
            cancel,
        )
    }

    fn lane(&self) -> vmux_job::blocking::Lane {
        vmux_job::blocking::Lane::Long
    }
}

#[derive(Clone)]
pub(super) struct UnpackJob {
    pub(super) downloaded: DownloadedInstall,
    pub(super) request: InstallRequest,
}

impl Job for UnpackJob {
    type Output = Result<InstallOutput, String>;

    fn run(self) -> Self::Output {
        if self.request.id != self.downloaded.id || self.request.profile != self.downloaded.profile
        {
            return Err("downloaded extension context changed".into());
        }
        let bytes = BoundedFile::read_regular(&self.downloaded.crx_path, 200 * 1024 * 1024)
            .map_err(|error| error.to_string())?;
        PackageInstaller {
            id: self.request.id,
            profile: self.request.profile,
            staging: self.downloaded.staging,
        }
        .unpack(bytes)
    }
}
