use std::io;
use std::path::Path;
use std::thread;
use std::time::Duration;

use super::Status;
use super::preparation::Owner;
use super::startup::EngineLocks;
use crate::engine::{Phase, State, StateFile};
use crate::http::UnixHttp;
use crate::platform::StopCommandSent;
use crate::storage::fs::{ProcessFs, Timeout};
use crate::{Settings, SettingsPaths};

pub(super) struct EngineProbe {
    settings: Settings,
}

impl EngineProbe {
    pub(super) fn new(settings: &Settings) -> Self {
        Self {
            settings: settings.clone(),
        }
    }

    pub(super) fn request_stop(&self) -> io::Result<()> {
        StopCommandSent::try_from((
            SettingsPaths::from(&self.settings).control_socket.as_path(),
            "VM refused shutdown",
        ))
        .map(|sent| sent.0)
    }

    pub(super) fn status(&self) -> Status {
        let running = ProcessFs::new(&self.settings.directory).is_lease_locked("engine.lock");
        let state = vmux_path::BoundedFile::read_decoded(
            StateFile(&self.settings.directory).path(),
            64 * 1024,
            |bytes| serde_json::from_slice::<State>(bytes),
        )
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
        let paths = SettingsPaths::from(&self.settings);
        let socket = paths.socket;
        Status {
            running,
            docker_ready: running && Self::ping(&socket),
            socket,
            log: paths.log,
            phase,
            failure: state.and_then(|state| state.failure),
        }
    }

    pub(super) fn ping(path: &Path) -> bool {
        match UnixHttp::new(path).get("/_ping") {
            Ok(response) => matches!(response.require_success(), Ok(body) if body == b"OK"),
            Err(_) => false,
        }
    }
}

pub(super) struct EngineShutdown {
    settings: Settings,
}

impl EngineShutdown {
    pub(super) fn new(settings: &Settings) -> Self {
        Self {
            settings: settings.clone(),
        }
    }

    pub(super) fn stop(&self) -> io::Result<()> {
        let probe = EngineProbe::new(&self.settings);
        let locks = EngineLocks::new(&self.settings.directory);
        let deadline = Timeout::after(Duration::from_secs(75));
        if self.settings.directory.exists() {
            vmux_path::AtomicFile::write(self.settings.directory.join("stop.request"), b"")?;
        }
        let status = probe.status();
        if status.running
            && let Err(error) = probe.request_stop()
            && !(matches!(
                error.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
            ) && (matches!(
                status.phase,
                Phase::Created | Phase::NetworkStarting | Phase::Stopping
            ) || locks
                .lock_named("start.lock")
                .is_err_and(|error| error.kind() == io::ErrorKind::WouldBlock)
                || !probe.status().running))
        {
            return Err(error);
        }
        let _start = match locks.wait_start(deadline) {
            Ok(lock) => lock,
            Err(error) if error.kind() == io::ErrorKind::NotFound && !probe.status().running => {
                return Ok(());
            }
            Err(error) => return Err(error),
        };
        self.stop_running(deadline)
    }

    pub(super) fn stop_running(&self, deadline: Timeout) -> io::Result<()> {
        let probe = EngineProbe::new(&self.settings);
        let locks = EngineLocks::new(&self.settings.directory);
        let mut stop_sent = false;
        loop {
            let status = probe.status();
            if !status.running {
                return locks.wait_retired();
            }
            if status.phase != Phase::Stopping && !stop_sent {
                match probe.request_stop() {
                    Ok(()) => stop_sent = true,
                    Err(error)
                        if matches!(
                            error.kind(),
                            io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
                        ) => {}
                    Err(error) => return Err(error),
                }
            }
            if deadline.expired() {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "VM did not finish shutdown",
                ));
            }
            thread::sleep(Duration::from_millis(100));
        }
    }
}

pub(super) struct OwnedShutdown {
    settings: Settings,
}

impl OwnedShutdown {
    pub(super) fn new(settings: &Settings) -> Self {
        Self {
            settings: settings.clone(),
        }
    }

    pub(super) fn stop(&self, owner: &Owner) -> io::Result<()> {
        let probe = EngineProbe::new(&self.settings);
        let locks = EngineLocks::new(&self.settings.directory);
        let deadline = Timeout::after(Duration::from_secs(75));
        let _start = match locks.wait_start(deadline) {
            Ok(lock) => lock,
            Err(error) if error.kind() == io::ErrorKind::NotFound && !probe.status().running => {
                return Ok(());
            }
            Err(error) => return Err(error),
        };
        let Some(state) = vmux_path::BoundedFile::read_optional_decoded(
            StateFile(&self.settings.directory).path(),
            64 * 1024,
            |bytes| serde_json::from_slice::<State>(bytes),
        )
        .map_err(|error| match error {
            vmux_path::FileCodecError::Io(error) => error,
            vmux_path::FileCodecError::Encode(error) | vmux_path::FileCodecError::Decode(error) => {
                io::Error::other(error)
            }
        })?
        else {
            return Ok(());
        };
        if state.owner.as_deref() != Some(owner.scope.as_path()) {
            return Ok(());
        }
        if probe.status().running {
            return EngineShutdown::new(&self.settings).stop_running(deadline);
        }
        if let Err(error) = ProcessFs::new(&self.settings.directory).retired() {
            if error.kind() != io::ErrorKind::WouldBlock {
                return Err(error);
            }
            let _ = probe.request_stop();
            locks.wait_retired()?;
        }
        Ok(())
    }
}
