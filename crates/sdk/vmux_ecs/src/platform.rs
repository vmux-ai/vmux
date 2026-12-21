use std::fs::OpenOptions;

pub(crate) use digest::DigestPlatform;
#[cfg(not(unix))]
pub(crate) use fallback::Host;
#[cfg(all(host, feature = "host"))]
pub(crate) use page::PageAssetsPlatform;
#[cfg(unix)]
pub(crate) use unix::Host;

#[cfg(feature = "clipboard")]
pub(crate) mod clipboard;
mod digest;
#[cfg(not(unix))]
mod fallback;
#[cfg(all(host, feature = "host"))]
mod page;
#[cfg(unix)]
mod unix;

pub(crate) trait EcsPlatform {
    fn apply_nonblock_read_flags(options: &mut OpenOptions);

    #[cfg(all(host, feature = "host"))]
    fn apply_nofollow_nonblock_flags(options: &mut OpenOptions);
}
