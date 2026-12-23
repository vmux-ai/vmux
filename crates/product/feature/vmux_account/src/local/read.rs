use std::path::PathBuf;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use rusqlite::Connection;
use vmux_ecs::record::Record;
use vmux_ecs::{Operation, OperationState};
use vmux_job::{
    BlockingSubmit, BlockingTaskPlugin, BlockingTaskRunning, CancelToken, JobSet, Lane,
};

use super::db::AccountDb;
use crate::platform::{AccountPlatform, Host};
use crate::{DirectoryObservation, Loaded};

pub(super) struct LocalReadPlugin;

impl Plugin for LocalReadPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(BlockingTaskPlugin::<ReadOutcome>::default())
            .add_systems(
                Update,
                submit
                    .in_set(JobSet::Submit)
                    .run_if(any_with_component::<ReadJob>),
            );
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

type PendingReads<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static ReadJob,
        Option<&'static ChildOf>,
        &'static OperationState,
    ),
    (With<Operation>, Without<BlockingTaskRunning<ReadOutcome>>),
>;

fn submit(pending: PendingReads, mut submit: BlockingSubmit, mut commands: Commands) {
    const MAX_NAME: u64 = 8192;
    for (entity, job, parent, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            commands.entity(entity).try_remove::<ReadJob>();
            continue;
        }
        let data = job.data.clone();
        if !submit.spawn_with_cancel(entity, Lane::Short, move |cancel| {
            let result = (|| -> Result<Loaded, String> {
                if cancel.is_canceled() {
                    return Err("account IO canceled".into());
                }
                std::fs::create_dir_all(&data).map_err(|e| e.to_string())?;
                let conn =
                    Connection::open(data.join("accounts.sqlite")).map_err(|e| e.to_string())?;
                let (generation, records) = AccountReader(conn).load(&cancel)?;
                let mut directories = Vec::new();
                let entries = match std::fs::read_dir(data.join("profiles")) {
                    Ok(entries) => Some(entries),
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
                    Err(e) => return Err(e.to_string()),
                };
                for entry in entries.into_iter().flatten() {
                    if cancel.is_canceled() {
                        return Err("account IO canceled".into());
                    }
                    let entry = entry.map_err(|e| e.to_string())?;
                    if !entry.file_type().map_err(|e| e.to_string())?.is_dir() {
                        continue;
                    }
                    if directories.len() >= 4096 {
                        return Err("profile directory count exceeds limit".into());
                    }
                    let Ok(id) = entry.file_name().into_string() else {
                        continue;
                    };
                    if id.starts_with('.') || vmux_profile::Profile::named(&id).id() != id {
                        continue;
                    }
                    let path = entry.path().join("display_name");
                    let name = match std::fs::symlink_metadata(&path) {
                        Ok(meta) => {
                            if !meta.is_file()
                                || meta.file_type().is_symlink()
                                || meta.len() > MAX_NAME
                            {
                                return Err("invalid legacy profile name file".into());
                            }
                            let mut options = std::fs::OpenOptions::new();
                            options.read(true);
                            Host::apply_regular_read_flags(&mut options);
                            match options.open(&path) {
                                Ok(file) => {
                                    let opened = file.metadata().map_err(|e| e.to_string())?;
                                    if !opened.file_type().is_file() || opened.len() > MAX_NAME {
                                        return Err("invalid legacy profile name file".into());
                                    }
                                    let mut bytes = Vec::with_capacity(opened.len() as usize);
                                    std::io::Read::read_to_end(
                                        &mut std::io::Read::take(file, MAX_NAME + 1),
                                        &mut bytes,
                                    )
                                    .map_err(|e| e.to_string())?;
                                    if bytes.len() as u64 > MAX_NAME {
                                        return Err("invalid legacy profile name file".into());
                                    }
                                    Some(String::from_utf8(bytes).map_err(|e| e.to_string())?)
                                }
                                Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
                                Err(e) => return Err(e.to_string()),
                            }
                        }
                        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
                        Err(e) => return Err(e.to_string()),
                    };
                    directories.push(DirectoryObservation { id, name });
                }
                Ok(Loaded {
                    generation,
                    records,
                    directories,
                })
            })();
            ReadOutcome(Some(result))
        }) {
            continue;
        }
        commands.entity(entity).try_remove::<ReadJob>().try_insert((
            OperationState::Running,
            ReadOwner(parent.map(ChildOf::parent)),
        ));
    }
}
