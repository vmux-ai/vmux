pub use client::{EngineClient, Owner, Status};
pub use docker::{
    Client as DockerClient, Condition as DockerCondition, Container,
    Dependency as DockerDependency, Port as DockerPort,
};
pub use engine::{Engine, EnginePlugin, Failure, Phase};
use platform::NativeVmRun;
pub use process::{Executable, NetworkProxy, ParentWatch, VmEnvConfig};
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

pub struct NativeVm(Settings);

impl NativeVm {
    pub fn new(settings: Settings) -> Self {
        Self(settings)
    }

    pub fn run(self) -> std::io::Result<()> {
        NativeVmRun::try_from(self.0)?;
        Ok(())
    }
}
