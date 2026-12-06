pub(crate) struct PrivateFile(std::path::PathBuf);

impl PrivateFile {
    pub(crate) fn new(path: impl Into<std::path::PathBuf>) -> Self {
        Self(path.into())
    }

    pub(crate) fn write(&self, contents: impl AsRef<[u8]>) -> std::io::Result<()> {
        vmux_path::AtomicFile::write_private(&self.0, contents.as_ref())
    }
}

pub(crate) struct RemoteFs;

impl RemoteFs {
    pub(crate) fn read_to_string(path: &std::path::Path) -> std::io::Result<String> {
        std::fs::read_to_string(path)
    }

    pub(crate) fn write(path: &std::path::Path, contents: impl AsRef<[u8]>) -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(path, contents)
    }

    pub(crate) fn remove_file(path: &std::path::Path) -> std::io::Result<()> {
        std::fs::remove_file(path)
    }
}
