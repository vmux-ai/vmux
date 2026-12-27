use std::path::Path;

use vmux_os::installer::download::{
    ArtifactDownloaded, PACKAGE_MAX_BYTES, UnverifiedDownloadRequest,
};

pub(crate) struct Downloader<'a>(pub(crate) &'a vmux_job::CancelToken);

impl Downloader<'_> {
    pub(crate) fn fetch(
        &self,
        url: &str,
        destination: &Path,
        progress: impl FnMut(u64, Option<u64>),
    ) -> Result<(), String> {
        ArtifactDownloaded::try_from(UnverifiedDownloadRequest {
            url,
            destination,
            max_bytes: PACKAGE_MAX_BYTES,
            progress,
            is_canceled: self.0.checker(),
        })
        .map(|_| ())
        .map_err(|error| error.to_string())
    }
}
