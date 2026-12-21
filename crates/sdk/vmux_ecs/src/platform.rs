use std::fs::OpenOptions;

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
    fn apply_nonblock_read_flags(options: &mut OpenOptions);

    #[cfg(all(host, feature = "host"))]
    fn apply_nofollow_nonblock_flags(options: &mut OpenOptions);
}
