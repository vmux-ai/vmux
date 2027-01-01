use std::path::PathBuf;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{JobWake, UiEvent, UiPlugin, UiState, UiStatePlugin, UiStateWrite};

use crate::host::runtime::{GitTask, Runtime};
use crate::host::state::GitState;
use crate::platform::{ConfiguredCommand, GhExecutable, PlatformQuery};
use crate::review::{
    ReviewDraftAddRequest, ReviewDraftClearRequest, ReviewDraftComment, ReviewDraftRemoveRequest,
    ReviewRemoteComment, ReviewSubmitRequest, ReviewSyncRequest, ReviewToggleRequest,
    ReviewUiState,
};

use cli::GitHubCli;
use parse::SyncedGitHubPr;
use payload::GitHubReviewPayload;

mod cli;
mod parse;
mod payload;

pub(super) struct ReviewPlugin;

impl Plugin for ReviewPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiStatePlugin::<ReviewUiState>::default())
            .add_plugins(UiPlugin::events::<(
                ReviewToggleRequest,
                ReviewSyncRequest,
                ReviewDraftAddRequest,
                ReviewDraftRemoveRequest,
                ReviewDraftClearRequest,
                ReviewSubmitRequest,
            )>())
            .add_observer(on_toggle)
            .add_observer(on_sync)
            .add_observer(on_add_draft)
            .add_observer(on_remove_draft)
            .add_observer(on_clear_drafts)
            .add_observer(on_submit)
            .add_systems(
                Update,
                (poll_submit_tasks, poll_sync_tasks, project_ui).chain(),
            );
    }
}

#[derive(Component, Clone)]
pub(super) struct GitReviewState {
    pub(super) open: bool,
    pub(super) next_id: u64,
    pub(super) pr_number: String,
    pub(super) pr_title: String,
    pub(super) pr_url: String,
    pub(super) pr_state: String,
    pub(super) event: String,
    pub(super) summary: String,
    pub(super) comments: Vec<ReviewDraftComment>,
    pub(super) remote_comments: Vec<ReviewRemoteComment>,
    pub(super) syncing: bool,
    pub(super) submitting: bool,
    pub(super) status: String,
    pub(super) error: String,
}

impl Default for GitReviewState {
    fn default() -> Self {
        Self {
            open: false,
            next_id: 1,
            pr_number: String::new(),
            pr_title: String::new(),
            pr_url: String::new(),
            pr_state: String::new(),
            event: "COMMENT".to_string(),
            summary: String::new(),
            comments: Vec::new(),
            remote_comments: Vec::new(),
            syncing: false,
            submitting: false,
            status: String::new(),
            error: String::new(),
        }
    }
}

#[derive(Component)]
struct GitReviewSubmitTask {
    page: Entity,
    repo_root: PathBuf,
    pr_number: u64,
    task: GitTask<Result<String, String>>,
}

#[derive(Component)]
struct GitReviewSyncTask {
    page: Entity,
    task: GitTask<Result<SyncedGitHubPr, String>>,
}

struct CanonicalRepoRoot(Option<PathBuf>);

impl From<Option<&GitState>> for CanonicalRepoRoot {
    fn from(git: Option<&GitState>) -> Self {
        Self(
            git.and_then(|git| {
                git.snapshot
                    .repository
                    .as_ref()
                    .map(|repo| repo.repo_root.trim())
                    .filter(|root| !root.is_empty())
                    .or_else(|| {
                        let ws = git.snapshot.workspace.trim();
                        (!ws.is_empty()).then_some(ws)
                    })
                    .map(PathBuf::from)
            })
            .filter(|root| !root.as_os_str().is_empty()),
        )
    }
}

fn on_toggle(
    trigger: On<UiEvent<ReviewToggleRequest>>,
    mut states: Query<&mut GitReviewState>,
    git_states: Query<&GitState>,
    runtime: Res<Runtime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let page = trigger.event().page;
    let mut should_sync = false;
    let mut pr_override = None;
    if let Ok(mut state) = states.get_mut(page) {
        state.open = !state.open;
        if state.open && !state.syncing {
            should_sync = true;
            pr_override = state
                .pr_number
                .trim()
                .trim_start_matches('#')
                .parse::<u64>()
                .ok()
                .filter(|&n| n > 0);
            state.syncing = true;
        }
    } else {
        let root_ok = CanonicalRepoRoot::from(git_states.get(page).ok())
            .0
            .is_some();
        commands.entity(page).try_insert(GitReviewState {
            open: true,
            syncing: root_ok,
            ..Default::default()
        });
        should_sync = root_ok;
    }
    if should_sync
        && let Some(repo_root) = CanonicalRepoRoot::from(git_states.get(page).ok()).0
        && let Some(task) = GitTask::try_from((
            &runtime.interactive,
            wake.as_deref().map(|w| w.0.clone()),
            move |cancel| SyncedGitHubPr::try_from((repo_root.as_path(), pr_override, cancel)),
            true,
        ))
        .ok()
    {
        commands.spawn(GitReviewSyncTask { page, task });
    } else if should_sync && let Ok(mut state) = states.get_mut(page) {
        state.syncing = false;
    }
}

fn on_sync(
    trigger: On<UiEvent<ReviewSyncRequest>>,
    mut states: Query<&mut GitReviewState>,
    git_states: Query<&GitState>,
    runtime: Res<Runtime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let page = trigger.event().page;
    let payload = &trigger.event().payload;
    let pr_override = payload
        .pr_number
        .trim()
        .trim_start_matches('#')
        .parse::<u64>()
        .ok()
        .filter(|&n| n > 0);
    let Some(repo_root) = CanonicalRepoRoot::from(git_states.get(page).ok()).0 else {
        if let Ok(mut state) = states.get_mut(page) {
            state.error = "No repository root available for GitHub PR sync".to_string();
        }
        return;
    };
    if let Ok(mut state) = states.get_mut(page) {
        if state.syncing {
            return;
        }
        if !payload.pr_number.trim().is_empty() {
            state.pr_number = payload.pr_number.trim().to_string();
        }
        state.syncing = true;
        state.error.clear();
    } else {
        commands.entity(page).try_insert(GitReviewState {
            pr_number: payload.pr_number.trim().to_string(),
            syncing: true,
            ..Default::default()
        });
    }
    let Some(task) = GitTask::try_from((
        &runtime.interactive,
        wake.as_deref().map(|w| w.0.clone()),
        move |cancel| SyncedGitHubPr::try_from((repo_root.as_path(), pr_override, cancel)),
        true,
    ))
    .ok() else {
        if let Ok(mut state) = states.get_mut(page) {
            state.syncing = false;
            state.error = "Git runtime worker pool is unavailable".to_string();
        }
        return;
    };
    commands.spawn(GitReviewSyncTask { page, task });
}

fn on_add_draft(
    trigger: On<UiEvent<ReviewDraftAddRequest>>,
    mut states: Query<&mut GitReviewState>,
    mut commands: Commands,
) {
    let page = trigger.event().page;
    let payload = &trigger.event().payload;
    let path = payload.path.trim();
    let body = payload.body.trim();
    if path.is_empty() || body.is_empty() || payload.line == 0 {
        return;
    }
    let side = if payload.side.eq_ignore_ascii_case("LEFT") {
        "LEFT".to_string()
    } else {
        "RIGHT".to_string()
    };
    if let Ok(mut state) = states.get_mut(page) {
        let id = state.next_id;
        state.next_id = state.next_id.saturating_add(1);
        state.open = true;
        state.error.clear();
        state.comments.push(ReviewDraftComment {
            id,
            path: path.to_string(),
            line: payload.line,
            side,
            body: body.to_string(),
        });
    } else {
        commands.entity(page).try_insert(GitReviewState {
            open: true,
            next_id: 2,
            comments: vec![ReviewDraftComment {
                id: 1,
                path: path.to_string(),
                line: payload.line,
                side,
                body: body.to_string(),
            }],
            ..Default::default()
        });
    }
}

fn on_remove_draft(
    trigger: On<UiEvent<ReviewDraftRemoveRequest>>,
    mut states: Query<&mut GitReviewState>,
) {
    if let Ok(mut state) = states.get_mut(trigger.event().page) {
        let target_id = trigger.event().payload.id;
        state.comments.retain(|comment| comment.id != target_id);
    }
}

fn on_clear_drafts(
    trigger: On<UiEvent<ReviewDraftClearRequest>>,
    mut states: Query<&mut GitReviewState>,
) {
    if let Ok(mut state) = states.get_mut(trigger.event().page) {
        state.comments.clear();
        state.status.clear();
        state.error.clear();
    }
}

fn on_submit(
    trigger: On<UiEvent<ReviewSubmitRequest>>,
    mut states: Query<&mut GitReviewState>,
    git_states: Query<&GitState>,
    runtime: Res<Runtime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let page = trigger.event().page;
    let payload = &trigger.event().payload;
    let Ok(mut state) = states.get_mut(page) else {
        return;
    };
    if state.submitting {
        return;
    }
    state.pr_number = payload.pr_number.clone();
    state.event = payload.event.clone();
    state.summary = payload.summary.clone();
    state.status.clear();
    state.error.clear();
    let mut merged = state.comments.clone();
    for extra in &payload.extra_comments {
        if extra.path.trim().is_empty() || extra.line == 0 || extra.body.trim().is_empty() {
            continue;
        }
        let dup = merged.iter().any(|c| {
            c.path == extra.path
                && c.line == extra.line
                && c.side.eq_ignore_ascii_case(&extra.side)
                && c.body.trim() == extra.body.trim()
        });
        if !dup {
            merged.push(extra.clone());
        }
    }
    let built = <(u64, String)>::try_from(GitHubReviewPayload {
        pr_number: &payload.pr_number,
        event: &payload.event,
        summary: &payload.summary,
        comments: &merged,
    });
    let (pr_number, json_body) = match built {
        Ok(value) => value,
        Err(error) => {
            state.error = error;
            return;
        }
    };
    let Some(repo_root) = CanonicalRepoRoot::from(git_states.get(page).ok()).0 else {
        state.error = "No repository root available for review submission".to_string();
        return;
    };
    let wake = wake.as_deref().map(|wake| wake.0.clone());
    let submit_root = repo_root.clone();
    let Ok(task) = GitTask::try_from((
        &runtime.interactive,
        wake,
        move |cancel| {
            let endpoint = format!("repos/{{owner}}/{{repo}}/pulls/{pr_number}/reviews");
            let mut command =
                crate::storage::LocalCommand::from(GhExecutable::from(PlatformQuery(())).0).0;
            let _ = ConfiguredCommand::from(&mut command);
            command
                .current_dir(&submit_root)
                .env("GH_PROMPT_DISABLED", "1")
                .env("GIT_TERMINAL_PROMPT", "0")
                .args(["api", &endpoint, "--method", "POST", "--input", "-"]);
            GitHubCli::try_from((
                command,
                Some(json_body.as_str()),
                GitHubCli::TIMEOUT,
                &cancel,
            ))
            .map(|_| format!("Submitted GitHub review for PR #{pr_number}"))
        },
        true,
    )) else {
        state.error = "Git runtime worker pool is unavailable".to_string();
        return;
    };
    state.submitting = true;
    commands.spawn(GitReviewSubmitTask {
        page,
        repo_root,
        pr_number,
        task,
    });
}

fn poll_submit_tasks(
    mut tasks: Query<(Entity, &mut GitReviewSubmitTask)>,
    mut states: Query<&mut GitReviewState>,
    runtime: Res<Runtime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, mut submit) in &mut tasks {
        let Some(result) = submit.task.next() else {
            continue;
        };
        let page = submit.page;
        let repo_root = submit.repo_root.clone();
        let pr_number = submit.pr_number;
        commands.entity(entity).despawn();
        if let Ok(mut state) = states.get_mut(page) {
            state.submitting = false;
            match result {
                Ok(Ok(message)) => {
                    state.status = message;
                    state.error.clear();
                    state.comments.clear();
                    state.summary.clear();
                    if !state.syncing
                        && let Ok(sync_task) = GitTask::try_from((
                            &runtime.interactive,
                            wake.as_deref().map(|w| w.0.clone()),
                            move |cancel| {
                                SyncedGitHubPr::try_from((
                                    repo_root.as_path(),
                                    Some(pr_number),
                                    cancel,
                                ))
                            },
                            true,
                        ))
                    {
                        state.syncing = true;
                        commands.spawn(GitReviewSyncTask {
                            page,
                            task: sync_task,
                        });
                    }
                }
                Ok(Err(error)) => {
                    state.error = error;
                }
                Err(_) => {
                    state.error = "PR review submission worker panicked".to_string();
                }
            }
        }
    }
}

fn poll_sync_tasks(
    mut tasks: Query<(Entity, &mut GitReviewSyncTask)>,
    mut states: Query<&mut GitReviewState>,
    mut commands: Commands,
) {
    for (entity, mut sync) in &mut tasks {
        let Some(result) = sync.task.next() else {
            continue;
        };
        let page = sync.page;
        commands.entity(entity).despawn();
        if let Ok(mut state) = states.get_mut(page) {
            state.syncing = false;
            match result {
                Ok(Ok(synced)) => {
                    state.pr_number = synced.pr_number.to_string();
                    state.pr_title = synced.title;
                    state.pr_url = synced.url;
                    state.pr_state = synced.state;
                    state.remote_comments = synced.comments;
                    state.error.clear();
                }
                Ok(Err(error)) => {
                    if !state.pr_number.trim().is_empty() {
                        state.error = error;
                    }
                }
                Err(_) => {
                    state.error = "GitHub PR sync worker panicked".to_string();
                }
            }
        }
    }
}

fn project_ui(
    pages: Query<
        (Entity, &GitReviewState, Option<&UiState<ReviewUiState>>),
        Changed<GitReviewState>,
    >,
    mut commands: Commands,
) {
    for (entity, state, current) in &pages {
        let snapshot = ReviewUiState {
            open: state.open,
            pr_number: state.pr_number.clone(),
            pr_title: state.pr_title.clone(),
            pr_url: state.pr_url.clone(),
            pr_state: state.pr_state.clone(),
            event: state.event.clone(),
            summary: state.summary.clone(),
            comments: state.comments.clone(),
            remote_comments: state.remote_comments.clone(),
            syncing: state.syncing,
            submitting: state.submitting,
            status: state.status.clone(),
            error: state.error.clone(),
        };
        if current.is_some_and(|existing| existing.retained.as_ref() == Some(&snapshot)) {
            continue;
        }
        commands.trigger(UiStateWrite::<ReviewUiState>::from_event(entity, &snapshot));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn github_review_payload_validates_pr_event_and_comments() {
        let comments = vec![ReviewDraftComment {
            id: 1,
            path: "src/lib.rs".to_string(),
            line: 42,
            side: "RIGHT".to_string(),
            body: "Check error handling here.".to_string(),
        }];
        let (pr, body) = <(u64, String)>::try_from(GitHubReviewPayload {
            pr_number: "#123",
            event: "REQUEST_CHANGES",
            summary: "Please address inline notes.",
            comments: &comments,
        })
        .unwrap();
        assert_eq!(pr, 123);
        assert!(body.contains("\"event\":\"REQUEST_CHANGES\""));
        assert!(body.contains("\"body\":\"Please address inline notes.\""));
        assert!(body.contains("\"path\":\"src/lib.rs\""));
        assert!(body.contains("\"line\":42"));
        assert!(body.contains("\"side\":\"RIGHT\""));
        assert!(body.contains("\"body\":\"Check error handling here.\""));

        assert!(
            <(u64, String)>::try_from(GitHubReviewPayload {
                pr_number: "abc",
                event: "COMMENT",
                summary: "hi",
                comments: &[],
            })
            .is_err()
        );
        assert!(
            <(u64, String)>::try_from(GitHubReviewPayload {
                pr_number: "10",
                event: "COMMENT",
                summary: "",
                comments: &[],
            })
            .is_err()
        );
    }

    #[test]
    fn review_ui_events_manage_inline_draft_queue_and_project_state() {
        let mut app = App::new();
        app.init_resource::<Runtime>()
            .add_plugins((vmux_ecs::UiIpcPlugin, ReviewPlugin));
        let page = app.world_mut().spawn_empty().id();
        app.world_mut().trigger(UiEvent {
            page,
            payload: ReviewDraftAddRequest {
                path: "crates/sdk/vmux_git/src/lib.rs".to_string(),
                line: 18,
                side: "RIGHT".to_string(),
                body: "Consider simplifying this branch.".to_string(),
            },
        });
        app.update();
        let state = app.world().get::<GitReviewState>(page).unwrap();
        assert!(state.open);
        assert_eq!(state.comments.len(), 1);
        assert_eq!(state.comments[0].id, 1);

        app.world_mut().trigger(UiEvent {
            page,
            payload: ReviewDraftRemoveRequest { id: 1 },
        });
        app.update();
        assert!(
            app.world()
                .get::<GitReviewState>(page)
                .unwrap()
                .comments
                .is_empty()
        );
    }

    #[test]
    fn duplicate_submit_is_ignored_while_submitting() {
        let mut app = App::new();
        app.init_resource::<Runtime>()
            .add_plugins((vmux_ecs::UiIpcPlugin, ReviewPlugin));
        let page = app
            .world_mut()
            .spawn(GitReviewState {
                open: true,
                submitting: true,
                pr_number: "42".to_string(),
                ..Default::default()
            })
            .id();
        app.world_mut().trigger(UiEvent {
            page,
            payload: ReviewSubmitRequest {
                repo_root: "/tmp".to_string(),
                pr_number: "99".to_string(),
                event: "APPROVE".to_string(),
                summary: "duplicate".to_string(),
                extra_comments: Vec::new(),
            },
        });
        app.update();
        let state = app.world().get::<GitReviewState>(page).unwrap();
        assert_eq!(state.pr_number, "42");
        assert!(state.submitting);
    }
}
