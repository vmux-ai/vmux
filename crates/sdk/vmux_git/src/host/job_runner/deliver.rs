use std::path::Path;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::OperationCompleted;
use vmux_path::PathIdentity;

use crate::event::{GitDiffNextRequest, GitDiffViewport, GitOperationError};
use crate::state::{
    GitBranchFilesPagePatch, GitBranchFilesPatch, GitPageControllerState, GitPanel, GitUiState,
};

use super::super::controller::PendingBranchCheckout;
use super::super::diff::{
    BranchDiffs, GitBranchFilesQuery, GitDiffQuery, PendingGitDiffSeek, PrefetchBudget,
};
use super::super::job::{BranchFilesJob, CommitJob, DiffJob, FetchJob, RepositoryJob};
use super::super::read::{PageRepositorySource, RepositoryRequestIdentity};
use super::super::repository::GitRepository;
#[cfg(test)]
use super::super::repository::RepositorySnapshot;
use super::super::state::{
    GitCatalogRevision, GitDiffProjectionState, GitDiffRevealRanges, GitState, GitStates,
};
use super::super::status::{
    FileGit, FileGitDiffApplied, FileGitDiffFailed, FileGitResultApplied, FileGitStatusApplied,
};
use super::super::watch::GitWatch;
use super::{
    BranchFilesOutput, DiffOutput, FailureOutput, GitJob, GitMutation, JobPhaseSet,
    OperationOutput, RepositoryOutput,
};

#[derive(Component)]
struct ClearFetching;

pub(super) struct DeliverPlugin;

impl Plugin for DeliverPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                (
                    repository_outputs,
                    branch_files_outputs,
                    diff_outputs,
                    operation_outputs,
                    failure_outputs,
                ),
                clear_fetching,
            )
                .chain()
                .in_set(JobPhaseSet::Deliver),
        );
    }
}

fn clear_fetching(
    mut states: Query<(Entity, &mut GitState, Has<ClearFetching>)>,
    mut commands: Commands,
) {
    for (entity, mut state, forced) in &mut states {
        if forced {
            state.snapshot.fetching = false;
            commands.entity(entity).remove::<ClearFetching>();
        } else if state.snapshot.fetching && state.snapshot.repository.is_none() {
            state.snapshot.fetching = false;
        }
    }
}

fn repository_outputs(
    outputs: Query<(
        Entity,
        &GitJob,
        &RepositoryJob,
        &RepositoryOutput,
        Option<&PageRepositorySource>,
    )>,
    sources: Query<&PageRepositorySource>,
    presented: Query<(), With<vmux_ecs::PagePresented>>,
    mut watch: Option<NonSendMut<GitWatch>>,
    mut pages: Query<&mut vmux_ecs::PageMetadata>,
    mut states: GitStates,
    routes: Query<&crate::RouteCodec>,
    mut commands: Commands,
) {
    let routes = routes.iter().next().copied().unwrap_or_default();
    for (entity, owner, request, output, source) in &outputs {
        let webview = owner.webview;
        if !states.repository_requested_at(webview, &request.path, request.revision) {
            commands.entity(entity).despawn();
            continue;
        }
        match &output.0 {
            Ok(event) => {
                if let Some(source) = source {
                    let mut source = source.clone();
                    if let Ok(previous) = sources.get(webview)
                        && source.root == previous.root
                    {
                        source.requested.clone_from(&previous.requested);
                        source.request.clone_from(&previous.request);
                    }
                    commands.entity(webview).insert(source);
                }
                let mut snapshot = event.snapshot.clone();
                snapshot.path = request.path.to_string_lossy().into_owned();
                if presented.contains(webview)
                    && let Some(watch) = watch.as_deref_mut()
                    && let Err(error) =
                        watch.subscribe_page(webview, &request.path, event.watch.clone())
                {
                    states.apply_error(webview, &GitOperationError { message: error.0 });
                }
                if let Ok(mut page) = pages.get_mut(webview)
                    && crate::RouteMatch::from((routes, page.url.as_str())).0
                {
                    if let Some(url) = crate::BuiltRoute::from((
                        routes,
                        Path::new(&snapshot.repo_root),
                        page.url.as_str(),
                    ))
                    .0
                    {
                        page.url = url;
                    }
                    page.title = if snapshot.branch.is_empty() {
                        format!("Git · {}", snapshot.repo_name)
                    } else {
                        format!("Git · {} · {}", snapshot.repo_name, snapshot.branch)
                    };
                }
                if let Some(patch) =
                    states.set_repository(webview, snapshot, request.refresh_catalogs)
                {
                    let write = vmux_ecs::UiStateWrite::<GitUiState>::from_event(webview, &patch);
                    commands.trigger(write);
                }
            }
            Err(error) => states.fail_repository(webview, error),
        }
        commands.entity(entity).despawn();
    }
}

fn diff_outputs(
    mut outputs: Query<(Entity, &GitJob, &mut DiffOutput)>,
    presented: Query<Has<PendingGitDiffSeek>, With<vmux_ecs::PagePresented>>,
    mut views: Query<(
        &mut GitState,
        &mut GitDiffRevealRanges,
        &mut GitDiffProjectionState,
    )>,
    mut files: Query<&mut FileGit>,
    mut diffs: Query<(&mut GitDiffQuery, Option<&mut PrefetchBudget>)>,
    mut branch_diffs: BranchDiffs,
    mut commands: Commands,
) {
    for (entity, job, mut output) in &mut outputs {
        let webview = job.webview;
        let Ok((mut query, budget)) = diffs.get_mut(webview) else {
            commands.entity(entity).despawn();
            continue;
        };
        let succeeded = output.viewport.error.is_empty();
        let mut event = GitDiffViewport::from(&mut *output);
        if query.generation != event.generation {
            commands.entity(entity).despawn();
            continue;
        }
        query.loading = false;
        query.revision = query.revision.wrapping_add(1).max(1);
        event.revision = query.revision;
        let loaded_lines = u32::try_from(event.lines.len()).unwrap_or(u32::MAX);
        let meta = (
            output.branch_top_line,
            loaded_lines,
            output.branch_page_complete,
            succeeded,
        );
        let branch_has_more = branch_diffs.complete(
            webview,
            &output.branch_paths,
            meta,
            output.source.clone(),
            &mut commands,
        );
        if !output.branch_paths.is_empty() {
            event.has_more = branch_has_more;
            if !succeeded {
                event.total_lines = event.first_line;
            }
        }
        if !query.target.scope.is_branch() {
            query.cached_source = event.has_more.then_some(output.source.clone()).flatten();
        }
        if let Ok((mut view, mut revealed, mut projection)) = views.get_mut(webview) {
            if view.snapshot.can_append_diff(&event) {
                let snapshot = &mut view.bypass_change_detection().snapshot;
                let append = snapshot
                    .append_diff_patch(event, &revealed.0)
                    .expect("appendability was checked");
                *projection = GitDiffProjectionState::from((&*snapshot, revealed.0.as_slice()));
                let write = vmux_ecs::UiStateWrite::<GitUiState>::from_event(webview, &append);
                commands.trigger(write);
            } else {
                view.snapshot.diff_loading = false;
                view.snapshot.diff_viewport = Some(event);
                revealed.0.clear();
            }
            if presented.get(webview).is_ok_and(|seeking| !seeking)
                && branch_has_more
                && succeeded
                && budget.is_some_and(|mut budget| {
                    budget.batches = budget.batches.saturating_sub(1);
                    budget.rows = budget.rows.saturating_sub(loaded_lines);
                    budget.batches > 0 && budget.rows > 0
                })
            {
                let payload = GitDiffNextRequest {
                    generation: query.generation,
                    revision: query.revision,
                };
                commands.trigger(vmux_ecs::UiEvent {
                    page: webview,
                    payload,
                });
            }
            commands.entity(entity).despawn();
            continue;
        }
        if let Ok(mut file) = files.get_mut(webview)
            && query
                .file
                .is_some_and(|id| file.document == id.document && file.generation == id.refresh)
        {
            drop(FileGitDiffApplied::from((&mut *file, event)));
        }
        commands.entity(entity).despawn();
    }
}

fn branch_files_outputs(
    mut outputs: Query<(Entity, &GitJob, &mut BranchFilesOutput)>,
    mut queries: Query<&mut GitBranchFilesQuery>,
    mut states: Query<(
        &mut GitState,
        &GitPageControllerState,
        &mut GitCatalogRevision,
    )>,
    mut commands: Commands,
) {
    for (entity, job, mut output) in &mut outputs {
        let Ok(mut query) = queries.get_mut(job.webview) else {
            commands.entity(entity).despawn();
            continue;
        };
        if query.generation != output.generation || query.reference != output.reference {
            commands.entity(entity).despawn();
            continue;
        }
        let Ok((mut state, controller, mut revision)) = states.get_mut(job.webview) else {
            commands.entity(entity).despawn();
            continue;
        };
        let reference = output.reference.clone();
        let patch = match &mut output.result {
            Ok(catalog) => {
                let base_ref = catalog.base_ref().to_string();
                let diff_paths = catalog.path_labels();
                query.catalog = std::mem::take(catalog);
                query.ready = true;
                let page = query.catalog.page(0, GitBranchFilesQuery::PAGE_SIZE);
                GitBranchFilesPatch {
                    reference: reference.clone(),
                    base_ref: Some(base_ref),
                    diff_paths: Some(diff_paths),
                    page: Some(GitBranchFilesPagePatch {
                        offset: 0,
                        files: page.files,
                        total: page.total,
                        has_more: page.has_more,
                    }),
                    diff_loading: None,
                    loading: false,
                    error: String::new(),
                }
            }
            Err(error) => GitBranchFilesPatch {
                reference: reference.clone(),
                base_ref: None,
                diff_paths: None,
                page: None,
                diff_loading: (controller.focused_panel == GitPanel::Branches
                    && controller.selected_branch == reference)
                    .then_some(false),
                loading: false,
                error: std::mem::take(&mut error.message),
            },
        };
        state
            .bypass_change_detection()
            .snapshot
            .apply_branch_files_patch(&patch);
        revision.sequence = revision.sequence.wrapping_add(1).max(1);
        let write = vmux_ecs::UiStateWrite::<GitUiState>::from_event(job.webview, &patch);
        commands.trigger(write);
        commands.entity(entity).despawn();
    }
}

fn operation_outputs(
    outputs: Query<(Entity, &GitJob, &OperationOutput)>,
    mut pending_branches: Query<&mut PendingBranchCheckout>,
    mut controllers: Query<&mut GitPageControllerState>,
    mut states: GitStates,
    mut files: Query<&mut FileGit>,
    wake: Option<Res<vmux_ecs::JobWake>>,
    mut commands: Commands,
) {
    let wake = wake.as_deref().map(|wake| wake.0.clone());
    for (entity, job, output) in &outputs {
        let result = if output.result.ok {
            Ok(())
        } else {
            Err(output.result.message.clone())
        };
        commands.trigger(OperationCompleted { entity, result });
        commands
            .entity(entity)
            .remove::<(GitJob, OperationOutput, GitRepository)>();
        let webview = job.webview;
        if states.contains(webview) {
            if !states.repository_matches(webview, &output.repository) {
                if output.result.operation == "commit"
                    && let Ok(mut controller) = controllers.get_mut(webview)
                {
                    controller.commit_pending.clear();
                } else if output.result.operation == "fetch" {
                    commands.entity(webview).try_insert(ClearFetching);
                }
                continue;
            }
            let branch = if output.result.operation == "new branch" && output.result.ok {
                pending_branches
                    .get_mut(webview)
                    .ok()
                    .map(|mut pending| std::mem::take(&mut pending.0))
                    .filter(|branch| !branch.is_empty())
            } else {
                None
            };
            let (workspace, revision) = states
                .apply_result(webview, &output.result)
                .unwrap_or_default();
            if let Some(branch) = branch {
                commands.trigger(vmux_ecs::UiEvent {
                    page: webview,
                    payload: vmux_ecs::event::space::ProjectActivateRequest {
                        path: workspace.clone(),
                        branch,
                        checkout: String::new(),
                        pane_id: None,
                    },
                });
            }
            if let Some(Err(error)) = &output.status {
                states.apply_error(webview, error);
            }
            if !workspace.is_empty() {
                commands.spawn((
                    GitJob::new(webview),
                    RepositoryRequestIdentity::capture(Path::new(&workspace)),
                    RepositoryJob {
                        path: workspace.into(),
                        refresh_catalogs: true,
                        revision,
                    },
                ));
            }
        } else if let Ok(mut file) = files.get_mut(webview) {
            let matches_repo = !file.state.repo_root.is_empty()
                && PathIdentity::lexical(Path::new(&file.state.repo_root))
                    == PathIdentity::lexical(&output.repository);
            if matches_repo {
                let refresh =
                    FileGitResultApplied::from((&mut *file, output.result.clone(), wake.clone())).0;
                match &output.status {
                    Some(Ok(status)) => {
                        drop(FileGitStatusApplied::from((&mut *file, status.clone())))
                    }
                    Some(Err(error)) => file.state.message.clone_from(&error.message),
                    None => {}
                }
                commands.entity(webview).insert(refresh);
            } else if output.result.operation == "commit" {
                file.state.commit_pending.clear();
            }
        }
    }
}

#[derive(bevy_ecs::query::QueryData)]
struct FailedJobOutput {
    entity: Entity,
    job: &'static GitJob,
    output: &'static FailureOutput,
    repository: Option<&'static RepositoryJob>,
    branch_files: Option<&'static BranchFilesJob>,
    diff: Option<&'static DiffJob>,
    commit: Option<&'static CommitJob>,
    fetch: Option<&'static FetchJob>,
    authority: Option<&'static GitRepository>,
}

fn failure_outputs(
    outputs: Query<FailedJobOutput>,
    branch_queries: Query<&GitBranchFilesQuery>,
    mut diff_queries: Query<&mut GitDiffQuery>,
    mut controllers: Query<&mut GitPageControllerState>,
    mut states: GitStates,
    mut files: Query<&mut FileGit>,
    operations: Query<(), With<GitMutation>>,
    mut commands: Commands,
) {
    for item in &outputs {
        let (entity, job, output) = (item.entity, item.job, item.output);
        let operation = operations.contains(entity);
        if operation {
            let result = Err(output.0.message.clone());
            commands.trigger(OperationCompleted { entity, result });
            commands
                .entity(entity)
                .remove::<(GitJob, FailureOutput, GitRepository)>();
        }
        if item.fetch.is_some() {
            commands.entity(job.webview).try_insert(ClearFetching);
        }
        if item.commit.is_some() {
            if let Ok(mut controller) = controllers.get_mut(job.webview) {
                controller.commit_pending.clear();
            }
            if let Ok(mut file) = files.get_mut(job.webview) {
                file.state.commit_pending.clear();
            }
        }
        if let Some(repository) = item.repository {
            if states.repository_requested_at(job.webview, &repository.path, repository.revision) {
                states.fail_repository(job.webview, &output.0);
            }
        } else if states.contains(job.webview) {
            let current = item
                .authority
                .is_some_and(|repo| states.repository_matches(job.webview, &repo.0));
            if current {
                if let Some(bf) = item.branch_files
                    && branch_queries
                        .get(job.webview)
                        .is_ok_and(|q| q.generation == bf.generation && q.reference == bf.reference)
                {
                    states.fail_branch_files(job.webview, &output.0);
                } else if let Some(diff) = item.diff
                    && let Ok(mut query) = diff_queries.get_mut(job.webview)
                    && query.generation == diff.generation
                {
                    query.loading = false;
                    query.revision = query.revision.wrapping_add(1).max(1);
                    states.fail_diff(job.webview, diff.generation, &output.0);
                } else if item.branch_files.is_none() && item.diff.is_none() {
                    states.apply_error(job.webview, &output.0);
                }
            }
        } else if let Ok(mut file) = files.get_mut(job.webview) {
            let current = item.authority.is_some_and(|repo| {
                !file.state.repo_root.is_empty()
                    && PathIdentity::lexical(Path::new(&file.state.repo_root))
                        == PathIdentity::lexical(&repo.0)
            });
            if current {
                if let Some(diff) = item.diff
                    && let Ok(mut query) = diff_queries.get_mut(job.webview)
                    && query.generation == diff.generation
                    && query.file.is_some_and(|id| {
                        file.document == id.document && file.generation == id.refresh
                    })
                {
                    query.loading = false;
                    query.revision = query.revision.wrapping_add(1).max(1);
                    drop(FileGitDiffFailed::from((
                        &mut *file,
                        diff.generation,
                        output.0.message.clone(),
                    )));
                } else if item.diff.is_none() {
                    file.state.message.clone_from(&output.0.message);
                }
            }
        }
        if !operation {
            commands.entity(entity).despawn();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::process::Command;

    use super::*;
    use crate::host::job::DiffScope;

    #[test]
    fn failure_outputs_clear_diff_query_loading_and_commit_pending() {
        let dir = tempfile::tempdir().unwrap();
        let status = Command::new("git")
            .args(["init", "-q"])
            .current_dir(dir.path())
            .status()
            .unwrap();
        assert!(status.success());
        let repo_root = dir.path().canonicalize().unwrap();
        let snapshot = RepositorySnapshot(&repo_root)
            .load_summary()
            .unwrap()
            .snapshot;

        let mut app = App::new();
        app.add_plugins(DeliverPlugin);
        let mut state = GitState::default();
        state.snapshot.repository = Some(snapshot);
        let page = app
            .world_mut()
            .spawn((
                state,
                GitPageControllerState {
                    commit_pending: "feat: wip".to_string(),
                    ..Default::default()
                },
                GitDiffQuery::for_test_loading(7),
            ))
            .id();
        app.world_mut().spawn((
            GitJob::new(page),
            GitRepository::at(repo_root.clone()),
            DiffJob {
                path: repo_root.join("file.rs"),
                scope: DiffScope::file(),
                branch_paths: Vec::new(),
                cached_source: None,
                branch_source: PathBuf::new(),
                branch_merge_base: String::new(),
                branch_top_line: 0,
                branch_has_more: false,
                generation: 7,
                top_line: 0,
                rows: 100,
                content: None,
            },
            FailureOutput(GitOperationError {
                message: "worker panic".to_string(),
            }),
        ));
        app.world_mut().spawn((
            GitJob::new(page),
            GitRepository::at(PathBuf::from("/tmp/other-repo")),
            CommitJob {
                path: PathBuf::from("/tmp/other-repo"),
                message: "feat: wip".to_string(),
            },
            FailureOutput(GitOperationError {
                message: "commit worker panic".to_string(),
            }),
        ));

        app.update();

        assert!(!app.world().get::<GitDiffQuery>(page).unwrap().loading);
        assert!(
            app.world()
                .get::<GitPageControllerState>(page)
                .unwrap()
                .commit_pending
                .is_empty()
        );
    }

    #[test]
    fn file_diff_query_rejects_previous_document_and_refresh() {
        bevy_tasks::IoTaskPool::get_or_init(bevy_tasks::TaskPool::new);
        let mut app = App::new();
        app.add_plugins(DeliverPlugin);
        let entity = app
            .world_mut()
            .spawn((
                FileGit::from(("/repo/a.rs", 7)),
                GitDiffQuery {
                    target: crate::host::diff::GitDiffTarget {
                        repo_root: "/repo".into(),
                        path: "/repo/a.rs".into(),
                        path_bytes: Vec::new(),
                        scope: DiffScope::file(),
                    },
                    generation: 3,
                    revision: 0,
                    file: Some(crate::host::diff::FileDiffIdentity {
                        document: 7,
                        refresh: 1,
                    }),
                    page_revision: None,
                    cached_source: None,
                    loading: true,
                },
            ))
            .id();
        app.world_mut().spawn((
            GitJob::new(entity),
            DiffOutput {
                viewport: GitDiffViewport {
                    generation: 3,
                    revision: 1,
                    first_line: 0,
                    total_lines: 0,
                    has_more: false,
                    lines: Vec::new(),
                    markers: Vec::new(),
                    error: String::new(),
                },
                branch_paths: Vec::new(),
                source: None,
                branch_top_line: 0,
                branch_page_complete: false,
            },
        ));
        app.update();
        assert!(
            app.world()
                .get::<FileGit>(entity)
                .unwrap()
                .state
                .diff_viewport
                .is_none()
        );

        app.world_mut()
            .get_mut::<GitDiffQuery>(entity)
            .unwrap()
            .file
            .as_mut()
            .unwrap()
            .refresh = 0;
        app.world_mut().spawn((
            GitJob::new(entity),
            DiffOutput {
                viewport: GitDiffViewport {
                    generation: 3,
                    revision: 1,
                    first_line: 0,
                    total_lines: 0,
                    has_more: false,
                    lines: Vec::new(),
                    markers: Vec::new(),
                    error: String::new(),
                },
                branch_paths: Vec::new(),
                source: None,
                branch_top_line: 0,
                branch_page_complete: false,
            },
        ));
        app.update();
        assert!(
            app.world()
                .get::<FileGit>(entity)
                .unwrap()
                .state
                .diff_viewport
                .is_some()
        );
    }
}
