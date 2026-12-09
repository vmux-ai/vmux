use std::fs::{DirEntry, File, Metadata, OpenOptions, Permissions};
use std::io::Read;
#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

pub(crate) struct EditorFsIo;

#[allow(dead_code)]
impl EditorFsIo {
    pub(crate) fn read(path: impl AsRef<Path>) -> std::io::Result<Vec<u8>> {
        std::fs::read(path)
    }

    pub(crate) fn read_bounded_regular(
        path: impl AsRef<Path>,
        max_bytes: u64,
    ) -> std::io::Result<Option<Vec<u8>>> {
        let mut options = OpenOptions::new();
        options.read(true);
        #[cfg(unix)]
        options.custom_flags(libc::O_NONBLOCK);
        let file = options.open(path.as_ref())?;
        let metadata = file.metadata()?;
        if !metadata.file_type().is_file() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "path is not a regular file",
            ));
        }
        if metadata.len() > max_bytes {
            return Ok(None);
        }
        let mut bytes = Vec::with_capacity(metadata.len().min(max_bytes) as usize);
        file.take(max_bytes.saturating_add(1))
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 > max_bytes {
            return Ok(None);
        }
        Ok(Some(bytes))
    }

    pub(crate) fn read_to_string(path: impl AsRef<Path>) -> std::io::Result<String> {
        std::fs::read_to_string(path)
    }

    pub(crate) fn read_bounded_utf8(
        path: impl AsRef<Path>,
        max_bytes: u64,
    ) -> std::io::Result<String> {
        let mut options = OpenOptions::new();
        options.read(true);
        #[cfg(unix)]
        options.custom_flags(libc::O_NONBLOCK);
        let file = options.open(path.as_ref())?;
        let opened = file.metadata()?;
        if !opened.file_type().is_file() || opened.len() > max_bytes {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "file is not a regular file within size limit",
            ));
        }
        let mut bytes = Vec::with_capacity(opened.len() as usize);
        file.take(max_bytes.saturating_add(1))
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 > max_bytes {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "file exceeds size limit",
            ));
        }
        String::from_utf8(bytes)
            .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))
    }

    pub(crate) fn read_bounded_regular_utf8(
        path: impl AsRef<Path>,
        max_bytes: u64,
    ) -> std::io::Result<String> {
        let mut options = OpenOptions::new();
        options.read(true);
        #[cfg(unix)]
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
        let file = options.open(path.as_ref())?;
        let metadata = file.metadata()?;
        if !metadata.file_type().is_file() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "path is not a regular file",
            ));
        }
        if metadata.len() > max_bytes {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "file exceeds size limit",
            ));
        }
        let mut bytes = Vec::with_capacity(metadata.len() as usize);
        file.take(max_bytes.saturating_add(1))
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 > max_bytes {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "file exceeds size limit",
            ));
        }
        String::from_utf8(bytes)
            .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))
    }

    pub(crate) fn write(path: impl AsRef<Path>, contents: impl AsRef<[u8]>) -> std::io::Result<()> {
        vmux_path::AtomicFile::write(path.as_ref(), contents.as_ref())
    }

    pub(crate) fn create_dir(path: impl AsRef<Path>) -> std::io::Result<()> {
        std::fs::create_dir(path)
    }

    pub(crate) fn create_dir_all(path: impl AsRef<Path>) -> std::io::Result<()> {
        std::fs::create_dir_all(path)
    }

    pub(crate) fn remove_file(path: impl AsRef<Path>) -> std::io::Result<()> {
        std::fs::remove_file(path)
    }

    pub(crate) fn remove_dir(path: impl AsRef<Path>) -> std::io::Result<()> {
        std::fs::remove_dir(path)
    }

    pub(crate) fn remove_dir_all(path: impl AsRef<Path>) -> std::io::Result<()> {
        std::fs::remove_dir_all(path)
    }

    pub(crate) fn rename(from: impl AsRef<Path>, to: impl AsRef<Path>) -> std::io::Result<()> {
        std::fs::rename(from, to)
    }

    pub(crate) fn copy(from: impl AsRef<Path>, to: impl AsRef<Path>) -> std::io::Result<u64> {
        std::fs::copy(from, to)
    }

    pub(crate) fn hard_link(
        original: impl AsRef<Path>,
        link: impl AsRef<Path>,
    ) -> std::io::Result<()> {
        std::fs::hard_link(original, link)
    }

    pub(crate) fn open(path: impl AsRef<Path>) -> std::io::Result<File> {
        File::open(path)
    }

    pub(crate) fn create(path: impl AsRef<Path>) -> std::io::Result<File> {
        File::create(path)
    }

    pub(crate) fn create_new(path: impl AsRef<Path>) -> std::io::Result<()> {
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)
            .map(|_| ())
    }

    pub(crate) fn canonicalize(path: impl AsRef<Path>) -> std::io::Result<PathBuf> {
        std::fs::canonicalize(path)
    }

    pub(crate) fn open_with(
        options: &OpenOptions,
        path: impl AsRef<Path>,
    ) -> std::io::Result<File> {
        options.open(path)
    }

    pub(crate) fn read_dir(
        path: impl AsRef<Path>,
    ) -> std::io::Result<Vec<std::io::Result<DirEntry>>> {
        Ok(std::fs::read_dir(path)?.collect())
    }

    pub(crate) fn metadata(path: impl AsRef<Path>) -> std::io::Result<Metadata> {
        std::fs::metadata(path)
    }

    pub(crate) fn symlink_metadata(path: impl AsRef<Path>) -> std::io::Result<Metadata> {
        std::fs::symlink_metadata(path)
    }

    pub(crate) fn set_permissions(
        path: impl AsRef<Path>,
        perm: Permissions,
    ) -> std::io::Result<()> {
        std::fs::set_permissions(path, perm)
    }

    pub(crate) fn sync_all(file: &File) -> std::io::Result<()> {
        file.sync_all()
    }

    #[cfg(unix)]
    pub(crate) fn symlink(
        original: impl AsRef<Path>,
        link: impl AsRef<Path>,
    ) -> std::io::Result<()> {
        std::os::unix::fs::symlink(original, link)
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn bounded_reads_reject_fifo_symlink_and_oversized_files() {
        let dir = tempfile::tempdir().unwrap();
        let fifo = dir.path().join("pipe.txt");
        let name = std::ffi::CString::new(fifo.as_os_str().as_encoded_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
        assert!(EditorFsIo::read_bounded_utf8(&fifo, 1024).is_err());
        assert!(EditorFsIo::read_bounded_regular_utf8(&fifo, 1024).is_err());

        let regular = dir.path().join("ok.txt");
        std::fs::write(&regular, "hello").unwrap();
        let link = dir.path().join("link.txt");
        std::os::unix::fs::symlink(&regular, &link).unwrap();
        assert!(EditorFsIo::read_bounded_regular_utf8(&link, 1024).is_err());
        assert!(EditorFsIo::read_bounded_utf8(&regular, 4).is_err());
        assert!(EditorFsIo::read_bounded_regular_utf8(&regular, 4).is_err());
        assert_eq!(
            EditorFsIo::read_bounded_regular_utf8(&regular, 5).unwrap(),
            "hello"
        );
    }
}
