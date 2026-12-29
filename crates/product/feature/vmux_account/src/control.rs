use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use std::path::PathBuf;
use std::time::Instant;
use uuid::Uuid;
use vmux_ecs::Revision;

pub use crate::cloud::transport::LocalCertificate as LocalTrust;
use crate::connection::KeyMaterial;

mod lease;
mod session;

pub struct ControlBrokerPlugin;

impl bevy_app::Plugin for ControlBrokerPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<StoredKeyRequest>()
            .configure_sets(
                Update,
                (Phase::Session, Phase::Lease)
                    .chain()
                    .after(crate::Set::Publish),
            )
            .add_plugins((session::SessionPlugin, lease::LeasePlugin));
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Phase {
    Session,
    Lease,
}

#[derive(Component)]
#[component(immutable)]
#[require(Revision)]
pub struct ControlBroker {
    pub environment: String,
}

#[derive(Component)]
#[require(Step = Step::Key)]
pub(super) struct Peer;

#[derive(Component, PartialEq, Eq)]
#[component(immutable)]
pub(super) struct Context {
    pub(super) account: Entity,
    pub(super) local: Uuid,
    pub(super) remote: Uuid,
    pub(super) generation: u64,
    pub(super) data: PathBuf,
    pub(super) environment: String,
}

#[derive(Component)]
pub(super) enum Step {
    Key,
    Open,
    Challenge,
    Prove,
    Lease,
    Wait,
    Retry,
}

#[derive(Component)]
pub(super) struct ProvenDevice(pub(super) Uuid);

#[derive(Component)]
pub(super) struct NextAt(pub(super) Instant);

#[derive(Component)]
pub struct Unavailable(pub crate::Failure);

#[derive(Message)]
pub(crate) struct StoredKeyRequest {
    pub entity: Entity,
    pub data: PathBuf,
    pub scope: String,
}

#[derive(Component)]
pub(crate) struct StoredKeyPrepared(pub Option<Result<Option<KeyMaterial>, String>>);
