#[cfg(feature = "runtime")]
use std::fs::OpenOptions;
#[cfg(feature = "runtime")]
use std::io;
#[cfg(feature = "runtime")]
use std::process::Command;

#[cfg(feature = "runtime")]
use super::CliEnvConfig;
use super::CliPlatform;
#[cfg(feature = "runtime")]
use super::unix::UnixPlatform;

pub(crate) struct Platform;

impl CliPlatform for Platform {
    fn select_interactive(label: &str, values: &[String]) -> Option<Result<String, String>> {
        #[cfg(feature = "runtime")]
        {
            UnixPlatform::select_interactive(label, values)
        }
        #[cfg(not(feature = "runtime"))]
        {
            let _ = (label, values);
            None
        }
    }

    #[cfg(feature = "runtime")]
    fn apply_nonblocking_read_flags(options: &mut OpenOptions) {
        UnixPlatform::apply_nonblocking_read_flags(options);
    }

    #[cfg(feature = "runtime")]
    fn open_app(_env: &CliEnvConfig) -> io::Result<()> {
        match Command::new("open").arg("-a").arg("Vmux").status() {
            Ok(status) if status.success() => Ok(()),
            Ok(status) => Err(io::Error::other(format!(
                "open -a Vmux exited with {status}"
            ))),
            Err(error) => Err(error),
        }
    }
}
