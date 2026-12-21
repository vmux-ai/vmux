pub use client::{EngineClient, Owner, Status};
pub use docker::{
    Client as DockerClient, Condition as DockerCondition, Container,
    Dependency as DockerDependency, Port as DockerPort,
};
pub use engine::{Engine, EnginePlugin, Failure, Phase};
pub use process::{Executable, NetworkProxy};
pub use settings::{Settings, SettingsPaths};
pub use storage::settings::SettingsIo;

mod batch;
mod client;
mod connection;
mod control;
mod docker;
mod engine;
mod http;
mod platform;
mod ports;
mod process;
mod settings;
mod storage;

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
mod native;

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
