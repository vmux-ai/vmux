use std::fs::OpenOptions;
use std::io::{self, Read, Seek, SeekFrom};
#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt;

use vmux_vm::{Settings, SettingsPaths};

pub(crate) struct EngineLogsIo;

impl EngineLogsIo {
    const MAX_LOG_TAIL_BYTES: u64 = 65536;

    pub(crate) fn read(settings: &Settings) -> io::Result<String> {
        let mut logs = String::new();
        for path in [
            SettingsPaths(settings).log(),
            settings.directory.join("guest.log"),
        ] {
            let meta = match std::fs::symlink_metadata(&path) {
                Ok(meta) => meta,
                Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                Err(error) => return Err(error),
            };
            if meta.file_type().is_symlink() || !meta.file_type().is_file() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "VM log path must be a regular file",
                ));
            }
            let mut options = OpenOptions::new();
            options.read(true);
            #[cfg(unix)]
            options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
            let mut file = match options.open(&path) {
                Ok(file) => file,
                Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                Err(error) => return Err(error),
            };
            let opened = file.metadata()?;
            if !opened.file_type().is_file() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "VM log path must be a regular file",
                ));
            }
            file.seek(SeekFrom::Start(
                opened.len().saturating_sub(Self::MAX_LOG_TAIL_BYTES),
            ))?;
            let mut bytes = Vec::new();
            file.take(Self::MAX_LOG_TAIL_BYTES)
                .read_to_end(&mut bytes)?;
            logs.push_str(&String::from_utf8_lossy(&bytes));
        }
        Ok(logs)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_caps_tail_to_64kib() {
        let dir = tempfile::tempdir().unwrap();
        let settings = Settings::new(dir.path(), dir.path());
        let mut payload = vec![b'a'; 128 * 1024];
        payload.extend_from_slice(b"TAIL");
        std::fs::write(dir.path().join("guest.log"), payload).unwrap();
        let logs = EngineLogsIo::read(&settings).unwrap();
        assert_eq!(logs.len(), 65536);
        assert!(logs.ends_with("TAIL"));
    }

    #[cfg(unix)]
    #[test]
    fn read_rejects_symlinks_and_fifos() {
        let dir = tempfile::tempdir().unwrap();
        let secret = dir.path().join("secret.txt");
        std::fs::write(&secret, "top-secret").unwrap();
        let link = dir.path().join("guest.log");
        std::os::unix::fs::symlink(&secret, &link).unwrap();
        let settings = Settings::new(dir.path(), dir.path());
        assert!(EngineLogsIo::read(&settings).is_err());

        std::fs::remove_file(&link).unwrap();
        let c_fifo = std::ffi::CString::new(link.to_str().unwrap()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(c_fifo.as_ptr(), 0o600) }, 0);
        assert!(EngineLogsIo::read(&settings).is_err());
    }
}
