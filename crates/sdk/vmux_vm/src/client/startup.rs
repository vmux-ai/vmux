use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Child;
use std::thread;
use std::time::Duration;

use vmux_job::process::Reaper;

use super::Status;
use super::preparation::{Owner, Preparation};
use super::shutdown::EngineProbe;
use crate::engine::Phase;
use crate::platform::{
    EngineHelperProcess, EngineHelperSpec, FileRemovedIfExists, NativeBackendSupport,
};
use crate::storage::fs::{ProcessFs, RegularFile, Timeout};
use crate::storage::image::GuestImage;
use crate::storage::ssh::SshConfig;
use crate::{Settings, SettingsIo, SettingsPaths};

pub(super) struct EngineStartup {
    settings: Settings,
}

impl EngineStartup {
    pub(super) fn new(settings: &Settings) -> Self {
        Self {
            settings: settings.clone(),
        }
    }

    pub(super) fn prepare(&self) -> io::Result<()> {
        self.prepare_for(&Preparation::new(None))
    }

    fn prepare_for(&self, preparation: &Preparation<'_>) -> io::Result<()> {
        preparation.check()?;
        let mut settings = self.settings.clone();
        SettingsIo::validate(&mut settings)?;
        vmux_path::SecurePath::restrict_dir(&settings.directory)?;
        let locks = EngineLocks::new(&self.settings.directory);
        let _lock = locks.lock_retry()?;
        let _machine = locks.lock_named("machine.lock")?;
        let _network = locks.lock_named("network.lock")?;
        GuestImage::new(&settings).prepare(preparation)?;
        SshConfig::new(&settings).prepare(preparation)?;
        preparation.check()?;
        SettingsIo::save(&settings)?;
        Ok(())
    }

    pub(super) fn configure(&self) -> io::Result<Settings> {
        let mut settings = self.settings.clone();
        SettingsIo::validate(&mut settings)?;
        let locks = EngineLocks::new(&self.settings.directory);
        let _start = locks.lock_named("start.lock")?;
        let _engine = locks.lock_retry()?;
        let _machine = locks.lock_named("machine.lock")?;
        let _network = locks.lock_named("network.lock")?;
        SettingsIo::save(&settings)?;
        Ok(settings)
    }

    pub(super) fn start(&self, helper: &Path, owner: Option<&Owner>) -> io::Result<Status> {
        if let Some(owner) = owner {
            owner.check()?;
        }
        NativeBackendSupport::try_from(())?;
        let mut settings = self.settings.clone();
        SettingsIo::validate(&mut settings)?;
        let preparation = Preparation::new(owner).watch(&settings.directory)?;
        let locks = EngineLocks::new(&self.settings.directory);
        let wait = ReadinessWait::new(&self.settings);
        let probe = EngineProbe::new(&self.settings);
        let _start = locks.lock_named("start.lock")?;
        preparation.check()?;
        if probe.status().running {
            let saved = Settings::load(&settings.directory.join("settings.ron"))?;
            if saved != settings {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "stop the running VM before changing its resources or shared directory",
                ));
            }
            return wait.wait_ready(None, &preparation);
        }
        locks.wait_retired()?;
        self.prepare_for(&preparation)?;
        let log = RegularFile::new(SettingsPaths::from(&settings).log).open_append()?;
        let helper = ProcessFs::new(&settings.directory).named_helper(helper, "")?;
        let mut child = EngineHelperProcess::try_from(EngineHelperSpec {
            helper: &helper,
            settings: &settings,
            owner_scope: owner.map(|owner| owner.scope.as_path()),
            log,
            check: || preparation.check(),
        })?
        .0;
        let result = wait.wait_ready(Some(&mut child), &preparation);
        wait.finish_launch(child, result)
    }
}

pub(super) struct ReadinessWait {
    settings: Settings,
}

impl ReadinessWait {
    pub(super) fn new(settings: &Settings) -> Self {
        Self {
            settings: settings.clone(),
        }
    }

    pub(super) fn wait_ready(
        &self,
        mut child: Option<&mut Child>,
        preparation: &Preparation<'_>,
    ) -> io::Result<Status> {
        let probe = EngineProbe::new(&self.settings);
        let deadline = Timeout::after(Duration::from_secs(240));
        loop {
            preparation.check()?;
            let status = probe.status();
            if (child.is_none() && !status.running)
                || (status.running
                    && matches!(
                        status.phase,
                        Phase::Stopping | Phase::Stopped | Phase::Failed
                    ))
            {
                return Err(io::Error::other(format!(
                    "container engine stopped during startup; see {}",
                    SettingsPaths::from(&self.settings).log.display()
                )));
            }
            if status.docker_ready {
                FileRemovedIfExists::try_from(self.settings.directory.join("data.new").as_path())?;
                return Ok(status);
            }
            if let Some(child) = child.as_deref_mut()
                && let Some(status) = child.try_wait()?
            {
                return Err(io::Error::other(format!(
                    "container engine exited: {status}; see {}",
                    SettingsPaths::from(&self.settings).log.display()
                )));
            }
            if deadline.expired() {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    format!(
                        "Docker did not become ready; see {}",
                        SettingsPaths::from(&self.settings).log.display()
                    ),
                ));
            }
            thread::sleep(Duration::from_millis(250));
        }
    }

    fn finish_launch(&self, mut child: Child, result: io::Result<Status>) -> io::Result<Status> {
        let probe = EngineProbe::new(&self.settings);
        let locks = EngineLocks::new(&self.settings.directory);
        if result.is_err() {
            let mut stop_sent = probe.request_stop().is_ok();
            let deadline = Timeout::after(Duration::from_secs(65));
            while matches!(child.try_wait(), Ok(None)) && !deadline.expired() {
                if !stop_sent {
                    stop_sent = probe.request_stop().is_ok();
                }
                thread::sleep(Duration::from_millis(50));
            }
            if !matches!(child.try_wait(), Ok(Some(_))) {
                let _ = child.kill();
            }
            let _ = child.wait();
            let _ = locks.wait_retired();
        } else if let Err(error) = Reaper::start(child) {
            let _ = probe.request_stop();
            let _ = locks.wait_retired();
            return Err(error);
        }
        result
    }
}

pub(super) struct EngineLocks {
    directory: PathBuf,
}

impl EngineLocks {
    pub(super) fn new(directory: &Path) -> Self {
        Self {
            directory: directory.to_path_buf(),
        }
    }

    pub(super) fn lock_retry(&self) -> io::Result<File> {
        let deadline = Timeout::after(Duration::from_millis(250));
        loop {
            match self.lock_named("engine.lock") {
                Err(e) if e.kind() == io::ErrorKind::WouldBlock && !deadline.expired() => {
                    thread::sleep(Duration::from_millis(10));
                }
                outcome => return outcome,
            }
        }
    }

    pub(super) fn wait_start(&self, deadline: Timeout) -> io::Result<File> {
        loop {
            match self.lock_named("start.lock") {
                Ok(lock) => return Ok(lock),
                Err(error) if error.kind() == io::ErrorKind::WouldBlock && !deadline.expired() => {
                    thread::sleep(Duration::from_millis(25));
                }
                Err(error) => return Err(error),
            }
        }
    }

    pub(super) fn wait_retired(&self) -> io::Result<()> {
        let deadline = Timeout::after(Duration::from_secs(65));
        loop {
            match ProcessFs::new(&self.directory).retired() {
                Ok(()) => return Ok(()),
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                    if deadline.expired() {
                        return Err(io::Error::new(
                            io::ErrorKind::TimedOut,
                            "previous VM did not finish cleanup",
                        ));
                    }
                    thread::sleep(Duration::from_millis(100));
                }
                Err(error) => return Err(error),
            }
        }
    }

    pub(super) fn lock_named(&self, name: &str) -> io::Result<File> {
        ProcessFs::new(&self.directory).open_lease(name)
    }
}
