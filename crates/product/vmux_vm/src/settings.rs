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

    pub fn validate(&mut self) -> io::Result<()> {
        SettingsIo::validate(self)
    }

    pub fn rootfs(&self) -> PathBuf {
        self.directory.join("rootfs")
    }

    pub fn socket(&self) -> PathBuf {
        self.directory.join("docker.sock")
    }

    pub fn transport_socket(&self) -> PathBuf {
        self.directory.join("docker-vsock.sock")
    }

    pub fn control_socket(&self) -> PathBuf {
        self.directory.join("control.sock")
    }

    pub fn guest_control(&self) -> PathBuf {
        self.directory.join("guest-control.sock")
    }

    pub fn network_socket(&self) -> PathBuf {
        self.directory.join("network.sock")
    }

    pub fn network_api(&self) -> PathBuf {
        self.directory.join("network-api.sock")
    }

    pub fn disk(&self) -> PathBuf {
        self.directory.join("data.raw")
    }

    pub fn log(&self) -> PathBuf {
        self.directory.join("engine.log")
    }

    pub fn save(&self) -> io::Result<PathBuf> {
        SettingsIo::save(self)
    }

    pub fn load(path: &Path) -> io::Result<Self> {
        SettingsIo::load(path)
    }
}
