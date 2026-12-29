use std::fs::File;
use std::io;
use std::path::Path;
use std::process::Child;
use std::thread;
use std::time::Duration;

use vmux_job::process::Reaper;
use vmux_path::SecurePath;

use super::Status;
use super::preparation::{Owner, Preparation};
use crate::engine::Phase;
use crate::platform::{
    EngineHelperProcess, EngineHelperSpec, FileRemovedIfExists, NativeBackendSupport,
    StopCommandSent,
};
use crate::storage::fs::{ProcessFs, RegularFile, Timeout};
use crate::storage::image::GuestImage;
use crate::storage::ssh::SshConfig;
use crate::{Settings, SettingsIo, SettingsPaths};

pub(super) struct EngineStartup(pub(super) Settings);

impl TryFrom<(&Settings, &Preparation<'_>)> for EngineStartup {
    type Error = io::Error;

    fn try_from((settings, preparation): (&Settings, &Preparation<'_>)) -> io::Result<Self> {
        preparation.check()?;
        let mut settings = settings.clone();
        SettingsIo::validate(&mut settings)?;
        SecurePath::restrict_dir(&settings.directory)?;
        let process_fs = ProcessFs::new(&settings.directory);
        let _lock = EngineLocks::try_from(settings.directory.as_path())?;
        let _machine = process_fs.open_lease("machine.lock")?;
        let _network = process_fs.open_lease("network.lock")?;
        GuestImage::new(&settings).prepare(preparation)?;
        SshConfig::new(&settings).prepare(preparation)?;
        preparation.check()?;
        SettingsIo::save(&settings)?;
        Ok(Self(settings))
    }
}

impl TryFrom<&Settings> for EngineStartup {
    type Error = io::Error;

    fn try_from(settings: &Settings) -> io::Result<Self> {
        let mut settings = settings.clone();
        SettingsIo::validate(&mut settings)?;
        let process_fs = ProcessFs::new(&settings.directory);
        let _start = process_fs.open_lease("start.lock")?;
        let _engine = EngineLocks::try_from(settings.directory.as_path())?;
        let _machine = process_fs.open_lease("machine.lock")?;
        let _network = process_fs.open_lease("network.lock")?;
        SettingsIo::save(&settings)?;
        Ok(Self(settings))
    }
}

pub(super) struct ReadinessWait(pub(super) Status);

impl TryFrom<(&Settings, &Path, Option<&Owner>)> for ReadinessWait {
    type Error = io::Error;

    fn try_from((settings, helper, owner): (&Settings, &Path, Option<&Owner>)) -> io::Result<Self> {
        if let Some(owner) = owner {
            owner.check()?;
        }
        NativeBackendSupport::try_from(())?;
        let mut settings = settings.clone();
        SettingsIo::validate(&mut settings)?;
        let preparation = Preparation::new(owner).watch(&settings.directory)?;
        let process_fs = ProcessFs::new(&settings.directory);
        let _start = process_fs.open_lease("start.lock")?;
        preparation.check()?;
        if Status::from(&settings).running {
            let saved = Settings::load(&settings.directory.join("settings.ron"))?;
            if saved != settings {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "stop the running VM before changing its resources or shared directory",
                ));
            }
            return Self::try_from((&settings, None, &preparation));
        }
        EngineLocks::try_from((settings.directory.as_path(), Duration::from_secs(65)))?;
        EngineStartup::try_from((&settings, &preparation))?;
        let log = RegularFile::new(SettingsPaths::from(&settings).log).open_append()?;
        let helper = process_fs.named_helper(helper, "")?;
        let mut child = EngineHelperProcess::try_from(EngineHelperSpec {
            helper: &helper,
            settings: &settings,
            owner_scope: owner.map(|owner| owner.scope.as_path()),
            log,
            check: || preparation.check(),
        })?
        .0;
        let result = Self::try_from((&settings, Some(&mut child), &preparation)).map(|wait| wait.0);
        Self::try_from((&settings, child, result))
    }
}

impl TryFrom<(&Settings, Option<&mut Child>, &Preparation<'_>)> for ReadinessWait {
    type Error = io::Error;

    fn try_from(
        (settings, mut child, preparation): (&Settings, Option<&mut Child>, &Preparation<'_>),
    ) -> io::Result<Self> {
        let mut deadline = Timeout::from(Duration::from_secs(240));
        loop {
            preparation.check()?;
            let status = Status::from(settings);
            if (child.is_none() && !status.running)
                || (status.running
                    && matches!(
                        status.phase,
                        Phase::Stopping | Phase::Stopped | Phase::Failed
                    ))
            {
                return Err(io::Error::other(format!(
                    "container engine stopped during startup; see {}",
                    SettingsPaths::from(settings).log.display()
                )));
            }
            if status.docker_ready {
                FileRemovedIfExists::try_from(settings.directory.join("data.new").as_path())?;
                return Ok(Self(status));
            }
            if let Some(child) = child.as_deref_mut()
                && let Some(status) = child.try_wait()?
            {
                return Err(io::Error::other(format!(
                    "container engine exited: {status}; see {}",
                    SettingsPaths::from(settings).log.display()
                )));
            }
            if deadline.next().is_none() {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    format!(
                        "Docker did not become ready; see {}",
                        SettingsPaths::from(settings).log.display()
                    ),
                ));
            }
            thread::sleep(Duration::from_millis(250));
        }
    }
}

impl TryFrom<(&Settings, Child, io::Result<Status>)> for ReadinessWait {
    type Error = io::Error;

    fn try_from(
        (settings, mut child, result): (&Settings, Child, io::Result<Status>),
    ) -> io::Result<Self> {
        if result.is_err() {
            let control = SettingsPaths::from(settings).control_socket;
            let mut stop_sent =
                StopCommandSent::try_from((control.as_path(), "VM refused shutdown")).is_ok();
            let mut deadline = Timeout::from(Duration::from_secs(65));
            while matches!(child.try_wait(), Ok(None)) && deadline.next().is_some() {
                if !stop_sent {
                    stop_sent =
                        StopCommandSent::try_from((control.as_path(), "VM refused shutdown"))
                            .is_ok();
                }
                thread::sleep(Duration::from_millis(50));
            }
            if !matches!(child.try_wait(), Ok(Some(_))) {
                let _ = child.kill();
            }
            let _ = child.wait();
            let _ = EngineLocks::try_from((settings.directory.as_path(), Duration::from_secs(65)));
        } else if let Err(error) = Reaper::start(child) {
            let _ = StopCommandSent::try_from((
                SettingsPaths::from(settings).control_socket.as_path(),
                "VM refused shutdown",
            ));
            let _ = EngineLocks::try_from((settings.directory.as_path(), Duration::from_secs(65)));
            return Err(error);
        }
        result.map(Self)
    }
}

pub(super) struct EngineLocks {
    _lease: Option<File>,
}

impl TryFrom<&Path> for EngineLocks {
    type Error = io::Error;

    fn try_from(directory: &Path) -> io::Result<Self> {
        let mut deadline = Timeout::from(Duration::from_millis(250));
        let process_fs = ProcessFs::new(directory);
        loop {
            match process_fs.open_lease("engine.lock") {
                Err(e) if e.kind() == io::ErrorKind::WouldBlock && deadline.next().is_some() => {
                    thread::sleep(Duration::from_millis(10));
                }
                outcome => return outcome.map(|file| Self { _lease: Some(file) }),
            }
        }
    }
}

impl TryFrom<(&Path, Timeout)> for EngineLocks {
    type Error = io::Error;

    fn try_from((directory, mut deadline): (&Path, Timeout)) -> io::Result<Self> {
        let process_fs = ProcessFs::new(directory);
        loop {
            match process_fs.open_lease("start.lock") {
                Ok(lock) => return Ok(Self { _lease: Some(lock) }),
                Err(error)
                    if error.kind() == io::ErrorKind::WouldBlock && deadline.next().is_some() =>
                {
                    thread::sleep(Duration::from_millis(25));
                }
                Err(error) => return Err(error),
            }
        }
    }
}

impl TryFrom<(&Path, Duration)> for EngineLocks {
    type Error = io::Error;

    fn try_from((directory, timeout): (&Path, Duration)) -> io::Result<Self> {
        let mut deadline = Timeout::from(timeout);
        let process_fs = ProcessFs::new(directory);
        loop {
            match process_fs.retired() {
                Ok(()) => return Ok(Self { _lease: None }),
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                    if deadline.next().is_none() {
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
}
