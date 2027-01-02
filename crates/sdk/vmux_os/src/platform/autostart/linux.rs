use std::fs;
use std::io::ErrorKind;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::message::{MessageReader, MessageWriter};
use bevy_ecs::schedule::IntoScheduleConfigs;
use bevy_ecs::system::{Res, Single};
use vmux_path::{AtomicPublication, UserConfigDir};

use crate::autostart::{
    AutostartBackend, AutostartBackendKind, AutostartChanged, AutostartConfig, AutostartEnvConfig,
    AutostartError, AutostartSet, AutostartState, AutostartStatus, DesktopEntry, DesktopFileName,
    DisableAutostartRequest, EnableAutostartRequest, QueryAutostartRequest,
};

pub(crate) struct PlatformAutostartPlugin;

impl Plugin for PlatformAutostartPlugin {
    fn build(&self, app: &mut App) {
        if !app.world().contains_resource::<AutostartEnvConfig>() {
            let default_root = UserConfigDir::from(()).0.map(|dir| dir.join("autostart"));
            app.insert_resource(AutostartEnvConfig { default_root });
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
    let root =
        match backend.kind {
            AutostartBackendKind::Native => env_config.default_root.as_deref().ok_or_else(|| {
                AutostartError::MissingEnvironment {
                    name: "XDG_CONFIG_HOME or HOME".to_string(),
                }
            }),
            AutostartBackendKind::Directory => backend
                .root
                .as_deref()
                .ok_or(AutostartError::MissingDirectoryRoot),
            AutostartBackendKind::Memory => return,
        };
    let outcome = root.and_then(|dir| {
        let file_name = DesktopFileName::try_from(*config)?;
        let entry = DesktopEntry::try_from(*config)?;
        let path = dir.join(file_name.0);
        AtomicPublication::from((path.as_ref(), entry.0.as_bytes()))
            .result
            .map_err(|error| AutostartError::from(("write desktop entry", error)))?;
        Ok(AutostartState::Enabled)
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
    let root =
        match backend.kind {
            AutostartBackendKind::Native => env_config.default_root.as_deref().ok_or_else(|| {
                AutostartError::MissingEnvironment {
                    name: "XDG_CONFIG_HOME or HOME".to_string(),
                }
            }),
            AutostartBackendKind::Directory => backend
                .root
                .as_deref()
                .ok_or(AutostartError::MissingDirectoryRoot),
            AutostartBackendKind::Memory => return,
        };
    let outcome = root.and_then(|dir| {
        let file_name = DesktopFileName::try_from(*config)?;
        let path = dir.join(file_name.0);
        match fs::remove_file(&path) {
            Ok(()) => Ok(AutostartState::Disabled),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(AutostartState::Disabled),
            Err(error) => Err(AutostartError::from(("remove desktop entry", error))),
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
    let root =
        match backend.kind {
            AutostartBackendKind::Native => env_config.default_root.as_deref().ok_or_else(|| {
                AutostartError::MissingEnvironment {
                    name: "XDG_CONFIG_HOME or HOME".to_string(),
                }
            }),
            AutostartBackendKind::Directory => backend
                .root
                .as_deref()
                .ok_or(AutostartError::MissingDirectoryRoot),
            AutostartBackendKind::Memory => return,
        };
    let outcome = root.and_then(|dir| {
        let file_name = DesktopFileName::try_from(*config)?;
        let path = dir.join(file_name.0);
        if path.is_file() {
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
