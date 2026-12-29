use std::fs::File;
use std::io::{self, Read};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, TryRecvError};
use std::time::{Duration, Instant};

use bevy_ecs::prelude::{Component, Resource};

use crate::storage::fs::{LocalCommand, ProcessFs};
use crate::{Settings, SettingsPaths};

#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub struct EnvConfig {
    pub engine_owner: Option<PathBuf>,
    pub engine_parent: Option<String>,
}

pub(crate) struct ProcessVmEnv;

impl From<ProcessVmEnv> for EnvConfig {
    fn from(_: ProcessVmEnv) -> Self {
        let mut config = Self::default();
        for (key, value) in std::env::vars_os() {
            if key == "VMUX_ENGINE_OWNER" {
                config.engine_owner = Some(PathBuf::from(value));
            } else if key == "VMUX_ENGINE_PARENT" {
                config.engine_parent = Some(value.to_string_lossy().into_owned());
            }
        }
        config
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Executable(PathBuf);

impl TryFrom<&str> for Executable {
    type Error = io::Error;

    fn try_from(name: &str) -> io::Result<Self> {
        vmux_path::Executable::find(name)
            .map(vmux_path::Executable::into_path)
            .map(Self)
            .ok_or_else(|| {
                io::Error::new(io::ErrorKind::NotFound, format!("{name} is not installed"))
            })
    }
}

impl From<Executable> for PathBuf {
    fn from(executable: Executable) -> Self {
        executable.0
    }
}

#[derive(Component)]
pub(crate) struct Process {
    pub(crate) child: Child,
    pub(crate) supervised: bool,
}

impl Process {
    pub(crate) fn new(command: &mut Command, supervised: bool) -> io::Result<Self> {
        vmux_job::process::Descriptors::isolate(command)?;
        if supervised {
            command.process_group(0);
            Ok(Self {
                child: command.stdin(Stdio::piped()).spawn()?,
                supervised: true,
            })
        } else {
            Ok(Self {
                child: command.stdin(Stdio::null()).spawn()?,
                supervised: false,
            })
        }
    }
}

impl From<Child> for Process {
    fn from(child: Child) -> Self {
        Self {
            child,
            supervised: false,
        }
    }
}

impl<R: Read + Send + 'static> TryFrom<(Child, R)> for Process {
    type Error = io::Error;

    fn try_from((child, mut input): (Child, R)) -> io::Result<Self> {
        let (mut process, (tx, rx)) = (Self::from(child), mpsc::channel());
        let builder = std::thread::Builder::new().name("vmux-network-parent".into());
        builder.spawn(move || _ = (io::copy(&mut input, &mut io::sink()), tx.send(())))?;
        loop {
            if let Some(status) = process.child.try_wait()? {
                return status
                    .success()
                    .then_some(process)
                    .ok_or_else(|| io::Error::other(format!("network helper exited: {status}")));
            }
            if !matches!(rx.try_recv(), Err(TryRecvError::Empty)) {
                let _ = process.child.kill();
                process.child.wait()?;
                return Ok(process);
            }
            std::thread::sleep(Duration::from_millis(25));
        }
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        let mut exited = matches!(self.child.try_wait(), Ok(Some(_)));
        if !exited && self.supervised {
            self.child.stdin.take();
            let deadline = Instant::now() + Duration::from_secs(3);
            while Instant::now() < deadline {
                if matches!(self.child.try_wait(), Ok(Some(_))) {
                    exited = true;
                    break;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        }
        if self.supervised {
            if let Ok(group) = vmux_job::process::ProcessGroup::of(self.child.id()) {
                let _ = group.kill();
            }
            let _ = self.child.wait();
        } else if !exited {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

#[derive(Component)]
pub(crate) struct Lease(File);

impl Lease {
    pub(crate) fn new(directory: &Path, name: &str) -> io::Result<Self> {
        Ok(Self(ProcessFs::new(directory).open_lease(name)?))
    }
}

pub struct NetworkProxy {
    pub settings: Settings,
    pub ssh_port: u16,
}

impl NetworkProxy {
    pub fn run(self) -> io::Result<()> {
        let _lease = Lease::new(&self.settings.directory, "network.lock")?;
        let mut command = LocalCommand::command(PathBuf::from(Executable::try_from("gvproxy")?));
        vmux_job::process::Descriptors::isolate(&mut command)?;
        let paths = SettingsPaths::from(&self.settings);
        let sock = format!("unixgram://{}", paths.network_socket.display());
        let api = format!("unix://{}", paths.network_api.display());
        command
            .args(["-ssh-port", &self.ssh_port.to_string()])
            .args(["-listen-vfkit", &sock])
            .args(["-services", &api])
            .stdin(Stdio::null());
        Process::try_from((command.spawn()?, io::stdin()))?;
        Ok(())
    }
}

pub struct ParentWatch(pub Settings);

impl TryFrom<Settings> for ParentWatch {
    type Error = io::Error;

    fn try_from(settings: Settings) -> io::Result<Self> {
        let Some(parent) = EnvConfig::from(ProcessVmEnv).engine_parent else {
            return Ok(Self(settings));
        };
        let parent = parent.parse::<u32>().map_err(io::Error::other)?;
        let watched = settings.clone();
        std::thread::Builder::new()
            .name("vmux-machine-parent".into())
            .spawn(move || {
                while std::os::unix::process::parent_id() == parent {
                    std::thread::sleep(Duration::from_millis(100));
                }
                let deadline = Instant::now() + Duration::from_secs(60);
                while Instant::now() < deadline {
                    let _ = crate::control::GuestControl::for_settings(&watched).stop();
                    std::thread::sleep(Duration::from_secs(1));
                }
                std::process::exit(1);
            })?;
        Ok(Self(settings))
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::net::UnixStream;
    use vmux_job::process::ProcessGroup;
    use vmux_path::SecurePath;

    #[test]
    fn named_helpers_remain_executable_and_replace_obsolete_copies() {
        let directory = vmux_test::TempDir::new("vm").unwrap();
        let settings = Settings::new(directory.path().join("Docker"), directory.path());
        let source = directory.path().join("helper");
        std::fs::write(&source, b"#!/bin/sh\nprintf '%s' \"$0\"\n").unwrap();
        SecurePath::set_mode(&source, 0o755).unwrap();
        let helper = ProcessFs::new(&settings.directory)
            .named_helper(&source, " - Linux")
            .unwrap();
        std::fs::write(&helper, b"obsolete helper").unwrap();
        let helper = ProcessFs::new(&settings.directory)
            .named_helper(&source, " - Linux")
            .unwrap();
        let result = Command::new(&helper).output().unwrap();
        assert!(result.status.success());
        assert_eq!(
            Path::new(std::str::from_utf8(&result.stdout).unwrap())
                .file_name()
                .unwrap(),
            "Vmux VM (Docker) - Linux"
        );
    }

    #[test]
    fn dropping_a_stopping_supervised_child_waits_for_its_cleanup() {
        let directory = vmux_test::TempDir::new("vm").unwrap();
        let marker = directory.path().join("cleaned");
        let mut command = Command::new("sh");
        command
            .args(["-c", "read line; sleep 0.1; touch \"$1\"", "cleanup"])
            .arg(&marker);
        let mut process = Process::new(&mut command, true).unwrap();
        process.child.stdin.take();
        drop(process);
        assert!(marker.exists());
    }

    #[test]
    fn closing_the_parent_channel_reaps_the_network_child() {
        let (input, parent) = UnixStream::pair().unwrap();
        let child = Command::new("sleep").arg("60").spawn().unwrap();
        let pid = child.id();
        let watcher = std::thread::spawn(move || Process::try_from((child, input)));
        drop(parent);
        watcher.join().unwrap().unwrap();
        assert!(!ProcessGroup::alive(pid as i32));
    }
}
