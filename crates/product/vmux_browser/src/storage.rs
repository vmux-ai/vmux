use std::fs;
use std::path::{Path, PathBuf};

pub(crate) struct LocalFs(PathBuf);

impl LocalFs {
    pub(crate) fn is_file(path: impl AsRef<Path>) -> bool {
        let target = Self(path.as_ref().to_path_buf());
        fs::metadata(&target.0).is_ok_and(|meta| meta.is_file())
    }
}
