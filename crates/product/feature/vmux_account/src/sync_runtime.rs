use std::marker::PhantomData;
use std::time::Duration;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::query::QueryData;
use bevy_ecs::system::SystemParam;
use uuid::Uuid;
use vmux_contract::account::{
    ProfileSyncActivity, ProfileSyncAvailable, ProfileSyncConflict, RemoteProfileVisible,
};
use vmux_ecs::record::{Deleted, Record};
use vmux_ecs::{Operation, Revision, Uuid as Id};
use vmux_flag::{FlagSet, Flags};
use vmux_job::BlockingTaskFailed;

use crate::mutations::{Proposal, Target};
use crate::sync::{ExpectedScope, Origin};
use crate::wire::ProfileChange;
use crate::{
    Account, Binding, CloudAvailable, Connection, Owner, Phase, Profile, Root, Set, SyncEnabled,
};

pub use projection::SyncProjection;
pub use vmux_contract::account::{
    Conflict, ImportRequest, KeepLocalRequest, RemoteDeleted, RemoteProfile, RemoteRevision,
    SyncedRevision, UseRemoteRequest,
};

mod conflicts;
mod discovery;
mod inventory;
mod projection;
mod settlement;
mod settlement_jobs;
pub(crate) mod store;
mod transfer;

pub(crate) struct ProfileSyncPlugin;

impl bevy_app::Plugin for ProfileSyncPlugin {
    fn build(&self, app: &mut App) {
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
                    SyncPhase::Project,
                )
                    .chain()
                    .after(Set::Publish)
                    .after(FlagSet::Evaluate)
                    .after(vmux_flag::Set::Publish),
            )
            .add_plugins((
                settlement::SettlementPlugin,
                conflicts::ConflictsPlugin,
                inventory::InventoryPlugin,
                discovery::DiscoveryPlugin,
                transfer::TransferPlugin,
            ))
            .add_systems(Update, publish.in_set(SyncPhase::Project));
    }

    fn finish(&self, app: &mut App) {
        assert!(
            app.is_plugin_added::<vmux_flag::FlagPlugin>(),
            "ProfileSyncPlugin requires AccountPlugin or vmux_flag::FlagPlugin"
        );
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum SyncPhase {
    Settlement,
    Conflicts,
    Inventory,
    Discovery,
    Transfer,
    Project,
}

#[derive(Component)]
pub struct ProfileSyncToggle;

#[derive(Component, Clone)]
struct Pause {
    duration: Duration,
}

#[derive(Component, Clone)]
struct DiscoveryPause {
    duration: Duration,
}

struct SyncPause;

struct DiscoverySyncPause;

#[derive(Component, Default)]
struct Attempts(u32);

impl From<&Attempts> for Duration {
    fn from(attempts: &Attempts) -> Self {
        Self::from_millis(250u64.saturating_mul(1u64 << attempts.0.min(3)))
    }
}

#[derive(Component)]
struct Delayed;

#[derive(Component)]
struct DiscoveryDelayed;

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
    roots: Query<
        'w,
        's,
        (),
        (
            With<Root>,
            With<CloudAvailable>,
            Without<crate::Disconnecting>,
        ),
    >,
    flags: Flags<'w, 's>,
    profiles: Query<'w, 's, ProfileContext, (With<Profile>, Without<Proposal>)>,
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
            if owner.parent() == root && crate::BindingState::from(binding).linked {
                let account = binding.account_id.as_deref()?.parse().ok()?;
                let origin = Origin {
                    server: binding.server.clone(),
                    account,
                };
                return Some((origin, revision.0));
            }
        }
        None
    }

    fn scope(&self, root: Entity) -> Option<ExpectedScope> {
        let (origin, binding_revision) = self.origin(root)?;
        let (_, id, _, _) = self
            .accounts
            .iter()
            .find(|(parent, _, _, _)| parent.parent() == root)?;
        Some(ExpectedScope {
            account_id: id.0.parse().ok()?,
            binding_revision,
            origin,
        })
    }

    pub(crate) fn accepts_scope(&self, root: Entity, scope: &ExpectedScope) -> bool {
        self.connection(root).is_some_and(|(_, origin, revision)| {
            origin == scope.origin && revision == scope.binding_revision
        }) && self.accounts.iter().any(|(parent, id, binding, revision)| {
            parent.parent() == root && *scope == (id, Some(binding), revision.0)
        })
    }

    fn connection(&self, root: Entity) -> Option<(Entity, Origin, u64)> {
        if !self.roots.contains(root) || !self.flags.enabled(crate::PROFILE_SYNC_FLAG) {
            return None;
        }
        let (origin, revision) = self.origin(root)?;
        let connection = self.connections.iter().find(|conn| {
            conn.parent.parent() == root
                && *conn.phase == Phase::Connected
                && conn.server.to_string() == origin.server
                && conn.account.0 == origin.account
                && self.accounts.iter().any(|(parent, _, binding, _)| {
                    parent.parent() == root && binding.credential_generation == conn.generation.0
                })
        })?;
        Some((connection.entity, origin, revision))
    }

    fn profile(&self, root: Entity, target: Uuid, origin: &Origin) -> Option<(Entity, u64)> {
        if self.selections.iter().any(|(parent, profile, enabled)| {
            parent.parent() == root && profile.0 == target && !enabled.0
        }) {
            return None;
        }
        let target_id = target.to_string();
        let profile = self.profiles.iter().find(|profile| {
            profile.id.0 == target_id
                && profile.enabled.is_some_and(|enabled| enabled.0)
                && self
                    .accounts
                    .get(profile.owner.0)
                    .is_ok_and(|(parent, _, _, _)| parent.parent() == root)
        })?;
        if profile.origin == Some(origin) {
            return (!profile.deleted).then(|| (profile.entity, profile.remote.map_or(0, |r| r.0)));
        }
        Some((profile.entity, 0))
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
        let root = pending.parent.parent();
        DispatchCheck(&pending).matches(connection, change)
            && self
                .connection(root)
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
        if name.trim().is_empty() || name.len() > 256 || name.chars().any(char::is_control) {
            return Err("invalid remote Profile name".into());
        }
        if record.deleted {
            return Ok(None);
        }
        Ok(Some(name.to_string()))
    }
}

#[derive(Component)]
struct TaskOwner<Out: Component>(Option<Entity>, PhantomData<fn() -> Out>);

type TaskResultFilter<Out> = Or<(With<Out>, With<BlockingTaskFailed<Out>>)>;

fn publish(
    projection: SyncProjection,
    roots: Query<(Entity, Has<ProfileSyncAvailable>), With<Root>>,
    accounts: Query<&ChildOf, With<Account>>,
    profiles: Query<
        (Entity, &Id, &Owner, Option<&ProfileSyncActivity>),
        (With<Profile>, Without<Proposal>),
    >,
    remotes: Query<(Entity, &ChildOf, &Id, Has<RemoteProfileVisible>), With<RemoteProfile>>,
    mut commands: Commands,
) {
    for (root, has_available) in &roots {
        let available = projection.available(root);
        if available && !has_available {
            commands.entity(root).insert(ProfileSyncAvailable);
        } else if !available && has_available {
            commands.entity(root).remove::<ProfileSyncAvailable>();
        }
    }
    for (entity, parent, id, has_visible) in &remotes {
        let visible = projection.visible(parent.parent(), &id.0);
        if visible && !has_visible {
            commands.entity(entity).insert(RemoteProfileVisible);
        } else if !visible && has_visible {
            commands.entity(entity).remove::<RemoteProfileVisible>();
        }
    }
    for (entity, id, owner, existing) in &profiles {
        let root = accounts.get(owner.0).ok().map(ChildOf::parent);
        let next = root
            .zip(id.0.parse::<Uuid>().ok())
            .map(|(root, profile_id)| {
                let (pending, active, _) = projection.activity(root, profile_id);
                let conflict = projection.conflict(root, profile_id).map(
                    |(id, remote_revision, remote_deleted, remote_name)| ProfileSyncConflict {
                        id,
                        remote_revision,
                        remote_deleted,
                        remote_name,
                    },
                );
                ProfileSyncActivity {
                    pending,
                    active,
                    conflict,
                }
            })
            .unwrap_or_default();
        if existing.is_some_and(|current| *current == next) {
            continue;
        }
        commands.entity(entity).insert(next);
    }
}
