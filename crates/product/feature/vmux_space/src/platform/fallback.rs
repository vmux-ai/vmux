use std::path::Path;

use super::SpacePlatform;

pub(crate) struct Host;

impl SpacePlatform for Host {
    fn sync_dir(_dir: &Path) -> std::io::Result<()> {
        Ok(())
    }
}
