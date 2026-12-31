use std::marker::PhantomData;
use std::time::Duration;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::query::QueryData;
use uuid::Uuid;
use vmux_contract::account::{
    ProfileSyncActivity, ProfileSyncAvailable, ProfileSyncConflict, RemoteProfileVisible,
};
use vmux_ecs::record::{Deleted, Record};
use vmux_ecs::{Revision, Uuid as Id};
use vmux_flag::{FlagSet, Index, State};

use crate::mutations::{Proposal, Target};
use crate::sync::{ExpectedScope, Origin};
use crate::{
    Account, Binding, CloudAvailable, Connection, Owner, Phase, Profile, Root, Set, SyncEnabled,
};

pub use vmux_contract::account::{
    Conflict, ImportRequest, KeepLocalRequest, RemoteDeleted, RemoteProfile, RemoteRevision,
    SyncedRevision, UseRemoteRequest,
};

mod conflicts;
mod discovery;
mod inventory;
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
                    SyncPhase::Refresh,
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
            .add_systems(
                Update,
                (refresh_session, ApplyDeferred)
                    .chain()
                    .after(Set::Adopt)
                    .before(Set::Prepare),
            )
            .add_systems(
                Update,
                (refresh_session, ApplyDeferred)
                    .chain()
                    .in_set(SyncPhase::Refresh),
            )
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
    Refresh,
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
pub(crate) struct BaseRevision(pub(crate) Option<u64>);

#[derive(Component)]
pub(crate) struct SentOn {
    pub(crate) connection: Entity,
    pub(crate) binding_revision: u64,
}

#[derive(Component)]
struct Enumerated(Entity);

#[derive(Component)]
struct Busy;

#[derive(Component, Clone, PartialEq, Eq)]
pub(crate) struct SyncSession {
    pub(crate) account: Entity,
    pub(crate) origin: Origin,
    pub(crate) binding_revision: u64,
    pub(crate) scope: Option<ExpectedScope>,
    pub(crate) connection: Option<Entity>,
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
pub(crate) struct ProfileContext {
    pub(crate) entity: Entity,
    pub(crate) id: &'static Id,
    pub(crate) owner: &'static Owner,
    pub(crate) enabled: Option<&'static SyncEnabled>,
    pub(crate) origin: Option<&'static Origin>,
    pub(crate) remote: Option<&'static RemoteRevision>,
    pub(crate) deleted: Has<RemoteDeleted>,
    pub(crate) name: &'static Name,
    pub(crate) revision: &'static Revision,
    pub(crate) synced: Option<&'static SyncedRevision>,
}

#[derive(QueryData)]
pub(crate) struct DispatchContext {
    pub(crate) parent: &'static ChildOf,
    pub(crate) id: &'static Id,
    pub(crate) target: &'static Target,
    pub(crate) origin: &'static Origin,
    pub(crate) sent: &'static SentOn,
    pub(crate) base: &'static BaseRevision,
    pub(crate) name: Option<&'static Name>,
    pub(crate) deleted: Has<Deleted>,
}

fn refresh_session(
    roots: Query<
        (
            Entity,
            Has<CloudAvailable>,
            Has<crate::Disconnecting>,
            Option<&SyncSession>,
        ),
        With<Root>,
    >,
    accounts: Query<(Entity, &ChildOf, &Id, &Binding, &Revision), With<Account>>,
    connections: Query<ConnectedContext, With<Connection>>,
    index: Option<Res<Index>>,
    states: Query<&State>,
    mut commands: Commands,
) {
    let flag_enabled = index
        .as_deref()
        .and_then(|index| index.0.get(crate::PROFILE_SYNC_FLAG).copied())
        .and_then(|entity| states.get(entity).ok())
        .is_some_and(|state| state.enabled);
    for (root, cloud_available, disconnecting, existing) in &roots {
        let mut linked = None;
        for (account, owner, id, binding, revision) in &accounts {
            if owner.parent() == root && crate::BindingState::from(binding).linked {
                if let Some(remote_account) =
                    binding.account_id.as_deref().and_then(|s| s.parse().ok())
                {
                    let origin = Origin {
                        server: binding.server.clone(),
                        account: remote_account,
                    };
                    let scope = id.0.parse().ok().map(|account_id| ExpectedScope {
                        account_id,
                        binding_revision: revision.0,
                        origin: origin.clone(),
                    });
                    linked = Some((
                        account,
                        origin,
                        revision.0,
                        scope,
                        binding.credential_generation,
                    ));
                }
                break;
            }
        }
        let next = linked.map(|(account, origin, binding_revision, scope, generation)| {
            let connection = if cloud_available && !disconnecting && flag_enabled {
                connections
                    .iter()
                    .find(|conn| {
                        conn.parent.parent() == root
                            && *conn.phase == Phase::Connected
                            && conn.server.to_string() == origin.server
                            && conn.account.0 == origin.account
                            && conn.generation.0 == generation
                    })
                    .map(|conn| conn.entity)
            } else {
                None
            };
            SyncSession {
                account,
                origin,
                binding_revision,
                scope,
                connection,
            }
        });
        match (next, existing) {
            (Some(next), Some(current)) if *current == next => {}
            (Some(next), _) => {
                commands.entity(root).insert(next);
            }
            (None, Some(_)) => {
                commands.entity(root).remove::<SyncSession>();
            }
            (None, None) => {}
        }
    }
}

struct RemoteProfilePage<'a> {
    records: &'a [Record],
    after: Option<Uuid>,
    next: Option<Uuid>,
    scope: Uuid,
}

impl From<RemoteProfilePage<'_>> for bool {
    fn from(page: RemoteProfilePage<'_>) -> Self {
        if page.records.len() > 16 {
            return false;
        }
        let mut previous = page.after;
        for record in page.records {
            if previous.is_some_and(|previous| record.id <= previous)
                || Option::<String>::try_from(RemoteProfileRecord(record, page.scope)).is_err()
            {
                return false;
            }
            previous = Some(record.id);
        }
        page.next.is_none() || page.records.len() == 16 && page.next == previous
    }
}

struct RemoteProfileRecord<'a>(&'a Record, Uuid);

impl TryFrom<RemoteProfileRecord<'_>> for Option<String> {
    type Error = String;

    fn try_from(
        RemoteProfileRecord(record, scope): RemoteProfileRecord<'_>,
    ) -> Result<Self, Self::Error> {
        if !bool::from(record)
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

fn publish(
    roots: Query<(Entity, Option<&SyncSession>, Has<ProfileSyncAvailable>), With<Root>>,
    accounts: Query<&ChildOf, With<Account>>,
    profiles: Query<
        (Entity, &Id, &Owner, Option<&ProfileSyncActivity>),
        (With<Profile>, Without<Proposal>),
    >,
    remotes: Query<
        (Entity, &ChildOf, Option<&Origin>, Has<RemoteProfileVisible>),
        With<RemoteProfile>,
    >,
    pending: Query<
        (
            &ChildOf,
            &Target,
            &Origin,
            Has<Busy>,
            Option<&Conflict>,
            &Id,
        ),
        With<Outbound>,
    >,
    mut commands: Commands,
) {
    for (root, session, has_available) in &roots {
        let available = session.is_some_and(|session| session.connection.is_some());
        if available && !has_available {
            commands.entity(root).insert(ProfileSyncAvailable);
        } else if !available && has_available {
            commands.entity(root).remove::<ProfileSyncAvailable>();
        }
    }
    for (entity, parent, origin, has_visible) in &remotes {
        let visible = origin.is_some_and(|origin| {
            roots
                .get(parent.parent())
                .ok()
                .and_then(|(_, session, _)| session)
                .is_some_and(|session| session.origin == *origin)
        });
        if visible && !has_visible {
            commands.entity(entity).insert(RemoteProfileVisible);
        } else if !visible && has_visible {
            commands.entity(entity).remove::<RemoteProfileVisible>();
        }
    }
    for (entity, id, owner, existing) in &profiles {
        let next = accounts
            .get(owner.0)
            .ok()
            .map(ChildOf::parent)
            .zip(id.0.parse::<Uuid>().ok())
            .and_then(|(root, profile_id)| {
                let (_, Some(session), _) = roots.get(root).ok()? else {
                    return None;
                };
                let mut is_pending = false;
                let mut active = false;
                let mut conflict = None;
                for (parent, target, origin, busy, item_conflict, op_id) in &pending {
                    if parent.parent() != root
                        || target.0 != profile_id
                        || *origin != session.origin
                    {
                        continue;
                    }
                    is_pending = true;
                    active |= busy;
                    if conflict.is_none()
                        && let Some(item_conflict) = item_conflict
                        && let Ok(conflict_id) = op_id.0.parse()
                    {
                        let remote_revision =
                            item_conflict.0.as_ref().map_or(0, |record| record.revision);
                        let remote_deleted = item_conflict
                            .0
                            .as_ref()
                            .is_some_and(|record| record.deleted);
                        let remote_name = match &item_conflict.0 {
                            Some(record) => Option::<String>::try_from(RemoteProfileRecord(
                                record,
                                session.origin.account,
                            ))
                            .ok()
                            .flatten(),
                            None => None,
                        };
                        conflict = Some(ProfileSyncConflict {
                            id: conflict_id,
                            remote_revision,
                            remote_deleted,
                            remote_name,
                        });
                    }
                }
                Some(ProfileSyncActivity {
                    pending: is_pending,
                    active,
                    conflict,
                })
            })
            .unwrap_or_default();
        if existing.is_some_and(|current| *current == next) {
            continue;
        }
        commands.entity(entity).insert(next);
    }
}
