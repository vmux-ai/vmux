use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use tokio::sync::mpsc;
use uuid::Uuid;
use vmux_api::control::{
    ControlCredentialSet, ControlReady, CredentialOffer, CredentialOutcome, CredentialReply,
};
use vmux_contract::service::Protocols;
use vmux_ecs::{OperationBundle, Revision};
use vmux_flag::http::{Credential, CredentialSource, Endpoint};
use vmux_flag::{InstallationScope, ReleaseProvider, Set};
use vmux_transport::service::ServiceProtocolHandle;
use vmux_transport::{Register, Wake};

#[cfg(all(test, target_os = "macos"))]
use super::peer::TrustedDesktop;
use super::server::Daemon;
use bridge::{Driver, Inbox};
use operation::OperationPlugin;
use reply::ReplyPlugin;

mod bridge;
mod operation;
mod reply;
#[cfg(all(test, target_os = "macos"))]
mod tests;

pub(super) struct ControlPlugin;

#[derive(SystemSet, Clone, Debug, Hash, PartialEq, Eq)]
struct PrepareSet;

#[derive(SystemSet, Clone, Debug, Hash, PartialEq, Eq)]
struct OperationSet;

#[derive(SystemSet, Clone, Debug, Hash, PartialEq, Eq)]
struct ReplySet;

impl bevy_app::Plugin for ControlPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((OperationPlugin, ReplyPlugin))
            .configure_sets(
                Update,
                (PrepareSet, OperationSet, ReplySet)
                    .chain()
                    .in_set(ControlCredentialSet)
                    .after(Set::Clock)
                    .before(Set::Prepare),
            )
            .add_systems(Update, register.in_set(Register))
            .add_systems(
                Update,
                (sample, bind, receive, expire).chain().in_set(PrepareSet),
            )
            .add_systems(Update, sync_binding.before(expire).in_set(PrepareSet));
        let world = app.world_mut();
        if world.query::<&ControlTime>().iter(world).next().is_none() {
            world.spawn((Name::new("Service control time"), ControlTime::default()));
        }
    }
}

#[derive(Component, Default)]
struct ControlTime(u64);

#[derive(Component)]
#[require(Revision, ActiveBinding)]
struct ControlSource;

#[derive(Component)]
struct ActiveBinding {
    scope: Result<Uuid, CredentialOutcome>,
    binding: Option<Binding>,
}

impl Default for ActiveBinding {
    fn default() -> Self {
        Self {
            scope: Err(CredentialOutcome::Unavailable),
            binding: None,
        }
    }
}

#[derive(Component, Default)]
struct Epoch(u64);

#[derive(Clone, PartialEq, Eq)]
struct Binding {
    provider: Entity,
    installation: Uuid,
    environment: String,
    endpoint: Endpoint,
}

#[derive(Component)]
#[component(immutable)]
struct Session {
    nonce: Uuid,
    epoch: u64,
    binding: Binding,
}

#[derive(Component, Clone)]
#[component(immutable)]
struct Installed {
    nonce: Uuid,
    epoch: u64,
    generation: u64,
    revision: u64,
    operation: Uuid,
    withdrawn: bool,
    binding: Binding,
}

#[derive(Component)]
struct HelloReply {
    client: Option<Entity>,
    value: ControlReady,
}

#[derive(Component)]
struct LeaseReply(CredentialReply);

struct ValidatedOffer;

impl TryFrom<(&CredentialOffer, u64)> for ValidatedOffer {
    type Error = CredentialOutcome;

    fn try_from((offer, now): (&CredentialOffer, u64)) -> Result<Self, CredentialOutcome> {
        if offer.version != 1 {
            return Err(CredentialOutcome::Unsupported);
        }
        if offer.operation_id.is_nil()
            || offer.source_generation == 0
            || offer.source_revision == 0
            || !bool::from(&offer.lease)
        {
            return Err(CredentialOutcome::Invalid);
        }
        if offer.lease.expires_at <= now {
            return Err(CredentialOutcome::Expired);
        }
        if offer.lease.expires_at > now.saturating_add(300) {
            return Err(CredentialOutcome::Invalid);
        }
        Ok(Self)
    }
}

fn sync_binding(
    mut sources: Populated<&mut ActiveBinding, With<ControlSource>>,
    scopes: Query<&vmux_flag::flag::Context, With<InstallationScope>>,
    providers: Query<(Entity, &Name, &Endpoint), With<ReleaseProvider>>,
) {
    let scope = match scopes.single() {
        Err(_) => Err(CredentialOutcome::Unavailable),
        Ok(ctx) => {
            if vmux_flag::flag::ValidContext::try_from(ctx).is_err() {
                Err(CredentialOutcome::Invalid)
            } else {
                Uuid::parse_str(&ctx.subject.key).map_err(|_| CredentialOutcome::Invalid)
            }
        }
    };
    let binding = scope.ok().and_then(|installation| {
        providers
            .single()
            .ok()
            .map(|(provider, name, endpoint)| Binding {
                provider,
                installation,
                environment: name.as_str().into(),
                endpoint: endpoint.clone(),
            })
    });
    for mut active in &mut sources {
        active.scope = scope;
        active.binding = binding.clone();
    }
}

fn sample(
    mut ticks: PopulatedMessageReader<vmux_flag::Tick>,
    If(mut time): If<Single<&mut ControlTime>>,
) {
    for tick in ticks.read() {
        time.0 = tick.0;
    }
}

fn register(
    mut daemons: Populated<(Entity, &mut Protocols, &Wake), With<Daemon>>,
    sources: Query<&ChildOf, With<ControlSource>>,
    mut commands: Commands,
) {
    for (daemon, mut protocols, wake) in &mut daemons {
        if sources.iter().any(|parent| parent.parent() == daemon) {
            continue;
        }
        let (hello_tx, hello_rx) = mpsc::channel(64);
        let (offer_tx, offer_rx) = mpsc::channel(64);
        let (withdraw_tx, withdraw_rx) = mpsc::channel(64);
        let driver = Driver {
            hello: hello_tx,
            offer: offer_tx,
            withdraw: withdraw_tx,
            wake: wake.0.clone(),
        };
        let inbox = Inbox {
            hello: hello_rx,
            offer: offer_rx,
            withdraw: withdraw_rx,
        };
        protocols.0.push(ServiceProtocolHandle::from(driver));
        commands.spawn((
            Name::new("Service Control credentials"),
            ControlSource,
            Epoch::default(),
            inbox,
            ChildOf(daemon),
        ));
    }
}

fn bind(
    providers: Populated<(Entity, Option<&CredentialSource>), With<ReleaseProvider>>,
    If(source): If<Single<Entity, With<ControlSource>>>,
    mut commands: Commands,
) {
    let source = *source;
    for (provider, existing) in &providers {
        if existing.is_none_or(|existing| existing.0 != source) {
            commands.entity(provider).insert(CredentialSource(source));
        }
    }
}

fn receive(
    mut sources: Populated<(Entity, &mut Inbox), With<ControlSource>>,
    mut commands: Commands,
) {
    for (source, mut inbox) in &mut sources {
        while let Ok(input) = inbox.hello.try_recv() {
            commands.spawn((
                OperationBundle::try_new("control.hello").expect("Control hello kind"),
                ChildOf(source),
                input,
            ));
        }
        while let Ok(input) = inbox.offer.try_recv() {
            commands.spawn((
                OperationBundle::try_new("control.credential.offer").expect("Control offer kind"),
                ChildOf(source),
                input,
            ));
        }
        while let Ok(input) = inbox.withdraw.try_recv() {
            commands.spawn((
                OperationBundle::try_new("control.credential.withdraw")
                    .expect("Control withdraw kind"),
                ChildOf(source),
                input,
            ));
        }
    }
}

fn expire(
    sources: Populated<(Entity, &Installed, &Credential, &ActiveBinding), With<ControlSource>>,
    times: Query<&ControlTime>,
    mut commands: Commands,
) {
    let now = times.single().map_or(0, |time| time.0);
    for (source, installed, credential, active) in &sources {
        if credential.as_ref().expires_at <= now
            || active.binding.as_ref() != Some(&installed.binding)
        {
            commands.entity(source).remove::<Credential>();
        }
    }
}
