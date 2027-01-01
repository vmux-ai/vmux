use std::fs::File;
use std::io;
use std::path::Path;
use std::process::Child;
use std::thread;
use std::time::Duration;

use vmux_job::process::Reaper;
use vmux_path::{FileModeSet, SecurePath};

use super::Status;
use super::preparation::{Owner, Preparation};
use crate::engine::Phase;
use crate::platform::{
    EngineHelperProcess, EngineHelperSpec, FileRemovedIfExists, NativeBackendSupport,
    StopCommandSent,
};
use crate::process::Lease;
use crate::storage::fs::{ProcessFs, RegularFile, Timeout};
use crate::storage::image::GuestImage;
use crate::storage::ssh::SshConfig;
use crate::{Settings, SettingsIo, SettingsPaths};

pub struct EngineStartup(pub Settings);

impl TryFrom<(&Settings, Option<&Owner>)> for EngineStartup {
    type Error = io::Error;

    fn try_from((settings, owner): (&Settings, Option<&Owner>)) -> io::Result<Self> {
        Self::try_from((settings, &Preparation::from(owner)))
    }
}

impl TryFrom<(&Settings, &Preparation<'_>)> for EngineStartup {
    type Error = io::Error;

    fn try_from((settings, preparation): (&Settings, &Preparation<'_>)) -> io::Result<Self> {
        <()>::try_from(preparation)?;
        let mut settings = settings.clone();
        SettingsIo::try_from(&mut settings)?;
        FileModeSet::try_from((settings.directory.as_path(), SecurePath::PRIVATE_DIR_MODE))
            .map(|_| ())?;
        let _lock = EngineLocks::try_from(settings.directory.as_path())?;
        let _machine = Lease::try_from((settings.directory.as_path(), "machine.lock"))?;
        let _network = Lease::try_from((settings.directory.as_path(), "network.lock"))?;
        GuestImage::try_from((&settings, preparation))?;
        SshConfig::try_from((&settings, preparation))?;
        <()>::try_from(preparation)?;
        SettingsIo::try_from(&settings)?;
        Ok(Self(settings))
    }
}

impl TryFrom<&Settings> for EngineStartup {
    type Error = io::Error;

    fn try_from(settings: &Settings) -> io::Result<Self> {
        let mut settings = settings.clone();
        SettingsIo::try_from(&mut settings)?;
        let _start = Lease::try_from((settings.directory.as_path(), "start.lock"))?;
        let _engine = EngineLocks::try_from(settings.directory.as_path())?;
        let _machine = Lease::try_from((settings.directory.as_path(), "machine.lock"))?;
        let _network = Lease::try_from((settings.directory.as_path(), "network.lock"))?;
        SettingsIo::try_from(&settings)?;
        Ok(Self(settings))
    }
}

pub(super) struct ReadinessWait(pub(super) Status);

impl TryFrom<(&Settings, &Path, Option<&Owner>)> for ReadinessWait {
    type Error = io::Error;

    fn try_from((settings, helper, owner): (&Settings, &Path, Option<&Owner>)) -> io::Result<Self> {
        if let Some(owner) = owner {
            <()>::try_from(owner)?;
        }
        NativeBackendSupport::try_from(())?;
        let mut settings = settings.clone();
        SettingsIo::try_from(&mut settings)?;
        let preparation =
            Preparation::try_from((Preparation::from(owner), settings.directory.as_path()))?;
        let process_fs = ProcessFs::from(&settings.directory);
        let _start = Lease::try_from((settings.directory.as_path(), "start.lock"))?;
        <()>::try_from(&preparation)?;
        if Status::from(&settings).running {
            let saved = Settings::try_from(settings.directory.join("settings.ron").as_path())?;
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
        let log = File::try_from(&RegularFile::from(SettingsPaths::from(&settings).log))?;
        let helper = ProcessFs::try_from((&process_fs, helper, ""))?.0;
        let mut child = EngineHelperProcess::try_from(EngineHelperSpec {
            helper: &helper,
            settings: &settings,
            owner_scope: owner.map(|owner| owner.scope.as_path()),
            log,
            check: || <()>::try_from(&preparation),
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
            <()>::try_from(preparation)?;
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
        } else if let Err(error) = <()>::try_from(Reaper(child)) {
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
    _lease: Option<Lease>,
}

impl TryFrom<&Path> for EngineLocks {
    type Error = io::Error;

    fn try_from(directory: &Path) -> io::Result<Self> {
        let mut deadline = Timeout::from(Duration::from_millis(250));
        loop {
            match Lease::try_from((directory, "engine.lock")) {
                Err(e) if e.kind() == io::ErrorKind::WouldBlock && deadline.next().is_some() => {
                    thread::sleep(Duration::from_millis(10));
                }
                outcome => {
                    return outcome.map(|lease| Self {
                        _lease: Some(lease),
                    });
                }
            }
        }
    }
}

impl TryFrom<(&Path, Timeout)> for EngineLocks {
    type Error = io::Error;

    fn try_from((directory, mut deadline): (&Path, Timeout)) -> io::Result<Self> {
        loop {
            match Lease::try_from((directory, "start.lock")) {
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
        let process_fs = ProcessFs::from(directory);
        loop {
            match <()>::try_from(&process_fs) {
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
