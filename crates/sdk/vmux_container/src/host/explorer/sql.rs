use std::mem;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::{Operation, OperationBundle, OperationState};
use vmux_job::{
    JobSet, JobWake, Lane, WorkerRuntime, WorkerTaskFailed, WorkerTaskPlugin, WorkerTaskRunning,
    WorkerTaskSpawned,
};

use crate::explorer::{SqlHistoryRow, SqlSnapshot, SqlTableSchema};
use crate::{SqlDraftRequest, SqlRunRequest};

use super::ExplorerSet;
use super::job::{PendingSqlExplorer, SqlExplorerOutcome};

pub(super) struct SqlExplorerPlugin;

impl Plugin for SqlExplorerPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(WorkerTaskPlugin::<SqlExplorerOutcome>::default())
            .add_systems(Update, (apply_draft, apply_run))
            .add_systems(Update, submit_tasks.in_set(JobSet::Submit))
            .add_systems(Update, poll_tasks.in_set(ExplorerSet::Poll))
            .add_systems(Update, project_snapshot.in_set(ExplorerSet::Project));
    }
}

#[derive(Component, Clone, Default)]
pub(in crate::host) struct SqlExplorerState {
    pub(in crate::host) initialized: bool,
    pub(in crate::host) request_id: u64,
    pub(in crate::host) connection: String,
    pub(in crate::host) query: String,
    pub(in crate::host) loading: bool,
    pub(in crate::host) columns: Vec<String>,
    pub(in crate::host) rows: Vec<Vec<String>>,
    pub(in crate::host) row_count: u32,
    pub(in crate::host) elapsed_ms: u64,
    pub(in crate::host) error: String,
    pub(in crate::host) history: Vec<SqlHistoryRow>,
    pub(in crate::host) tables: Vec<SqlTableSchema>,
}

#[derive(Component)]
pub(in crate::host) struct SqlExplorerTask {
    pub(in crate::host) page: Entity,
    pub(in crate::host) request_id: u64,
}

fn apply_draft(
    mut requests: PopulatedMessageReader<SqlDraftRequest>,
    mut states: Query<&mut SqlExplorerState>,
    mut commands: Commands,
) {
    for request in requests.read() {
        let page = request.target;
        if let Ok(mut state) = states.get_mut(page) {
            state.initialized = true;
            state.connection = request.connection.clone();
            state.query = request.query.clone();
        } else {
            commands.entity(page).insert(SqlExplorerState {
                initialized: true,
                connection: request.connection.clone(),
                query: request.query.clone(),
                ..Default::default()
            });
        }
    }
}

fn apply_run(
    mut requests: PopulatedMessageReader<SqlRunRequest>,
    mut states: Query<&mut SqlExplorerState>,
    existing_tasks: Query<(Entity, &SqlExplorerTask)>,
    mut commands: Commands,
) {
    for request in requests.read() {
        let page = request.target;
        let (request_id, history, tables) = states
            .get(page)
            .map(|state| {
                (
                    state.request_id.wrapping_add(1),
                    state.history.clone(),
                    state.tables.clone(),
                )
            })
            .unwrap_or_else(|_| (1, Vec::new(), Vec::new()));
        for (task_entity, task) in &existing_tasks {
            if task.page == page {
                commands.entity(task_entity).despawn();
            }
        }
        let next = SqlExplorerState {
            initialized: true,
            request_id,
            connection: request.connection.clone(),
            query: request.query.clone(),
            loading: true,
            columns: Vec::new(),
            rows: Vec::new(),
            row_count: 0,
            elapsed_ms: 0,
            error: String::new(),
            history,
            tables,
        };
        if let Ok(mut state) = states.get_mut(page) {
            *state = next;
        } else {
            commands.entity(page).insert(next);
        }
        commands.spawn((
            OperationBundle::named("explorer.sql"),
            SqlExplorerTask { page, request_id },
            PendingSqlExplorer {
                connection: request.connection.clone(),
                query: request.query.clone(),
                readonly: false,
            },
        ));
    }
}

fn submit_tasks(
    pending: Populated<
        (Entity, &PendingSqlExplorer, &OperationState),
        (
            With<Operation>,
            Without<WorkerTaskRunning<SqlExplorerOutcome>>,
        ),
    >,
    runtime: Res<WorkerRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, request, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let request = request.clone();
        if WorkerTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            Lane::Process,
            move |_| SqlExplorerOutcome::from(request),
        ))
        .0
        {
            commands
                .entity(entity)
                .try_remove::<PendingSqlExplorer>()
                .try_insert(OperationState::Running);
        }
    }
}

fn poll_tasks(
    mut tasks: Populated<
        (
            Entity,
            &SqlExplorerTask,
            Option<&mut SqlExplorerOutcome>,
            Option<&WorkerTaskFailed<SqlExplorerOutcome>>,
        ),
        Or<(
            With<SqlExplorerOutcome>,
            With<WorkerTaskFailed<SqlExplorerOutcome>>,
        )>,
    >,
    mut states: Query<&mut SqlExplorerState>,
    mut commands: Commands,
) {
    for (entity, pending, outcome, failed) in &mut tasks {
        commands.entity(entity).despawn();
        let result = match (outcome, failed) {
            (Some(mut outcome), _) => mem::replace(&mut outcome.0, Err(String::new())),
            (None, Some(failed)) => Err(failed.error.to_string()),
            (None, None) => continue,
        };
        if let Ok(mut state) = states.get_mut(pending.page) {
            if state.request_id != pending.request_id {
                continue;
            }
            state.loading = false;
            match result {
                Ok(output) => {
                    state.row_count = output.rows.len() as u32;
                    state.columns = output.columns;
                    state.rows = output.rows;
                    state.elapsed_ms = output.elapsed_ms;
                    if !output.tables.is_empty() {
                        state.tables = output.tables;
                    }
                    state.error.clear();
                    let row = SqlHistoryRow {
                        connection: state.connection.clone(),
                        query: state.query.clone(),
                        row_count: state.row_count,
                        elapsed_ms: output.elapsed_ms,
                    };
                    state.history.retain(|item| {
                        !(item.connection == row.connection && item.query == row.query)
                    });
                    state.history.insert(0, row);
                    state.history.truncate(12);
                }
                Err(error) => {
                    state.error = error;
                }
            }
        }
    }
}

fn project_snapshot(
    pages: Populated<(Entity, &SqlExplorerState, Option<&SqlSnapshot>), Changed<SqlExplorerState>>,
    mut commands: Commands,
) {
    for (entity, state, current) in &pages {
        let snapshot = SqlSnapshot {
            initialized: state.initialized,
            connection: state.connection.clone(),
            query: state.query.clone(),
            loading: state.loading,
            columns: state.columns.clone(),
            rows: state.rows.clone(),
            row_count: state.row_count,
            elapsed_ms: state.elapsed_ms,
            error: state.error.clone(),
            history: state.history.clone(),
            tables: state.tables.clone(),
        };
        if current == Some(&snapshot) {
            continue;
        }
        commands.entity(entity).insert(snapshot);
    }
}
