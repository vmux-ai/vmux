use std::path::Path;

use super::SpacePlatform;

pub(crate) struct Host;

impl SpacePlatform for Host {
    fn sync_dir(dir: &Path) -> std::io::Result<()> {
        std::fs::File::open(dir)?.sync_all()
    }
}
