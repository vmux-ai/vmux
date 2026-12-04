pub use docker::{
    Client as DockerClient, Condition as DockerCondition, Container,
    Dependency as DockerDependency, Port as DockerPort,
};
pub use driver::client::{EngineClient, Owner, Status};
pub use engine::{Engine, EnginePlugin, Failure, Phase};
pub use process::{Executable, NetworkProxy};
pub use settings::Settings;

mod batch;
mod connection;
mod control;
mod docker;
mod driver;
mod engine;
mod http;
mod ports;
mod process;
mod root;
mod settings;
mod ssh;

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
mod native;

#[cfg(target_os = "macos")]
mod sandbox;

pub struct NativeVm;

impl NativeVm {
    pub fn run(settings: Settings) -> std::io::Result<()> {
        #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
        {
            native::Context::run(settings)
        }
        #[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
        {
            let _ = settings;
            Err(std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                "the native VM backend currently requires Apple Silicon macOS",
            ))
        }
    }
}
