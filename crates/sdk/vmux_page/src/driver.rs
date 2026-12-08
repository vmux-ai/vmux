#[cfg(native_host)]
pub(crate) use renderer::{
    NativeRenderer, NativeUpdate, mount_page, set_page_appearance, set_page_bounds, unmount_page,
};

#[cfg(feature = "hot-reload")]
pub(crate) fn read_stylesheet(path: &std::path::Path) -> Result<String, std::io::Error> {
    const MAX_STYLESHEET_BYTES: u64 = 16 * 1024 * 1024;
    let meta = std::fs::symlink_metadata(path)?;
    if meta.file_type().is_symlink() || !meta.file_type().is_file() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "stylesheet must be a regular file",
        ));
    }
    if meta.len() > MAX_STYLESHEET_BYTES {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "stylesheet exceeds size limit",
        ));
    }
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::custom_flags(
        &mut options,
        libc::O_NONBLOCK | libc::O_NOFOLLOW,
    );
    let file = options.open(path)?;
    let opened = file.metadata()?;
    if !opened.file_type().is_file() || opened.len() > MAX_STYLESHEET_BYTES {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "stylesheet must be a regular file within size limit",
        ));
    }
    let mut bytes = Vec::with_capacity(opened.len() as usize);
    std::io::Read::read_to_end(
        &mut std::io::Read::take(file, MAX_STYLESHEET_BYTES + 1),
        &mut bytes,
    )?;
    if bytes.len() as u64 > MAX_STYLESHEET_BYTES {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "stylesheet exceeds size limit",
        ));
    }
    String::from_utf8(bytes)
        .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))
}

pub(crate) mod reactor;
#[cfg(native_host)]
mod renderer;
