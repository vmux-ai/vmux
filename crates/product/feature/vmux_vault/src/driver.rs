#[cfg(feature = "host")]
pub(crate) mod reconcile;
#[cfg(feature = "host")]
pub(crate) mod vault;

pub(crate) struct VaultFileIo;

impl VaultFileIo {
    const MAX_FILE_BYTES: u64 = 64 * 1024 * 1024;

    pub(crate) fn read_regular_bounded(path: &std::path::Path) -> Result<Vec<u8>, String> {
        let mut options = std::fs::OpenOptions::new();
        options.read(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::custom_flags(
            &mut options,
            libc::O_NONBLOCK | libc::O_NOFOLLOW | libc::O_CLOEXEC,
        );
        let file = options.open(path).map_err(|error| error.to_string())?;
        let meta = file.metadata().map_err(|error| error.to_string())?;
        if !meta.file_type().is_file() || meta.len() > Self::MAX_FILE_BYTES {
            return Err(format!(
                "Vault file is not a regular file within size limit: {}",
                path.display()
            ));
        }
        let mut bytes = Vec::with_capacity(meta.len() as usize);
        std::io::Read::read_to_end(
            &mut std::io::Read::take(file, Self::MAX_FILE_BYTES + 1),
            &mut bytes,
        )
        .map_err(|error| error.to_string())?;
        if bytes.len() as u64 > Self::MAX_FILE_BYTES {
            return Err(format!("Vault file exceeds size limit: {}", path.display()));
        }
        Ok(bytes)
    }

    pub(crate) fn read_regular_utf8_optional(
        path: &std::path::Path,
    ) -> Result<Option<String>, String> {
        let mut options = std::fs::OpenOptions::new();
        options.read(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::custom_flags(
            &mut options,
            libc::O_NONBLOCK | libc::O_NOFOLLOW | libc::O_CLOEXEC,
        );
        let file = match options.open(path) {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.to_string()),
        };
        let meta = file.metadata().map_err(|error| error.to_string())?;
        if !meta.file_type().is_file() || meta.len() > Self::MAX_FILE_BYTES {
            return Err(format!(
                "Vault file is not a regular file within size limit: {}",
                path.display()
            ));
        }
        let mut bytes = Vec::with_capacity(meta.len() as usize);
        std::io::Read::read_to_end(
            &mut std::io::Read::take(file, Self::MAX_FILE_BYTES + 1),
            &mut bytes,
        )
        .map_err(|error| error.to_string())?;
        if bytes.len() as u64 > Self::MAX_FILE_BYTES {
            return Err(format!("Vault file exceeds size limit: {}", path.display()));
        }
        String::from_utf8(bytes)
            .map(Some)
            .map_err(|error| error.to_string())
    }
}
