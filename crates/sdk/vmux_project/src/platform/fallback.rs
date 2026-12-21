use std::path::Path;

use super::ProjectPlatform;
use crate::Error;

pub(crate) struct Host;

impl ProjectPlatform for Host {
    fn symlink_dir(_original: &Path, _link: &Path) -> Result<(), Error> {
        Err(Error::Unavailable(
            "directory attachments are unavailable on this platform".to_string(),
        ))
    }
}
