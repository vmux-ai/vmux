use std::path::PathBuf;
use std::time::Duration;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use rusqlite::{Connection, params};
use uuid::Uuid;
use vmux_ecs::record::Deleted;
use vmux_ecs::{JobWake, Operation, Revision, Uuid as Id};
use vmux_job::{Job, JobPlugin, JobRequest, JobResult};

use super::store::SyncDb;
use super::{
    BaseRevision, Busy, Conflict, Context, Delayed, Outbound, Pause, Refresh, RemoteDeleted,
    RemoteRevision, Results, Seed, SyncPhase, SyncedRevision,
};
use crate::mutations::{MutationCompleted, Target};
use crate::sync::{Checkpoint, Origin, Pending};
use crate::{Account, Location, Owner, Profile, Root};

pub(super) struct InventoryPlugin;

impl bevy_app::Plugin for InventoryPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(JobPlugin::<Load>::default())
            .add_observer(wake::<Load>)
            .add_systems(
                Update,
                (
                    refresh.run_if(on_message::<MutationCompleted>),
                    load.run_if(any_with_component::<Root>),
                    receive_load.run_if(any_with_component::<JobResult<Load>>),
                    restore_outbound.run_if(any_with_component::<Loaded>),
                    restore_checkpoints.run_if(any_with_component::<Loaded>),
                    finish_load.run_if(any_with_component::<Loaded>),
                )
                    .chain()
                    .in_set(SyncPhase::Inventory),
            );
    }
}

#[derive(Component)]
pub(super) struct OutboxLoading;

#[derive(Component)]
pub(super) struct Loaded {
    pub(super) pending: Vec<(u32, Pending)>,
    pub(super) checkpoints: Vec<Checkpoint>,
    pub(super) next: Option<u32>,
    pub(super) through: u32,
}

#[derive(Component, Clone, Copy)]
pub(super) struct Inventory {
    pub(super) id: Uuid,
    pub(super) after: u32,
    pub(super) through: Option<u32>,
}

#[derive(Component)]
struct Seen(Uuid);

#[derive(Component, Clone)]
pub(super) struct Load {
    pub(super) data: PathBuf,
    pub(super) origin: Origin,
    pub(super) inventory: Inventory,
}

impl Job for Load {
    type Output = Result<Loaded, String>;

    fn run(self) -> Self::Output {
        let mut db = SyncDb(
            Connection::open(self.data.join("accounts.sqlite"))
                .map_err(|error| error.to_string())?,
        );
        db.ensure_schema()?;
        let transaction = db.0.transaction().map_err(|error| error.to_string())?;
        let through = match self.inventory.through {
            Some(value) => value,
            None => transaction
                .query_row(
                    "select coalesce(max(sequence), 0) from profile_outbox where server=?1 and account_id=?2",
                    params![self.origin.server, self.origin.account.to_string()],
                    |row| row.get(0),
                )
                .map_err(|error| error.to_string())?,
        };
        let mut outbox = transaction
            .prepare(
                "select sequence, value from profile_outbox where server=?1 and account_id=?2 and sequence>?3 and sequence<=?4 order by sequence limit 17",
            )
            .map_err(|error| error.to_string())?;
        let mut rows = outbox
            .query(params![
                self.origin.server,
                self.origin.account.to_string(),
                self.inventory.after,
                through
            ])
            .map_err(|error| error.to_string())?;
        let mut pending = Vec::new();
        while let Some(row) = rows.next().map_err(|error| error.to_string())? {
            let sequence = row.get(0).map_err(|error| error.to_string())?;
            let value: String = row.get(1).map_err(|error| error.to_string())?;
            pending.push((
                sequence,
                serde_json::from_str(&value).map_err(|error| error.to_string())?,
            ));
        }
        let next = if pending.len() > 16 {
            pending.pop();
            pending.last().map(|entry| entry.0)
        } else {
            None
        };
        let mut checkpoints = Vec::new();
        if next.is_none() {
            let mut state = transaction
                .prepare(
                    "select profile_id, remote_revision, local_revision, deleted from profile_checkpoint where server=?1 and account_id=?2 limit 4096",
                )
                .map_err(|error| error.to_string())?;
            let mut rows = state
                .query(params![self.origin.server, self.origin.account.to_string()])
                .map_err(|error| error.to_string())?;
            while let Some(row) = rows.next().map_err(|error| error.to_string())? {
                let id: String = row.get(0).map_err(|error| error.to_string())?;
                checkpoints.push(Checkpoint {
                    profile_id: id.parse().map_err(|error: uuid::Error| error.to_string())?,
                    remote_revision: row.get(1).map_err(|error| error.to_string())?,
                    local_revision: row.get(2).map_err(|error| error.to_string())?,
                    deleted: row.get(3).map_err(|error| error.to_string())?,
                });
            }
        }
        Ok(Loaded {
            pending,
            checkpoints,
            next,
            through,
        })
    }
}

fn wake<J: Job>(_input: On<Add<JobRequest<J>>>, wake: Option<Res<JobWake>>) {
    if let Some(wake) = wake {
        wake.0.wake_by_ref();
    }
}

type LoadRoots<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Location,
        Option<&'static Origin>,
        Has<Refresh>,
        Option<&'static Inventory>,
    ),
    (With<Root>, Without<OutboxLoading>, Without<Delayed>),
>;

type ReceiveLoadProfiles<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Id,
        &'static Owner,
        Option<&'static Origin>,
        Option<&'static RemoteRevision>,
        Option<&'static SyncedRevision>,
    ),
    With<Profile>,
>;

type FinishLoadOutbound<'w, 's> =
    Query<'w, 's, (Entity, &'static ChildOf, Has<Busy>, Option<&'static Seen>), With<Outbound>>;

fn refresh(
    mut completions: MessageReader<MutationCompleted>,
    roots: Query<(), With<Root>>,
    mut commands: Commands,
) {
    for completion in completions.read() {
        if completion.result.is_ok() && roots.contains(completion.root) {
            commands.entity(completion.root).try_insert(Refresh);
        }
    }
}

fn load(roots: LoadRoots<'_, '_>, context: Context, mut commands: Commands) {
    for (root, path, previous, refresh, inventory) in &roots {
        let Some((origin, _)) = context.origin(root) else {
            continue;
        };
        if previous == Some(&origin) && !refresh && inventory.is_none() {
            continue;
        }
        let (continuing, inventory) = match inventory {
            Some(existing) if previous == Some(&origin) => (true, *existing),
            _ => (
                false,
                Inventory {
                    id: Uuid::new_v4(),
                    after: 0,
                    through: None,
                },
            ),
        };
        let request = Load {
            data: path.0.clone(),
            origin: origin.clone(),
            inventory,
        };
        commands.spawn((
            Operation::bundle("account.profile-outbox-read").unwrap(),
            ChildOf(root),
            request.clone(),
            JobRequest(request),
        ));
        let mut root = commands.entity(root);
        root.insert((origin, OutboxLoading, inventory));
        if !continuing {
            root.remove::<Refresh>().remove::<Seed>();
        }
    }
}

fn receive_load(
    mut results: Results<Load>,
    requests: Query<&Load>,
    context: Context,
    inventories: Query<&Inventory, With<Root>>,
    mut commands: Commands,
) {
    for (operation, mut result, owner, parent) in &mut results {
        if !vmux_job::JobOwnership::accepts(owner, parent) {
            continue;
        }
        let Some(parent) = parent else {
            continue;
        };
        let root = parent.parent();
        let Ok(request) = requests.get(operation) else {
            continue;
        };
        let origin = &request.origin;
        let current = inventories.get(root).is_ok_and(|current| {
            current.id == request.inventory.id && current.after == request.inventory.after
        });
        if !current {
            commands.entity(operation).despawn();
            continue;
        }
        if context.origin(root).as_ref().map(|value| &value.0) != Some(origin) {
            commands
                .entity(root)
                .remove::<OutboxLoading>()
                .remove::<Inventory>();
            commands.entity(operation).despawn();
            continue;
        }
        let value = std::mem::replace(&mut result.0, Err("consumed".into()));
        if let Ok(Ok(loaded)) = value {
            let loaded: Loaded = loaded;
            commands
                .entity(operation)
                .insert(loaded)
                .remove::<JobResult<Load>>()
                .remove::<JobRequest<Load>>();
        } else {
            commands.entity(root).remove::<OutboxLoading>().insert((
                Refresh,
                Pause {
                    duration: Duration::from_secs(1),
                },
            ));
            commands.entity(operation).despawn();
        }
    }
}

fn restore_outbound(
    pages: Query<(&Load, &Loaded, &ChildOf)>,
    outbound: Query<(Entity, &Id, &ChildOf), With<Outbound>>,
    mut commands: Commands,
) {
    for (request, page, parent) in &pages {
        let root = parent.parent();
        for (order, entry) in &page.pending {
            if let Some((entity, _, _)) = outbound.iter().find(|(_, id, parent)| {
                parent.parent() == root && id.0 == entry.operation_id.to_string()
            }) {
                commands.entity(entity).insert(Seen(request.inventory.id));
                continue;
            }
            let mut entity = commands.spawn((
                Operation::bundle("account.profile-transfer").unwrap(),
                Outbound,
                Target(entry.profile_id),
                entry.origin.clone(),
                Revision(entry.local_revision),
                BaseRevision(entry.base_revision),
                ChildOf(root),
                vmux_ecs::Order(*order),
                Seen(request.inventory.id),
            ));
            entity.insert(Id(entry.operation_id.to_string()));
            if let Some(name) = &entry.name {
                entity.insert(Name::new(name.clone()));
            } else {
                entity.insert((Deleted, Name::new("Deleted profile")));
            }
            if entry.conflicted {
                entity.insert(Conflict(entry.conflict.clone()));
            }
        }
    }
}

fn restore_checkpoints(
    pages: Query<(&Load, &Loaded, &ChildOf)>,
    profiles: ReceiveLoadProfiles<'_, '_>,
    accounts: Query<&ChildOf, With<Account>>,
    mut commands: Commands,
) {
    for (request, page, parent) in &pages {
        let root = parent.parent();
        let origin = &request.origin;
        for checkpoint in &page.checkpoints {
            for (entity, id, owner, previous, remote, synced) in &profiles {
                if id.0 != checkpoint.profile_id.to_string()
                    || !accounts
                        .get(owner.0)
                        .is_ok_and(|account| account.parent() == root)
                {
                    continue;
                }
                if previous == Some(origin)
                    && (remote.is_some_and(|remote| remote.0 > checkpoint.remote_revision)
                        || synced.is_some_and(|synced| synced.0 > checkpoint.local_revision))
                {
                    continue;
                }
                let mut entity = commands.entity(entity);
                entity.insert((
                    origin.clone(),
                    RemoteRevision(checkpoint.remote_revision),
                    SyncedRevision(checkpoint.local_revision),
                ));
                if checkpoint.deleted {
                    entity.insert(RemoteDeleted);
                } else {
                    entity.remove::<RemoteDeleted>();
                }
            }
        }
    }
}

fn finish_load(
    pages: Query<(Entity, &Load, &Loaded, &ChildOf)>,
    outbound: FinishLoadOutbound<'_, '_>,
    mut commands: Commands,
) {
    for (operation, request, page, parent) in &pages {
        let root = parent.parent();
        commands.entity(root).remove::<OutboxLoading>();
        if let Some(after) = page.next {
            commands.entity(root).insert(Inventory {
                id: request.inventory.id,
                after,
                through: Some(page.through),
            });
        } else {
            for (entity, parent, busy, seen) in &outbound {
                if parent.parent() == root
                    && !busy
                    && seen.is_none_or(|seen| seen.0 != request.inventory.id)
                {
                    commands.entity(entity).despawn();
                }
            }
            commands.entity(root).remove::<Inventory>().insert(Seed);
        }
        commands.entity(operation).despawn();
    }
}
