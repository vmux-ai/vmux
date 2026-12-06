use std::path::Path;

pub(crate) struct Downloader;

impl Downloader {
    pub(crate) fn fetch(
        url: &str,
        destination: &Path,
        progress: impl FnMut(u64, Option<u64>),
    ) -> Result<(), String> {
        vmux_artifact::download::RemoteArtifact::fetch_unverified_to(
            url,
            destination,
            vmux_artifact::download::PACKAGE_MAX_BYTES,
            progress,
            vmux_job::BlockingCancellation::canceled,
        )
    }
}
