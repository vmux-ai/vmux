use crate::host::snapshot::{
    CommandBarProjectRoots, CommandBarWorkSnapshot, CommandBarWorkspaceSnapshot,
    WriteCommandBarSnapshots,
};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use bevy_tasks::{IoTaskPool, Task};
use ignore::WalkBuilder;
use std::cmp::Ordering;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use vmux_api::command_bar::{CommandBarRecentFile, PathCompleteResponse, PathEntry};
use vmux_ecs::search::SearchSet;
use vmux_ecs::{DomainSet, JobWake, PipelinePlugin};

mod index;
mod queries;
#[cfg(test)]
mod tests;

pub(super) struct CompletionPlugin;

impl Plugin for CompletionPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(PipelinePlugin)
            .configure_sets(
                Update,
                (CompletionPhase::Walks, CompletionPhase::Queries)
                    .chain()
                    .after(WriteCommandBarSnapshots)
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

struct CompletionRanker<'a>(&'a [(&'a Path, &'a RootWalkResult)]);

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
        let mut terms = Vec::new();
        let mut needed = 0u64;
        for term in query.split_whitespace() {
            let term = term.to_lowercase();
            needed |= WalkedPathScorer::mask_for(&term);
            terms.push(term);
        }
        let mut partial = false;
        let mut seen = 0usize;
        let mut best: Vec<(i32, &Path, &WalkedPath)> = Vec::with_capacity(Self::MAX_RESULTS + 1);
        for favoured in [true, false] {
            for (root, walked) in self.0 {
                let is_favoured = active == Some(*root);
                if is_favoured != favoured {
                    continue;
                }
                partial |= walked.partial;
                let lift = if is_favoured {
                    Self::ACTIVE_PROJECT_LIFT
                } else {
                    0
                };
                for path in &walked.paths {
                    let Some(score) = WalkedPathScorer(path).score(&terms, needed) else {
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
        left: &(i32, &Path, &WalkedPath),
        right: &(i32, &Path, &WalkedPath),
    ) -> Ordering {
        right
            .0
            .cmp(&left.0)
            .then(left.2.relative.len().cmp(&right.2.relative.len()))
            .then(left.2.relative.cmp(&right.2.relative))
    }

    fn offer<'a>(
        best: &mut Vec<(i32, &'a Path, &'a WalkedPath)>,
        seen: &mut usize,
        candidate: (i32, &'a Path, &'a WalkedPath),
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

struct CompletionHits<'a, 'b>(&'a mut [(i32, &'b Path, &'b WalkedPath)]);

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

impl RootWalkBuiltAt {
    const TTL: Duration = Duration::from_secs(60);
}

#[derive(Component)]
struct RootWalkTask(Task<RootWalkResult>);

impl RootWalkTask {
    fn spawn(root: &Path, wake: Option<&JobWake>) -> Self {
        let walked = root.to_path_buf();
        let wake = vmux_ecs::JobWakeOps::optional_waker(wake);
        Self(IoTaskPool::get().spawn(async move {
            let result = RootWalkResult::scan(&walked);
            if let Some(wake) = wake {
                wake.wake();
            }
            result
        }))
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
struct WalkedPath {
    relative: String,
    folded: Option<String>,
    mask: u64,
    is_dir: bool,
}

impl WalkedPath {
    fn new(relative: String, is_dir: bool) -> Self {
        let lowered = relative.to_lowercase();
        let mask = WalkedPathScorer::mask_for(&lowered);
        let folded = if lowered == relative {
            None
        } else {
            Some(lowered)
        };
        Self {
            relative,
            folded,
            mask,
            is_dir,
        }
    }
}

#[derive(Component, Default)]
struct RootWalkResult {
    paths: Vec<WalkedPath>,
    partial: bool,
}

impl RootWalkResult {
    const MAX_INDEXED_PATHS: usize = 400_000;

    fn scan(root: &Path) -> Self {
        let mut walked = Self::default();
        let walk = WalkBuilder::new(root)
            .hidden(true)
            .parents(true)
            .git_ignore(true)
            .git_global(true)
            .git_exclude(true)
            .follow_links(false)
            .build();
        for entry in walk {
            if walked.paths.len() >= Self::MAX_INDEXED_PATHS {
                walked.partial = true;
                break;
            }
            let Ok(entry) = entry else {
                continue;
            };
            if entry.depth() == 0 {
                continue;
            }
            let Some(kind) = entry.file_type() else {
                continue;
            };
            let Ok(relative) = entry.path().strip_prefix(root) else {
                continue;
            };
            walked = walked.with_capped_entry(
                relative.to_string_lossy().into_owned(),
                kind.is_dir(),
                Self::MAX_INDEXED_PATHS,
            );
        }
        walked
    }

    fn with_capped_entry(mut self, relative: String, is_dir: bool, ceiling: usize) -> Self {
        if self.paths.len() >= ceiling {
            self.partial = true;
            return self;
        }
        self.paths.push(WalkedPath::new(relative, is_dir));
        self
    }
}

struct WalkedPathScorer<'a>(&'a WalkedPath);

impl WalkedPathScorer<'_> {
    fn mask_for(folded: &str) -> u64 {
        let mut held = 0u64;
        for ch in folded.chars() {
            if ch.is_ascii_lowercase() {
                held |= 1 << (ch as u8 - b'a');
            } else if ch.is_ascii_digit() {
                held |= 1 << (26 + ch as u8 - b'0');
            }
        }
        held
    }

    fn score(&self, terms: &[String], needed: u64) -> Option<i32> {
        if self.0.mask & needed != needed {
            return None;
        }
        let folded = match &self.0.folded {
            Some(folded) => folded.as_str(),
            None => self.0.relative.as_str(),
        };
        let mut total = 0;
        for term in terms {
            total += Self::score_term(folded, term)?;
        }
        Some(total)
    }

    fn score_term(lowered: &str, needle: &str) -> Option<i32> {
        if needle.is_empty() {
            return Some(0);
        }
        let base = Self::walk_subsequence(lowered, needle)?;
        let basename = lowered.rsplit('/').next().unwrap_or(lowered);
        let mut score = base;
        if basename.contains(needle) {
            score += 60;
        }
        if basename.starts_with(needle) {
            score += 40;
        }
        score -= (lowered.len() / 16) as i32;
        Some(score)
    }

    fn walk_subsequence(haystack: &str, needle: &str) -> Option<i32> {
        let mut remaining = needle.chars();
        let Some(mut wanted) = remaining.next() else {
            return Some(0);
        };
        let mut score = 0i32;
        let mut previous_end: Option<usize> = None;
        let mut previous_char: Option<char> = None;
        for (at, ch) in haystack.chars().enumerate() {
            if ch == wanted {
                score += match previous_end {
                    Some(previous) if previous + 1 == at => 12,
                    Some(previous) => -((at - previous - 1).min(8usize) as i32),
                    None => 0,
                };
                if at == 0 {
                    score += 10;
                } else if previous_char
                    .is_some_and(|prev| matches!(prev, '/' | '_' | '-' | '.' | ' '))
                {
                    score += 8;
                }
                previous_end = Some(at);
                let Some(next) = remaining.next() else {
                    return Some(score);
                };
                wanted = next;
            }
            previous_char = Some(ch);
        }
        None
    }
}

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

type RootSnapshotQuery<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static CompletionRoot,
        Option<&'static RootWalkResult>,
        Option<&'static RootWalkBuiltAt>,
        Has<RootWalkTask>,
    ),
>;
