use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use std::time::Instant;
use uuid::Uuid;
use vmux_ecs::Revision;

use crate::availability::SecureCredentials;
use crate::catalog::Catalog;
pub use crate::cloud::transport::LocalCertificate as LocalTrust;
use crate::cloud::transport::LocalCertificate;
use crate::connection::KeyMaterial;
use crate::{Account, Binding, Location, Root, Server};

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

#[derive(Component)]
#[component(immutable)]
pub(super) struct Context {
    account: Entity,
    pub(super) local: Uuid,
    pub(super) remote: Uuid,
    pub(super) generation: u64,
    pub(super) data: std::path::PathBuf,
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
    #[cfg(target_os = "macos")]
    pub data: std::path::PathBuf,
    #[cfg(target_os = "macos")]
    pub scope: String,
}

#[derive(Component)]
pub(crate) struct StoredKeyPrepared(pub Option<Result<Option<KeyMaterial>, String>>);

#[derive(bevy_ecs::system::SystemParam)]
pub(super) struct Current<'w, 's> {
    catalog: Catalog<'w, 's>,
    roots: ConfiguredRoots<'w, 's>,
    accounts: Query<'w, 's, &'static Binding, With<Account>>,
}

type ConfiguredRoots<'w, 's> = Query<
    'w,
    's,
    (
        &'static Server,
        &'static Location,
        Option<&'static LocalCertificate>,
    ),
    (With<Root>, With<SecureCredentials>),
>;

impl Current<'_, '_> {
    pub(super) fn context(
        &self,
        root: Entity,
        environment: &str,
    ) -> Option<(Context, Server, Option<LocalCertificate>)> {
        let (account, local) = self.catalog.account(root)?;
        let (server, location, certificate) = self.roots.get(root).ok()?;
        let binding = self.accounts.get(account).ok()?;
        if !crate::profile::binding_is_valid(binding) || binding.server != server.to_string() {
            return None;
        }
        let remote = Uuid::parse_str(binding.account_id.as_deref()?).ok()?;
        Some((
            Context {
                account,
                local,
                remote,
                generation: binding.credential_generation,
                data: location.0.clone(),
                environment: environment.into(),
            },
            server.clone(),
            certificate.cloned(),
        ))
    }
}

pub(super) fn control_context_matches(left: &Context, right: &Context) -> bool {
    left.account == right.account
        && left.local == right.local
        && left.remote == right.remote
        && left.generation == right.generation
        && left.data == right.data
        && left.environment == right.environment
}
