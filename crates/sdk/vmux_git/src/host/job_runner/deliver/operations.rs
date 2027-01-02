use std::mem::take;
use std::path::Path;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::query::QueryData;
use vmux_api::space::ProjectActivateRequest;
use vmux_ecs::OperationCompleted;
use vmux_path::{LexicalPath, PathIdentity};

use crate::state::PageControllerState;

use super::super::super::controller::PendingBranchCheckout;
use super::super::super::diff::{GitBranchFilesQuery, GitDiffQuery};
use super::super::super::job::{BranchFilesJob, CommitJob, DiffJob, FetchJob, RepositoryJob};
use super::super::super::read::{PageRepositorySource, RepositoryRequestIdentity};
use super::super::super::repository::Repository;
use super::super::super::state::{
    DiffFailed, GitRepositoryLoadRevision, GitState, OperationResultApplied, RepositoryFailed,
    RepositoryMatched, RepositoryRequestedAt, WorkspaceErrorApplied,
};
use super::super::super::status::{
    FileGit, FileGitDiffFailed, FileGitStatusApplied, GitStatusRefresh,
};
use super::super::{FailureOutput, GitJob, GitMutation, OperationOutput};
use super::{ClearFetching, DeliverPhase};

pub(super) struct DeliverOperationsPlugin;

impl Plugin for DeliverOperationsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (apply_results, apply_failures).in_set(DeliverPhase::Outputs),
        );
    }
}

fn apply_results(
    outputs: Query<(Entity, &GitJob, &OperationOutput)>,
    mut pending_branches: Query<&mut PendingBranchCheckout>,
    mut controllers: Query<&mut PageControllerState>,
    mut states: Query<(
        &mut GitState,
        &mut GitRepositoryLoadRevision,
        Option<&PageRepositorySource>,
    )>,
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
            .remove::<(GitJob, OperationOutput, Repository)>();
        let webview = job.webview;
        if let Ok((mut state, mut load_revision, source)) = states.get_mut(webview) {
            if !RepositoryMatched::from((&*state, source, output.repository.as_path())).0 {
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
                    .map(|mut pending| take(&mut pending.0))
                    .filter(|branch| !branch.is_empty())
            } else {
                None
            };
            let revision =
                OperationResultApplied::from((&mut *state, &mut *load_revision, &output.result)).0;
            let workspace = state.snapshot.workspace.clone();
            if let Some(branch) = branch {
                commands.trigger(vmux_ecs::UiEvent {
                    page: webview,
                    payload: ProjectActivateRequest {
                        path: workspace.clone(),
                        branch,
                        checkout: String::new(),
                        pane_id: None,
                    },
                });
            }
            if let Some(Err(error)) = &output.status {
                let _ = WorkspaceErrorApplied::from((&mut *state, error.message.clone()));
            }
            if !workspace.is_empty() {
                commands.spawn((
                    GitJob { webview },
                    RepositoryRequestIdentity::from(Path::new(&workspace)),
                    RepositoryJob {
                        path: workspace.into(),
                        refresh_catalogs: true,
                        revision,
                    },
                ));
            }
        } else if let Ok(mut file) = files.get_mut(webview) {
            let matches_repo = !file.state.repo_root.is_empty()
                && PathIdentity::from(LexicalPath(Path::new(&file.state.repo_root)))
                    == PathIdentity::from(LexicalPath(output.repository.as_ref()));
            if matches_repo {
                let refresh =
                    GitStatusRefresh::from((&mut *file, output.result.clone(), wake.clone()));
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

#[derive(QueryData)]
struct FailedJobOutput {
    entity: Entity,
    job: &'static GitJob,
    output: &'static FailureOutput,
    repository: Option<&'static RepositoryJob>,
    branch_files: Option<&'static BranchFilesJob>,
    diff: Option<&'static DiffJob>,
    commit: Option<&'static CommitJob>,
    fetch: Option<&'static FetchJob>,
    authority: Option<&'static Repository>,
}

fn apply_failures(
    outputs: Query<FailedJobOutput>,
    branch_queries: Query<&GitBranchFilesQuery>,
    mut diff_queries: Query<&mut GitDiffQuery>,
    mut controllers: Query<&mut PageControllerState>,
    mut states: Query<(
        &mut GitState,
        &GitRepositoryLoadRevision,
        Option<&PageRepositorySource>,
    )>,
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
                .remove::<(GitJob, FailureOutput, Repository)>();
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
            if let Ok((mut state, load_revision, _)) = states.get_mut(job.webview)
                && RepositoryRequestedAt::from((
                    &*state,
                    load_revision,
                    repository.path.as_path(),
                    repository.revision,
                ))
                .0
            {
                let _ = RepositoryFailed::from((&mut *state, &output.0));
            }
        } else if let Ok((mut state, _, source)) = states.get_mut(job.webview) {
            let current = item
                .authority
                .is_some_and(|repo| RepositoryMatched::from((&*state, source, repo.0.as_path())).0);
            if current {
                if let Some(bf) = item.branch_files
                    && branch_queries
                        .get(job.webview)
                        .is_ok_and(|q| q.generation == bf.generation && q.reference == bf.reference)
                {
                    state.snapshot.branch_files_loading = false;
                    state.snapshot.diff_loading = false;
                    state
                        .snapshot
                        .branch_files_error
                        .clone_from(&output.0.message);
                } else if let Some(diff) = item.diff
                    && let Ok(mut query) = diff_queries.get_mut(job.webview)
                    && query.generation == diff.generation
                {
                    query.loading = false;
                    query.revision = query.revision.wrapping_add(1).max(1);
                    let _ = DiffFailed::from((&mut *state, diff.generation, &output.0));
                } else if item.branch_files.is_none() && item.diff.is_none() {
                    let _ = WorkspaceErrorApplied::from((&mut *state, output.0.message.clone()));
                }
            }
        } else if let Ok(mut file) = files.get_mut(job.webview) {
            let current = item.authority.is_some_and(|repo| {
                !file.state.repo_root.is_empty()
                    && PathIdentity::from(LexicalPath(Path::new(&file.state.repo_root)))
                        == PathIdentity::from(LexicalPath(repo.0.as_ref()))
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
