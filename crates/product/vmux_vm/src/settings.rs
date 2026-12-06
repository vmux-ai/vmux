use std::io;
use std::path::{Path, PathBuf};

use bevy_ecs::prelude::Component;
use serde::{Deserialize, Serialize};

use crate::driver::settings::SettingsIo;

#[derive(Component, Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct Settings {
    pub directory: PathBuf,
    pub shared_directory: PathBuf,
    pub cpus: u8,
    pub memory_mib: u32,
    pub disk_gib: u64,
}

impl Settings {
    pub fn new(directory: impl Into<PathBuf>, shared_directory: impl Into<PathBuf>) -> Self {
        Self {
            directory: directory.into(),
            shared_directory: shared_directory.into(),
            cpus: 2,
            memory_mib: 2048,
            disk_gib: 32,
        }
    }

    pub fn load(path: &Path) -> io::Result<Self> {
        SettingsIo::load(path)
    }
}

pub struct SettingsPaths<'a>(pub &'a Settings);

impl SettingsPaths<'_> {
    pub fn rootfs(&self) -> PathBuf {
        self.0.directory.join("rootfs")
    }

    pub fn socket(&self) -> PathBuf {
        self.0.directory.join("docker.sock")
    }

    pub fn transport_socket(&self) -> PathBuf {
        self.0.directory.join("docker-vsock.sock")
    }

    pub fn control_socket(&self) -> PathBuf {
        self.0.directory.join("control.sock")
    }

    pub fn guest_control(&self) -> PathBuf {
        self.0.directory.join("guest-control.sock")
    }

    pub fn network_socket(&self) -> PathBuf {
        self.0.directory.join("network.sock")
    }

    pub fn network_api(&self) -> PathBuf {
        self.0.directory.join("network-api.sock")
    }

    pub fn disk(&self) -> PathBuf {
        self.0.directory.join("data.raw")
    }

    pub fn log(&self) -> PathBuf {
        self.0.directory.join("engine.log")
    }
}
