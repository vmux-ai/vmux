use crate::host::snapshot::{CommandBarProjectRoots, CommandBarWorkspaceSnapshot};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_tasks::{IoTaskPool, Task};
use std::cmp::Ordering;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use vmux_api::command_bar::{CommandBarRecentFile, PathCompleteResponse, PathEntry};
use vmux_ecs::search::SearchSet;
use vmux_ecs::{CommandSet, DomainSet, JobWake, PipelinePlugin};
use vmux_path::FileUrl;
use vmux_project::search::{
    FileWalkConfig, FuzzyMatch, FuzzyMatcher, IndexedPath, WorkspaceFileIndex,
};

mod index;
mod queries;
#[cfg(test)]
mod tests;

const ROOT_WALK_TTL: Duration = Duration::from_secs(60);

pub(super) struct CompletionPlugin;

impl Plugin for CompletionPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(PipelinePlugin)
            .configure_sets(
                Update,
                (CompletionPhase::Walks, CompletionPhase::Queries)
                    .chain()
                    .after(CommandSet::WriteBarSnapshots)
                    .after(DomainSet::Command)
                    .after(SearchSet),
            )
            .add_plugins((index::IndexPlugin, queries::QueriesPlugin));
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum CompletionPhase {
    Walks,
    Queries,
}

#[derive(Component, Default)]
struct CompletionIndex {
    generation: u64,
}

struct CompletionRanker<'a> {
    roots: &'a [(&'a Path, &'a RootWalkOutcome)],
    active: Option<&'a Path>,
    recent: &'a [String],
    query: &'a str,
    request_id: u64,
}

impl CompletionRanker<'_> {
    const MAX_RESULTS: usize = 200;
    const ACTIVE_PROJECT_LIFT: i32 = 40;
    const RECENT_FILE_LIFT: i32 = 16;
}

impl From<CompletionRanker<'_>> for Option<PathCompleteResponse> {
    fn from(ranker: CompletionRanker<'_>) -> Self {
        if ranker.roots.is_empty() {
            return None;
        }
        let compare_hit =
            |left: &(i32, &Path, &IndexedPath), right: &(i32, &Path, &IndexedPath)| -> Ordering {
                right
                    .0
                    .cmp(&left.0)
                    .then(left.2.relative.len().cmp(&right.2.relative.len()))
                    .then(left.2.relative.cmp(&right.2.relative))
            };
        let matcher = FuzzyMatcher::from(ranker.query);
        let mut partial = false;
        let mut seen = 0usize;
        let mut best: Vec<(i32, &Path, &IndexedPath)> =
            Vec::with_capacity(CompletionRanker::MAX_RESULTS + 1);
        for favoured in [true, false] {
            for (root, walked) in ranker.roots {
                let is_favoured = ranker.active == Some(*root);
                if is_favoured != favoured {
                    continue;
                }
                partial |= walked.0.partial;
                let lift = if is_favoured {
                    CompletionRanker::ACTIVE_PROJECT_LIFT
                } else {
                    0
                };
                for path in &walked.0.paths {
                    let folded = path.folded.as_deref().unwrap_or(path.relative.as_str());
                    let Ok(hit) = FuzzyMatch::try_from((&matcher, folded, path.mask)) else {
                        continue;
                    };
                    let candidate = (hit.score + lift, *root, path);
                    seen += 1;
                    if best.len() == CompletionRanker::MAX_RESULTS
                        && let Some(worst) = best.last()
                        && compare_hit(&candidate, worst).is_ge()
                    {
                        continue;
                    }
                    let at = best.partition_point(|held| compare_hit(&candidate, held).is_ge());
                    best.insert(at, candidate);
                    best.truncate(CompletionRanker::MAX_RESULTS);
                }
            }
        }
        if !ranker.recent.is_empty() {
            let mut lifted = false;
            for (score, root, path) in &mut best {
                let Some(root_str) = root.to_str() else {
                    continue;
                };
                let matched = ranker.recent.iter().any(|candidate| {
                    candidate
                        .strip_prefix(root_str)
                        .is_some_and(|rest| rest.strip_prefix('/').unwrap_or(rest) == path.relative)
                });
                if matched {
                    *score += CompletionRanker::RECENT_FILE_LIFT;
                    lifted = true;
                }
            }
            if lifted {
                best.sort_by(compare_hit);
            }
        }
        let mut completions = Vec::with_capacity(best.len());
        for (_, root, path) in best {
            let project = root
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_else(|| root.to_string_lossy().into_owned());
            completions.push(PathEntry {
                name: path.relative.clone(),
                is_dir: path.is_dir,
                full_path: root.join(&path.relative).to_string_lossy().into_owned(),
                project,
            });
        }
        Some(PathCompleteResponse {
            request_id: ranker.request_id,
            completions,
            truncated: partial,
            total: u32::try_from(seen).unwrap_or(u32::MAX),
        })
    }
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
struct CompletionRoot(PathBuf);

#[derive(Component)]
struct RootWalkBuiltAt(Instant);

#[derive(Component)]
struct RootWalkTask(Task<RootWalkOutcome>);

impl From<(&Path, Option<&JobWake>)> for RootWalkTask {
    fn from((root, wake): (&Path, Option<&JobWake>)) -> Self {
        let walked = root.to_path_buf();
        let wake = wake.map(|wake: &JobWake| wake.0.clone());
        Self(IoTaskPool::get().spawn(async move {
            let result = RootWalkOutcome(WorkspaceFileIndex::from((
                walked.as_path(),
                FileWalkConfig::default(),
            )));
            if let Some(wake) = wake {
                wake.wake();
            }
            result
        }))
    }
}

#[derive(Component, Default)]
struct RootWalkOutcome(WorkspaceFileIndex);

#[derive(Component, Clone)]
struct PendingProjectCompletion {
    request_id: u64,
    query: String,
    roots: Vec<PathBuf>,
    answered_with: u64,
}

#[derive(Component)]
struct PendingPathCompletion {
    request_id: u64,
    query: String,
}

#[derive(Clone, Copy)]
struct CompletionRoots<'a>(&'a CommandBarWorkspaceSnapshot, &'a CommandBarProjectRoots);

impl From<CompletionRoots<'_>> for Vec<PathBuf> {
    fn from(CompletionRoots(workspace, projects): CompletionRoots<'_>) -> Self {
        let mut roots = Vec::new();
        for candidate in workspace
            .project_root
            .as_deref()
            .into_iter()
            .chain(projects.roots.iter().map(String::as_str))
        {
            let root = PathBuf::from(candidate.trim());
            if roots.contains(&root) || !root.is_dir() {
                continue;
            }
            roots.push(root);
        }
        roots
    }
}

#[derive(Clone, Copy)]
struct ActiveCompletionRoot<'a>(&'a CommandBarWorkspaceSnapshot, &'a CommandBarProjectRoots);

impl From<ActiveCompletionRoot<'_>> for Option<PathBuf> {
    fn from(ActiveCompletionRoot(workspace, projects): ActiveCompletionRoot<'_>) -> Self {
        for candidate in [
            projects.active.as_deref(),
            workspace.project_root.as_deref(),
        ] {
            let Some(candidate) = candidate else {
                continue;
            };
            let trimmed = candidate.trim();
            if !trimmed.is_empty() {
                return Some(PathBuf::from(trimmed));
            }
        }
        None
    }
}

#[derive(Clone, Copy)]
struct RecentFilePaths<'a>(&'a [CommandBarRecentFile]);

impl From<RecentFilePaths<'_>> for Vec<String> {
    fn from(RecentFilePaths(files): RecentFilePaths<'_>) -> Self {
        let mut opened = Vec::with_capacity(files.len());
        for file in files {
            let Some(path) = FileUrl::try_from(&file.url)
                .and_then(PathBuf::try_from)
                .ok()
            else {
                continue;
            };
            opened.push(path.to_string_lossy().into_owned());
        }
        opened
    }
}
