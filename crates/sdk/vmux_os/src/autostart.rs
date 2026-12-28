use bevy_app::{App, Plugin, Update};
use bevy_ecs::entity::Entity;
use bevy_ecs::message::{MessageReader, MessageWriter};
use bevy_ecs::name::Name;
use bevy_ecs::query::With;
use bevy_ecs::schedule::{IntoScheduleConfigs, SystemSet};
use bevy_ecs::system::{Res, ResMut, Single};

pub use codec::{
    CodecError, DesktopEntry, DesktopFileName, LaunchAgentFileName, LaunchAgentPlist,
    WindowsRunEntry,
};
pub use model::{
    AutostartBackend, AutostartBackendKind, AutostartChanged, AutostartConfig, AutostartEnvConfig,
    AutostartError, AutostartState, AutostartStatus, DisableAutostartRequest,
    EnableAutostartRequest, QueryAutostartRequest, SecondInstanceArgsReceived,
};

use crate::platform::autostart::PlatformAutostartPlugin;

mod codec;
mod model;

#[derive(Default)]
pub struct AutostartPlugin;

impl Plugin for AutostartPlugin {
    fn build(&self, app: &mut App) {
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
            .add_plugins(PlatformAutostartPlugin)
            .add_systems(Update, enable_memory.in_set(AutostartSet::Enable))
            .add_systems(Update, disable_memory.in_set(AutostartSet::Disable))
            .add_systems(Update, query_memory.in_set(AutostartSet::Query));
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

fn enable_memory(
    mut requests: MessageReader<EnableAutostartRequest>,
    config: Single<&AutostartConfig>,
    mut backend: ResMut<AutostartBackend>,
    mut status: Single<&mut AutostartStatus>,
    mut changed: MessageWriter<AutostartChanged>,
) {
    if requests.read().count() == 0 || backend.kind != AutostartBackendKind::Memory {
        return;
    }
    let outcome = if let Some(error) = backend.forced_error.clone() {
        Err(error)
    } else if let Err(error) = LaunchAgentPlist::try_from(*config) {
        Err(AutostartError::from(error))
    } else {
        backend.memory_state = AutostartState::Enabled;
        Ok(AutostartState::Enabled)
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

fn disable_memory(
    mut requests: MessageReader<DisableAutostartRequest>,
    config: Single<&AutostartConfig>,
    mut backend: ResMut<AutostartBackend>,
    mut status: Single<&mut AutostartStatus>,
    mut changed: MessageWriter<AutostartChanged>,
) {
    if requests.read().count() == 0 || backend.kind != AutostartBackendKind::Memory {
        return;
    }
    let outcome = if let Some(error) = backend.forced_error.clone() {
        Err(error)
    } else if let Err(error) = LaunchAgentFileName::try_from(*config) {
        Err(AutostartError::from(error))
    } else {
        backend.memory_state = AutostartState::Disabled;
        Ok(AutostartState::Disabled)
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

fn query_memory(
    mut requests: MessageReader<QueryAutostartRequest>,
    config: Single<&AutostartConfig>,
    backend: Res<AutostartBackend>,
    mut status: Single<&mut AutostartStatus>,
    mut changed: MessageWriter<AutostartChanged>,
) {
    if requests.read().count() == 0 || backend.kind != AutostartBackendKind::Memory {
        return;
    }
    let outcome = if let Some(error) = backend.forced_error.clone() {
        Err(error)
    } else if let Err(error) = LaunchAgentFileName::try_from(*config) {
        Err(AutostartError::from(error))
    } else {
        Ok(backend.memory_state)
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
