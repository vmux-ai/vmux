use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};

use super::http::UnixHttp;
use super::image::GuestImage;
use super::ssh::Ssh;
use crate::engine::{Phase, State};
use crate::process::Executable;
use crate::{Settings, SettingsIo, SettingsPaths};

pub struct EngineClient {
    settings: Settings,
}

#[derive(Clone)]
pub struct Owner {
    scope: PathBuf,
    cancelled: Arc<AtomicBool>,
    lifetime: Option<Arc<AtomicBool>>,
}

pub(crate) struct Preparation<'a> {
    owner: Option<&'a Owner>,
    stop: Option<(PathBuf, Option<File>)>,
}

impl<'a> Preparation<'a> {
    pub(crate) fn new(owner: Option<&'a Owner>) -> Self {
        Self { owner, stop: None }
    }

    fn watch(mut self, directory: &Path) -> io::Result<Self> {
        let path = directory.join("stop.request");
        let mut options = OpenOptions::new();
        options.read(true);
        std::os::unix::fs::OpenOptionsExt::custom_flags(
            &mut options,
            libc::O_NOFOLLOW | libc::O_NONBLOCK,
        );
        let previous = match options.open(&path) {
            Ok(file) => {
                if !file.metadata()?.file_type().is_file() {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "VM stop marker must be a regular file",
                    ));
                }
                Some(file)
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            Err(error) => return Err(error),
        };
        self.stop = Some((path, previous));
        Ok(self)
    }

    pub(crate) fn check(&self) -> io::Result<()> {
        if let Some(owner) = self.owner {
            owner.check()?;
        }
        if let Some((path, previous)) = &self.stop {
            let current = match std::fs::symlink_metadata(path) {
                Ok(m) if !m.file_type().is_file() => {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "VM stop marker must be a regular file",
                    ));
                }
                Ok(m) => Some((m.dev(), m.ino())),
                Err(e) if e.kind() == io::ErrorKind::NotFound => None,
                Err(e) => return Err(e),
            };
            let previous = previous
                .as_ref()
                .map(|file| file.metadata().map(|m| (m.dev(), m.ino())))
                .transpose()?;
            if current != previous {
                return Err(io::Error::new(
                    io::ErrorKind::Interrupted,
                    "VM startup cancelled by Stop",
                ));
            }
        }
        Ok(())
    }

    pub(crate) fn run(&self, command: &mut Command) -> io::Result<std::process::ExitStatus> {
        self.check()?;
        command.process_group(0);
        vmux_spawn::Descriptors::isolate(command)?;
        let mut child = command.spawn()?;
        let group = vmux_spawn::ProcessGroup::of(child.id())?;
        let result = loop {
            if let Err(error) = self.check() {
                break Err(error);
            }
            match child.try_wait() {
                Ok(Some(status)) => break Ok(status),
                Ok(None) => std::thread::sleep(Duration::from_millis(25)),
                Err(error) => break Err(error),
            }
        };
        if result.is_err() {
            let _ = group.kill();
            let _ = child.kill();
            let _ = child.wait();
        }
        result
    }
}

impl Owner {
    pub fn new(scope: PathBuf) -> Self {
        Self {
            scope: Self::normalize(scope),
            cancelled: Arc::new(AtomicBool::new(false)),
            lifetime: None,
        }
    }

    pub fn operation(&self) -> Self {
        Self {
            scope: self.scope.clone(),
            cancelled: Arc::new(AtomicBool::new(false)),
            lifetime: Some(self.lifetime.as_ref().unwrap_or(&self.cancelled).clone()),
        }
    }

    fn normalize(scope: PathBuf) -> PathBuf {
        for ancestor in scope.ancestors() {
            if let Ok(resolved) = ancestor.canonicalize()
                && let Ok(suffix) = scope.strip_prefix(ancestor)
            {
                return resolved.join(suffix);
            }
        }
        scope
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
    }

    pub(crate) fn check(&self) -> io::Result<()> {
        if self.cancelled.load(Ordering::Acquire)
            || self
                .lifetime
                .as_ref()
                .is_some_and(|token| token.load(Ordering::Acquire))
        {
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "application VM startup cancelled",
            ));
        }
        Ok(())
    }
}

#[derive(Clone, Debug)]
pub struct Status {
    pub running: bool,
    pub docker_ready: bool,
    pub socket: PathBuf,
    pub log: PathBuf,
    pub phase: Phase,
    pub failure: Option<String>,
}

impl EngineClient {
    pub fn new(settings: Settings) -> Self {
        Self { settings }
    }

    pub fn prepare(&self) -> io::Result<()> {
        self.prepare_for(&Preparation::new(None))
    }

    fn prepare_for(&self, preparation: &Preparation<'_>) -> io::Result<()> {
        preparation.check()?;
        let mut settings = self.settings.clone();
        SettingsIo::validate(&mut settings)?;
        #[cfg(unix)]
        {
            std::fs::set_permissions(&settings.directory, std::fs::Permissions::from_mode(0o700))?;
        }
        let _lock = self.lock_retry()?;
        let _machine = self.lock_named("machine.lock")?;
        let _network = self.lock_named("network.lock")?;
        GuestImage::prepare(&settings, preparation)?;
        Ssh::prepare(&settings, preparation)?;
        preparation.check()?;
        SettingsIo::save(&settings)?;
        Ok(())
    }

    pub fn configure(&self) -> io::Result<Settings> {
        let mut settings = self.settings.clone();
        SettingsIo::validate(&mut settings)?;
        let _start = self.lock_named("start.lock")?;
        let _engine = self.lock_retry()?;
        let _machine = self.lock_named("machine.lock")?;
        let _network = self.lock_named("network.lock")?;
        SettingsIo::save(&settings)?;
        Ok(settings)
    }

    pub fn start(&self, helper: &Path) -> io::Result<Status> {
        self.start_for(helper, None)
    }

    pub fn start_owned(&self, helper: &Path, owner: &Owner) -> io::Result<Status> {
        self.start_for(helper, Some(owner))
    }

    fn start_for(&self, helper: &Path, owner: Option<&Owner>) -> io::Result<Status> {
        if let Some(owner) = owner {
            owner.check()?;
        }
        if !cfg!(all(target_os = "macos", target_arch = "aarch64")) {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "the native VM backend currently requires Apple Silicon macOS",
            ));
        }
        let mut settings = self.settings.clone();
        SettingsIo::validate(&mut settings)?;
        let preparation = Preparation::new(owner).watch(&settings.directory)?;
        let _start = self.lock_named("start.lock")?;
        preparation.check()?;
        if self.status().running {
            let saved = Settings::load(&settings.directory.join("settings.json"))?;
            if saved != settings {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "stop the running VM before changing its resources or shared directory",
                ));
            }
            return self.wait_ready(None, &preparation);
        }
        self.wait_retired()?;
        self.prepare_for(&preparation)?;
        let log = crate::driver::process::ProcessFsDriver::open_regular_append(
            &SettingsPaths(&settings).log(),
        )?;
        let mut command = Command::new(Executable::named(helper, &settings, "")?);
        command
            .arg("run")
            .arg(settings.directory.join("settings.json"))
            .stdin(Stdio::null())
            .stdout(log.try_clone()?)
            .stderr(log);
        command.process_group(0);
        command.env_remove("VMUX_ENGINE_OWNER");
        if let Some(owner) = owner {
            command.env("VMUX_ENGINE_OWNER", &owner.scope);
            owner.check()?;
        }
        vmux_spawn::Descriptors::isolate(&mut command)?;
        preparation.check()?;
        let mut child = command.spawn()?;
        let result = self.wait_ready(Some(&mut child), &preparation);
        if result.is_err() {
            let mut stop_sent = self.request_stop().is_ok();
            let deadline = Instant::now() + Duration::from_secs(65);
            while matches!(child.try_wait(), Ok(None)) && Instant::now() < deadline {
                if !stop_sent {
                    stop_sent = self.request_stop().is_ok();
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            if !matches!(child.try_wait(), Ok(Some(_))) {
                let _ = child.kill();
            }
            let _ = child.wait();
            let _ = self.wait_retired();
        } else if let Err(error) = vmux_spawn::Reaper::start(child) {
            let _ = self.request_stop();
            let _ = self.wait_retired();
            return Err(error);
        }
        result
    }

    pub fn foreground(&self, helper: &Path) -> io::Result<()> {
        crate::engine::Runtime::run(self.settings.clone(), helper.to_path_buf())
    }

    pub fn stop(&self) -> io::Result<()> {
        let deadline = Instant::now() + Duration::from_secs(75);
        if self.settings.directory.exists() {
            vmux_path::AtomicFile::write(self.settings.directory.join("stop.request"), b"")?;
        }
        let status = self.status();
        if status.running
            && let Err(error) = self.request_stop()
            && !(matches!(
                error.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
            ) && (matches!(
                status.phase,
                Phase::Created | Phase::NetworkStarting | Phase::Stopping
            ) || self
                .lock_named("start.lock")
                .is_err_and(|error| error.kind() == io::ErrorKind::WouldBlock)
                || !self.status().running))
        {
            return Err(error);
        }
        let _start = match self.wait_start(deadline) {
            Ok(lock) => lock,
            Err(error) if error.kind() == io::ErrorKind::NotFound && !self.status().running => {
                return Ok(());
            }
            Err(error) => return Err(error),
        };
        self.stop_running(deadline)
    }

    fn stop_running(&self, deadline: Instant) -> io::Result<()> {
        let mut stop_sent = false;
        loop {
            let status = self.status();
            if !status.running {
                return self.wait_retired();
            }
            if status.phase != Phase::Stopping && !stop_sent {
                match self.request_stop() {
                    Ok(()) => stop_sent = true,
                    Err(error)
                        if matches!(
                            error.kind(),
                            io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
                        ) => {}
                    Err(error) => return Err(error),
                }
            }
            if Instant::now() >= deadline {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "VM did not finish shutdown",
                ));
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    pub fn stop_owned(&self, owner: &Owner) -> io::Result<()> {
        let deadline = Instant::now() + Duration::from_secs(75);
        let _start = match self.wait_start(deadline) {
            Ok(lock) => lock,
            Err(error) if error.kind() == io::ErrorKind::NotFound && !self.status().running => {
                return Ok(());
            }
            Err(error) => return Err(error),
        };
        let bytes = match crate::driver::process::ProcessFsDriver::read_regular_bounded(
            &self.settings.directory.join("engine-state.json"),
            64 * 1024,
        ) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(error),
        };
        let state: State = serde_json::from_slice(&bytes).map_err(io::Error::other)?;
        if state.owner.as_deref() != Some(owner.scope.as_path()) {
            return Ok(());
        }
        if self.status().running {
            return self.stop_running(deadline);
        }
        if let Err(error) =
            crate::driver::process::ProcessFsDriver::retired(&self.settings.directory)
        {
            if error.kind() != io::ErrorKind::WouldBlock {
                return Err(error);
            }
            let _ = self.request_stop();
            self.wait_retired()?;
        }
        Ok(())
    }

    fn wait_start(&self, deadline: Instant) -> io::Result<File> {
        loop {
            match self.lock_named("start.lock") {
                Ok(lock) => return Ok(lock),
                Err(error)
                    if error.kind() == io::ErrorKind::WouldBlock && Instant::now() < deadline =>
                {
                    std::thread::sleep(Duration::from_millis(25));
                }
                Err(error) => return Err(error),
            }
        }
    }

    pub(crate) fn request_stop(&self) -> io::Result<()> {
        let mut control = UnixStream::connect(SettingsPaths(&self.settings).control_socket())?;
        control.set_read_timeout(Some(Duration::from_secs(2)))?;
        control.set_write_timeout(Some(Duration::from_secs(2)))?;
        control.write_all(b"STOP\n")?;
        let mut reply = [0; 9];
        control.read_exact(&mut reply)?;
        if &reply != b"STOPPING\n" {
            return Err(io::Error::other("VM refused shutdown"));
        }
        Ok(())
    }

    pub fn status(&self) -> Status {
        let running = self.is_locked();
        let state = crate::driver::process::ProcessFsDriver::read_regular_bounded(
            &self.settings.directory.join("engine-state.json"),
            64 * 1024,
        )
        .ok()
        .and_then(|bytes| serde_json::from_slice::<State>(&bytes).ok());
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
        let paths = SettingsPaths(&self.settings);
        let socket = paths.socket();
        Status {
            running,
            docker_ready: running && Self::ping(&socket),
            socket,
            log: paths.log(),
            phase,
            failure: state.and_then(|state| state.failure),
        }
    }

    fn wait_ready(
        &self,
        mut child: Option<&mut Child>,
        preparation: &Preparation<'_>,
    ) -> io::Result<Status> {
        let deadline = Instant::now() + Duration::from_secs(240);
        loop {
            preparation.check()?;
            let status = self.status();
            if (child.is_none() && !status.running)
                || (status.running
                    && matches!(
                        status.phase,
                        Phase::Stopping | Phase::Stopped | Phase::Failed
                    ))
            {
                return Err(io::Error::other(format!(
                    "container engine stopped during startup; see {}",
                    SettingsPaths(&self.settings).log().display()
                )));
            }
            if status.docker_ready {
                match std::fs::remove_file(self.settings.directory.join("data.new")) {
                    Ok(()) => {}
                    Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                    Err(error) => return Err(error),
                }
                return Ok(status);
            }
            if let Some(child) = child.as_deref_mut()
                && let Some(status) = child.try_wait()?
            {
                return Err(io::Error::other(format!(
                    "container engine exited: {status}; see {}",
                    SettingsPaths(&self.settings).log().display()
                )));
            }
            if Instant::now() >= deadline {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    format!(
                        "Docker did not become ready; see {}",
                        SettingsPaths(&self.settings).log().display()
                    ),
                ));
            }
            std::thread::sleep(Duration::from_millis(250));
        }
    }

    pub(crate) fn ping(path: &Path) -> bool {
        match UnixHttp::new(path).get("/_ping") {
            Ok(response) => matches!(response.require_success(), Ok(body) if body == b"OK"),
            Err(_) => false,
        }
    }

    #[cfg(test)]
    fn lock(&self) -> io::Result<File> {
        self.lock_named("engine.lock")
    }

    fn lock_retry(&self) -> io::Result<File> {
        let deadline = Instant::now() + Duration::from_millis(250);
        loop {
            match self.lock_named("engine.lock") {
                Err(e) if e.kind() == io::ErrorKind::WouldBlock && Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(10));
                }
                outcome => return outcome,
            }
        }
    }

    fn wait_retired(&self) -> io::Result<()> {
        let deadline = Instant::now() + Duration::from_secs(65);
        loop {
            let result = crate::driver::process::ProcessFsDriver::retired(&self.settings.directory);
            match result {
                Ok(()) => return Ok(()),
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                    if Instant::now() >= deadline {
                        return Err(io::Error::new(
                            io::ErrorKind::TimedOut,
                            "previous VM did not finish cleanup",
                        ));
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
                Err(error) => return Err(error),
            }
        }
    }

    fn lock_named(&self, name: &str) -> io::Result<File> {
        super::process::ProcessFsDriver::open_lease(&self.settings.directory, name)
    }

    fn is_locked(&self) -> bool {
        super::process::ProcessFsDriver::is_lease_locked(&self.settings.directory, "engine.lock")
    }
}

#[cfg(test)]
mod tests;
