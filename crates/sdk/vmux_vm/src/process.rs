use std::env;
use std::fs::{File, TryLockError};
use std::io::{self, Read};
use std::os::unix::process::{CommandExt, parent_id};
use std::path::{Path, PathBuf};
use std::process::{self, Child, Command, Stdio};
use std::sync::mpsc::{self, TryRecvError};
use std::thread;
use std::time::{Duration, Instant};

use bevy_ecs::prelude::{Component, Resource};
use vmux_job::process::{Descriptors, ProcessGroup};
#[cfg(test)]
use vmux_path::FileModeSet;
use vmux_path::{ExclusiveFileLock, FileLock};

use crate::control::GuestControl;
use crate::storage::fs::LocalCommand;
#[cfg(test)]
use crate::storage::fs::ProcessFs;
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
        for (key, value) in env::vars_os() {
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
        vmux_path::Executable::try_from(name)
            .ok()
            .map(PathBuf::from)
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

impl TryFrom<(&mut Command, bool)> for Process {
    type Error = io::Error;

    fn try_from((command, supervised): (&mut Command, bool)) -> io::Result<Self> {
        Descriptors::try_from(&mut *command)?;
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
        let builder = thread::Builder::new().name("vmux-network-parent".into());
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
            thread::sleep(Duration::from_millis(25));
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
                thread::sleep(Duration::from_millis(10));
            }
        }
        if self.supervised {
            if let Ok(group) = ProcessGroup::try_from(self.child.id()) {
                let _ = <()>::try_from(&group);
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

impl TryFrom<(&Path, &str)> for Lease {
    type Error = io::Error;

    fn try_from((directory, name): (&Path, &str)) -> io::Result<Self> {
        if !directory.exists() {
            return Err(io::Error::from(io::ErrorKind::NotFound));
        }
        let file = FileLock::try_from((directory.join(name)).as_ref()).map(|lock| lock.0)?;
        match ExclusiveFileLock::try_from(&file).map(|_| ()) {
            Ok(()) => Ok(Self(file)),
            Err(TryLockError::WouldBlock) => Err(io::Error::from(io::ErrorKind::WouldBlock)),
            Err(TryLockError::Error(error)) => Err(error),
        }
    }
}

pub struct NetworkProxy {
    pub settings: Settings,
    pub ssh_port: u16,
}

impl TryFrom<NetworkProxy> for () {
    type Error = io::Error;

    fn try_from(proxy: NetworkProxy) -> io::Result<Self> {
        let _lease = Lease::try_from((proxy.settings.directory.as_path(), "network.lock"))?;
        let mut command = Command::from(LocalCommand(PathBuf::from(Executable::try_from(
            "gvproxy",
        )?)));
        Descriptors::try_from(&mut command)?;
        let paths = SettingsPaths::from(&proxy.settings);
        let sock = format!("unixgram://{}", paths.network_socket.display());
        let api = format!("unix://{}", paths.network_api.display());
        command
            .args(["-ssh-port", &proxy.ssh_port.to_string()])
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
        thread::Builder::new()
            .name("vmux-machine-parent".into())
            .spawn(move || {
                while parent_id() == parent {
                    thread::sleep(Duration::from_millis(100));
                }
                let deadline = Instant::now() + Duration::from_secs(60);
                while Instant::now() < deadline {
                    let _ = <()>::try_from(&GuestControl::from(&watched));
                    thread::sleep(Duration::from_secs(1));
                }
                process::exit(1);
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
    use std::fs;
    use std::os::unix::net::UnixStream;
    use std::str;
    use vmux_job::process::ProcessAlive;

    #[test]
    fn named_helpers_remain_executable_and_replace_obsolete_copies() {
        let directory = vmux_test::TempDir::new("vm").unwrap();
        let settings = Settings::from((directory.path().join("Docker"), directory.path()));
        let source = directory.path().join("helper");
        fs::write(&source, b"#!/bin/sh\nprintf '%s' \"$0\"\n").unwrap();
        FileModeSet::try_from((source.as_path(), 0o755))
            .map(|_| ())
            .unwrap();
        let process_fs = ProcessFs::from(&settings.directory);
        let helper = ProcessFs::try_from((&process_fs, source.as_path(), " - Linux"))
            .unwrap()
            .0;
        fs::write(&helper, b"obsolete helper").unwrap();
        let helper = ProcessFs::try_from((&process_fs, source.as_path(), " - Linux"))
            .unwrap()
            .0;
        let result = Command::new(&helper).output().unwrap();
        assert!(result.status.success());
        assert_eq!(
            Path::new(str::from_utf8(&result.stdout).unwrap())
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
        let mut process = Process::try_from((&mut command, true)).unwrap();
        process.child.stdin.take();
        drop(process);
        assert!(marker.exists());
    }

    #[test]
    fn closing_the_parent_channel_reaps_the_network_child() {
        let (input, parent) = UnixStream::pair().unwrap();
        let child = Command::new("sleep").arg("60").spawn().unwrap();
        let pid = child.id();
        let watcher = thread::spawn(move || Process::try_from((child, input)));
        drop(parent);
        watcher.join().unwrap().unwrap();
        assert!(!ProcessAlive::from(pid as i32).0);
    }
}
