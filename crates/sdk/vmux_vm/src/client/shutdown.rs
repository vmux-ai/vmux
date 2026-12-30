use std::io;
use std::thread;
use std::time::Duration;

use vmux_path::{AtomicFile, BoundedFile, FileCodecError};

use super::Status;
use super::preparation::Owner;
use super::startup::EngineLocks;
use crate::engine::{Phase, State, StateFile};
use crate::http::UnixHttp;
use crate::platform::StopCommandSent;
use crate::storage::fs::{ProcessFs, Timeout};
use crate::{Settings, SettingsPaths};

impl From<&Settings> for Status {
    fn from(settings: &Settings) -> Self {
        let running = ProcessFs::new(&settings.directory).is_lease_locked("engine.lock");
        let state =
            BoundedFile::read_decoded(StateFile(&settings.directory).path(), 64 * 1024, |bytes| {
                serde_json::from_slice::<State>(bytes)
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
            && match UnixHttp::new(&socket).get("/_ping") {
                Ok(response) => matches!(response.require_success(), Ok(body) if body == b"OK"),
                Err(_) => false,
            };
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

pub(super) struct EngineShutdown;

impl TryFrom<&Settings> for EngineShutdown {
    type Error = io::Error;

    fn try_from(settings: &Settings) -> io::Result<Self> {
        let deadline = Timeout::from(Duration::from_secs(75));
        if settings.directory.exists() {
            AtomicFile::write(settings.directory.join("stop.request"), b"")?;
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
            ) || ProcessFs::new(&settings.directory)
                .open_lease("start.lock")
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

pub(super) struct OwnedShutdown;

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
        let Some(state) = BoundedFile::read_optional_decoded(
            StateFile(&settings.directory).path(),
            64 * 1024,
            |bytes| serde_json::from_slice::<State>(bytes),
        )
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
        if let Err(error) = ProcessFs::new(&settings.directory).retired() {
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
