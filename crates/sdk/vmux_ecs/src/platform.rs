use std::fs::File;
#[cfg(all(host, feature = "host"))]
use std::fs::OpenOptions;
use std::io;
use std::path::Path;

#[cfg(not(unix))]
pub(crate) use fallback::Host;
#[cfg(unix)]
pub(crate) use unix::Host;

#[cfg(feature = "clipboard")]
pub(crate) mod clipboard;
#[cfg(not(unix))]
mod fallback;
#[cfg(unix)]
mod unix;

pub(crate) trait EcsPlatform {
    fn open_regular_nonblock(path: &Path) -> io::Result<File>;

    #[cfg(all(host, feature = "host"))]
    fn apply_nofollow_nonblock_flags(options: &mut OpenOptions);
}
