use std::io;
use std::path::{Path, PathBuf};
#[cfg(test)]
use std::process::Child;

pub use preparation::Owner;
pub(crate) use preparation::Preparation;
pub use shutdown::{EngineShutdown, OwnedShutdown};
pub use startup::EngineStartup;

use startup::ReadinessWait;

use crate::Settings;
#[cfg(test)]
use crate::SettingsPaths;
use crate::engine::{Phase, Runtime};
#[cfg(test)]
use crate::platform::StopCommandSent;
#[cfg(test)]
use crate::process::Lease;

mod preparation;
mod shutdown;
mod startup;

#[derive(Clone, Debug)]
pub struct Status {
    pub running: bool,
    pub docker_ready: bool,
    pub socket: PathBuf,
    pub log: PathBuf,
    pub phase: Phase,
    pub failure: Option<String>,
}

impl TryFrom<(&Settings, &Path)> for Status {
    type Error = io::Error;

    fn try_from((settings, helper): (&Settings, &Path)) -> io::Result<Self> {
        ReadinessWait::try_from((settings, helper, None)).map(|wait| wait.0)
    }
}

impl TryFrom<(&Settings, &Path, &Owner)> for Status {
    type Error = io::Error;

    fn try_from((settings, helper, owner): (&Settings, &Path, &Owner)) -> io::Result<Self> {
        ReadinessWait::try_from((settings, helper, Some(owner))).map(|wait| wait.0)
    }
}

pub struct EngineClient {
    pub settings: Settings,
}

impl From<Settings> for EngineClient {
    fn from(settings: Settings) -> Self {
        Self { settings }
    }
}

impl TryFrom<(EngineClient, PathBuf)> for EngineClient {
    type Error = io::Error;

    fn try_from((client, helper): (EngineClient, PathBuf)) -> io::Result<Self> {
        Runtime::try_from((client.settings.clone(), helper))?;
        Ok(client)
    }
}

#[cfg(test)]
impl EngineClient {
    pub(crate) fn request_stop(&self) -> io::Result<()> {
        StopCommandSent::try_from((
            SettingsPaths::from(&self.settings).control_socket.as_path(),
            "VM refused shutdown",
        ))
        .map(|sent| sent.0)
    }

    fn wait_ready(
        &self,
        child: Option<&mut Child>,
        preparation: &Preparation<'_>,
    ) -> io::Result<Status> {
        ReadinessWait::try_from((&self.settings, child, preparation)).map(|wait| wait.0)
    }

    fn lock(&self) -> io::Result<Lease> {
        Lease::try_from((self.settings.directory.as_path(), "engine.lock"))
    }

    fn lock_named(&self, name: &str) -> io::Result<Lease> {
        Lease::try_from((self.settings.directory.as_path(), name))
    }
}

#[cfg(test)]
mod tests;
