use std::path::PathBuf;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use rusqlite::Connection;
use vmux_ecs::record::Record;
use vmux_ecs::{Operation, OperationState};
use vmux_job::{
    BlockingRuntime, BlockingTaskPlugin, BlockingTaskRunning, BlockingTaskSpawned, CancelToken,
    JobSet, JobWake, Lane,
};

use super::db::AccountDb;
use crate::Loaded;
use crate::storage::LocalAccountStorage;

pub(super) struct LocalReadPlugin;

impl Plugin for LocalReadPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(BlockingTaskPlugin::<ReadOutcome>::default())
            .add_systems(Update, submit.in_set(JobSet::Submit));
    }
}

#[derive(Component, Clone)]
pub(super) struct ReadJob {
    pub(super) data: PathBuf,
}

#[derive(Component)]
pub(super) struct ReadOwner(pub(super) Option<Entity>);

#[derive(Component)]
pub(super) struct ReadOutcome(pub(super) Option<Result<Loaded, String>>);

struct AccountReader(Connection);

impl AccountReader {
    fn load(self, cancel: &CancelToken) -> Result<(u64, Vec<Record>), String> {
        let mut db = AccountDb(self.0);
        db.ensure_schema()?;
        let transaction = db.0.transaction().map_err(|error| error.to_string())?;
        let generation = transaction
            .query_row(
                "select generation from store_meta where id = 1",
                [],
                |row| row.get::<_, u64>(0),
            )
            .map_err(|error| error.to_string())?;
        let mut statement = transaction
            .prepare("select value from records order by id")
            .map_err(|error| error.to_string())?;
        let mut rows = statement.query([]).map_err(|error| error.to_string())?;
        let mut records = Vec::new();
        let mut bytes = 0usize;
        while let Some(row) = rows.next().map_err(|error| error.to_string())? {
            if cancel.is_canceled() {
                return Err("account IO canceled".into());
            }
            let value: String = row.get(0).map_err(|error| error.to_string())?;
            bytes = bytes
                .checked_add(value.len())
                .ok_or("account records exceed limit")?;
            if bytes > 16 * 1024 * 1024 || records.len() >= 4096 {
                return Err("account records exceed limit".into());
            }
            records
                .push(serde_json::from_str::<Record>(&value).map_err(|error| error.to_string())?);
        }
        drop(rows);
        drop(statement);
        transaction.commit().map_err(|error| error.to_string())?;
        Ok((generation, records))
    }
}

fn submit(
    pending: Populated<
        (Entity, &ReadJob, Option<&ChildOf>, &OperationState),
        (With<Operation>, Without<BlockingTaskRunning<ReadOutcome>>),
    >,
    runtime: Res<BlockingRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job, parent, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            commands.entity(entity).try_remove::<ReadJob>();
            continue;
        }
        let data = job.data.clone();
        if !BlockingTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            Lane::Short,
            move |cancel: CancelToken| {
                let result = (|| -> Result<Loaded, String> {
                    if cancel.is_canceled() {
                        return Err("account IO canceled".into());
                    }
                    let storage = LocalAccountStorage(&data);
                    storage.ensure_root()?;
                    let conn = Connection::open(data.join("accounts.sqlite"))
                        .map_err(|e| e.to_string())?;
                    let (generation, records) = AccountReader(conn).load(&cancel)?;
                    let directories = storage.observe_profile_directories(&cancel)?;
                    Ok(Loaded {
                        generation,
                        records,
                        directories,
                    })
                })();
                ReadOutcome(Some(result))
            },
        ))
        .0
        {
            continue;
        }
        commands.entity(entity).try_remove::<ReadJob>().try_insert((
            OperationState::Running,
            ReadOwner(parent.map(ChildOf::parent)),
        ));
    }
}
