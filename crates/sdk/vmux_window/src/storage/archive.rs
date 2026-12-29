use std::fs;
use std::path::{Component, Path, PathBuf};

use flate2::read::GzDecoder;
use tar::Archive;

pub(super) struct UpdateArchiveUnpacker<'a>(pub(super) &'a [u8], pub(super) &'a Path);

impl TryFrom<UpdateArchiveUnpacker<'_>> for PathBuf {
    type Error = String;

    fn try_from(unpacker: UpdateArchiveUnpacker<'_>) -> Result<Self, Self::Error> {
        let stage_dir = unpacker.1;
        fs::create_dir_all(stage_dir).map_err(|error| format!("install failed: {error}"))?;
        let mut tar_archive = Archive::new(GzDecoder::new(unpacker.0));
        let entries = tar_archive.entries().map_err(|error| {
            let _ = fs::remove_dir_all(stage_dir);
            format!("install failed: {error}")
        })?;
        for entry in entries {
            let mut entry = entry.map_err(|error| {
                let _ = fs::remove_dir_all(stage_dir);
                format!("install failed: {error}")
            })?;
            let rel = entry.path().map_err(|error| {
                let _ = fs::remove_dir_all(stage_dir);
                format!("install failed: {error}")
            })?;
            if rel.is_absolute()
                || rel
                    .components()
                    .any(|component| matches!(component, Component::ParentDir))
            {
                let _ = fs::remove_dir_all(stage_dir);
                return Err("install failed: update archive contains unsafe path".to_string());
            }
            entry.unpack_in(stage_dir).map_err(|error| {
                let _ = fs::remove_dir_all(stage_dir);
                format!("install failed: {error}")
            })?;
        }
        for entry in fs::read_dir(stage_dir).map_err(|error| {
            let _ = fs::remove_dir_all(stage_dir);
            format!("install failed: {error}")
        })? {
            let path = entry
                .map_err(|error| {
                    let _ = fs::remove_dir_all(stage_dir);
                    format!("install failed: {error}")
                })?
                .path();
            if path.is_dir() && path.extension().is_some_and(|ext| ext == "app") {
                return Ok(path);
            }
        }
        let _ = fs::remove_dir_all(stage_dir);
        Err("install failed: update archive did not contain a .app bundle".to_string())
    }
}
