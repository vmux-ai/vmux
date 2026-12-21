use std::path::Path;

use crate::Result;

pub(crate) struct PresetCatalogStore;

impl PresetCatalogStore {
    pub(crate) fn read(path: &Path) -> Result<String> {
        vmux_path::BoundedFile::read_regular_to_string(path, 4 * 1024 * 1024).map_err(|error| {
            format!(
                "Failed to read screenshot preset catalog {}: {error}",
                path.display()
            )
            .into()
        })
    }
}
