use crate::host::snapshot::{
    CommandBarProjectRoots, CommandBarWorkSnapshot, CommandBarWorkspaceSnapshot,
};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use bevy_tasks::{IoTaskPool, Task};
use std::cmp::Ordering;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use vmux_api::command_bar::{CommandBarRecentFile, PathCompleteResponse, PathEntry};
use vmux_ecs::search::SearchSet;
use vmux_ecs::{CommandSet, DomainSet, JobWake, PipelinePlugin};
use vmux_project::search::{FileWalkConfig, FuzzyMatcher, IndexedPath, WorkspaceFileIndex};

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

struct CompletionRanker<'a>(&'a [(&'a Path, &'a RootWalkOutcome)]);

impl CompletionRanker<'_> {
    const MAX_RESULTS: usize = 200;
    const ACTIVE_PROJECT_LIFT: i32 = 40;
    const RECENT_FILE_LIFT: i32 = 16;

    fn rank(
        &self,
        active: Option<&Path>,
        recent: &[String],
        query: &str,
        request_id: u64,
    ) -> Option<PathCompleteResponse> {
        if self.0.is_empty() {
            return None;
        }
        let matcher = FuzzyMatcher::new(query);
        let mut partial = false;
        let mut seen = 0usize;
        let mut best: Vec<(i32, &Path, &IndexedPath)> = Vec::with_capacity(Self::MAX_RESULTS + 1);
        for favoured in [true, false] {
            for (root, walked) in self.0 {
                let is_favoured = active == Some(*root);
                if is_favoured != favoured {
                    continue;
                }
                partial |= walked.0.partial;
                let lift = if is_favoured {
                    Self::ACTIVE_PROJECT_LIFT
                } else {
                    0
                };
                for path in &walked.0.paths {
                    let Some(score) = matcher.score_folded(path.folded(), path.mask()) else {
                        continue;
                    };
                    Self::offer(&mut best, &mut seen, (score + lift, *root, path));
                }
            }
        }
        CompletionHits(&mut best).apply_recency(recent);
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
            request_id,
            completions,
            truncated: partial,
            total: u32::try_from(seen).unwrap_or(u32::MAX),
        })
    }

    fn compare_hit(
        left: &(i32, &Path, &IndexedPath),
        right: &(i32, &Path, &IndexedPath),
    ) -> Ordering {
        FuzzyMatcher::compare((left.0, &left.2.relative), (right.0, &right.2.relative))
    }

    fn offer<'a>(
        best: &mut Vec<(i32, &'a Path, &'a IndexedPath)>,
        seen: &mut usize,
        candidate: (i32, &'a Path, &'a IndexedPath),
    ) {
        *seen += 1;
        if best.len() == Self::MAX_RESULTS
            && let Some(worst) = best.last()
            && Self::compare_hit(&candidate, worst).is_ge()
        {
            return;
        }
        let at = best.partition_point(|held| Self::compare_hit(&candidate, held).is_ge());
        best.insert(at, candidate);
        best.truncate(Self::MAX_RESULTS);
    }
}

struct CompletionHits<'a, 'b>(&'a mut [(i32, &'b Path, &'b IndexedPath)]);

impl CompletionHits<'_, '_> {
    fn apply_recency(&mut self, recent: &[String]) {
        if recent.is_empty() {
            return;
        }
        let mut lifted = false;
        for (score, root, path) in self.0.iter_mut() {
            let Some(root_str) = root.to_str() else {
                continue;
            };
            let matched = recent.iter().any(|candidate| {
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
            self.0.sort_by(CompletionRanker::compare_hit);
        }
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
            let result =
                RootWalkOutcome(WorkspaceFileIndex::scan(&walked, FileWalkConfig::default()));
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
struct PathCompletionRequest {
    request_id: u64,
    query: String,
}

#[derive(SystemParam)]
struct Sources<'w, 's> {
    workspace: Single<'w, 's, Ref<'static, CommandBarWorkspaceSnapshot>>,
    projects: Single<'w, 's, Ref<'static, CommandBarProjectRoots>>,
    work: Single<'w, 's, Ref<'static, CommandBarWorkSnapshot>>,
}

impl Sources<'_, '_> {
    fn roots(&self, query: &str) -> Vec<PathBuf> {
        let trimmed = query.trim();
        if trimmed.starts_with('/') || trimmed.starts_with('~') || trimmed.starts_with('.') {
            return Vec::new();
        }
        self.all()
    }

    fn all(&self) -> Vec<PathBuf> {
        let mut roots = Vec::new();
        for candidate in self
            .workspace
            .project_root
            .as_deref()
            .into_iter()
            .chain(self.projects.roots.iter().map(String::as_str))
        {
            let root = PathBuf::from(candidate.trim());
            if roots.contains(&root) || !root.is_dir() {
                continue;
            }
            roots.push(root);
        }
        roots
    }

    fn include(roots: &mut Vec<PathBuf>, additional: &[PathBuf]) {
        for root in additional {
            if !roots.contains(root) {
                roots.push(root.clone());
            }
        }
    }

    fn active_root(&self) -> Option<PathBuf> {
        for candidate in [
            self.projects.active.as_deref(),
            self.workspace.project_root.as_deref(),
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

    fn recent_paths(&self) -> Vec<String> {
        Self::extract_recent_paths(&self.work.recent_files)
    }

    fn extract_recent_paths(files: &[CommandBarRecentFile]) -> Vec<String> {
        let mut opened = Vec::with_capacity(files.len());
        for file in files {
            let Some(path) = vmux_path::FileUrl::parse(&file.url).and_then(|url| url.path()) else {
                continue;
            };
            opened.push(path.to_string_lossy().into_owned());
        }
        opened
    }
}
