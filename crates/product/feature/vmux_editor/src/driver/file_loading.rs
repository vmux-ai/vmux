use std::fs::OpenOptions;
use std::io::{self, Read};
#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use vmux_ecs::event::FileDirEntry;
use vmux_job::Job;

#[derive(Clone)]
pub(crate) struct Inspect {
    pub path: PathBuf,
}

impl Inspect {
    pub(crate) fn modified_at(path: &Path) -> Option<std::time::SystemTime> {
        std::fs::metadata(path).ok()?.modified().ok()
    }
}

impl Job for Inspect {
    type Output = io::Result<std::fs::Metadata>;

    fn run(self) -> Self::Output {
        std::fs::metadata(self.path)
    }
}

#[derive(Clone)]
pub(crate) struct Directory {
    pub path: PathBuf,
}

impl Job for Directory {
    type Output = io::Result<Vec<FileDirEntry>>;

    fn run(self) -> Self::Output {
        let directory = std::fs::read_dir(self.path)?;
        let mut entries = Vec::new();
        for entry in directory {
            let Ok(entry) = entry else {
                continue;
            };
            let path = entry.path();
            let is_dir = match entry.file_type() {
                Ok(kind) if kind.is_dir() => true,
                Ok(kind) if kind.is_symlink() => {
                    std::fs::metadata(&path).is_ok_and(|metadata| metadata.is_dir())
                }
                _ => false,
            };
            entries.push(FileDirEntry {
                name: entry.file_name().to_string_lossy().into_owned(),
                path: path.to_string_lossy().into_owned(),
                is_dir,
            });
        }
        Ok(entries)
    }
}

#[derive(Clone)]
pub(crate) struct Bytes {
    pub path: PathBuf,
    pub maximum: u64,
}

impl Job for Bytes {
    type Output = io::Result<Vec<u8>>;

    fn run(self) -> Self::Output {
        let mut options = OpenOptions::new();
        options.read(true);
        #[cfg(unix)]
        options.custom_flags(libc::O_NONBLOCK);
        let file = options.open(&self.path)?;
        if !file.metadata()?.file_type().is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "not a regular file",
            ));
        }
        let mut bytes = Vec::new();
        file.take(self.maximum.saturating_add(1))
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 > self.maximum {
            return Err(io::Error::other(format!(
                "file too large (max {} bytes)",
                self.maximum
            )));
        }
        Ok(bytes)
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn bytes_job_rejects_fifo_without_blocking_and_follows_regular_symlinks() {
        let dir = tempfile::tempdir().unwrap();
        let fifo = dir.path().join("pipe");
        let cname = std::ffi::CString::new(fifo.as_os_str().as_encoded_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(cname.as_ptr(), 0o600) }, 0);
        let err = Bytes {
            path: fifo,
            maximum: 1024,
        }
        .run()
        .unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput);

        let target = dir.path().join("target.txt");
        std::fs::write(&target, b"ok").unwrap();
        let link = dir.path().join("link.txt");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        assert_eq!(
            Bytes {
                path: link,
                maximum: 1024,
            }
            .run()
            .unwrap(),
            b"ok"
        );
    }
}
