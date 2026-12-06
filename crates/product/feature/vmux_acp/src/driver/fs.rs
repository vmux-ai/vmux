#[cfg(feature = "app")]
use std::fs::{File, Metadata, ReadDir};
use std::path::Path;
#[cfg(feature = "service")]
use std::path::PathBuf;

pub(crate) struct ExternalFsIo;

impl ExternalFsIo {
    #[cfg(feature = "app")]
    pub(crate) fn open(path: &Path) -> std::io::Result<File> {
        File::open(path)
    }

    #[cfg(feature = "app")]
    pub(crate) fn file_metadata(file: &File) -> std::io::Result<Metadata> {
        file.metadata()
    }

    #[cfg(feature = "app")]
    pub(crate) fn metadata(path: &Path) -> std::io::Result<Metadata> {
        std::fs::metadata(path)
    }

    #[cfg(feature = "app")]
    pub(crate) fn symlink_metadata(path: &Path) -> std::io::Result<Metadata> {
        std::fs::symlink_metadata(path)
    }

    #[cfg(feature = "app")]
    pub(crate) fn read_dir(path: &Path) -> std::io::Result<ReadDir> {
        std::fs::read_dir(path)
    }

    #[cfg(feature = "service")]
    pub(crate) fn git_common_dir(start: &Path) -> Option<PathBuf> {
        for ancestor in start.ancestors() {
            let marker = ancestor.join(".git");
            let Ok(meta) = std::fs::symlink_metadata(&marker) else {
                continue;
            };
            if meta.is_dir() {
                return marker.canonicalize().ok();
            }
            if !meta.is_file() {
                return None;
            }
            let raw = std::fs::read_to_string(&marker).ok()?;
            let gitdir = raw.trim().strip_prefix("gitdir:")?.trim();
            let resolved = {
                let candidate = Path::new(gitdir);
                if candidate.is_absolute() {
                    candidate.to_path_buf()
                } else {
                    ancestor.join(candidate)
                }
            }
            .canonicalize()
            .ok()?;
            let commondir_file = resolved.join("commondir");
            if let Ok(common_raw) = std::fs::read_to_string(&commondir_file) {
                let common = common_raw.trim();
                let candidate = Path::new(common);
                let path = if candidate.is_absolute() {
                    candidate.to_path_buf()
                } else {
                    resolved.join(candidate)
                };
                return path.canonicalize().ok();
            }
            return Some(resolved);
        }
        None
    }
}
