use bevy::prelude::*;
use bevy::tasks::Task;
use bevy_cef::prelude::{UiEventPlugin, UiInput};
use vmux_ecs::page::HostedPage;
use vmux_ecs::{UiState, UiStatePlugin, UiStateWrite};

use crate::driver::explorer::{ExplorerDriver, RawHttpOutput, SqlExplorerOutput};
use crate::explorer::{
    HttpExplorerSendRequest, HttpExplorerUiState, SqlExplorerRunRequest, SqlExplorerUiState,
};

pub(super) struct ExplorerPlugin;

impl Plugin for ExplorerPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            crate::HttpExplorer::manifest()
                .plugin()
                .hosted(HostedPage::page(
                    crate::HttpExplorer::url(),
                    "HTTP Explorer",
                )),
            crate::SqlExplorer::manifest()
                .plugin()
                .hosted(HostedPage::page(crate::SqlExplorer::url(), "SQL Explorer")),
        ))
        .add_plugins(UiStatePlugin::<HttpExplorerUiState>::default())
        .add_plugins(UiStatePlugin::<SqlExplorerUiState>::default())
        .add_plugins(UiEventPlugin::<(
            HttpExplorerSendRequest,
            SqlExplorerRunRequest,
        )>::default())
        .add_observer(on_http_send)
        .add_observer(on_sql_run)
        .add_systems(
            Update,
            (
                poll_http_tasks,
                poll_sql_tasks,
                project_http_ui,
                project_sql_ui,
            )
                .chain(),
        );
        #[cfg(ui)]
        app.add_plugins((
            crate::ui::explorer::HttpPage::plugin(),
            crate::ui::explorer::SqlPage::plugin(),
        ));
    }
}

#[derive(Component, Clone, Default)]
struct HttpExplorerState {
    method: String,
    url: String,
    headers_text: String,
    request_body: String,
    loading: bool,
    status_code: Option<u16>,
    response_headers: String,
    response_body: String,
    elapsed_ms: u64,
    error: String,
}

#[derive(Component, Clone, Default)]
struct SqlExplorerState {
    connection: String,
    query: String,
    loading: bool,
    columns: Vec<String>,
    rows: Vec<Vec<String>>,
    row_count: u32,
    elapsed_ms: u64,
    error: String,
}

#[derive(Component)]
struct HttpExplorerTask {
    page: Entity,
    task: Task<Result<RawHttpOutput, String>>,
}

struct ParsedHttpResponse {
    status_code: u16,
    headers: String,
    body: String,
    elapsed_ms: u64,
}

impl TryFrom<RawHttpOutput> for ParsedHttpResponse {
    type Error = String;

    fn try_from(output: RawHttpOutput) -> Result<Self, Self::Error> {
        let (head, body) = output
            .raw
            .split_once("\r\n\r\n")
            .or_else(|| output.raw.split_once("\n\n"))
            .unwrap_or((&output.raw, ""));
        let status_code = head
            .lines()
            .next()
            .and_then(|line| line.split_whitespace().nth(1))
            .and_then(|code| code.parse::<u16>().ok())
            .ok_or_else(|| "could not parse HTTP status line".to_string())?;
        Ok(Self {
            status_code,
            headers: head.to_string(),
            body: body.to_string(),
            elapsed_ms: output.elapsed_ms,
        })
    }
}

#[derive(Component)]
struct SqlExplorerTask {
    page: Entity,
    task: Task<Result<SqlExplorerOutput, String>>,
}

fn on_http_send(
    trigger: On<UiInput<HttpExplorerSendRequest>>,
    mut states: Query<&mut HttpExplorerState>,
    mut commands: Commands,
) {
    let page = trigger.event().webview;
    let payload = trigger.event().payload.clone();
    let next = HttpExplorerState {
        method: payload.method.clone(),
        url: payload.url.clone(),
        headers_text: payload.headers_text.clone(),
        request_body: payload.body.clone(),
        loading: true,
        status_code: None,
        response_headers: String::new(),
        response_body: String::new(),
        elapsed_ms: 0,
        error: String::new(),
    };
    if let Ok(mut state) = states.get_mut(page) {
        *state = next;
    } else {
        commands.entity(page).insert(next);
    }
    let task = bevy_tasks::IoTaskPool::get().spawn(async move {
        ExplorerDriver::send_http(
            &payload.method,
            &payload.url,
            &payload.headers_text,
            &payload.body,
        )
    });
    commands.spawn(HttpExplorerTask { page, task });
}

fn on_sql_run(
    trigger: On<UiInput<SqlExplorerRunRequest>>,
    mut states: Query<&mut SqlExplorerState>,
    mut commands: Commands,
) {
    let page = trigger.event().webview;
    let payload = trigger.event().payload.clone();
    let next = SqlExplorerState {
        connection: payload.connection.clone(),
        query: payload.query.clone(),
        loading: true,
        columns: Vec::new(),
        rows: Vec::new(),
        row_count: 0,
        elapsed_ms: 0,
        error: String::new(),
    };
    if let Ok(mut state) = states.get_mut(page) {
        *state = next;
    } else {
        commands.entity(page).insert(next);
    }
    let task = bevy_tasks::IoTaskPool::get()
        .spawn(async move { ExplorerDriver::run_sql(&payload.connection, &payload.query) });
    commands.spawn(SqlExplorerTask { page, task });
}

fn poll_http_tasks(
    mut tasks: Query<(Entity, &mut HttpExplorerTask)>,
    mut states: Query<&mut HttpExplorerState>,
    mut commands: Commands,
) {
    for (entity, mut pending) in &mut tasks {
        let Some(result) = bevy_tasks::block_on(bevy_tasks::poll_once(&mut pending.task)) else {
            continue;
        };
        commands.entity(entity).despawn();
        if let Ok(mut state) = states.get_mut(pending.page) {
            state.loading = false;
            match result.and_then(ParsedHttpResponse::try_from) {
                Ok(output) => {
                    state.status_code = Some(output.status_code);
                    state.response_headers = output.headers;
                    state.response_body = output.body;
                    state.elapsed_ms = output.elapsed_ms;
                    state.error.clear();
                }
                Err(error) => {
                    state.error = error;
                }
            }
        }
    }
}

fn poll_sql_tasks(
    mut tasks: Query<(Entity, &mut SqlExplorerTask)>,
    mut states: Query<&mut SqlExplorerState>,
    mut commands: Commands,
) {
    for (entity, mut pending) in &mut tasks {
        let Some(result) = bevy_tasks::block_on(bevy_tasks::poll_once(&mut pending.task)) else {
            continue;
        };
        commands.entity(entity).despawn();
        if let Ok(mut state) = states.get_mut(pending.page) {
            state.loading = false;
            match result {
                Ok(output) => {
                    state.row_count = output.rows.len() as u32;
                    state.columns = output.columns;
                    state.rows = output.rows;
                    state.elapsed_ms = output.elapsed_ms;
                    state.error.clear();
                }
                Err(error) => {
                    state.error = error;
                }
            }
        }
    }
}

#[allow(clippy::type_complexity)]
fn project_http_ui(
    pages: Query<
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
            method: state.method.clone(),
            url: state.url.clone(),
            headers_text: state.headers_text.clone(),
            request_body: state.request_body.clone(),
            loading: state.loading,
            status_code: state.status_code,
            response_headers: state.response_headers.clone(),
            response_body: state.response_body.clone(),
            elapsed_ms: state.elapsed_ms,
            error: state.error.clone(),
        };
        if current.is_some_and(|existing| existing.current() == Some(&snapshot)) {
            continue;
        }
        commands.trigger(UiStateWrite::<HttpExplorerUiState>::from_event(
            entity, &snapshot,
        ));
    }
}

#[allow(clippy::type_complexity)]
fn project_sql_ui(
    pages: Query<
        (
            Entity,
            &SqlExplorerState,
            Option<&UiState<SqlExplorerUiState>>,
        ),
        Changed<SqlExplorerState>,
    >,
    mut commands: Commands,
) {
    for (entity, state, current) in &pages {
        let snapshot = SqlExplorerUiState {
            connection: state.connection.clone(),
            query: state.query.clone(),
            loading: state.loading,
            columns: state.columns.clone(),
            rows: state.rows.clone(),
            row_count: state.row_count,
            elapsed_ms: state.elapsed_ms,
            error: state.error.clone(),
        };
        if current.is_some_and(|existing| existing.current() == Some(&snapshot)) {
            continue;
        }
        commands.trigger(UiStateWrite::<SqlExplorerUiState>::from_event(
            entity, &snapshot,
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sql_driver_executes_sqlite_queries_and_returns_columns_and_rows() {
        let output =
            ExplorerDriver::run_sql(":memory:", "SELECT 42 AS answer, 'ok' AS status").unwrap();
        assert_eq!(output.columns, vec!["answer", "status"]);
        assert_eq!(output.rows, vec![vec!["42", "ok"]]);
        assert!(ExplorerDriver::run_sql(":memory:", "").is_err());
    }

    #[test]
    fn http_response_parser_extracts_status_headers_and_body() {
        let parsed = ParsedHttpResponse::try_from(RawHttpOutput {
            raw: "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n\r\n{\"healthy\":true}"
                .to_string(),
            elapsed_ms: 18,
        })
        .unwrap();
        assert_eq!(parsed.status_code, 200);
        assert!(parsed.headers.contains("Content-Type: application/json"));
        assert_eq!(parsed.body, "{\"healthy\":true}");
        assert_eq!(parsed.elapsed_ms, 18);
    }
}
