use std::path::Path;

pub(crate) struct Downloader<'a>(pub(crate) &'a vmux_job::CancelToken);

impl Downloader<'_> {
    pub(crate) fn fetch(
        &self,
        url: &str,
        destination: &Path,
        progress: impl FnMut(u64, Option<u64>),
    ) -> Result<(), String> {
        vmux_artifact::download::RemoteArtifact::fetch_unverified_to(
            url,
            destination,
            vmux_artifact::download::PACKAGE_MAX_BYTES,
            progress,
            self.0.checker(),
        )
        .map_err(|error| error.to_string())
    }
}
