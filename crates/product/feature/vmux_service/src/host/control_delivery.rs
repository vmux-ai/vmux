use bevy_app::{App, Startup, Update};
use bevy_ecs::prelude::*;
use std::path::PathBuf;
use std::sync::Arc;
use uuid::Uuid;
#[cfg(all(test, target_os = "macos"))]
use vmux_ecs::Revision;
use vmux_ecs::time::DeadlinePlugin;
use vmux_flag::Set;
use vmux_flag::http::Endpoint;
#[cfg(all(test, target_os = "macos"))]
use vmux_flag::http::{Credential, CredentialSource};
#[cfg(all(test, target_os = "macos"))]
use vmux_flag::{InstallationScope, ReleaseProvider};
use vmux_job::JobSet;
use vmux_transport::service_peer::CodeRequirement;

use crate::platform::EffectiveUid;
use jobs::{Connection, ControlDeliveryJobsPlugin};
use lease::LeasePlugin;
use session::SessionPlugin;

mod jobs;
mod lease;
mod session;
#[cfg(all(test, target_os = "macos"))]
mod tests;

pub struct ControlDeliveryPlugin;

#[derive(SystemSet, Clone, Debug, Hash, PartialEq, Eq)]
struct SessionSubmitSet;

#[derive(SystemSet, Clone, Debug, Hash, PartialEq, Eq)]
struct LeaseSubmitSet;

#[derive(SystemSet, Clone, Debug, Hash, PartialEq, Eq)]
struct SessionApplySet;

#[derive(SystemSet, Clone, Debug, Hash, PartialEq, Eq)]
struct LeaseApplySet;

impl bevy_app::Plugin for ControlDeliveryPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            DeadlinePlugin::<ControlRetryWake>::default(),
            ControlDeliveryJobsPlugin,
            SessionPlugin,
            LeasePlugin,
        ))
        .configure_sets(
            Update,
            (SessionSubmitSet, LeaseSubmitSet)
                .chain()
                .after(Set::Clock)
                .before(JobSet::Submit),
        )
        .configure_sets(
            Update,
            (SessionApplySet, LeaseApplySet)
                .chain()
                .after(JobSet::Apply),
        )
        .add_systems(Startup, configure);
    }
}

#[derive(Component, Clone)]
pub struct ControlDeliveryTarget {
    socket: PathBuf,
    requirement: CodeRequirement,
    uid: u32,
}

impl TryFrom<(PathBuf, &std::path::Path)> for ControlDeliveryTarget {
    type Error = String;

    fn try_from((socket, binary): (PathBuf, &std::path::Path)) -> Result<Self, String> {
        Ok(Self {
            socket,
            requirement: CodeRequirement::for_binary(binary).map_err(|error| error.to_string())?,
            uid: EffectiveUid::from(()).0,
        })
    }
}

#[derive(Resource)]
struct TargetUnavailable;

#[derive(Component)]
struct Channel;

#[derive(Component, Clone)]
#[component(immutable)]
struct Binding {
    provider: Entity,
    installation: Uuid,
    environment: String,
    endpoint: Endpoint,
}

#[derive(Component, Clone)]
struct Connected(Arc<Connection>);

#[derive(Component)]
struct Nonce(Uuid);

#[derive(Component)]
struct HelloPending {
    operation: Uuid,
}

#[derive(Component, Default)]
struct Delivery {
    generation: u64,
    source: Option<Entity>,
    revision: u64,
    applied: bool,
    operation: Option<Uuid>,
    operation_revision: u64,
    operation_withdrawing: bool,
}

#[derive(Component)]
struct Pending(Entity);

#[derive(Component, Clone, Copy)]
#[component(immutable)]
struct OwnerChannel(Entity);

struct ControlRetryWake;

#[derive(Component, Clone)]
#[component(immutable)]
struct Captured {
    operation: Uuid,
    nonce: Uuid,
    generation: u64,
    revision: u64,
}

fn configure(targets: Query<(), With<ControlDeliveryTarget>>, mut commands: Commands) {
    if !targets.is_empty() {
        return;
    }
    let result = super::daemon::DaemonBinary::current()
        .map_err(|error| error.to_string())
        .and_then(|binary| {
            ControlDeliveryTarget::try_from((
                crate::ServicePaths::current().socket(),
                binary.0.as_path(),
            ))
        });
    match result {
        Ok(target) => {
            commands.spawn((Name::new("Control delivery target"), target));
        }
        Err(_) => {
            commands.insert_resource(TargetUnavailable);
        }
    }
}
