#[cfg(target_os = "macos")]
pub(crate) mod macos_input;
#[cfg(target_os = "macos")]
pub(crate) mod macos_url;
#[cfg(target_os = "macos")]
pub(crate) mod macos_window;
#[cfg(target_os = "macos")]
pub(crate) mod window_input;

pub(crate) struct MediaPermissionIo;

impl MediaPermissionIo {
    const MAX_BYTES: u64 = 1024 * 1024;

    pub(crate) fn read(path: &std::path::Path) -> std::io::Result<String> {
        let mut options = std::fs::OpenOptions::new();
        options.read(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::custom_flags(
            &mut options,
            libc::O_NONBLOCK | libc::O_NOFOLLOW | libc::O_CLOEXEC,
        );
        let file = options.open(path)?;
        let meta = file.metadata()?;
        if !meta.file_type().is_file() || meta.len() > Self::MAX_BYTES {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "media permissions must be a regular file within size limit",
            ));
        }
        let mut bytes = Vec::with_capacity(meta.len() as usize);
        std::io::Read::read_to_end(
            &mut std::io::Read::take(file, Self::MAX_BYTES + 1),
            &mut bytes,
        )?;
        if bytes.len() as u64 > Self::MAX_BYTES {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "media permissions exceed size limit",
            ));
        }
        String::from_utf8(bytes)
            .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))
    }

    pub(crate) fn write(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
        static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let parent = path.parent().ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "media permissions path needs a parent directory",
            )
        })?;
        std::fs::create_dir_all(parent)?;
        for _ in 0..16 {
            let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let tmp = parent.join(format!(
                ".media_permissions.{}.{seq}.tmp",
                std::process::id()
            ));
            let mut options = std::fs::OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            std::os::unix::fs::OpenOptionsExt::custom_flags(&mut options, libc::O_NOFOLLOW);
            let mut file = match options.open(&tmp) {
                Ok(file) => file,
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error),
            };
            let result = (|| -> std::io::Result<()> {
                std::io::Write::write_all(&mut file, bytes)?;
                file.sync_all()?;
                drop(file);
                std::fs::rename(&tmp, path)?;
                #[cfg(unix)]
                std::fs::File::open(parent)?.sync_all()?;
                Ok(())
            })();
            if result.is_err() {
                let _ = std::fs::remove_file(&tmp);
            }
            return result;
        }
        Err(std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            "media permissions temp file collision",
        ))
    }
}
