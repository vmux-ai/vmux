use std::path::Path;

use super::ProjectPlatform;
use crate::Error;

pub(crate) struct Host;

impl ProjectPlatform for Host {
    fn symlink_dir(original: &Path, link: &Path) -> Result<(), Error> {
        std::os::unix::fs::symlink(original, link)
            .map_err(|error| Error::Unavailable(error.to_string()))
    }
}
