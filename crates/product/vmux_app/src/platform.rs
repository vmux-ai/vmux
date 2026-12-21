use std::path::Path;

#[cfg(not(unix))]
pub use fallback::Host;
#[cfg(unix)]
pub use unix::Host;

#[cfg(not(unix))]
mod fallback;
#[cfg(unix)]
mod unix;

pub trait ServiceHostPlatform {
    fn restrict_service_dir(path: &Path);

    fn restrict_service_socket(path: &Path);
}
