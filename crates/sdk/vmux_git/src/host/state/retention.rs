use std::cmp::Reverse;
use std::mem;
use std::path::{Path, PathBuf};
use std::time::Instant;

use bevy_app::{App, Plugin, PostUpdate};
use bevy_ecs::prelude::*;
use vmux_path::{LexicalPath, PathIdentity};

use crate::state::{PageControllerState, PageSnapshot};

use super::super::controller::{
    GitCommitResultSequence, LocationCursor, PendingBranchCheckout, SelectionRevealRevision,
};
use super::super::diff::{
    BranchDiffCursor, BranchDiffPriority, GitBranchFilesQuery, GitDiffQuery, ParkBranchDiff,
    PendingGitDiff, PendingGitDiffSeek, PrefetchBudget,
};
use super::super::directory::GitDirectoryNavigation;
use super::super::job_runner::{GitJob, GitJobRunning};
use super::super::read::{PageRepositorySource, SourceIdentity, SourceMatch};
use super::super::watch::{GitWatch, GitWatchSubscription, TakenPageSubscription};
use super::GitState;
use super::projection::{GitDiffProjectionState, GitDiffRevealRanges};

pub(super) struct RetentionPlugin;

impl Plugin for RetentionPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(PostUpdate, evict_retained_pages)
            .add_observer(cache_removed_page);
    }
}

#[derive(Component)]
pub(in crate::host) struct CachedGitPage {
    aliases: Vec<(PathBuf, SourceIdentity)>,
    pub(in crate::host) snapshot: PageSnapshot,
    pub(in crate::host) controller: PageControllerState,
    pub(in crate::host) watch: Option<GitWatchSubscription>,
}

impl
    TryFrom<(
        &mut GitState,
        &PageControllerState,
        Option<GitWatchSubscription>,
        Option<&PageRepositorySource>,
    )> for CachedGitPage
{
    type Error = ();

    fn try_from(
        (state, controller, watch, source): (
            &mut GitState,
            &PageControllerState,
            Option<GitWatchSubscription>,
            Option<&PageRepositorySource>,
        ),
    ) -> Result<Self, Self::Error> {
        if state.snapshot.loading || state.snapshot.repository.is_none() {
            return Err(());
        }
        let repository = state.snapshot.repository.as_ref().ok_or(())?;
        let mut aliases = Vec::new();
        for path in [
            &state.snapshot.workspace,
            &repository.path,
            &repository.repo_root,
        ] {
            if !path.is_empty() {
                let lexical = PathBuf::from(PathIdentity::from(LexicalPath(path.as_ref())));
                let identity = match source {
                    Some(source) if lexical == source.requested => source.request.clone(),
                    Some(source) => source.root.clone(),
                    None => SourceIdentity::from(Path::new(path)),
                };
                aliases.push((lexical, identity));
            }
        }
        if let Some(source) = source {
            aliases.push((source.requested.clone(), source.request.clone()));
        }
        let mut snapshot = mem::take(&mut state.snapshot);
        snapshot.loading = false;
        snapshot.fetching = false;
        snapshot.diff_loading = false;
        snapshot.branch_files_loading = false;
        snapshot.branch_files_error.clear();
        snapshot.message.clear();
        snapshot.result = None;
        snapshot.result_sequence = 0;
        if let Some(viewport) = snapshot.diff_viewport.as_mut() {
            viewport.error.clear();
        }
        for progress in [
            &mut snapshot.local_branches,
            &mut snapshot.remote_branches,
            &mut snapshot.tags,
            &mut snapshot.commits,
            &mut snapshot.stashes,
        ] {
            progress.loading = false;
            progress.failed = false;
        }
        let mut controller = controller.clone();
        controller.confirm_discard.clear();
        controller.shortcut_help_visible = false;
        controller.branch_prompt = None;
        controller.branch_draft.clear();
        controller.commit_pending.clear();
        controller.operations = Default::default();
        Ok(Self {
            aliases,
            snapshot,
            controller,
            watch,
        })
    }
}

#[derive(Component)]
pub(in crate::host) struct RetainedPageTouch(Instant);

#[derive(bevy_ecs::query::QueryData)]
#[query_data(mutable)]
pub(in crate::host) struct RetainedPageData {
    entity: Entity,
    cached: &'static mut CachedGitPage,
    touched: &'static mut RetainedPageTouch,
    source: Option<&'static PageRepositorySource>,
    diff: Option<&'static GitDiffQuery>,
    branch_files: Option<&'static GitBranchFilesQuery>,
}

pub(in crate::host) struct RestoredPage {
    pub(in crate::host) entity: Entity,
    pub(in crate::host) cached: CachedGitPage,
    pub(in crate::host) source: Option<PageRepositorySource>,
    pub(in crate::host) diff: Option<GitDiffQuery>,
    pub(in crate::host) branch_files: Option<GitBranchFilesQuery>,
}

impl TryFrom<(&mut Query<'_, '_, RetainedPageData>, &str)> for RestoredPage {
    type Error = ();

    fn try_from(
        (entries, path): (&mut Query<'_, '_, RetainedPageData>, &str),
    ) -> Result<Self, Self::Error> {
        let requested = PathBuf::from(PathIdentity::from(LexicalPath(path.as_ref())));
        for mut entry in entries.iter_mut() {
            let matches = entry
                .source
                .is_none_or(|source| SourceMatch::from((source, path)).0)
                && entry
                    .cached
                    .aliases
                    .iter()
                    .any(|(alias, id)| *alias == requested && *id == *Path::new(path));
            if !matches {
                continue;
            }
            let mut restored = CachedGitPage {
                aliases: entry.cached.aliases.clone(),
                snapshot: entry.cached.snapshot.clone(),
                controller: entry.cached.controller.clone(),
                watch: entry.cached.watch.take(),
            };
            restored.snapshot.loading = true;
            restored.snapshot.fetching = false;
            restored.controller.operations = Default::default();
            entry.touched.0 = Instant::now();
            return Ok(Self {
                entity: entry.entity,
                cached: restored,
                source: entry.source.cloned(),
                diff: entry.diff.map(|diff| GitDiffQuery {
                    loading: false,
                    ..diff.clone()
                }),
                branch_files: entry.branch_files.cloned(),
            });
        }
        Err(())
    }
}

fn evict_retained_pages(
    pages: Query<(Entity, &CachedGitPage, &RetainedPageTouch)>,
    mut commands: Commands,
) {
    let mut retained = Vec::new();
    for (entity, cached, touched) in &pages {
        let Some(repository) = &cached.snapshot.repository else {
            commands.entity(entity).despawn();
            continue;
        };
        let root = PathIdentity::from(LexicalPath(repository.repo_root.as_ref()));
        retained.push((touched.0, entity, root));
    }
    retained.sort_by_key(|(touched, _, _)| Reverse(*touched));
    const CAPACITY: usize = 4;
    let mut roots = Vec::new();
    for (_, entity, root) in retained {
        if roots.contains(&root) || roots.len() >= CAPACITY {
            commands.entity(entity).despawn();
        } else {
            roots.push(root);
        }
    }
}

fn cache_removed_page(
    trigger: On<Remove<GitState>>,
    mut pages: Query<(
        &mut GitState,
        &PageControllerState,
        Option<&PageRepositorySource>,
    )>,
    queries: Query<(
        Option<&GitDiffQuery>,
        Option<&GitBranchFilesQuery>,
        Option<&PrefetchBudget>,
    )>,
    jobs: Query<(
        Entity,
        &GitJob,
        Has<GitJobRunning>,
        Has<vmux_ecs::Operation>,
    )>,
    mut watch: Option<NonSendMut<GitWatch>>,
    mut commands: Commands,
) {
    let owner = trigger.event_target();
    let subscription = watch
        .as_deref_mut()
        .and_then(|watch| TakenPageSubscription::from((watch, owner)).0);
    if let Ok((mut state, controller, source)) = pages.get_mut(owner) {
        let (diff, branch_files, budget) = queries.get(owner).unwrap_or_default();
        let retain_diff = !state.snapshot.diff_loading;
        let retain_branch_files = !state.snapshot.branch_files_loading;
        if let Ok(cached) = CachedGitPage::try_from((&mut *state, controller, subscription, source))
        {
            let mut retained = commands.spawn((
                Name::new("git.retained.page"),
                cached,
                RetainedPageTouch(Instant::now()),
            ));
            if let Some(source) = source {
                retained.insert(source.clone());
            }
            if retain_diff && let Some(diff) = diff {
                retained.insert(GitDiffQuery {
                    loading: false,
                    ..diff.clone()
                });
                if let Some(budget) = budget {
                    retained.insert(*budget);
                }
            }
            if retain_branch_files && let Some(branch_files) = branch_files {
                retained.insert(branch_files.clone());
            }
            let retained_id = retained.id();
            if retain_diff && diff.is_some() {
                commands.queue(ParkBranchDiff {
                    from: owner,
                    to: retained_id,
                });
            }
        }
    }
    commands
        .entity(owner)
        .try_remove::<(
            GitDiffQuery,
            GitBranchFilesQuery,
            PendingGitDiff,
            PendingGitDiffSeek,
            BranchDiffCursor,
            BranchDiffPriority,
            PrefetchBudget,
        )>()
        .try_remove::<(
            GitDiffProjectionState,
            PageControllerState,
            GitDirectoryNavigation,
            PendingBranchCheckout,
            SelectionRevealRevision,
            GitCommitResultSequence,
            LocationCursor,
            GitDiffRevealRanges,
            PageRepositorySource,
        )>()
        .try_remove::<super::super::catalog::CatalogPageCleanup>();
    for (entity, job, running, operation) in &jobs {
        if job.webview != owner {
            continue;
        }
        if running || operation {
            commands.entity(entity).try_remove::<GitJob>();
        } else {
            commands.entity(entity).try_despawn();
        }
    }
}
