#[cfg(feature = "runtime")]
use std::fs::OpenOptions;
#[cfg(feature = "runtime")]
use std::io;

#[cfg(feature = "runtime")]
use super::CliEnvConfig;
use super::CliPlatform;
#[cfg(all(unix, feature = "runtime"))]
use super::unix::UnixPlatform;

pub(crate) struct Platform;

impl CliPlatform for Platform {
    fn select_interactive(label: &str, values: &[String]) -> Option<Result<String, String>> {
        #[cfg(all(unix, feature = "runtime"))]
        {
            UnixPlatform::select_interactive(label, values)
        }
        #[cfg(not(all(unix, feature = "runtime")))]
        {
            let _ = (label, values);
            None
        }
    }

    #[cfg(feature = "runtime")]
    fn apply_nonblocking_read_flags(options: &mut OpenOptions) {
        #[cfg(unix)]
        UnixPlatform::apply_nonblocking_read_flags(options);
        #[cfg(not(unix))]
        let _ = options;
    }

    #[cfg(feature = "runtime")]
    fn open_app(_env: &CliEnvConfig) -> io::Result<()> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "launching the Vmux app is not supported on this platform yet",
        ))
    }
}
