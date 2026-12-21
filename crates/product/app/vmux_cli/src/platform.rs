#[cfg(feature = "runtime")]
use std::fs::OpenOptions;
#[cfg(feature = "runtime")]
use std::io;

#[cfg(target_os = "linux")]
pub(crate) use linux::Platform;
#[cfg(target_os = "macos")]
pub(crate) use macos::Platform;
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub(crate) use other::Platform;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
mod other;
#[cfg(all(unix, feature = "runtime"))]
mod unix;

pub(crate) trait CliPlatform {
    fn select_interactive(label: &str, values: &[String]) -> Option<Result<String, String>>;

    #[cfg(feature = "runtime")]
    fn apply_nonblocking_read_flags(options: &mut OpenOptions);

    #[cfg(feature = "runtime")]
    fn open_app() -> io::Result<()>;
}
