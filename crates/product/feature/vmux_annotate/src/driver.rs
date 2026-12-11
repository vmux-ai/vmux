use std::path::{Path, PathBuf};

use vmux_api::annotate::StoredSpaceAnnotations;

const MAX_STORE_BYTES: u64 = 4 * 1024 * 1024;

pub(crate) struct AnnotationStoreIo;

impl AnnotationStoreIo {
    pub(crate) fn default_root() -> PathBuf {
        vmux_profile::ProfilePaths::current()
            .profile()
            .join("annotations")
    }

    pub(crate) fn load(path: &Path) -> Result<StoredSpaceAnnotations, String> {
        match vmux_path::BoundedFile::read_regular_to_string(path, MAX_STORE_BYTES) {
            Ok(raw) => ron::from_str::<StoredSpaceAnnotations>(&raw)
                .map_err(|error| format!("invalid annotations store: {error}")),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                Ok(StoredSpaceAnnotations {
                    version: 1,
                    next_number: 1,
                    items: Vec::new(),
                })
            }
            Err(error) => Err(error.to_string()),
        }
    }

    pub(crate) fn save(path: &Path, stored: &StoredSpaceAnnotations) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        }
        let serialized = ron::ser::to_string_pretty(stored, ron::ser::PrettyConfig::new())
            .map_err(|error| error.to_string())?;
        vmux_path::AtomicFile::write_with_mode(path, serialized.as_bytes(), 0o644)
            .map_err(|error| error.to_string())
    }
}
