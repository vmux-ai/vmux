use std::io;
use std::path::{Path, PathBuf};

use bevy_ecs::prelude::Component;
use serde::{Deserialize, Serialize};

use crate::storage::settings::SettingsIo;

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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SettingsPaths {
    pub rootfs: PathBuf,
    pub socket: PathBuf,
    pub transport_socket: PathBuf,
    pub control_socket: PathBuf,
    pub guest_control: PathBuf,
    pub network_socket: PathBuf,
    pub network_api: PathBuf,
    pub disk: PathBuf,
    pub log: PathBuf,
}

impl From<&Settings> for SettingsPaths {
    fn from(settings: &Settings) -> Self {
        Self {
            rootfs: settings.directory.join("rootfs"),
            socket: settings.directory.join("docker.sock"),
            transport_socket: settings.directory.join("docker-vsock.sock"),
            control_socket: settings.directory.join("control.sock"),
            guest_control: settings.directory.join("guest-control.sock"),
            network_socket: settings.directory.join("network.sock"),
            network_api: settings.directory.join("network-api.sock"),
            disk: settings.directory.join("data.raw"),
            log: settings.directory.join("engine.log"),
        }
    }
}
