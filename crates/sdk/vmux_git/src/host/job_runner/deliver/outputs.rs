use std::mem::take;
use std::path::Path;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_api::git::GitDiffAppendCheck;

use crate::event::{DiffNextRequest, GitDiffViewport};
use crate::state::{
    BranchFilesPagePatch, BranchFilesPatch, DiffAppend, PageControllerState, Panel,
    RepositoryPatch, RepositoryUiState,
};

use super::super::super::diff::{
    BranchDiffCompletion, BranchDiffContinuationOf, BranchDiffCursor, BranchDiffPriority,
    GitBranchFilesQuery, GitDiffQuery, PendingGitDiffSeek, PrefetchBudget,
};
use super::super::super::job::{DiffScopeKind, RepositoryJob};
use super::super::super::read::PageRepositorySource;
use super::super::super::state::{
    GitCatalogRevision, GitDiffProjectionState, GitDiffRevealRanges, GitRepositoryLoadRevision,
    GitRepositoryRevision, GitState, RepositoryFailed, RepositoryRequestedAt,
};
use super::super::super::status::{FileGit, FileGitDiffApplied};
use super::super::super::watch::{GitSubscriptionKind, GitWatch, SubscribedRepoRoot};
use super::super::{BranchFilesOutput, DiffOutput, GitJob, RepositoryOutput};
use super::DeliverPhase;

pub(super) struct DeliverOutputsPlugin;

impl Plugin for DeliverOutputsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (repository, branch_files, diff).in_set(DeliverPhase::Outputs),
        );
    }
}

fn repository(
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
    mut states: Query<(
        &mut GitState,
        &GitRepositoryLoadRevision,
        &mut GitRepositoryRevision,
        &mut GitCatalogRevision,
    )>,
    routes: Query<&crate::RouteCodec>,
    mut commands: Commands,
) {
    let routes = routes.iter().next().copied().unwrap_or_default();
    for (entity, owner, request, output, source) in &outputs {
        let webview = owner.webview;
        let Ok((mut state, load_revision, mut repo_revision, mut catalog_revision)) =
            states.get_mut(webview)
        else {
            commands.entity(entity).despawn();
            continue;
        };
        if !RepositoryRequestedAt::from((
            &*state,
            load_revision,
            request.path.as_path(),
            request.revision,
        ))
        .0
        {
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
                {
                    let _ = SubscribedRepoRoot::from((
                        watch,
                        webview,
                        request.path.as_path(),
                        GitSubscriptionKind::Page,
                        event.watch.clone(),
                    ));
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
                let patch = RepositoryPatch::from((
                    &mut state.bypass_change_detection().snapshot,
                    snapshot,
                    request.refresh_catalogs,
                ));
                repo_revision.0 = repo_revision.0.wrapping_add(1).max(1);
                catalog_revision.sequence = catalog_revision.sequence.wrapping_add(1).max(1);
                let write =
                    vmux_ecs::UiStateWrite::<RepositoryUiState>::from_event(webview, &patch);
                commands.trigger(write);
            }
            Err(error) => {
                let _ = RepositoryFailed::from((&mut *state, error));
            }
        }
        commands.entity(entity).despawn();
    }
}

fn diff(
    mut outputs: Query<(Entity, &GitJob, &mut DiffOutput)>,
    presented: Query<Has<PendingGitDiffSeek>, With<vmux_ecs::PagePresented>>,
    mut views: Query<(
        &mut GitState,
        &mut GitDiffRevealRanges,
        &mut GitDiffProjectionState,
    )>,
    mut files: Query<&mut FileGit>,
    mut diffs: Query<(
        &mut GitDiffQuery,
        Option<&mut PrefetchBudget>,
        Option<&mut BranchDiffCursor>,
        Option<&mut BranchDiffPriority>,
    )>,
    continuations: Query<(Entity, &BranchDiffContinuationOf)>,
    mut commands: Commands,
) {
    for (entity, job, mut output) in &mut outputs {
        let webview = job.webview;
        let Ok((mut query, budget, mut cursor, mut priority)) = diffs.get_mut(webview) else {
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
        let branch_has_more = BranchDiffCompletion::from((
            webview,
            cursor.as_deref_mut(),
            priority.as_deref_mut(),
            &continuations,
            output.branch_paths.as_slice(),
            meta,
            output.source.clone(),
            &mut commands,
        ))
        .0;
        if !output.branch_paths.is_empty() {
            event.has_more = branch_has_more;
            if !succeeded {
                event.total_lines = event.first_line;
            }
        }
        if query.target.scope.kind != DiffScopeKind::Branch {
            query.cached_source = event.has_more.then_some(output.source.clone()).flatten();
        }
        if let Ok((mut view, mut revealed, mut projection)) = views.get_mut(webview) {
            if view
                .snapshot
                .diff_viewport
                .as_ref()
                .is_some_and(|current| bool::from(GitDiffAppendCheck(current, &event)))
            {
                let snapshot = &mut view.bypass_change_detection().snapshot;
                let append = DiffAppend::try_from((&mut *snapshot, event, revealed.0.as_slice()))
                    .expect("appendability was checked");
                *projection = GitDiffProjectionState::from((&*snapshot, revealed.0.as_slice()));
                let write =
                    vmux_ecs::UiStateWrite::<RepositoryUiState>::from_event(webview, &append);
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
                let payload = DiffNextRequest {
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

fn branch_files(
    mut outputs: Query<(Entity, &GitJob, &mut BranchFilesOutput)>,
    mut queries: Query<&mut GitBranchFilesQuery>,
    mut states: Query<(&mut GitState, &PageControllerState, &mut GitCatalogRevision)>,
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
                let base_ref = catalog.0.base_ref.clone();
                let diff_paths = catalog
                    .0
                    .files
                    .iter()
                    .map(|entry| entry.path.clone())
                    .collect();
                query.catalog = take(catalog);
                query.ready = true;
                let page =
                    BranchFilesPagePatch::from((&query.catalog, 0, GitBranchFilesQuery::PAGE_SIZE));
                BranchFilesPatch {
                    reference: reference.clone(),
                    base_ref: Some(base_ref),
                    diff_paths: Some(diff_paths),
                    page: Some(page),
                    diff_loading: None,
                    loading: false,
                    error: String::new(),
                }
            }
            Err(error) => BranchFilesPatch {
                reference: reference.clone(),
                base_ref: None,
                diff_paths: None,
                page: None,
                diff_loading: (controller.focused_panel == Panel::Branches
                    && controller.selected_branch == reference)
                    .then_some(false),
                loading: false,
                error: take(&mut error.message),
            },
        };
        state.bypass_change_detection().snapshot.extend([&patch]);
        revision.sequence = revision.sequence.wrapping_add(1).max(1);
        let write = vmux_ecs::UiStateWrite::<RepositoryUiState>::from_event(job.webview, &patch);
        commands.trigger(write);
        commands.entity(entity).despawn();
    }
}
