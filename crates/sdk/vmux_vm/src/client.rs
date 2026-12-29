#[cfg(test)]
use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};
#[cfg(test)]
use std::process::Child;

pub use preparation::Owner;
pub(crate) use preparation::Preparation;

use shutdown::{EngineProbe, EngineShutdown, OwnedShutdown};
use startup::EngineStartup;
#[cfg(test)]
use startup::{EngineLocks, ReadinessWait};

use crate::Settings;
use crate::engine::Phase;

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

impl EngineClient {
    pub fn new(settings: Settings) -> Self {
        Self { settings }
    }

    pub fn prepare(&self) -> io::Result<()> {
        EngineStartup::new(&self.settings).prepare()
    }

    pub fn configure(&self) -> io::Result<Settings> {
        EngineStartup::new(&self.settings).configure()
    }

    pub fn start(&self, helper: &Path) -> io::Result<Status> {
        EngineStartup::new(&self.settings).start(helper, None)
    }

    pub fn start_owned(&self, helper: &Path, owner: &Owner) -> io::Result<Status> {
        EngineStartup::new(&self.settings).start(helper, Some(owner))
    }

    pub fn foreground(&self, helper: &Path) -> io::Result<()> {
        crate::engine::Runtime::new(self.settings.clone(), helper.to_path_buf()).run()
    }

    pub fn stop(&self) -> io::Result<()> {
        EngineShutdown::new(&self.settings).stop()
    }

    pub fn stop_owned(&self, owner: &Owner) -> io::Result<()> {
        OwnedShutdown::new(&self.settings).stop(owner)
    }

    pub fn status(&self) -> Status {
        EngineProbe::new(&self.settings).status()
    }

    #[cfg(test)]
    pub(crate) fn request_stop(&self) -> io::Result<()> {
        EngineProbe::new(&self.settings).request_stop()
    }

    pub(crate) fn ping(path: &Path) -> bool {
        EngineProbe::ping(path)
    }

    #[cfg(test)]
    fn wait_ready(
        &self,
        child: Option<&mut Child>,
        preparation: &Preparation<'_>,
    ) -> io::Result<Status> {
        ReadinessWait::new(&self.settings).wait_ready(child, preparation)
    }

    #[cfg(test)]
    fn lock(&self) -> io::Result<File> {
        EngineLocks::new(&self.settings.directory).lock_named("engine.lock")
    }

    #[cfg(test)]
    fn lock_named(&self, name: &str) -> io::Result<File> {
        EngineLocks::new(&self.settings.directory).lock_named(name)
    }
}

#[cfg(test)]
mod tests;
