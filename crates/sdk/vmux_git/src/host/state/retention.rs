use std::path::{Path, PathBuf};
use std::time::Instant;

use bevy_app::{App, Plugin, PostUpdate};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_path::PathIdentity;

use crate::state::{GitPageControllerState, GitPageSnapshot};

use super::super::controller::{
    GitCommitResultSequence, LocationCursor, PendingBranchCheckout, SelectionRevealRevision,
};
use super::super::diff::{
    BranchDiffCursor, BranchDiffPriority, BranchDiffs, GitBranchFilesQuery, GitDiffQuery,
    GitDiffQueryOps, PendingGitDiff, PendingGitDiffSeek, PrefetchBudget,
};
use super::super::directory::GitDirectoryNavigation;
use super::super::job_runner::{GitJob, GitJobRunning};
use super::super::read::{PageRepositorySource, PageRepositorySourceOps, SourceIdentity};
use super::super::watch::{GitWatch, GitWatchSubscription};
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
    pub(in crate::host) snapshot: GitPageSnapshot,
    pub(in crate::host) controller: GitPageControllerState,
    pub(in crate::host) watch: Option<GitWatchSubscription>,
}

impl CachedGitPage {
    const CAPACITY: usize = 4;

    fn capture(
        state: &mut GitState,
        controller: &GitPageControllerState,
        watch: Option<GitWatchSubscription>,
        source: Option<&PageRepositorySource>,
    ) -> Option<Self> {
        if state.snapshot.loading || state.snapshot.repository.is_none() {
            return None;
        }
        let repository = state.snapshot.repository.as_ref()?;
        let mut aliases = Vec::new();
        for path in [
            &state.snapshot.workspace,
            &repository.path,
            &repository.repo_root,
        ] {
            if !path.is_empty() {
                let identity = match source {
                    Some(source) => PageRepositorySourceOps(source).source_at(path),
                    None => SourceIdentity::capture(Path::new(path)),
                };
                aliases.push((PathIdentity::lexical(path).into_path_buf(), identity));
            }
        }
        if let Some(source) = source {
            aliases.push(PageRepositorySourceOps(source).request_alias());
        }
        let mut snapshot = std::mem::take(&mut state.snapshot);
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
        Some(Self {
            aliases,
            snapshot,
            controller,
            watch,
        })
    }

    fn restoring(mut self) -> Self {
        self.snapshot.loading = true;
        self.snapshot.fetching = false;
        self.controller.operations = Default::default();
        self
    }
}

struct CachedGitPageView<'a>(&'a CachedGitPage);

impl CachedGitPageView<'_> {
    fn matches(self, source: Option<&PageRepositorySource>, path: &str) -> bool {
        let requested = PathIdentity::lexical(path).into_path_buf();
        source.is_none_or(|source| PageRepositorySourceOps(source).matches(path))
            && self
                .0
                .aliases
                .iter()
                .any(|(alias, source)| *alias == requested && source.matches(Path::new(path)))
    }

    fn retained(self) -> CachedGitPage {
        CachedGitPage {
            aliases: self.0.aliases.clone(),
            snapshot: self.0.snapshot.clone(),
            controller: self.0.controller.clone(),
            watch: None,
        }
    }
}

#[derive(Component)]
struct RetainedPageTouch(Instant);

type RetainedPageEntry<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static mut CachedGitPage,
        &'static mut RetainedPageTouch,
        Option<&'static PageRepositorySource>,
        Option<&'static GitDiffQuery>,
        Option<&'static GitBranchFilesQuery>,
    ),
>;

#[derive(SystemParam)]
pub(in crate::host) struct RetainedPages<'w, 's> {
    entries: RetainedPageEntry<'w, 's>,
}

impl RetainedPages<'_, '_> {
    #[allow(clippy::type_complexity)]
    pub(in crate::host) fn restore(
        &mut self,
        path: &str,
    ) -> Option<(
        Entity,
        CachedGitPage,
        Option<PageRepositorySource>,
        Option<GitDiffQuery>,
        Option<GitBranchFilesQuery>,
    )> {
        for (entity, mut cached, mut touched, source, diff, branch_files) in &mut self.entries {
            if !CachedGitPageView(&cached).matches(source, path) {
                continue;
            }
            let mut restored = CachedGitPageView(&cached).retained();
            restored.watch = cached.watch.take();
            touched.0 = Instant::now();
            return Some((
                entity,
                restored.restoring(),
                source.cloned(),
                diff.map(|diff| GitDiffQueryOps(diff).parked()),
                branch_files.cloned(),
            ));
        }
        None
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
        let root = PathIdentity::lexical(&repository.repo_root);
        retained.push((touched.0, entity, root));
    }
    retained.sort_by_key(|(touched, _, _)| std::cmp::Reverse(*touched));
    let mut roots = Vec::new();
    for (_, entity, root) in retained {
        if roots.contains(&root) || roots.len() >= CachedGitPage::CAPACITY {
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
        &GitPageControllerState,
        Option<&PageRepositorySource>,
    )>,
    queries: Query<(
        Option<&GitDiffQuery>,
        Option<&GitBranchFilesQuery>,
        Option<&PrefetchBudget>,
    )>,
    branch_diffs: BranchDiffs,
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
        .and_then(|watch| watch.take_page_subscription(owner));
    if let Ok((mut state, controller, source)) = pages.get_mut(owner) {
        let (diff, branch_files, budget) = queries.get(owner).unwrap_or_default();
        let retain_diff = !state.snapshot.diff_loading;
        let retain_branch_files = !state.snapshot.branch_files_loading;
        if let Some(cached) = CachedGitPage::capture(&mut state, controller, subscription, source) {
            let mut retained = commands.spawn((
                Name::new("git.retained.page"),
                cached,
                RetainedPageTouch(Instant::now()),
            ));
            if let Some(source) = source {
                retained.insert(source.clone());
            }
            if retain_diff && let Some(diff) = diff {
                retained.insert(GitDiffQueryOps(diff).parked());
                if let Some(budget) = budget {
                    retained.insert(*budget);
                }
            }
            if retain_branch_files && let Some(branch_files) = branch_files {
                retained.insert(branch_files.clone());
            }
            let retained_id = retained.id();
            if retain_diff && diff.is_some() {
                branch_diffs.park_to(owner, retained_id, &mut commands);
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
            GitPageControllerState,
            GitDirectoryNavigation,
            PendingBranchCheckout,
            SelectionRevealRevision,
            GitCommitResultSequence,
            LocationCursor,
            GitDiffRevealRanges,
            PageRepositorySource,
        )>();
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
