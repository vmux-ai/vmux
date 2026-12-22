#[cfg(feature = "jobs")]
pub use storage::activation as activation_io;
pub use storage::archive;
pub use storage::download;
#[cfg(feature = "jobs")]
pub use storage::install as install_io;
pub use storage::store;
#[cfg(feature = "jobs")]
pub use storage::temporary;

#[cfg(feature = "jobs")]
pub mod activation;
#[cfg(feature = "jobs")]
pub mod http;
pub mod package_path;
mod platform;
mod storage;
#[allow(dead_code)]
mod win32_spec;
