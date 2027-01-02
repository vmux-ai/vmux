use std::io;
use std::path::PathBuf;
use std::thread;
use std::time::Duration;

use vmux_path::{AtomicPublication, BoundedRegular, FileCodecError};

use super::Status;
use super::preparation::Owner;
use super::startup::EngineLocks;
use crate::engine::{Phase, State, StateFile};
use crate::http::{Response, UnixHttp};
use crate::platform::StopCommandSent;
use crate::process::Lease;
use crate::storage::fs::{EngineLockHeld, ProcessFs, Timeout};
use crate::{Settings, SettingsPaths};

impl From<&Settings> for Status {
    fn from(settings: &Settings) -> Self {
        let running = EngineLockHeld::from(settings.directory.join("engine.lock").as_path()).0;
        let state = Vec::<u8>::try_from(BoundedRegular(
            (PathBuf::from(StateFile(&settings.directory))).as_ref(),
            64 * 1024,
        ))
        .map_err(FileCodecError::Io)
        .and_then(|bytes| {
            let bytes: &[u8] = &bytes;
            (serde_json::from_slice::<State>(bytes)).map_err(FileCodecError::Decode)
        })
        .ok();
        let phase = if running {
            match state.as_ref().map(|state| state.phase) {
                Some(Phase::Stopped | Phase::Failed) | None => Phase::Created,
                Some(phase) => phase,
            }
        } else if state
            .as_ref()
            .is_some_and(|state| state.phase == Phase::Failed)
        {
            Phase::Failed
        } else {
            Phase::Stopped
        };
        let paths = SettingsPaths::from(settings);
        let socket = paths.socket;
        let docker_ready = running
            && Response::try_from((&UnixHttp::from(socket.as_path()), "/_ping"))
                .and_then(Vec::<u8>::try_from)
                .is_ok_and(|body| body == b"OK");
        Self {
            running,
            docker_ready,
            socket,
            log: paths.log,
            phase,
            failure: state.and_then(|state| state.failure),
        }
    }
}

pub struct EngineShutdown;

impl TryFrom<&Settings> for EngineShutdown {
    type Error = io::Error;

    fn try_from(settings: &Settings) -> io::Result<Self> {
        let deadline = Timeout::from(Duration::from_secs(75));
        if settings.directory.exists() {
            AtomicPublication::from((
                (settings.directory.join("stop.request")).as_ref(),
                b"".as_slice(),
            ))
            .result?;
        }
        let status = Status::from(settings);
        if status.running
            && let Err(error) = StopCommandSent::try_from((
                SettingsPaths::from(settings).control_socket.as_path(),
                "VM refused shutdown",
            ))
            && !(matches!(
                error.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
            ) && (matches!(
                status.phase,
                Phase::Created | Phase::NetworkStarting | Phase::Stopping
            ) || Lease::try_from((settings.directory.as_path(), "start.lock"))
                .is_err_and(|error| error.kind() == io::ErrorKind::WouldBlock)
                || !Status::from(settings).running))
        {
            return Err(error);
        }
        let _start = match EngineLocks::try_from((settings.directory.as_path(), deadline)) {
            Ok(lock) => lock,
            Err(error)
                if error.kind() == io::ErrorKind::NotFound && !Status::from(settings).running =>
            {
                return Ok(Self);
            }
            Err(error) => return Err(error),
        };
        Self::try_from((settings, deadline))
    }
}

impl TryFrom<(&Settings, Timeout)> for EngineShutdown {
    type Error = io::Error;

    fn try_from((settings, mut deadline): (&Settings, Timeout)) -> io::Result<Self> {
        let mut stop_sent = false;
        loop {
            let status = Status::from(settings);
            if !status.running {
                EngineLocks::try_from((settings.directory.as_path(), Duration::from_secs(65)))?;
                return Ok(Self);
            }
            if status.phase != Phase::Stopping && !stop_sent {
                match StopCommandSent::try_from((
                    SettingsPaths::from(settings).control_socket.as_path(),
                    "VM refused shutdown",
                )) {
                    Ok(_) => stop_sent = true,
                    Err(error)
                        if matches!(
                            error.kind(),
                            io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
                        ) => {}
                    Err(error) => return Err(error),
                }
            }
            if deadline.next().is_none() {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "VM did not finish shutdown",
                ));
            }
            thread::sleep(Duration::from_millis(100));
        }
    }
}

pub struct OwnedShutdown;

impl TryFrom<(&Settings, &Owner)> for OwnedShutdown {
    type Error = io::Error;

    fn try_from((settings, owner): (&Settings, &Owner)) -> io::Result<Self> {
        let deadline = Timeout::from(Duration::from_secs(75));
        let _start = match EngineLocks::try_from((settings.directory.as_path(), deadline)) {
            Ok(lock) => lock,
            Err(error)
                if error.kind() == io::ErrorKind::NotFound && !Status::from(settings).running =>
            {
                return Ok(Self);
            }
            Err(error) => return Err(error),
        };
        let Some(state) = Option::<Vec<u8>>::try_from(BoundedRegular(
            (PathBuf::from(StateFile(&settings.directory))).as_ref(),
            64 * 1024,
        ))
        .map_err(FileCodecError::Io)
        .and_then(|opt| {
            opt.map(|bytes| {
                let bytes: &[u8] = &bytes;
                (serde_json::from_slice::<State>(bytes)).map_err(FileCodecError::Decode)
            })
            .transpose()
        })
        .map_err(|error| match error {
            FileCodecError::Io(error) => error,
            FileCodecError::Encode(error) | FileCodecError::Decode(error) => {
                io::Error::other(error)
            }
        })?
        else {
            return Ok(Self);
        };
        if state.owner.as_deref() != Some(owner.scope.as_path()) {
            return Ok(Self);
        }
        if Status::from(settings).running {
            EngineShutdown::try_from((settings, deadline))?;
            return Ok(Self);
        }
        if let Err(error) = <()>::try_from(&ProcessFs::from(&settings.directory)) {
            if error.kind() != io::ErrorKind::WouldBlock {
                return Err(error);
            }
            let _ = StopCommandSent::try_from((
                SettingsPaths::from(settings).control_socket.as_path(),
                "VM refused shutdown",
            ));
            EngineLocks::try_from((settings.directory.as_path(), Duration::from_secs(65)))?;
        }
        Ok(Self)
    }
}
