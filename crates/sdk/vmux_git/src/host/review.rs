use std::fmt::Write as _;
use std::path::PathBuf;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{JobWake, UiEvent, UiPlugin, UiState, UiStatePlugin, UiStateWrite};

use crate::driver::GitReviewDriver;
use crate::host::runtime::{GitRuntime, GitTask};
use crate::review::{
    GitReviewDraftAddRequest, GitReviewDraftClearRequest, GitReviewDraftComment,
    GitReviewDraftRemoveRequest, GitReviewSubmitRequest, GitReviewToggleRequest, GitReviewUiState,
};

pub(super) struct ReviewPlugin;

impl Plugin for ReviewPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiStatePlugin::<GitReviewUiState>::default())
            .add_plugins(UiPlugin::events::<(
                GitReviewToggleRequest,
                GitReviewDraftAddRequest,
                GitReviewDraftRemoveRequest,
                GitReviewDraftClearRequest,
                GitReviewSubmitRequest,
            )>())
            .add_observer(on_toggle)
            .add_observer(on_add_draft)
            .add_observer(on_remove_draft)
            .add_observer(on_clear_drafts)
            .add_observer(on_submit)
            .add_systems(Update, (poll_submit_tasks, project_ui).chain());
    }
}

#[derive(Component, Clone)]
pub(super) struct GitReviewState {
    pub(super) open: bool,
    pub(super) next_id: u64,
    pub(super) pr_number: String,
    pub(super) event: String,
    pub(super) summary: String,
    pub(super) comments: Vec<GitReviewDraftComment>,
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
            event: "COMMENT".to_string(),
            summary: String::new(),
            comments: Vec::new(),
            submitting: false,
            status: String::new(),
            error: String::new(),
        }
    }
}

#[derive(Component)]
struct GitReviewSubmitTask {
    page: Entity,
    task: GitTask<Result<String, String>>,
}

struct GitHubReviewPayload<'a> {
    pr_number: &'a str,
    event: &'a str,
    summary: &'a str,
    comments: &'a [GitReviewDraftComment],
}

impl GitHubReviewPayload<'_> {
    fn build(&self) -> Result<(u64, String), String> {
        let pr_number = self
            .pr_number
            .trim()
            .trim_start_matches('#')
            .parse::<u64>()
            .ok()
            .filter(|&number| number > 0)
            .ok_or_else(|| "Enter a valid positive PR number".to_string())?;
        let event = match self.event.trim().to_ascii_uppercase().as_str() {
            "" | "COMMENT" => "COMMENT",
            "APPROVE" => "APPROVE",
            "REQUEST_CHANGES" => "REQUEST_CHANGES",
            other => return Err(format!("Unsupported review event: {other}")),
        };
        let summary = self.summary.trim();
        if summary.is_empty() && self.comments.is_empty() && event != "APPROVE" {
            return Err("Add a review summary or at least one inline comment".to_string());
        }
        let mut payload = String::from("{\"body\":");
        Self::push_json_string(&mut payload, summary);
        payload.push_str(",\"event\":");
        Self::push_json_string(&mut payload, event);
        payload.push_str(",\"comments\":[");
        for (index, comment) in self.comments.iter().enumerate() {
            if index > 0 {
                payload.push(',');
            }
            let side = if comment.side.eq_ignore_ascii_case("LEFT") {
                "LEFT"
            } else {
                "RIGHT"
            };
            payload.push_str("{\"path\":");
            Self::push_json_string(&mut payload, &comment.path);
            let _ = write!(payload, ",\"line\":{},\"side\":", comment.line);
            Self::push_json_string(&mut payload, side);
            payload.push_str(",\"body\":");
            Self::push_json_string(&mut payload, &comment.body);
            payload.push('}');
        }
        payload.push_str("]}");
        Ok((pr_number, payload))
    }

    fn push_json_string(out: &mut String, text: &str) {
        out.push('"');
        for ch in text.chars() {
            match ch {
                '"' => out.push_str("\\\""),
                '\\' => out.push_str("\\\\"),
                '\n' => out.push_str("\\n"),
                '\r' => out.push_str("\\r"),
                '\t' => out.push_str("\\t"),
                c if (c as u32) < 0x20 => {
                    let _ = write!(out, "\\u{:04x}", c as u32);
                }
                c => out.push(c),
            }
        }
        out.push('"');
    }
}

fn on_toggle(
    trigger: On<UiEvent<GitReviewToggleRequest>>,
    mut states: Query<&mut GitReviewState>,
    mut commands: Commands,
) {
    let page = trigger.event().page;
    if let Ok(mut state) = states.get_mut(page) {
        state.open = !state.open;
    } else {
        commands.entity(page).insert(GitReviewState {
            open: true,
            ..Default::default()
        });
    }
}

fn on_add_draft(
    trigger: On<UiEvent<GitReviewDraftAddRequest>>,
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
        state.comments.push(GitReviewDraftComment {
            id,
            path: path.to_string(),
            line: payload.line,
            side,
            body: body.to_string(),
        });
    } else {
        commands.entity(page).insert(GitReviewState {
            open: true,
            next_id: 2,
            comments: vec![GitReviewDraftComment {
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
    trigger: On<UiEvent<GitReviewDraftRemoveRequest>>,
    mut states: Query<&mut GitReviewState>,
) {
    if let Ok(mut state) = states.get_mut(trigger.event().page) {
        let target_id = trigger.event().payload.id;
        state.comments.retain(|comment| comment.id != target_id);
    }
}

fn on_clear_drafts(
    trigger: On<UiEvent<GitReviewDraftClearRequest>>,
    mut states: Query<&mut GitReviewState>,
) {
    if let Ok(mut state) = states.get_mut(trigger.event().page) {
        state.comments.clear();
        state.status.clear();
        state.error.clear();
    }
}

fn on_submit(
    trigger: On<UiEvent<GitReviewSubmitRequest>>,
    mut states: Query<&mut GitReviewState>,
    git_states: Query<&crate::host::state::GitState>,
    runtime: Res<GitRuntime>,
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
    let built = GitHubReviewPayload {
        pr_number: &payload.pr_number,
        event: &payload.event,
        summary: &payload.summary,
        comments: &state.comments,
    }
    .build();
    let (pr_number, json_body) = match built {
        Ok(value) => value,
        Err(error) => {
            state.error = error;
            return;
        }
    };
    let canonical_root = git_states.get(page).ok().and_then(|git| {
        git.repository()
            .map(|repo| repo.repo_root.trim())
            .filter(|root| !root.is_empty())
            .or_else(|| {
                let ws = git.workspace().trim();
                (!ws.is_empty()).then_some(ws)
            })
            .map(PathBuf::from)
    });
    let repo_root = match canonical_root {
        Some(root) => root,
        None if git_states.contains(page) => {
            state.error = "No repository root available for review submission".to_string();
            return;
        }
        None => PathBuf::from(payload.repo_root.trim()),
    };
    if repo_root.as_os_str().is_empty() {
        state.error = "No repository root available for review submission".to_string();
        return;
    }
    let wake = wake.as_deref().map(|wake| wake.0.clone());
    let Some(task) = runtime.spawn(wake, move || {
        GitReviewDriver::submit_github_review(&repo_root, pr_number, &json_body)
    }) else {
        state.error = "Git runtime worker pool is unavailable".to_string();
        return;
    };
    state.submitting = true;
    commands.spawn(GitReviewSubmitTask { page, task });
}

fn poll_submit_tasks(
    mut tasks: Query<(Entity, &mut GitReviewSubmitTask)>,
    mut states: Query<&mut GitReviewState>,
    mut commands: Commands,
) {
    for (entity, mut submit) in &mut tasks {
        let Some(result) = submit.task.poll() else {
            continue;
        };
        commands.entity(entity).despawn();
        if let Ok(mut state) = states.get_mut(submit.page) {
            state.submitting = false;
            match result {
                Ok(Ok(message)) => {
                    state.status = message;
                    state.error.clear();
                    state.comments.clear();
                    state.summary.clear();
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

#[allow(clippy::type_complexity)]
fn project_ui(
    pages: Query<
        (Entity, &GitReviewState, Option<&UiState<GitReviewUiState>>),
        Changed<GitReviewState>,
    >,
    mut commands: Commands,
) {
    for (entity, state, current) in &pages {
        let snapshot = GitReviewUiState {
            open: state.open,
            pr_number: state.pr_number.clone(),
            event: state.event.clone(),
            summary: state.summary.clone(),
            comments: state.comments.clone(),
            submitting: state.submitting,
            status: state.status.clone(),
            error: state.error.clone(),
        };
        if current.is_some_and(|existing| existing.current() == Some(&snapshot)) {
            continue;
        }
        commands.trigger(UiStateWrite::<GitReviewUiState>::from_event(
            entity, &snapshot,
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn github_review_payload_validates_pr_event_and_comments() {
        let comments = vec![GitReviewDraftComment {
            id: 1,
            path: "src/lib.rs".to_string(),
            line: 42,
            side: "RIGHT".to_string(),
            body: "Check error handling here.".to_string(),
        }];
        let (pr, body) = GitHubReviewPayload {
            pr_number: "#123",
            event: "REQUEST_CHANGES",
            summary: "Please address inline notes.",
            comments: &comments,
        }
        .build()
        .unwrap();
        assert_eq!(pr, 123);
        assert!(body.contains("\"event\":\"REQUEST_CHANGES\""));
        assert!(body.contains("\"body\":\"Please address inline notes.\""));
        assert!(body.contains("\"path\":\"src/lib.rs\""));
        assert!(body.contains("\"line\":42"));
        assert!(body.contains("\"side\":\"RIGHT\""));
        assert!(body.contains("\"body\":\"Check error handling here.\""));

        assert!(
            GitHubReviewPayload {
                pr_number: "abc",
                event: "COMMENT",
                summary: "hi",
                comments: &[],
            }
            .build()
            .is_err()
        );
        assert!(
            GitHubReviewPayload {
                pr_number: "10",
                event: "COMMENT",
                summary: "",
                comments: &[],
            }
            .build()
            .is_err()
        );
    }

    #[test]
    fn review_ui_events_manage_inline_draft_queue_and_project_state() {
        let mut app = App::new();
        app.init_resource::<GitRuntime>().add_plugins(ReviewPlugin);
        let page = app.world_mut().spawn_empty().id();
        app.world_mut().trigger(UiEvent {
            page,
            payload: GitReviewDraftAddRequest {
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
            payload: GitReviewDraftRemoveRequest { id: 1 },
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
        app.init_resource::<GitRuntime>().add_plugins(ReviewPlugin);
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
            payload: GitReviewSubmitRequest {
                repo_root: "/tmp".to_string(),
                pr_number: "99".to_string(),
                event: "APPROVE".to_string(),
                summary: "duplicate".to_string(),
            },
        });
        app.update();
        let state = app.world().get::<GitReviewState>(page).unwrap();
        assert_eq!(state.pr_number, "42");
        assert!(state.submitting);
    }
}
