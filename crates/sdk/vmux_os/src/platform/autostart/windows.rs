use std::fs;
use std::io::ErrorKind;
use std::process::Command;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::message::{MessageReader, MessageWriter};
use bevy_ecs::schedule::IntoScheduleConfigs;
use bevy_ecs::system::{Res, Single};
use vmux_path::AtomicPublication;

use crate::autostart::{
    AutostartBackend, AutostartBackendKind, AutostartChanged, AutostartConfig, AutostartEnvConfig,
    AutostartError, AutostartSet, AutostartState, AutostartStatus, DisableAutostartRequest,
    EnableAutostartRequest, QueryAutostartRequest, WindowsRunEntry,
};

pub(crate) struct PlatformAutostartPlugin;

impl Plugin for PlatformAutostartPlugin {
    fn build(&self, app: &mut App) {
        if !app.world().contains_resource::<AutostartEnvConfig>() {
            app.insert_resource(AutostartEnvConfig { default_root: None });
        }
        app.add_systems(Update, enable.in_set(AutostartSet::Enable))
            .add_systems(Update, disable.in_set(AutostartSet::Disable))
            .add_systems(Update, query.in_set(AutostartSet::Query));
    }
}

fn enable(
    mut requests: MessageReader<EnableAutostartRequest>,
    config: Single<&AutostartConfig>,
    env_config: Res<AutostartEnvConfig>,
    backend: Res<AutostartBackend>,
    mut status: Single<&mut AutostartStatus>,
    mut changed: MessageWriter<AutostartChanged>,
) {
    if requests.read().count() == 0 || backend.kind == AutostartBackendKind::Memory {
        return;
    }
    let root_override = match backend.kind {
        AutostartBackendKind::Native => Ok(env_config.default_root.as_deref()),
        AutostartBackendKind::Directory => backend
            .root
            .as_deref()
            .map(Some)
            .ok_or(AutostartError::MissingDirectoryRoot),
        AutostartBackendKind::Memory => return,
    };
    let outcome = root_override.and_then(|root_override| {
        let entry = WindowsRunEntry::try_from(*config)?;
        if let Some(root) = root_override {
            let path = root.join(format!("{}.reg.txt", entry.value_name));
            let content = format!(
                "{}={}={}\n",
                entry.key_path, entry.value_name, entry.command
            );
            AtomicPublication::from((path.as_ref(), content.as_bytes()))
                .result
                .map_err(|error| AutostartError::from(("write registry entry", error)))?;
            return Ok(AutostartState::Enabled);
        }
        let output = Command::new("reg.exe")
            .args([
                "add",
                &entry.key_path,
                "/v",
                &entry.value_name,
                "/t",
                "REG_SZ",
                "/d",
                &entry.command,
                "/f",
            ])
            .output()
            .map_err(|error| AutostartError::from(("run reg.exe add", error)))?;
        if output.status.success() {
            Ok(AutostartState::Enabled)
        } else {
            Err(AutostartError::RegistryFailed {
                message: String::from_utf8_lossy(&output.stderr).trim().to_string(),
            })
        }
    });
    match outcome {
        Ok(state) => {
            status.state = state;
            status.last_error = None;
            changed.write(AutostartChanged { state, error: None });
        }
        Err(error) => {
            status.last_error = Some(error.clone());
            changed.write(AutostartChanged {
                state: status.state,
                error: Some(error),
            });
        }
    }
}

fn disable(
    mut requests: MessageReader<DisableAutostartRequest>,
    config: Single<&AutostartConfig>,
    env_config: Res<AutostartEnvConfig>,
    backend: Res<AutostartBackend>,
    mut status: Single<&mut AutostartStatus>,
    mut changed: MessageWriter<AutostartChanged>,
) {
    if requests.read().count() == 0 || backend.kind == AutostartBackendKind::Memory {
        return;
    }
    let root_override = match backend.kind {
        AutostartBackendKind::Native => Ok(env_config.default_root.as_deref()),
        AutostartBackendKind::Directory => backend
            .root
            .as_deref()
            .map(Some)
            .ok_or(AutostartError::MissingDirectoryRoot),
        AutostartBackendKind::Memory => return,
    };
    let outcome = root_override.and_then(|root_override| {
        let entry = WindowsRunEntry::try_from(*config)?;
        if let Some(root) = root_override {
            let path = root.join(format!("{}.reg.txt", entry.value_name));
            return match fs::remove_file(&path) {
                Ok(()) => Ok(AutostartState::Disabled),
                Err(error) if error.kind() == ErrorKind::NotFound => Ok(AutostartState::Disabled),
                Err(error) => Err(AutostartError::from(("remove registry entry", error))),
            };
        }
        let output = Command::new("reg.exe")
            .args(["delete", &entry.key_path, "/v", &entry.value_name, "/f"])
            .output()
            .map_err(|error| AutostartError::from(("run reg.exe delete", error)))?;
        if output.status.success() {
            Ok(AutostartState::Disabled)
        } else {
            let query = Command::new("reg.exe")
                .args(["query", &entry.key_path, "/v", &entry.value_name])
                .output()
                .map_err(|error| AutostartError::from(("run reg.exe query", error)))?;
            if !query.status.success() {
                Ok(AutostartState::Disabled)
            } else {
                Err(AutostartError::RegistryFailed {
                    message: String::from_utf8_lossy(&output.stderr).trim().to_string(),
                })
            }
        }
    });
    match outcome {
        Ok(state) => {
            status.state = state;
            status.last_error = None;
            changed.write(AutostartChanged { state, error: None });
        }
        Err(error) => {
            status.last_error = Some(error.clone());
            changed.write(AutostartChanged {
                state: status.state,
                error: Some(error),
            });
        }
    }
}

fn query(
    mut requests: MessageReader<QueryAutostartRequest>,
    config: Single<&AutostartConfig>,
    env_config: Res<AutostartEnvConfig>,
    backend: Res<AutostartBackend>,
    mut status: Single<&mut AutostartStatus>,
    mut changed: MessageWriter<AutostartChanged>,
) {
    if requests.read().count() == 0 || backend.kind == AutostartBackendKind::Memory {
        return;
    }
    let root_override = match backend.kind {
        AutostartBackendKind::Native => Ok(env_config.default_root.as_deref()),
        AutostartBackendKind::Directory => backend
            .root
            .as_deref()
            .map(Some)
            .ok_or(AutostartError::MissingDirectoryRoot),
        AutostartBackendKind::Memory => return,
    };
    let outcome = root_override.and_then(|root_override| {
        let entry = WindowsRunEntry::try_from(*config)?;
        if let Some(root) = root_override {
            let path = root.join(format!("{}.reg.txt", entry.value_name));
            return if path.is_file() {
                Ok(AutostartState::Enabled)
            } else {
                Ok(AutostartState::Disabled)
            };
        }
        let output = Command::new("reg.exe")
            .args(["query", &entry.key_path, "/v", &entry.value_name])
            .output()
            .map_err(|error| AutostartError::from(("run reg.exe query", error)))?;
        if output.status.success() {
            Ok(AutostartState::Enabled)
        } else {
            Ok(AutostartState::Disabled)
        }
    });
    match outcome {
        Ok(state) => {
            status.state = state;
            status.last_error = None;
            changed.write(AutostartChanged { state, error: None });
        }
        Err(error) => {
            status.last_error = Some(error.clone());
            changed.write(AutostartChanged {
                state: status.state,
                error: Some(error),
            });
        }
    }
}
