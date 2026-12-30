#[cfg(test)]
use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};
#[cfg(test)]
use std::process::Child;

pub use preparation::Owner;
pub(crate) use preparation::Preparation;

use shutdown::{EngineShutdown, OwnedShutdown};
use startup::{EngineStartup, ReadinessWait};

use crate::Settings;
#[cfg(test)]
use crate::SettingsPaths;
use crate::engine::{Phase, Runtime};
use crate::http::UnixHttp;
#[cfg(test)]
use crate::platform::StopCommandSent;
#[cfg(test)]
use crate::storage::fs::ProcessFs;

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

pub struct EngineClient {
    settings: Settings,
}

impl TryFrom<(EngineClient, PathBuf)> for EngineClient {
    type Error = io::Error;

    fn try_from((client, helper): (EngineClient, PathBuf)) -> io::Result<Self> {
        Runtime::new(client.settings.clone(), helper).run()?;
        Ok(client)
    }
}

impl EngineClient {
    pub fn new(settings: Settings) -> Self {
        Self { settings }
    }

    pub fn prepare(&self) -> io::Result<()> {
        EngineStartup::try_from((&self.settings, &Preparation::new(None)))?;
        Ok(())
    }

    pub fn configure(&self) -> io::Result<Settings> {
        EngineStartup::try_from(&self.settings).map(|configured| configured.0)
    }

    pub fn start(&self, helper: &Path) -> io::Result<Status> {
        ReadinessWait::try_from((&self.settings, helper, None)).map(|wait| wait.0)
    }

    pub fn start_owned(&self, helper: &Path, owner: &Owner) -> io::Result<Status> {
        ReadinessWait::try_from((&self.settings, helper, Some(owner))).map(|wait| wait.0)
    }

    pub fn stop(&self) -> io::Result<()> {
        EngineShutdown::try_from(&self.settings)?;
        Ok(())
    }

    pub fn stop_owned(&self, owner: &Owner) -> io::Result<()> {
        OwnedShutdown::try_from((&self.settings, owner))?;
        Ok(())
    }

    pub fn status(&self) -> Status {
        Status::from(&self.settings)
    }

    #[cfg(test)]
    pub(crate) fn request_stop(&self) -> io::Result<()> {
        StopCommandSent::try_from((
            SettingsPaths::from(&self.settings).control_socket.as_path(),
            "VM refused shutdown",
        ))
        .map(|sent| sent.0)
    }

    pub(crate) fn ping(path: &Path) -> bool {
        match UnixHttp::new(path).get("/_ping") {
            Ok(response) => matches!(response.require_success(), Ok(body) if body == b"OK"),
            Err(_) => false,
        }
    }

    #[cfg(test)]
    fn wait_ready(
        &self,
        child: Option<&mut Child>,
        preparation: &Preparation<'_>,
    ) -> io::Result<Status> {
        ReadinessWait::try_from((&self.settings, child, preparation)).map(|wait| wait.0)
    }

    #[cfg(test)]
    fn lock(&self) -> io::Result<File> {
        ProcessFs::new(&self.settings.directory).open_lease("engine.lock")
    }

    #[cfg(test)]
    fn lock_named(&self, name: &str) -> io::Result<File> {
        ProcessFs::new(&self.settings.directory).open_lease(name)
    }
}

#[cfg(test)]
mod tests;
