use std::io::ErrorKind;
use std::path::PathBuf;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::message::{Message, MessageReader, MessageWriter};
use bevy_ecs::name::Name;
use bevy_ecs::query::With;
use bevy_ecs::resource::Resource;
use bevy_ecs::schedule::{IntoScheduleConfigs, SystemSet};
use bevy_ecs::system::{Res, ResMut, Single};
use serde::{Deserialize, Serialize};

pub use codec::{
    CodecError, DesktopEntry, DesktopFileName, LaunchAgentFileName, LaunchAgentPlist,
    WindowsRunEntry,
};

use platform::{AutostartPlatform, Host};

mod codec;
mod platform;

#[derive(Default)]
pub struct AutostartPlugin;

impl Plugin for AutostartPlugin {
    fn build(&self, app: &mut App) {
        if !app.world().contains_resource::<AutostartEnvConfig>() {
            app.insert_resource(AutostartEnvConfig {
                default_root: Host::default_root(),
            });
        }
        app.init_resource::<AutostartBackend>()
            .add_message::<EnableAutostartRequest>()
            .add_message::<DisableAutostartRequest>()
            .add_message::<QueryAutostartRequest>()
            .add_message::<AutostartChanged>()
            .add_message::<SecondInstanceArgsReceived>()
            .configure_sets(
                Update,
                (
                    AutostartSet::Enable,
                    AutostartSet::Disable,
                    AutostartSet::Query,
                )
                    .chain(),
            )
            .add_systems(Update, enable.in_set(AutostartSet::Enable))
            .add_systems(Update, disable.in_set(AutostartSet::Disable))
            .add_systems(Update, query.in_set(AutostartSet::Query));
        if app
            .world_mut()
            .query_filtered::<Entity, With<AutostartConfig>>()
            .iter(app.world())
            .next()
            .is_none()
        {
            app.world_mut()
                .spawn((Name::new("Autostart config"), AutostartConfig::default()));
        }
        if app
            .world_mut()
            .query_filtered::<Entity, With<AutostartStatus>>()
            .iter(app.world())
            .next()
            .is_none()
        {
            app.world_mut()
                .spawn((Name::new("Autostart status"), AutostartStatus::default()));
        }
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AutostartSet {
    Enable,
    Disable,
    Query,
}

#[derive(Resource, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutostartEnvConfig {
    pub default_root: Option<PathBuf>,
}

#[derive(Component, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutostartConfig {
    pub app_id: String,
    pub display_name: String,
    pub executable: PathBuf,
    pub args: Vec<String>,
    pub hidden: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AutostartState {
    #[default]
    Unknown,
    Disabled,
    Enabled,
    RequiresApproval,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
pub enum AutostartError {
    #[error(transparent)]
    Codec(#[from] CodecError),
    #[error("autostart directory backend requires a root path")]
    MissingDirectoryRoot,
    #[error("required environment variable {name} is not set")]
    MissingEnvironment { name: String },
    #[error("autostart is unsupported on this platform")]
    UnsupportedPlatform,
    #[error("permission denied during autostart {operation}: {message}")]
    PermissionDenied { operation: String, message: String },
    #[error("autostart {operation} I/O failed: {message}")]
    Io { operation: String, message: String },
    #[error("autostart registry command failed: {message}")]
    RegistryFailed { message: String },
    #[error("{0}")]
    Backend(String),
}

impl From<(&'static str, std::io::Error)> for AutostartError {
    fn from((operation, error): (&'static str, std::io::Error)) -> Self {
        let operation = operation.to_string();
        let message = error.to_string();
        if error.kind() == ErrorKind::PermissionDenied {
            Self::PermissionDenied { operation, message }
        } else {
            Self::Io { operation, message }
        }
    }
}

#[derive(Component, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutostartStatus {
    pub state: AutostartState,
    pub last_error: Option<AutostartError>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AutostartBackendKind {
    #[default]
    Native,
    Directory,
    Memory,
}

#[derive(Resource, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutostartBackend {
    pub kind: AutostartBackendKind,
    pub root: Option<PathBuf>,
    pub memory_state: AutostartState,
    pub forced_error: Option<AutostartError>,
}

impl Default for AutostartBackend {
    fn default() -> Self {
        Self {
            kind: AutostartBackendKind::Native,
            root: None,
            memory_state: AutostartState::Disabled,
            forced_error: None,
        }
    }
}

#[derive(Message, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EnableAutostartRequest;

#[derive(Message, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DisableAutostartRequest;

#[derive(Message, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct QueryAutostartRequest;

#[derive(Message, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutostartChanged {
    pub state: AutostartState,
    pub error: Option<AutostartError>,
}

#[derive(Message, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SecondInstanceArgsReceived {
    pub args: Vec<String>,
    pub cwd: Option<PathBuf>,
}

fn enable(
    mut requests: MessageReader<EnableAutostartRequest>,
    config: Single<&AutostartConfig>,
    env_config: Res<AutostartEnvConfig>,
    mut backend: ResMut<AutostartBackend>,
    mut status: Single<&mut AutostartStatus>,
    mut changed: MessageWriter<AutostartChanged>,
) {
    if requests.read().count() == 0 {
        return;
    }
    let config = *config;
    let outcome = match backend.kind {
        AutostartBackendKind::Native => Host::enable(config, env_config.default_root.as_deref()),
        AutostartBackendKind::Directory => match backend.root.as_deref() {
            Some(root) => Host::enable(config, Some(root)),
            None => Err(AutostartError::MissingDirectoryRoot),
        },
        AutostartBackendKind::Memory => {
            if let Some(error) = backend.forced_error.clone() {
                Err(error)
            } else if let Err(error) = LaunchAgentPlist::try_from(config) {
                Err(AutostartError::from(error))
            } else {
                backend.memory_state = AutostartState::Enabled;
                Ok(AutostartState::Enabled)
            }
        }
    };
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
    mut backend: ResMut<AutostartBackend>,
    mut status: Single<&mut AutostartStatus>,
    mut changed: MessageWriter<AutostartChanged>,
) {
    if requests.read().count() == 0 {
        return;
    }
    let config = *config;
    let outcome = match backend.kind {
        AutostartBackendKind::Native => Host::disable(config, env_config.default_root.as_deref()),
        AutostartBackendKind::Directory => match backend.root.as_deref() {
            Some(root) => Host::disable(config, Some(root)),
            None => Err(AutostartError::MissingDirectoryRoot),
        },
        AutostartBackendKind::Memory => {
            if let Some(error) = backend.forced_error.clone() {
                Err(error)
            } else if let Err(error) = LaunchAgentFileName::try_from(config) {
                Err(AutostartError::from(error))
            } else {
                backend.memory_state = AutostartState::Disabled;
                Ok(AutostartState::Disabled)
            }
        }
    };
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
    if requests.read().count() == 0 {
        return;
    }
    let config = *config;
    let outcome = match backend.kind {
        AutostartBackendKind::Native => Host::query(config, env_config.default_root.as_deref()),
        AutostartBackendKind::Directory => match backend.root.as_deref() {
            Some(root) => Host::query(config, Some(root)),
            None => Err(AutostartError::MissingDirectoryRoot),
        },
        AutostartBackendKind::Memory => {
            if let Some(error) = backend.forced_error.clone() {
                Err(error)
            } else if let Err(error) = LaunchAgentFileName::try_from(config) {
                Err(AutostartError::from(error))
            } else {
                Ok(backend.memory_state)
            }
        }
    };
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
