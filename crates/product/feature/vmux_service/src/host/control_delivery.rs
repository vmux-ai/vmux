use async_io::Timer;
use bevy_app::{App, Startup, Update};
use bevy_ecs::prelude::*;
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;
use uuid::Uuid;
use vmux_api::control::{CredentialOutcome, CredentialReply};
use vmux_ecs::{JobWake, Revision};
use vmux_feature::http::{Credential, CredentialSource, Endpoint};
use vmux_feature::{InstallationScope, ReleaseProvider, Set};
use vmux_job::{JobPlugin, JobSet};
use vmux_transport::service_peer::CodeRequirement;

use crate::driver::control_delivery::{Connect, Connection, Hello, Offer, Withdraw};
use lease::LeasePlugin;
use session::SessionPlugin;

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
            JobPlugin::<Connect>::default(),
            JobPlugin::<Hello>::default(),
            JobPlugin::<Offer>::default(),
            JobPlugin::<Withdraw>::default(),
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

#[derive(Resource, Clone)]
pub struct ControlDeliveryTarget {
    socket: PathBuf,
    requirement: CodeRequirement,
    uid: u32,
}

impl ControlDeliveryTarget {
    pub fn for_binary(socket: PathBuf, binary: &std::path::Path) -> Result<Self, String> {
        Ok(Self {
            socket,
            requirement: CodeRequirement::for_binary(binary).map_err(|error| error.to_string())?,
            uid: unsafe { libc::geteuid() },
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

#[derive(Component)]
struct RetryAt {
    timer: Timer,
}

impl RetryAt {
    fn new(duration: Duration) -> Self {
        Self {
            timer: Timer::after(duration),
        }
    }

    fn ready(&mut self, wake: Option<&JobWake>) -> bool {
        let Some(wake) = wake else {
            return false;
        };
        let mut context = Context::from_waker(&wake.0);
        matches!(Pin::new(&mut self.timer).poll(&mut context), Poll::Ready(_))
    }
}

#[derive(Component, Clone)]
#[component(immutable)]
struct Captured {
    operation: Uuid,
    nonce: Uuid,
    generation: u64,
    revision: u64,
}

impl Captured {
    fn accepts(&self, reply: &CredentialReply) -> bool {
        reply.operation_id == self.operation
            && reply.nonce == self.nonce
            && reply.source_generation == self.generation
            && reply.source_revision == self.revision
            && reply.outcome == CredentialOutcome::Applied
    }
}

#[derive(bevy_ecs::system::SystemParam)]
struct Current<'w, 's> {
    providers: Query<
        'w,
        's,
        (
            &'static Name,
            &'static Endpoint,
            Option<&'static CredentialSource>,
        ),
        With<ReleaseProvider>,
    >,
    scopes: Query<'w, 's, &'static vmux_feature::flag::Context, With<InstallationScope>>,
    credentials: Query<'w, 's, (&'static Credential, &'static Revision)>,
}

impl Current<'_, '_> {
    fn valid(&self, binding: &Binding) -> bool {
        let Ok((name, endpoint, _)) = self.providers.get(binding.provider) else {
            return false;
        };
        let Ok(context) = self.scopes.single() else {
            return false;
        };
        name.as_str() == binding.environment
            && *endpoint == binding.endpoint
            && context.validate().is_ok()
            && Uuid::parse_str(&context.subject.key).ok() == Some(binding.installation)
    }

    fn source(&self, binding: &Binding) -> Option<(Entity, &Credential, u64)> {
        let (_, _, source) = self.providers.get(binding.provider).ok()?;
        let source = source?;
        let (credential, revision) = self.credentials.get(source.0).ok()?;
        if credential.environment() != binding.environment {
            return None;
        }
        Some((source.0, credential, revision.0))
    }
}

type ReadyChannels<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Binding,
        &'static mut Delivery,
        Option<&'static Connected>,
        Option<&'static Nonce>,
        Option<&'static mut RetryAt>,
    ),
    (With<Channel>, Without<Pending>),
>;

fn configure(target: Option<Res<ControlDeliveryTarget>>, mut commands: Commands) {
    if target.is_some() {
        return;
    }
    let result = super::daemon::DaemonBinary::current()
        .map_err(|error| error.to_string())
        .and_then(|binary| {
            ControlDeliveryTarget::for_binary(
                crate::ServicePaths::current().socket(),
                binary.path(),
            )
        });
    match result {
        Ok(target) => {
            commands.insert_resource(target);
        }
        Err(_) => {
            commands.insert_resource(TargetUnavailable);
        }
    }
}
