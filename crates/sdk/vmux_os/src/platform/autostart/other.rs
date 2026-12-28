use bevy_app::{App, Plugin, Update};
use bevy_ecs::message::{MessageReader, MessageWriter};
use bevy_ecs::schedule::IntoScheduleConfigs;
use bevy_ecs::system::{Res, Single};

use crate::autostart::{
    AutostartBackend, AutostartBackendKind, AutostartChanged, AutostartEnvConfig, AutostartError,
    AutostartSet, AutostartStatus, DisableAutostartRequest, EnableAutostartRequest,
    QueryAutostartRequest,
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
    backend: Res<AutostartBackend>,
    mut status: Single<&mut AutostartStatus>,
    mut changed: MessageWriter<AutostartChanged>,
) {
    if requests.read().count() == 0 || backend.kind == AutostartBackendKind::Memory {
        return;
    }
    let error = match backend.kind {
        AutostartBackendKind::Directory if backend.root.is_none() => {
            AutostartError::MissingDirectoryRoot
        }
        _ => AutostartError::UnsupportedPlatform,
    };
    status.last_error = Some(error.clone());
    changed.write(AutostartChanged {
        state: status.state,
        error: Some(error),
    });
}

fn disable(
    mut requests: MessageReader<DisableAutostartRequest>,
    backend: Res<AutostartBackend>,
    mut status: Single<&mut AutostartStatus>,
    mut changed: MessageWriter<AutostartChanged>,
) {
    if requests.read().count() == 0 || backend.kind == AutostartBackendKind::Memory {
        return;
    }
    let error = match backend.kind {
        AutostartBackendKind::Directory if backend.root.is_none() => {
            AutostartError::MissingDirectoryRoot
        }
        _ => AutostartError::UnsupportedPlatform,
    };
    status.last_error = Some(error.clone());
    changed.write(AutostartChanged {
        state: status.state,
        error: Some(error),
    });
}

fn query(
    mut requests: MessageReader<QueryAutostartRequest>,
    backend: Res<AutostartBackend>,
    mut status: Single<&mut AutostartStatus>,
    mut changed: MessageWriter<AutostartChanged>,
) {
    if requests.read().count() == 0 || backend.kind == AutostartBackendKind::Memory {
        return;
    }
    let error = match backend.kind {
        AutostartBackendKind::Directory if backend.root.is_none() => {
            AutostartError::MissingDirectoryRoot
        }
        _ => AutostartError::UnsupportedPlatform,
    };
    status.last_error = Some(error.clone());
    changed.write(AutostartChanged {
        state: status.state,
        error: Some(error),
    });
}
