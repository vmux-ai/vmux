use std::path::Path;

use vmux_os::installer::download::{
    ArtifactDownloaded, PACKAGE_MAX_BYTES, UnverifiedDownloadRequest,
};

pub(crate) struct DownloadRequest<'a, F> {
    pub(crate) cancel: &'a vmux_job::CancelToken,
    pub(crate) url: &'a str,
    pub(crate) destination: &'a Path,
    pub(crate) progress: F,
}

impl<F: FnMut(u64, Option<u64>)> TryFrom<DownloadRequest<'_, F>> for () {
    type Error = String;

    fn try_from(request: DownloadRequest<'_, F>) -> Result<Self, Self::Error> {
        ArtifactDownloaded::try_from(UnverifiedDownloadRequest {
            url: request.url,
            destination: request.destination,
            max_bytes: PACKAGE_MAX_BYTES,
            progress: request.progress,
            is_canceled: request.cancel.checker(),
        })
        .map(|_| ())
        .map_err(|error| error.to_string())
    }
}
