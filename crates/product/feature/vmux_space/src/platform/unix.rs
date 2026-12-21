use std::fs::OpenOptions;
use std::path::Path;

use super::SpacePlatform;

pub(crate) struct Host;

impl SpacePlatform for Host {
    fn sync_dir(dir: &Path) -> std::io::Result<()> {
        OpenOptions::new().read(true).open(dir)?.sync_all()
    }
}
