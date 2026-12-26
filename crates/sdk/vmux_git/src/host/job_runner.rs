use std::collections::{HashMap, HashSet};
use std::marker::PhantomData;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_job::{JobSet, JobsPlugin};

use crate::event::{
    DiffKind, DiffLine, GitDiffViewport, GitFileStatus, GitLineMarker, GitLineStatus,
    GitOperationError, GitOperationResult,
};

use super::GitUpdateSet;
use super::job::DiffJob;
use super::read::{ReadPlugin, ReadSet};
use super::repository::{
    BranchFilesCatalog, BranchPaths, ContentDiff, DiffSource, GitError, GitRepository,
    RepositoryQuery, RepositorySummary, ReviewWindow,
};
use super::runtime::GitRuntime;
use deliver::DeliverPlugin;
use lifecycle::LifecyclePlugin;
use start::StartPlugin;

mod deliver;
mod lifecycle;
mod start;

#[vmux_ecs::system_set]
enum JobPhaseSet {
    RetireFlush,
    Poll,
    Deliver,
    DeliverFlush,
    Start,
    StartFlush,
}

pub(super) struct JobPlugin;

impl Plugin for JobPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<GitRuntime>()
            .configure_sets(
                Update,
                (
                    RetirementSet,
                    JobPhaseSet::RetireFlush,
                    JobPhaseSet::Start,
                    JobPhaseSet::StartFlush,
                    JobSet::Submit,
                    JobSet::Collect,
                    JobSet::Apply,
                    JobPhaseSet::DeliverFlush,
                )
                    .chain()
                    .in_set(GitUpdateSet::Jobs),
            )
            .configure_sets(
                Update,
                (JobPhaseSet::Poll, JobPhaseSet::Deliver)
                    .chain()
                    .in_set(JobSet::Apply),
            )
            .configure_sets(
                Update,
                ReadSet
                    .after(JobPhaseSet::StartFlush)
                    .before(JobPhaseSet::Poll),
            )
            .add_systems(
                Update,
                (
                    bevy_ecs::schedule::ApplyDeferred.in_set(JobPhaseSet::RetireFlush),
                    bevy_ecs::schedule::ApplyDeferred.in_set(JobPhaseSet::StartFlush),
                    bevy_ecs::schedule::ApplyDeferred.in_set(JobPhaseSet::DeliverFlush),
                ),
            )
            .add_plugins((ReadPlugin, LifecyclePlugin, DeliverPlugin, StartPlugin));
    }

    fn finish(&self, app: &mut App) {
        assert!(
            app.is_plugin_added::<JobsPlugin>(),
            "JobPlugin requires JobsPlugin"
        );
    }
}

#[derive(Component)]
#[relationship(relationship_target = GitJobs)]
pub(super) struct GitJob {
    #[relationship]
    pub(super) webview: Entity,
}

impl GitJob {
    pub(super) fn new(webview: Entity) -> Self {
        Self { webview }
    }
}

#[derive(Component)]
#[relationship_target(relationship = GitJob)]
pub(super) struct GitJobs(Vec<Entity>);

#[derive(Component)]
pub(super) struct GitJobRunning;

#[derive(Component)]
struct GitJobRetired;

#[derive(Component)]
struct GitMutation;

#[vmux_ecs::system_set]
pub(super) struct RetirementSet;

pub(super) struct CancelQueuedGitJobs<J: Component> {
    webview: Entity,
    marker: PhantomData<J>,
}

impl<J: Component> From<Entity> for CancelQueuedGitJobs<J> {
    fn from(webview: Entity) -> Self {
        Self {
            webview,
            marker: PhantomData,
        }
    }
}

impl<J: Component> Command for CancelQueuedGitJobs<J> {
    type Out = ();

    fn apply(self, world: &mut World) {
        let Some(entities) = world
            .get::<GitJobs>(self.webview)
            .map(|queue| queue.iter().collect::<Vec<_>>())
        else {
            return;
        };
        for entity in entities {
            if world.get::<J>(entity).is_none() {
                continue;
            }
            let running = world.get::<GitJobRunning>(entity).is_some();
            let mutation = world.get::<GitMutation>(entity).is_some();
            let Ok(mut target) = world.get_entity_mut(entity) else {
                continue;
            };
            if running || mutation {
                target.remove::<GitJob>();
            } else {
                target.despawn();
            }
        }
    }
}

#[derive(Component, Clone)]
pub(super) struct RepositoryOutput(pub(super) Result<Arc<RepositorySummary>, GitOperationError>);

#[derive(Component)]
struct BranchFilesOutput {
    generation: u64,
    reference: String,
    result: Result<BranchFilesCatalog, GitOperationError>,
}

#[derive(Component)]
struct DiffOutput {
    viewport: GitDiffViewport,
    branch_paths: Vec<Vec<u8>>,
    source: Option<DiffSource>,
    branch_top_line: u32,
    branch_page_complete: bool,
}

impl From<&mut DiffOutput> for GitDiffViewport {
    fn from(output: &mut DiffOutput) -> Self {
        std::mem::replace(
            &mut output.viewport,
            GitDiffViewport {
                generation: 0,
                revision: 0,
                first_line: 0,
                total_lines: 0,
                has_more: false,
                lines: Vec::new(),
                markers: Vec::new(),
                error: String::new(),
            },
        )
    }
}

impl TryFrom<(&GitRepository, &DiffJob)> for DiffSource {
    type Error = GitError;

    fn try_from((repository, job): (&GitRepository, &DiffJob)) -> Result<Self, Self::Error> {
        match job.scope.kind {
            super::job::DiffScopeKind::File => match job.content.as_deref() {
                Some(content) => ContentDiff(&repository.0).source_with_content(&job.path, content),
                None => ReviewWindow(&repository.0).file_source(&job.path),
            },
            super::job::DiffScopeKind::Branch => {
                if !job.branch_source.as_os_str().is_empty() && !job.branch_merge_base.is_empty() {
                    BranchPaths(&job.branch_source).diff_source_against(
                        &job.scope.reference,
                        &job.branch_merge_base,
                        &job.branch_paths,
                    )
                } else {
                    BranchPaths(&repository.0).diff_source(&job.scope.reference, &job.branch_paths)
                }
            }
            super::job::DiffScopeKind::Commit => {
                ReviewWindow(&repository.0).commit_source(&job.scope.reference)
            }
            super::job::DiffScopeKind::Stash => {
                ReviewWindow(&repository.0).stash_source(&job.scope.reference)
            }
        }
    }
}

impl From<(&GitRepository, DiffJob)> for DiffOutput {
    fn from((repository, job): (&GitRepository, DiffJob)) -> Self {
        if !RepositoryQuery(&repository.0).has_repository() {
            return Self {
                viewport: GitDiffViewport {
                    generation: job.generation,
                    revision: 0,
                    first_line: job.top_line,
                    total_lines: 0,
                    has_more: false,
                    lines: Vec::new(),
                    markers: Vec::new(),
                    error: String::new(),
                },
                branch_paths: job.branch_paths,
                source: None,
                branch_top_line: job.branch_top_line,
                branch_page_complete: true,
            };
        }
        let result = match job.cached_source.clone() {
            Some(source) => Ok(source),
            None => DiffSource::try_from((repository, &job)),
        };
        let source = match result {
            Ok(source) => source,
            Err(error) => return Self::from((&job, error)),
        };
        let window_top = if job.scope.is_branch() {
            job.branch_top_line
        } else {
            job.top_line
        };
        let (source_total, lines) = match source.window(repository, window_top, job.rows) {
            Ok(window) => window,
            Err(error) => return Self::from((&job, error)),
        };
        let count = u32::try_from(lines.len()).unwrap_or(u32::MAX);
        let (first_line, total_lines, has_more, branch_page_complete) = if job.scope.is_branch() {
            let branch_loaded = job.branch_top_line.saturating_add(count);
            let branch_page_complete = branch_loaded >= source_total;
            (
                job.top_line,
                job.top_line.saturating_add(count),
                !branch_page_complete || job.branch_has_more,
                branch_page_complete,
            )
        } else {
            let loaded = job.top_line.saturating_add(count);
            (
                job.top_line.min(source_total),
                source_total,
                loaded < source_total,
                true,
            )
        };
        let markers = if job.scope.is_file() {
            DiffLineMarkers(&lines).collect()
        } else {
            Vec::new()
        };
        Self {
            viewport: GitDiffViewport {
                generation: job.generation,
                revision: 0,
                first_line,
                total_lines,
                has_more,
                lines,
                markers,
                error: String::new(),
            },
            branch_paths: job.branch_paths,
            source: Some(source),
            branch_top_line: job.branch_top_line,
            branch_page_complete,
        }
    }
}

impl From<(&DiffJob, GitError)> for DiffOutput {
    fn from((job, error): (&DiffJob, GitError)) -> Self {
        Self {
            viewport: GitDiffViewport {
                generation: job.generation,
                revision: 0,
                first_line: job.top_line,
                total_lines: 0,
                has_more: false,
                lines: Vec::new(),
                markers: Vec::new(),
                error: error.0,
            },
            branch_paths: job.branch_paths.clone(),
            source: None,
            branch_top_line: job.branch_top_line,
            branch_page_complete: false,
        }
    }
}

struct DiffLineMarkers<'a>(&'a [DiffLine]);

impl DiffLineMarkers<'_> {
    fn collect(&self) -> Vec<GitLineMarker> {
        let lines = self.0;
        let mut hunk_kinds = HashMap::<u32, (bool, bool)>::new();
        for line in lines {
            if let Some(hunk) = line.hunk {
                let kinds = hunk_kinds.entry(hunk).or_default();
                match line.kind {
                    DiffKind::Add => kinds.0 = true,
                    DiffKind::Remove => kinds.1 = true,
                    _ => {}
                }
            }
        }
        let replacements = Self::replacement_lines(lines);
        let mut markers = HashMap::new();
        for (index, line) in lines.iter().enumerate() {
            match line.kind {
                DiffKind::Add => {
                    let Some(line_number) = line.new_no else {
                        continue;
                    };
                    let modified = line
                        .hunk
                        .and_then(|hunk| hunk_kinds.get(&hunk))
                        .is_some_and(|(added, removed)| *added && *removed)
                        || replacements.contains(&index);
                    let status = if modified {
                        GitLineStatus::Modified
                    } else {
                        GitLineStatus::Added
                    };
                    Self::insert_marker(&mut markers, line_number, status);
                }
                DiffKind::Remove => {
                    let next = lines[index + 1..].iter().find_map(|next| next.new_no);
                    let prev = lines[..index].iter().rev().find_map(|prev| prev.new_no);
                    if let Some(line_number) = next.or(prev) {
                        Self::insert_marker(&mut markers, line_number, GitLineStatus::Deleted);
                    }
                }
                DiffKind::Staged => {
                    if let Some(line_number) = line.new_no {
                        Self::insert_marker(&mut markers, line_number, GitLineStatus::Staged);
                    }
                }
                DiffKind::Context | DiffKind::Hunk => {}
            }
        }
        let mut markers: Vec<_> = markers
            .into_iter()
            .map(|(line, status)| GitLineMarker { line, status })
            .collect();
        markers.sort_by_key(|marker| marker.line);
        markers
    }

    fn replacement_lines(lines: &[DiffLine]) -> HashSet<usize> {
        let mut replacements = HashSet::new();
        let mut index = 0;
        while index < lines.len() {
            if matches!(lines[index].kind, DiffKind::Context | DiffKind::Staged)
                || lines[index].hunk.is_some()
            {
                index += 1;
                continue;
            }
            let start = index;
            while index < lines.len()
                && !matches!(lines[index].kind, DiffKind::Context | DiffKind::Staged)
                && lines[index].hunk.is_none()
            {
                index += 1;
            }
            let slice = &lines[start..index];
            if slice.iter().any(|l| l.kind == DiffKind::Add)
                && slice.iter().any(|l| l.kind == DiffKind::Remove)
            {
                replacements.extend(start..index);
            }
        }
        replacements
    }

    fn insert_marker(markers: &mut HashMap<u32, GitLineStatus>, line: u32, status: GitLineStatus) {
        let rank = |s| match s {
            GitLineStatus::Staged => 0u8,
            GitLineStatus::Deleted => 1,
            GitLineStatus::Added => 2,
            GitLineStatus::Modified => 3,
        };
        if markers
            .get(&line)
            .is_none_or(|current| rank(*current) < rank(status))
        {
            markers.insert(line, status);
        }
    }
}

#[derive(Component, Clone, Debug)]
struct OperationOutput {
    repository: PathBuf,
    result: GitOperationResult,
    status: Option<Result<GitFileStatus, GitOperationError>>,
}

impl OperationOutput {
    fn success_with_status(
        repository: &GitRepository,
        path: &Path,
        operation: &str,
        message: &str,
    ) -> Self {
        Self {
            repository: repository.0.clone(),
            result: GitOperationResult {
                operation: operation.to_string(),
                ok: true,
                message: message.to_string(),
            },
            status: Some(
                RepositoryQuery(&repository.0)
                    .status(path)
                    .map_err(|error| GitOperationError { message: error.0 }),
            ),
        }
    }

    fn from_result(
        repository: &GitRepository,
        operation: &str,
        result: Result<String, GitError>,
    ) -> Self {
        match result {
            Ok(message) => Self {
                repository: repository.0.clone(),
                result: GitOperationResult {
                    operation: operation.to_string(),
                    ok: true,
                    message,
                },
                status: None,
            },
            Err(error) => Self::failure(&repository.0, operation, error),
        }
    }

    fn failure(repository: impl Into<PathBuf>, operation: &str, error: GitError) -> Self {
        Self {
            repository: repository.into(),
            result: GitOperationResult {
                operation: operation.to_string(),
                ok: false,
                message: error.0,
            },
            status: None,
        }
    }
}

#[derive(Component)]
struct FailureOutput(GitOperationError);

impl From<Box<dyn std::any::Any + Send>> for FailureOutput {
    fn from(panic: Box<dyn std::any::Any + Send>) -> Self {
        let message = if let Some(message) = panic.downcast_ref::<String>() {
            message.clone()
        } else if let Some(message) = panic.downcast_ref::<&str>() {
            (*message).to_string()
        } else {
            "blocking job panicked".to_string()
        };
        Self(GitOperationError { message })
    }
}

#[cfg(test)]
mod tests;
