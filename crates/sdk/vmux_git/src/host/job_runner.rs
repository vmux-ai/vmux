use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_job::{JobSet, JobsPlugin};

use crate::event::{
    DiffKind, DiffLine, GitDiffViewport, GitFileStatus, GitLineMarker, GitLineStatus,
    GitOperationError, GitOperationResult,
};

use super::GitUpdateSet;
use super::job::DiffJob;
use super::read::{ReadPlugin, ReadSet};
use super::repository::{
    BranchFilesCatalog, DiffSource, GitError, GitRepository, RepositorySummary,
};
use super::runtime::GitRuntime;
use catalog::CatalogRunnerPlugin;
use deliver::DeliverPlugin;
use lifecycle::LifecyclePlugin;
use start::StartPlugin;

mod catalog;
mod deliver;
mod lifecycle;
mod start;
mod work;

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
            .add_plugins((
                ReadPlugin,
                LifecyclePlugin,
                CatalogRunnerPlugin,
                DeliverPlugin,
                StartPlugin,
            ));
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

#[derive(SystemParam)]
pub(super) struct QueuedGitJobs<'w, 's, J: Component> {
    queues: Query<'w, 's, &'static GitJobs>,
    matching: Query<'w, 's, (Has<GitJobRunning>, Has<GitMutation>), With<J>>,
}

impl<J: Component> QueuedGitJobs<'_, '_, J> {
    pub(super) fn cancel_for(&self, webview: Entity, commands: &mut Commands) {
        let Ok(queue) = self.queues.get(webview) else {
            return;
        };
        for entity in queue.iter() {
            let Ok((running, mutation)) = self.matching.get(entity) else {
                continue;
            };
            if running || mutation {
                commands.entity(entity).remove::<GitJob>();
            } else {
                commands.entity(entity).despawn();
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

struct DiffOutputMut<'a>(&'a mut DiffOutput);

impl DiffOutputMut<'_> {
    fn take_viewport(&mut self) -> GitDiffViewport {
        std::mem::replace(
            &mut self.0.viewport,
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

struct DiffOutputReader<'a>(&'a GitRepository);

impl DiffOutputReader<'_> {
    fn failure(job: &DiffJob, error: GitError) -> DiffOutput {
        DiffOutput {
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

    fn read(&self, job: DiffJob) -> DiffOutput {
        let repository = self.0;
        if !crate::core::repository::GitRepositoryOps::has_repository(
            crate::core::repository::GitRepositoryOps(repository).path(),
        ) {
            return DiffOutput {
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
            None => DiffSourceLoader(repository).load_source(&job),
        };
        let source = match result {
            Ok(source) => source,
            Err(error) => return Self::failure(&job, error),
        };
        let window_top = if job.scope.is_branch() {
            job.branch_top_line
        } else {
            job.top_line
        };
        let (source_total, lines) = match source.window(repository, window_top, job.rows) {
            Ok(window) => window,
            Err(error) => return Self::failure(&job, error),
        };
        let (first_line, total_lines, has_more, branch_page_complete) =
            DiffSourceLoader::window_bounds(&job, source_total, &lines);
        let markers = if job.scope.is_file() {
            DiffLineMarkers(&lines).collect()
        } else {
            Vec::new()
        };
        DiffOutput {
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

struct DiffSourceLoader<'a>(&'a GitRepository);

impl DiffSourceLoader<'_> {
    fn load_source(&self, job: &DiffJob) -> Result<DiffSource, GitError> {
        let repository = self.0;
        match job.scope.kind {
            super::job::DiffScopeKind::File => match job.content.as_deref() {
                Some(content) => crate::core::repository::GitRepositoryOps(repository)
                    .diff_source_with_content(&job.path, content),
                None => {
                    crate::core::repository::GitRepositoryOps(repository).diff_source(&job.path)
                }
            },
            super::job::DiffScopeKind::Branch => {
                if !job.branch_source.as_os_str().is_empty() && !job.branch_merge_base.is_empty() {
                    crate::core::repository::GitRepositoryOps(&GitRepository::at(
                        job.branch_source.clone(),
                    ))
                    .branch_diff_source_for_paths_against(
                        &job.scope.reference,
                        &job.branch_merge_base,
                        &job.branch_paths,
                    )
                } else {
                    crate::core::repository::GitRepositoryOps(repository)
                        .branch_diff_source_for_paths(&job.scope.reference, &job.branch_paths)
                }
            }
            super::job::DiffScopeKind::Commit => {
                crate::core::repository::GitRepositoryOps(repository)
                    .commit_diff_source(&job.scope.reference)
            }
            super::job::DiffScopeKind::Stash => {
                crate::core::repository::GitRepositoryOps(repository)
                    .stash_diff_source(&job.scope.reference)
            }
        }
    }

    fn window_bounds(
        job: &DiffJob,
        source_total: u32,
        lines: &[DiffLine],
    ) -> (u32, u32, bool, bool) {
        let count = u32::try_from(lines.len()).unwrap_or(u32::MAX);
        if job.scope.is_branch() {
            let branch_loaded = job.branch_top_line.saturating_add(count);
            let branch_page_complete = branch_loaded >= source_total;
            return (
                job.top_line,
                job.top_line.saturating_add(count),
                !branch_page_complete || job.branch_has_more,
                branch_page_complete,
            );
        }
        let loaded = job.top_line.saturating_add(count);
        (
            job.top_line.min(source_total),
            source_total,
            loaded < source_total,
            true,
        )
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
            repository: crate::core::repository::GitRepositoryOps(repository)
                .path()
                .to_path_buf(),
            result: GitOperationResult {
                operation: operation.to_string(),
                ok: true,
                message: message.to_string(),
            },
            status: Some(
                crate::core::repository::GitRepositoryOps(repository)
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
                repository: crate::core::repository::GitRepositoryOps(repository)
                    .path()
                    .to_path_buf(),
                result: GitOperationResult {
                    operation: operation.to_string(),
                    ok: true,
                    message,
                },
                status: None,
            },
            Err(error) => Self::failure(
                crate::core::repository::GitRepositoryOps(repository).path(),
                operation,
                error,
            ),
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

#[cfg(test)]
mod tests;
