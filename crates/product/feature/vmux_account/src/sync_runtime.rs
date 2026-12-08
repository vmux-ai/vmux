use std::time::Duration;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::query::QueryData;
use bevy_ecs::system::SystemParam;
use uuid::Uuid;
use vmux_ecs::record::{Deleted, Record};
use vmux_ecs::{JobWake, Operation, Revision, Uuid as Id};
use vmux_feature::Current;
use vmux_job::{Job, JobOwner, JobResult};

use crate::mutations::{RemoteRenameRequest, Target};
use crate::sync::{ExpectedScope, Origin};
use crate::wire::ProfileChange;
use crate::{
    Account, Binding, CloudAvailable, Connection, Owner, Phase, Profile, Root, Set, SyncEnabled,
};

pub use projection::SyncProjection;

mod conflicts;
mod discovery;
mod inventory;
mod projection;
mod settlement;
mod transfer;

pub(crate) struct ProfileSyncPlugin;

impl bevy_app::Plugin for ProfileSyncPlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<vmux_feature::FeaturePlugin>() {
            app.add_plugins(vmux_feature::FeaturePlugin);
        }
        app.add_message::<ImportRequest>()
            .add_message::<KeepLocalRequest>()
            .add_message::<UseRemoteRequest>()
            .configure_sets(
                Update,
                (
                    SyncPhase::Settlement,
                    SyncPhase::Conflicts,
                    SyncPhase::Inventory,
                    SyncPhase::Discovery,
                    SyncPhase::Transfer,
                )
                    .chain()
                    .after(Set::Publish)
                    .after(vmux_feature::Set::Publish),
            )
            .add_plugins((
                settlement::SettlementPlugin,
                conflicts::ConflictsPlugin,
                inventory::InventoryPlugin,
                discovery::DiscoveryPlugin,
                transfer::TransferPlugin,
            ));
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum SyncPhase {
    Settlement,
    Conflicts,
    Inventory,
    Discovery,
    Transfer,
}

#[derive(Component)]
pub struct ProfileSyncFlag;

#[derive(Component, Clone, Copy, Default)]
pub struct RemoteRevision(pub u64);

#[derive(Component, Clone, Copy, Default)]
pub struct SyncedRevision(pub u64);

#[derive(Component)]
pub struct RemoteDeleted;

#[derive(Component)]
pub struct RemoteProfile;

#[derive(Component)]
pub struct Conflict(pub Option<Record>);

#[derive(Message)]
pub struct ImportRequest {
    pub root: Entity,
    pub profile_id: Uuid,
    pub binding_revision: u64,
    pub remote_revision: u64,
}

#[derive(Message)]
pub struct KeepLocalRequest {
    pub root: Entity,
    pub profile_id: Uuid,
    pub binding_revision: u64,
    pub local_revision: u64,
    pub remote_revision: u64,
    pub conflict_id: Uuid,
}

#[derive(Message)]
pub struct UseRemoteRequest {
    pub root: Entity,
    pub profile_id: Uuid,
    pub binding_revision: u64,
    pub local_revision: u64,
    pub remote_revision: u64,
    pub conflict_id: Uuid,
}

#[derive(Component, Clone)]
struct Pause {
    duration: Duration,
}

impl Job for Pause {
    type Output = ();

    fn lane(&self) -> vmux_job::Lane {
        vmux_job::Lane::Long
    }

    fn run(self) {
        let deadline = std::time::Instant::now() + self.duration;
        while std::time::Instant::now() < deadline {
            if vmux_job::blocking::BlockingCancellation::canceled() {
                return;
            }
            std::thread::sleep(
                deadline
                    .saturating_duration_since(std::time::Instant::now())
                    .min(Duration::from_millis(10)),
            );
        }
    }
}

#[derive(Component, Default)]
struct Attempts(u32);

struct RetryBackoff<'a>(&'a Attempts);

impl RetryBackoff<'_> {
    fn delay(&self) -> Duration {
        Duration::from_millis(250u64.saturating_mul(1u64 << self.0.0.min(3)))
    }
}

#[derive(Component)]
struct Delayed;

#[derive(Component)]
struct Refresh;

#[derive(Component)]
struct Seed;

#[derive(Component)]
pub(crate) struct Outbound;

#[derive(Component)]
struct BaseRevision(Option<u64>);

#[derive(Component)]
struct SentOn {
    connection: Entity,
    binding_revision: u64,
}

#[derive(Component)]
struct Enumerated(Entity);

#[derive(Component)]
struct Busy;

type AdmissionRoots<'w, 's> = Query<
    'w,
    's,
    (),
    (
        With<Root>,
        With<CloudAvailable>,
        Without<crate::Disconnecting>,
    ),
>;

#[derive(SystemParam)]
pub(crate) struct Context<'w, 's> {
    accounts: Query<
        'w,
        's,
        (
            &'static ChildOf,
            &'static Id,
            &'static Binding,
            &'static Revision,
        ),
        With<Account>,
    >,
    connections: Query<'w, 's, ConnectedContext, With<Connection>>,
    roots: AdmissionRoots<'w, 's>,
    flags: Query<'w, 's, &'static Current, With<ProfileSyncFlag>>,
    profiles: Query<'w, 's, ProfileContext, (With<Profile>, Without<crate::mutations::Proposal>)>,
    dispatches: Query<'w, 's, DispatchContext, With<Outbound>>,
    selections:
        Query<'w, 's, (&'static ChildOf, &'static Target, &'static SyncEnabled), With<Operation>>,
}

#[derive(QueryData)]
struct ConnectedContext {
    entity: Entity,
    parent: &'static ChildOf,
    phase: &'static Phase,
    server: &'static crate::Server,
    account: &'static crate::connection::RemoteAccount,
    generation: &'static Revision,
}

#[derive(QueryData)]
struct ProfileContext {
    entity: Entity,
    id: &'static Id,
    owner: &'static Owner,
    enabled: Option<&'static SyncEnabled>,
    origin: Option<&'static Origin>,
    remote: Option<&'static RemoteRevision>,
    deleted: Has<RemoteDeleted>,
    name: &'static Name,
    revision: &'static Revision,
    synced: Option<&'static SyncedRevision>,
}

#[derive(QueryData)]
struct DispatchContext {
    parent: &'static ChildOf,
    id: &'static Id,
    target: &'static Target,
    origin: &'static Origin,
    sent: &'static SentOn,
    base: &'static BaseRevision,
    name: Option<&'static Name>,
    deleted: Has<Deleted>,
}

impl Context<'_, '_> {
    fn origin(&self, root: Entity) -> Option<(Origin, u64)> {
        for (owner, _, binding, revision) in &self.accounts {
            if owner.parent() == root && crate::BindingState(binding).is_linked() {
                let account = binding.account_id.as_deref()?.parse().ok()?;
                return Some((
                    Origin {
                        server: binding.server.clone(),
                        account,
                    },
                    revision.0,
                ));
            }
        }
        None
    }

    fn scope(&self, root: Entity) -> Option<ExpectedScope> {
        let (origin, revision) = self.origin(root)?;
        for (parent, id, _, _) in &self.accounts {
            if parent.parent() == root {
                return Some(ExpectedScope {
                    account_id: id.0.parse().ok()?,
                    binding_revision: revision,
                    origin,
                });
            }
        }
        None
    }

    pub(crate) fn accepts_scope(&self, root: Entity, scope: &ExpectedScope) -> bool {
        self.connection(root).is_some_and(|(_, origin, revision)| {
            origin == scope.origin && revision == scope.binding_revision
        }) && self.accounts.iter().any(|(parent, id, binding, revision)| {
            parent.parent() == root
                && crate::sync::ScopeMatcher(scope).matches(id, Some(binding), revision.0)
        })
    }

    fn connection(&self, root: Entity) -> Option<(Entity, Origin, u64)> {
        if !self.roots.contains(root) || !self.flags.single().is_ok_and(|flag| flag.0) {
            return None;
        }
        let (origin, revision) = self.origin(root)?;
        for connection in &self.connections {
            if connection.parent.parent() == root
                && *connection.phase == Phase::Connected
                && connection.server.to_string() == origin.server
                && connection.account.0 == origin.account
                && self.accounts.iter().any(|(parent, _, binding, _)| {
                    parent.parent() == root
                        && binding.credential_generation == connection.generation.0
                })
            {
                return Some((connection.entity, origin, revision));
            }
        }
        None
    }

    fn profile(&self, root: Entity, target: Uuid, origin: &Origin) -> Option<(Entity, u64)> {
        if self.selections.iter().any(|(parent, profile, enabled)| {
            parent.parent() == root && profile.0 == target && !enabled.0
        }) {
            return None;
        }
        for profile in &self.profiles {
            if profile.id.0 != target.to_string()
                || !profile.enabled.is_some_and(|enabled| enabled.0)
                || !self
                    .accounts
                    .get(profile.owner.0)
                    .is_ok_and(|(parent, _, _, _)| parent.parent() == root)
            {
                continue;
            }
            if profile.origin == Some(origin) {
                if profile.deleted {
                    return None;
                }
                return Some((profile.entity, profile.remote.map_or(0, |remote| remote.0)));
            }
            return Some((profile.entity, 0));
        }
        None
    }

    fn replica(
        &self,
        root: Entity,
        target: Uuid,
        origin: &Origin,
    ) -> Option<(Entity, String, u64, u64, u64)> {
        let (entity, remote) = self.profile(root, target, origin)?;
        let profile = self.profiles.get(entity).ok()?;
        let synced = if profile.origin == Some(origin) {
            profile.synced.map_or(0, |value| value.0)
        } else {
            0
        };
        Some((
            entity,
            profile.name.as_str().into(),
            profile.revision.0,
            synced,
            remote,
        ))
    }

    pub(crate) fn permits(
        &self,
        entity: Entity,
        connection: Entity,
        change: &ProfileChange,
    ) -> bool {
        let Ok(pending) = self.dispatches.get(entity) else {
            return false;
        };
        if !DispatchCheck(&pending).matches(connection, change) {
            return false;
        }
        let root = pending.parent.parent();
        self.connection(root)
            .is_some_and(|(current, origin, revision)| {
                current == connection
                    && origin == *pending.origin
                    && revision == pending.sent.binding_revision
                    && self.profile(root, change.id, &origin).is_some()
            })
    }
}

struct DispatchCheck<'a>(&'a DispatchContextItem<'a, 'a>);

impl DispatchCheck<'_> {
    fn matches(&self, connection: Entity, change: &ProfileChange) -> bool {
        self.0.id.0 == change.operation_id.to_string()
            && self.0.target.0 == change.id
            && self.0.base.0 == Some(change.base_revision)
            && self.0.sent.connection == connection
            && self.0.deleted == change.name.is_none()
            && (self.0.deleted || self.0.name.map(|name| name.as_str()) == change.name.as_deref())
    }
}

struct RemoteProfilePage<'a>(&'a [Record]);

impl RemoteProfilePage<'_> {
    fn accepts(&self, after: Option<Uuid>, next: Option<Uuid>, scope: Uuid) -> bool {
        if self.0.len() > 16 {
            return false;
        }
        let mut previous = after;
        for record in self.0 {
            if previous.is_some_and(|previous| record.id <= previous)
                || RemoteProfileRecord(record).name(scope).is_err()
            {
                return false;
            }
            previous = Some(record.id);
        }
        next.is_none() || self.0.len() == 16 && next == previous
    }
}

struct RemoteProfileRecord<'a>(&'a Record);

impl RemoteProfileRecord<'_> {
    fn name(&self, scope: Uuid) -> Result<Option<String>, String> {
        let record = self.0;
        if !record.is_valid()
            || record.scope_id != scope
            || record.components.len() > 2
            || record.relationships.len() != 1
        {
            return Err("invalid remote Profile record".into());
        }
        if !record.components.iter().any(|component| {
            component.key == "profile" && component.version == 1 && component.value.is_null()
        }) {
            return Err("missing remote Profile marker".into());
        }
        let relationship = &record.relationships[0];
        if relationship.key != "account"
            || relationship.version != 1
            || relationship.target != scope
            || relationship.position != 0
            || !relationship.owned
        {
            return Err("invalid remote Profile owner".into());
        }
        let name = record
            .components
            .iter()
            .find(|component| component.key == "name" && component.version == 1)
            .and_then(|component| component.value.as_str());
        if record.deleted && record.components.len() == 1 {
            return Ok(None);
        }
        let name = name.ok_or("invalid remote Profile name")?;
        if name.trim().is_empty()
            || name.chars().count() > 256
            || name.chars().any(char::is_control)
        {
            return Err("invalid remote Profile name".into());
        }
        if record.deleted {
            return Ok(None);
        }
        Ok(Some(name.to_string()))
    }
}

#[derive(SystemParam)]
struct Adoption<'w> {
    requests: MessageWriter<'w, RemoteRenameRequest>,
    wake: Option<Res<'w, JobWake>>,
}

impl Adoption<'_> {
    fn write(&mut self, request: RemoteRenameRequest) {
        self.requests.write(request);
        if let Some(wake) = &self.wake {
            wake.0.wake_by_ref();
        }
    }
}

type Results<'w, 's, J> = Query<
    'w,
    's,
    (
        Entity,
        &'static mut JobResult<J>,
        &'static JobOwner<J>,
        Option<&'static ChildOf>,
    ),
>;
