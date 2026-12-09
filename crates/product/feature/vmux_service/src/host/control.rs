use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use std::sync::Arc;
use uuid::Uuid;
use vmux_api::control::{ControlCredentialSet, ControlReady, CredentialOutcome, CredentialReply};
use vmux_ecs::service::{Protocols, Register, Wake};
use vmux_ecs::{Operation, Revision, TokioTask};
use vmux_feature::http::{Credential, CredentialSource, Endpoint};
use vmux_feature::{InstallationScope, ReleaseProvider, Set};

use super::peer::{ClientPeer, DesktopPeer, TrustedDesktop};
use super::server::{Client, Daemon};
use crate::driver::control::{Driver, Inbox};
use operation::OperationPlugin;
use reply::ReplyPlugin;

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
        if !app.is_plugin_added::<vmux_feature::FeaturePlugin>() {
            app.add_plugins(vmux_feature::FeaturePlugin);
        }
        if !app.is_plugin_added::<vmux_feature::clock::ClockPlugin>() {
            app.add_plugins(vmux_feature::clock::ClockPlugin);
        }
        app.init_resource::<ControlTime>()
            .add_plugins((OperationPlugin, ReplyPlugin))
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
            );
    }
}

#[derive(Resource, Default)]
struct ControlTime(u64);

#[derive(Component)]
#[require(Revision)]
struct ControlSource;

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

struct InstalledOrder<'a>(&'a Installed);

impl InstalledOrder<'_> {
    fn permits(&self, epoch: u64, generation: u64, revision: u64) -> bool {
        if epoch > self.0.epoch {
            return true;
        }
        epoch == self.0.epoch
            && (generation > self.0.generation
                || generation == self.0.generation && revision > self.0.revision)
    }
}

#[derive(Component)]
struct HelloReply {
    client: Option<Entity>,
    value: ControlReady,
}

#[derive(Component)]
struct LeaseReply(CredentialReply);

#[derive(bevy_ecs::system::SystemParam)]
struct Current<'w, 's> {
    clients: Query<
        'w,
        's,
        (
            &'static ChildOf,
            &'static ClientPeer,
            &'static TokioTask,
            Has<DesktopPeer>,
        ),
        With<Client>,
    >,
    policies: Query<'w, 's, &'static TrustedDesktop, With<Daemon>>,
    sessions: Query<'w, 's, &'static Session>,
    scopes: Query<'w, 's, &'static vmux_feature::flag::Context, With<InstallationScope>>,
    providers: Query<'w, 's, (Entity, &'static Name, &'static Endpoint), With<ReleaseProvider>>,
}

struct OfferCheck<'a>(&'a vmux_api::control::CredentialOffer);

impl OfferCheck<'_> {
    fn validate(&self, now: u64) -> Result<(), CredentialOutcome> {
        if self.0.version != 1 {
            return Err(CredentialOutcome::Unsupported);
        }
        if self.0.operation_id.is_nil()
            || self.0.source_generation == 0
            || self.0.source_revision == 0
            || !self.0.lease.valid()
        {
            return Err(CredentialOutcome::Invalid);
        }
        if self.0.lease.expires_at <= now {
            return Err(CredentialOutcome::Expired);
        }
        if self.0.lease.expires_at > now.saturating_add(300) {
            return Err(CredentialOutcome::Invalid);
        }
        Ok(())
    }
}

impl Current<'_, '_> {
    fn hello(
        &self,
        client: Option<u64>,
        daemon: Entity,
        request: &vmux_api::control::ControlHello,
    ) -> Result<(Entity, Binding), CredentialOutcome> {
        (request.version == 1)
            .then_some(())
            .ok_or(CredentialOutcome::Unsupported)?;
        (!request.operation_id.is_nil())
            .then_some(())
            .ok_or(CredentialOutcome::Invalid)?;
        Ok((
            self.client(client, daemon)?,
            self.binding(request.installation, &request.environment)?,
        ))
    }

    fn offer(
        &self,
        client: Option<u64>,
        daemon: Entity,
        request: &vmux_api::control::CredentialOffer,
        now: u64,
        epoch: u64,
    ) -> Result<&Session, CredentialOutcome> {
        OfferCheck(request).validate(now)?;
        self.session(
            client,
            daemon,
            request.nonce,
            request.installation,
            &request.lease.environment,
            epoch,
        )
    }

    fn withdraw(
        &self,
        client: Option<u64>,
        daemon: Entity,
        request: &vmux_api::control::CredentialWithdraw,
        epoch: u64,
    ) -> Result<&Session, CredentialOutcome> {
        if request.version != 1 {
            return Err(CredentialOutcome::Unsupported);
        }
        if request.operation_id.is_nil()
            || request.source_generation == 0
            || request.source_revision == 0
        {
            return Err(CredentialOutcome::Invalid);
        }
        self.session(
            client,
            daemon,
            request.nonce,
            request.installation,
            &request.environment,
            epoch,
        )
    }

    fn client(&self, client: Option<u64>, daemon: Entity) -> Result<Entity, CredentialOutcome> {
        let client = Entity::from_bits(client.ok_or(CredentialOutcome::Refused)?);
        let (parent, peer, task, admitted) = self
            .clients
            .get(client)
            .map_err(|_| CredentialOutcome::Refused)?;
        if parent.parent() != daemon || !admitted || vmux_ecs::TokioTaskOps(task).is_finished() {
            return Err(CredentialOutcome::Refused);
        }
        let policy = self
            .policies
            .get(daemon)
            .map_err(|_| CredentialOutcome::Refused)?;
        if peer.0.uid() != policy.uid || !peer.0.verified_code() {
            return Err(CredentialOutcome::Refused);
        }
        Ok(client)
    }

    fn binding(&self, installation: Uuid, environment: &str) -> Result<Binding, CredentialOutcome> {
        let context = self
            .scopes
            .single()
            .map_err(|_| CredentialOutcome::Unavailable)?;
        if vmux_feature::flag::ContextOps(context).validate().is_err()
            || Uuid::parse_str(&context.subject.key).ok() != Some(installation)
        {
            return Err(CredentialOutcome::Invalid);
        }
        let (provider, name, endpoint) = self
            .providers
            .single()
            .map_err(|_| CredentialOutcome::Unavailable)?;
        (name.as_str() == environment)
            .then(|| Binding {
                provider,
                installation,
                environment: environment.into(),
                endpoint: endpoint.clone(),
            })
            .ok_or(CredentialOutcome::Invalid)
    }

    fn session(
        &self,
        client: Option<u64>,
        daemon: Entity,
        nonce: Uuid,
        installation: Uuid,
        environment: &str,
        epoch: u64,
    ) -> Result<&Session, CredentialOutcome> {
        let client = self.client(client, daemon)?;
        let session = self
            .sessions
            .get(client)
            .map_err(|_| CredentialOutcome::Refused)?;
        if session.nonce != nonce
            || session.epoch != epoch
            || session.binding != self.binding(installation, environment)?
        {
            return Err(CredentialOutcome::Stale);
        }
        Ok(session)
    }
}

fn sample(mut ticks: MessageReader<vmux_feature::Tick>, mut time: ResMut<ControlTime>) {
    for tick in ticks.read() {
        time.0 = tick.0;
    }
}

fn register(
    mut daemons: Query<(Entity, &mut Protocols, &Wake), With<Daemon>>,
    sources: Query<&ChildOf, With<ControlSource>>,
    mut commands: Commands,
) {
    for (daemon, mut protocols, wake) in &mut daemons {
        if sources.iter().any(|parent| parent.parent() == daemon) {
            continue;
        }
        let (driver, inbox) = Driver::new(wake.0.clone());
        protocols.0.push(Arc::new(driver));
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
    providers: Query<(Entity, Option<&CredentialSource>), With<ReleaseProvider>>,
    sources: Query<Entity, With<ControlSource>>,
    mut commands: Commands,
) {
    let Ok(source) = sources.single() else {
        return;
    };
    for (provider, existing) in &providers {
        if existing.is_none_or(|existing| existing.0 != source) {
            commands.entity(provider).insert(CredentialSource(source));
        }
    }
}

fn receive(mut sources: Query<(Entity, &mut Inbox), With<ControlSource>>, mut commands: Commands) {
    for (source, mut inbox) in &mut sources {
        while let Ok(input) = inbox.hello.try_recv() {
            commands.spawn((
                Operation::bundle("control.hello").expect("Control hello kind"),
                ChildOf(source),
                input,
            ));
        }
        while let Ok(input) = inbox.offer.try_recv() {
            commands.spawn((
                Operation::bundle("control.credential.offer").expect("Control offer kind"),
                ChildOf(source),
                input,
            ));
        }
        while let Ok(input) = inbox.withdraw.try_recv() {
            commands.spawn((
                Operation::bundle("control.credential.withdraw").expect("Control withdraw kind"),
                ChildOf(source),
                input,
            ));
        }
    }
}

fn expire(
    sources: Query<(Entity, &Installed, &Credential), With<ControlSource>>,
    now: Res<ControlTime>,
    current: Current,
    mut commands: Commands,
) {
    for (source, installed, credential) in &sources {
        if vmux_feature::http::CredentialOps(credential).expires_at() <= now.0
            || current
                .binding(
                    installed.binding.installation,
                    &installed.binding.environment,
                )
                .ok()
                .as_ref()
                != Some(&installed.binding)
        {
            commands.entity(source).remove::<Credential>();
        }
    }
}
