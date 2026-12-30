use std::io;

pub use client::{EngineClient, EngineShutdown, EngineStartup, OwnedShutdown, Owner, Status};
pub use docker::{
    Client as DockerClient, Condition as DockerCondition, Container, ContainerRemoved,
    ContainerRestarted, ContainerStopped, Dependency as DockerDependency, Output as ContainerLogs,
    Port as DockerPort,
};
pub use engine::{Engine, EnginePlugin, Failure, Phase};
use platform::NativeVmRun;
pub use process::{EnvConfig, Executable, NetworkProxy, ParentWatch};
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

pub struct NativeVm;

impl TryFrom<Settings> for NativeVm {
    type Error = io::Error;

    fn try_from(settings: Settings) -> io::Result<Self> {
        NativeVmRun::try_from(settings)?;
        Ok(Self)
    }
}
