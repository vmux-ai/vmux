use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use bevy_app::prelude::*;
use bevy_app::prelude::{App, Plugin};
use bevy_ecs::prelude::Commands;
use bevy_ecs::prelude::*;
use bevy_tasks::{IoTaskPool, Task};
use vmux_ecs::event::{ExplorerSearchFile, ExplorerSearchMatch, ExplorerSearchRequest};
use vmux_ecs::{
    JobWake, OperationBundle, OperationCompleted, OperationState, OperationTarget, TaskPoll,
    UiIpcEventPlugin,
};
use vmux_project::search::{ContentSearch, ContentSearchConfig};

use super::explorer::{
    ExplorerSearchCancelRequest, ExplorerSearchCompleted, ExplorerSearchQuery,
    ExplorerSearchRunRequest,
};
use crate::FileView;

pub(crate) struct SearchPlugin;

impl Plugin for SearchPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiIpcEventPlugin::<(ExplorerSearchRequest,)>::default())
            .add_observer(start_project)
            .add_observer(cancel_project)
            .add_systems(Update, finish_project);
    }
}

#[derive(Component)]
struct SearchRun {
    view: Entity,
    generation: u64,
    query: String,
    regex: bool,
    case_sensitive: bool,
    whole_word: bool,
    cancel: Arc<AtomicBool>,
}

#[derive(Component)]
struct SearchTask(Task<SearchOutput>);

struct SearchOutput {
    root: PathBuf,
    files: Vec<ExplorerSearchFile>,
    capped: bool,
}

fn cancel_project(
    trigger: On<ExplorerSearchCancelRequest>,
    runs: Query<(Entity, &SearchRun, &OperationState)>,
    mut commands: Commands,
) {
    for (operation, run, state) in &runs {
        if run.view != trigger.entity {
            continue;
        }
        run.cancel.store(true, Ordering::Relaxed);
        if matches!(state, OperationState::Pending | OperationState::Running) {
            commands.trigger(OperationCompleted {
                entity: operation,
                result: Err("Search canceled".to_string()),
            });
        }
        commands
            .entity(operation)
            .remove::<(SearchRun, SearchTask)>();
    }
}

fn start_project(
    trigger: On<ExplorerSearchRunRequest>,
    views: Query<&FileView>,
    runs: Query<(Entity, &SearchRun, &OperationState)>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let view = trigger.entity;
    for (operation, run, state) in &runs {
        if run.view != view {
            continue;
        }
        run.cancel.store(true, Ordering::Relaxed);
        if matches!(state, OperationState::Pending | OperationState::Running) {
            commands.trigger(OperationCompleted {
                entity: operation,
                result: Err("Search superseded".to_string()),
            });
        }
        commands
            .entity(operation)
            .remove::<(SearchRun, SearchTask)>();
    }
    let Ok(file) = views.get(view) else {
        return;
    };
    let pattern = if trigger.regex {
        crate::edit::search::Search::translate(&trigger.query)
    } else {
        trigger.query.clone()
    };
    let root = crate::host::directory::DirectoryPath(&file.path).project_root();
    let config = ContentSearchConfig {
        regex: trigger.regex,
        case_sensitive: trigger.case_sensitive,
        whole_word: trigger.whole_word,
        ..ContentSearchConfig::default()
    };
    let Ok(scanner) = ContentSearch::compile(root, &pattern, config) else {
        return;
    };
    let cancel = Arc::new(AtomicBool::new(false));
    let worker_cancel = cancel.clone();
    let wake = wake.as_deref().map(|wake: &JobWake| wake.0.clone());
    let task = IoTaskPool::get().spawn(async move {
        let result = scanner.run_with_reader(&worker_cancel, |path| {
            crate::encoding::DecodedText::read(path).map(|decoded| decoded.text)
        });
        let files = result
            .files
            .into_iter()
            .map(|file| ExplorerSearchFile {
                path: file.path.to_string_lossy().into_owned(),
                matches: file
                    .matches
                    .into_iter()
                    .map(|hit| ExplorerSearchMatch {
                        line: hit.line,
                        col: hit.col,
                        end_col: hit.end_col,
                        preview: hit.preview,
                    })
                    .collect(),
                capped: file.capped,
            })
            .collect();
        if let Some(wake) = wake {
            wake.wake();
        }
        SearchOutput {
            root: result.root,
            files,
            capped: result.capped,
        }
    });
    commands.spawn((
        OperationBundle::try_new("editor.search").unwrap().running(),
        OperationTarget::new(view),
        ChildOf(view),
        SearchRun {
            view,
            generation: trigger.generation,
            query: trigger.query.clone(),
            regex: trigger.regex,
            case_sensitive: trigger.case_sensitive,
            whole_word: trigger.whole_word,
            cancel,
        },
        SearchTask(task),
    ));
}

fn finish_project(
    mut tasks: Query<(Entity, &SearchRun, &mut SearchTask, &OperationState)>,
    queries: Query<&ExplorerSearchQuery>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let poll = TaskPoll(wake.as_deref());
    for (operation, run, mut task, state) in &mut tasks {
        let Some(output) = poll.poll(&mut task.0) else {
            continue;
        };
        commands
            .entity(operation)
            .remove::<(SearchRun, SearchTask)>();
        let canceled = run.cancel.load(Ordering::Relaxed)
            || !matches!(state, OperationState::Pending | OperationState::Running);
        if canceled {
            if matches!(state, OperationState::Pending | OperationState::Running) {
                commands.trigger(OperationCompleted {
                    entity: operation,
                    result: Err("Search canceled".to_string()),
                });
            }
            continue;
        }
        commands.trigger(OperationCompleted {
            entity: operation,
            result: Ok(()),
        });
        let current = queries
            .get(run.view)
            .is_ok_and(|query| query.generation == run.generation);
        if !current {
            continue;
        }
        commands.trigger(ExplorerSearchCompleted {
            entity: run.view,
            generation: run.generation,
            root: output.root.to_string_lossy().into_owned(),
            query: run.query.clone(),
            regex: run.regex,
            case_sensitive: run.case_sensitive,
            whole_word: run.whole_word,
            files: output.files,
            capped: output.capped,
        });
    }
}

#[cfg(test)]
mod tests;
