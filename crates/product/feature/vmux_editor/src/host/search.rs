use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::task::{Context, Poll, Waker};

use bevy::prelude::*;
use bevy::prelude::{App, Commands, Plugin};
use bevy::tasks::{IoTaskPool, Task};
use bevy_cef::prelude::UiEventPlugin;
use ignore::WalkBuilder;
use regex::{Regex, RegexBuilder};
use vmux_ecs::event::{ExplorerSearchFile, ExplorerSearchMatch, ExplorerSearchRequest};
use vmux_ecs::{
    JobWake, Operation, OperationCompleted, OperationPlugin, OperationState, OperationTarget,
};

use super::explorer::{
    ExplorerSearchCancelRequest, ExplorerSearchCompleted, ExplorerSearchQuery,
    ExplorerSearchRunRequest,
};
use crate::FileView;

pub(crate) struct SearchPlugin;

impl Plugin for SearchPlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<OperationPlugin>() {
            app.add_plugins(OperationPlugin);
        }
        app.add_plugins(UiEventPlugin::<(ExplorerSearchRequest,)>::default())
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
    let Some(scanner) = SearchScanner::compile(
        &file.path,
        &trigger.query,
        trigger.regex,
        trigger.case_sensitive,
        trigger.whole_word,
    ) else {
        return;
    };
    let cancel = Arc::new(AtomicBool::new(false));
    let worker_cancel = cancel.clone();
    let wake = vmux_ecs::JobWakeOps::optional_waker(wake.as_deref());
    let task = IoTaskPool::get().spawn(async move {
        let output = scanner.run(&worker_cancel);
        if let Some(wake) = wake {
            vmux_ecs::JobWakeOps(&wake).wake();
        }
        output
    });
    commands.spawn((
        Operation::bundle("editor.search").unwrap().running(),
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
    let waker = wake.as_ref().map_or(Waker::noop(), |wake| &wake.0);
    let mut context = Context::from_waker(waker);
    for (operation, run, mut task, state) in &mut tasks {
        let Poll::Ready(output) = Future::poll(Pin::new(&mut task.0), &mut context) else {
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

struct SearchScanner {
    root: PathBuf,
    pattern: Regex,
}

impl SearchScanner {
    const MAX_MATCHES: usize = 500;
    const MAX_MATCHES_PER_FILE: usize = 40;
    const MAX_FILE_BYTES: u64 = 2 * 1024 * 1024;
    const MAX_FILES_SCANNED: usize = 40_000;
    const MAX_PREVIEW_CHARS: usize = 240;

    fn compile(
        start: &Path,
        query: &str,
        regex: bool,
        case_sensitive: bool,
        whole_word: bool,
    ) -> Option<Self> {
        if query.trim().is_empty() {
            return None;
        }
        let mut source = match regex {
            true => crate::edit::search::Search::translate(query),
            false => regex::escape(query),
        };
        if whole_word {
            source = Self::whole_word(&source, (!regex).then_some(query));
        }
        let pattern = RegexBuilder::new(&source)
            .case_insensitive(!case_sensitive)
            .size_limit(1 << 20)
            .build()
            .ok()?;
        Some(Self {
            root: crate::host::directory::DirectoryPath(start).project_root(),
            pattern,
        })
    }

    fn run(self, cancel: &AtomicBool) -> SearchOutput {
        let mut files = Vec::new();
        let mut found = 0usize;
        let mut scanned = 0usize;
        let mut capped = false;
        let walk = WalkBuilder::new(&self.root)
            .hidden(true)
            .parents(true)
            .git_ignore(true)
            .git_global(true)
            .git_exclude(true)
            .follow_links(false)
            .max_filesize(Some(Self::MAX_FILE_BYTES))
            .build();
        for entry in walk {
            if cancel.load(Ordering::Relaxed) {
                break;
            }
            if found >= Self::MAX_MATCHES || scanned >= Self::MAX_FILES_SCANNED {
                capped = true;
                break;
            }
            let Ok(entry) = entry else {
                continue;
            };
            let Some(kind) = entry.file_type() else {
                continue;
            };
            if !kind.is_file() {
                continue;
            }
            scanned += 1;
            let Some(file) = self.scan(entry.path(), Self::MAX_MATCHES - found, cancel) else {
                continue;
            };
            found += file.matches.len();
            files.push(file);
        }
        SearchOutput {
            root: self.root,
            files,
            capped,
        }
    }

    fn scan(&self, path: &Path, budget: usize, cancel: &AtomicBool) -> Option<ExplorerSearchFile> {
        let text = crate::encoding::DecodedText::read(path)?.text;
        let limit = budget.min(Self::MAX_MATCHES_PER_FILE);
        let mut matches = Vec::new();
        let mut capped = false;
        for (index, line) in text.lines().enumerate() {
            if cancel.load(Ordering::Relaxed) {
                return None;
            }
            let Some(found) = self.pattern.find(line) else {
                continue;
            };
            if matches.len() >= limit {
                capped = true;
                break;
            }
            matches.push(ExplorerSearchMatch {
                line: index as u32 + 1,
                col: Self::utf16_col(line, found.start()),
                end_col: Self::utf16_col(line, found.end()),
                preview: line
                    .trim_end()
                    .chars()
                    .take(Self::MAX_PREVIEW_CHARS)
                    .collect(),
            });
        }
        if matches.is_empty() {
            return None;
        }
        Some(ExplorerSearchFile {
            path: path.to_string_lossy().into_owned(),
            matches,
            capped,
        })
    }

    fn whole_word(source: &str, literal: Option<&str>) -> String {
        let (lead, trail) = match literal {
            None => (true, true),
            Some(query) => (
                Self::word_edge(query.chars().next()),
                Self::word_edge(query.chars().next_back()),
            ),
        };
        let mut pattern = String::with_capacity(source.len() + 8);
        if lead {
            pattern.push_str("\\b");
        }
        pattern.push_str("(?:");
        pattern.push_str(source);
        pattern.push(')');
        if trail {
            pattern.push_str("\\b");
        }
        pattern
    }

    fn word_edge(edge: Option<char>) -> bool {
        matches!(edge, Some(c) if c.is_alphanumeric() || c == '_')
    }

    fn utf16_col(line: &str, byte: usize) -> u32 {
        let mut index = byte.min(line.len());
        while index > 0 && !line.is_char_boundary(index) {
            index -= 1;
        }
        line[..index].encode_utf16().count() as u32
    }
}

#[cfg(test)]
mod tests;
