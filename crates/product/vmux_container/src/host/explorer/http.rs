use std::mem;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::page::{HostedPage, PageManifestPlugin};
use vmux_ecs::{
    Operation, OperationBundle, OperationState, UiEvent, UiIpcEventPlugin, UiState, UiStatePlugin,
    UiStateWrite,
};
use vmux_job::{
    BlockingRuntime, BlockingTaskFailed, BlockingTaskPlugin, BlockingTaskRunning,
    BlockingTaskSpawned, JobSet, JobWake, Lane,
};

use crate::explorer::{
    HttpExplorerDraftRequest, HttpExplorerSendRequest, HttpExplorerTabRequest, HttpExplorerUiState,
    HttpHistoryRow, HttpRequestTab, HttpResponseTab,
};

use super::ExplorerSet;
use super::job::{HttpExplorerOutcome, PendingHttpExplorer};

pub(super) struct HttpExplorerPlugin;

impl Plugin for HttpExplorerPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(
            PageManifestPlugin::new(crate::HttpExplorer::manifest()).hosted(HostedPage::subtree(
                crate::HttpExplorer::url(),
                "HTTP Explorer",
            )),
        )
        .add_plugins(BlockingTaskPlugin::<HttpExplorerOutcome>::default())
        .add_plugins(UiStatePlugin::<HttpExplorerUiState>::default())
        .add_plugins(UiIpcEventPlugin::<(
            HttpExplorerDraftRequest,
            HttpExplorerSendRequest,
            HttpExplorerTabRequest,
        )>::default())
        .add_observer(on_draft)
        .add_observer(on_tab)
        .add_observer(on_send)
        .add_systems(Update, submit_tasks.in_set(JobSet::Submit))
        .add_systems(Update, poll_tasks.in_set(ExplorerSet::Poll))
        .add_systems(Update, project_ui.in_set(ExplorerSet::Project));
    }
}

#[derive(Component, Clone, Default)]
pub(in crate::host) struct HttpExplorerState {
    pub(in crate::host) initialized: bool,
    pub(in crate::host) request_id: u64,
    pub(in crate::host) method: String,
    pub(in crate::host) url: String,
    pub(in crate::host) headers_text: String,
    pub(in crate::host) request_body: String,
    pub(in crate::host) request_tab: HttpRequestTab,
    pub(in crate::host) response_tab: HttpResponseTab,
    pub(in crate::host) loading: bool,
    pub(in crate::host) status_code: Option<u16>,
    pub(in crate::host) response_headers: String,
    pub(in crate::host) response_body: String,
    pub(in crate::host) response_bytes: u64,
    pub(in crate::host) elapsed_ms: u64,
    pub(in crate::host) error: String,
    pub(in crate::host) history: Vec<HttpHistoryRow>,
}

#[derive(Component)]
pub(in crate::host) struct HttpExplorerTask {
    pub(in crate::host) page: Entity,
    pub(in crate::host) request_id: u64,
}

fn on_draft(
    trigger: On<UiEvent<HttpExplorerDraftRequest>>,
    mut states: Query<&mut HttpExplorerState>,
    mut commands: Commands,
) {
    let page = trigger.event_target();
    let payload = trigger.event().payload.clone();
    if let Ok(mut state) = states.get_mut(page) {
        state.initialized = true;
        state.method = payload.method;
        state.url = payload.url;
        state.headers_text = payload.headers_text;
        state.request_body = payload.body;
    } else {
        commands.entity(page).insert(HttpExplorerState {
            initialized: true,
            method: payload.method,
            url: payload.url,
            headers_text: payload.headers_text,
            request_body: payload.body,
            ..Default::default()
        });
    }
}

fn on_tab(
    trigger: On<UiEvent<HttpExplorerTabRequest>>,
    mut states: Query<&mut HttpExplorerState>,
    mut commands: Commands,
) {
    let page = trigger.event_target();
    let payload = trigger.event().payload;
    if let Ok(mut state) = states.get_mut(page) {
        if let Some(tab) = payload.request_tab {
            state.request_tab = tab;
        }
        if let Some(tab) = payload.response_tab {
            state.response_tab = tab;
        }
    } else {
        commands.entity(page).insert(HttpExplorerState {
            request_tab: payload.request_tab.unwrap_or_default(),
            response_tab: payload.response_tab.unwrap_or_default(),
            ..Default::default()
        });
    }
}

fn on_send(
    trigger: On<UiEvent<HttpExplorerSendRequest>>,
    mut states: Query<&mut HttpExplorerState>,
    existing_tasks: Query<(Entity, &HttpExplorerTask)>,
    mut commands: Commands,
) {
    let page = trigger.event_target();
    let payload = trigger.event().payload.clone();
    let (request_id, request_tab, response_tab, history) = states
        .get(page)
        .map(|state| {
            (
                state.request_id.wrapping_add(1),
                state.request_tab,
                state.response_tab,
                state.history.clone(),
            )
        })
        .unwrap_or_else(|_| {
            (
                1,
                HttpRequestTab::Headers,
                HttpResponseTab::Body,
                Vec::new(),
            )
        });
    for (task_entity, task) in &existing_tasks {
        if task.page == page {
            commands.entity(task_entity).despawn();
        }
    }
    let next = HttpExplorerState {
        initialized: true,
        request_id,
        method: payload.method.clone(),
        url: payload.url.clone(),
        headers_text: payload.headers_text.clone(),
        request_body: payload.body.clone(),
        request_tab,
        response_tab,
        loading: true,
        status_code: None,
        response_headers: String::new(),
        response_body: String::new(),
        response_bytes: 0,
        elapsed_ms: 0,
        error: String::new(),
        history,
    };
    if let Ok(mut state) = states.get_mut(page) {
        *state = next;
    } else {
        commands.entity(page).insert(next);
    }
    commands.spawn((
        OperationBundle::named("explorer.http"),
        HttpExplorerTask { page, request_id },
        PendingHttpExplorer {
            method: payload.method,
            url: payload.url,
            headers_text: payload.headers_text,
            body: payload.body,
        },
    ));
}

fn submit_tasks(
    pending: Populated<
        (Entity, &PendingHttpExplorer, &OperationState),
        (
            With<Operation>,
            Without<BlockingTaskRunning<HttpExplorerOutcome>>,
        ),
    >,
    runtime: Res<BlockingRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, request, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let request = request.clone();
        if BlockingTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            Lane::Process,
            move |_| HttpExplorerOutcome::from(request),
        ))
        .0
        {
            commands
                .entity(entity)
                .try_remove::<PendingHttpExplorer>()
                .try_insert(OperationState::Running);
        }
    }
}

fn poll_tasks(
    mut tasks: Populated<
        (
            Entity,
            &HttpExplorerTask,
            Option<&mut HttpExplorerOutcome>,
            Option<&BlockingTaskFailed<HttpExplorerOutcome>>,
        ),
        Or<(
            With<HttpExplorerOutcome>,
            With<BlockingTaskFailed<HttpExplorerOutcome>>,
        )>,
    >,
    mut states: Query<&mut HttpExplorerState>,
    mut commands: Commands,
) {
    for (entity, pending, outcome, failed) in &mut tasks {
        commands.entity(entity).despawn();
        let result = match (outcome, failed) {
            (Some(mut outcome), _) => mem::replace(&mut outcome.0, Err(String::new())),
            (None, Some(failed)) => Err(failed.error.to_string()),
            (None, None) => continue,
        };
        if let Ok(mut state) = states.get_mut(pending.page) {
            if state.request_id != pending.request_id {
                continue;
            }
            state.loading = false;
            match result {
                Ok(output) => match RawHttpResponse::try_from(output.raw.as_str()) {
                    Ok(RawHttpResponse { status, head, body }) => {
                        state.status_code = Some(status);
                        state.response_headers = head.to_string();
                        state.response_bytes = body.len() as u64;
                        state.response_body =
                            serde_json::from_str::<serde_json::Value>(body.trim())
                                .ok()
                                .and_then(|val| serde_json::to_string_pretty(&val).ok())
                                .unwrap_or_else(|| body.to_string());
                        state.elapsed_ms = output.elapsed_ms;
                        state.error.clear();
                        let row = HttpHistoryRow {
                            method: state.method.clone(),
                            url: state.url.clone(),
                            status_code: Some(status),
                            elapsed_ms: output.elapsed_ms,
                        };
                        state
                            .history
                            .retain(|item| !(item.method == row.method && item.url == row.url));
                        state.history.insert(0, row);
                        state.history.truncate(12);
                    }
                    Err(()) => {
                        state.error = "could not parse HTTP status line".to_string();
                    }
                },
                Err(error) => {
                    state.error = error;
                }
            }
        }
    }
}

pub(super) struct RawHttpResponse<'a> {
    pub(super) status: u16,
    pub(super) head: &'a str,
    pub(super) body: &'a str,
}

impl<'a> TryFrom<&'a str> for RawHttpResponse<'a> {
    type Error = ();

    fn try_from(value: &'a str) -> Result<Self, Self::Error> {
        let mut remaining = value;
        loop {
            let (head, body) = match (remaining.find("\r\n\r\n"), remaining.find("\n\n")) {
                (Some(crlf), Some(lf)) if lf < crlf => {
                    remaining.split_once("\n\n").unwrap_or((remaining, ""))
                }
                (Some(_), _) => remaining.split_once("\r\n\r\n").unwrap_or((remaining, "")),
                (None, Some(_)) => remaining.split_once("\n\n").unwrap_or((remaining, "")),
                (None, None) => (remaining, ""),
            };
            let first_line = head.lines().next().ok_or(())?;
            let status = first_line
                .split_whitespace()
                .nth(1)
                .and_then(|code| code.parse::<u16>().ok())
                .ok_or(())?;
            let is_proxy_established = status == 200
                && first_line
                    .to_ascii_lowercase()
                    .contains("connection established");
            let has_next_response = body.starts_with("HTTP/");
            if (status < 200 || is_proxy_established) && has_next_response {
                remaining = body;
                continue;
            }
            return Ok(Self { status, head, body });
        }
    }
}

fn project_ui(
    pages: Populated<
        (
            Entity,
            &HttpExplorerState,
            Option<&UiState<HttpExplorerUiState>>,
        ),
        Changed<HttpExplorerState>,
    >,
    mut commands: Commands,
) {
    for (entity, state, current) in &pages {
        let snapshot = HttpExplorerUiState {
            initialized: state.initialized,
            method: state.method.clone(),
            url: state.url.clone(),
            headers_text: state.headers_text.clone(),
            request_body: state.request_body.clone(),
            request_tab: state.request_tab,
            response_tab: state.response_tab,
            loading: state.loading,
            status_code: state.status_code,
            response_headers: state.response_headers.clone(),
            response_body: state.response_body.clone(),
            response_bytes: state.response_bytes,
            elapsed_ms: state.elapsed_ms,
            error: state.error.clone(),
            history: state.history.clone(),
        };
        if current.is_some_and(|existing| existing.retained.as_ref() == Some(&snapshot)) {
            continue;
        }
        commands.trigger(UiStateWrite::<HttpExplorerUiState>::from_event(
            entity, &snapshot,
        ));
    }
}
