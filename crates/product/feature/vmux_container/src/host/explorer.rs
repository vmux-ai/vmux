use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll, Waker};

use bevy::prelude::*;
use bevy::tasks::Task;
use bevy_cef::prelude::{UiEventPlugin, UiInput};
use vmux_ecs::page::HostedPage;
use vmux_ecs::{JobWake, UiState, UiStatePlugin, UiStateWrite};

use crate::driver::explorer::{ExplorerDriver, RawHttpOutput, SqlExplorerOutput};
use crate::explorer::{
    ContainerLogFilterRequest, ContainerLogFilterUiState, HttpExplorerDraftRequest,
    HttpExplorerSendRequest, HttpExplorerUiState, SqlExplorerDraftRequest, SqlExplorerRunRequest,
    SqlExplorerUiState,
};

pub(super) struct ExplorerPlugin;

impl Plugin for ExplorerPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            vmux_ecs::page::PageManifestOps(&crate::HttpExplorer::manifest())
                .plugin()
                .hosted(HostedPage::subtree(
                    crate::HttpExplorer::url(),
                    "HTTP Explorer",
                )),
            vmux_ecs::page::PageManifestOps(&crate::SqlExplorer::manifest())
                .plugin()
                .hosted(HostedPage::subtree(
                    crate::SqlExplorer::url(),
                    "SQL Explorer",
                )),
        ))
        .add_plugins(UiStatePlugin::<HttpExplorerUiState>::default())
        .add_plugins(UiStatePlugin::<SqlExplorerUiState>::default())
        .add_plugins(UiStatePlugin::<ContainerLogFilterUiState>::default())
        .add_plugins(UiEventPlugin::<(
            HttpExplorerDraftRequest,
            HttpExplorerSendRequest,
            SqlExplorerDraftRequest,
            SqlExplorerRunRequest,
            ContainerLogFilterRequest,
        )>::default())
        .add_observer(on_http_draft)
        .add_observer(on_http_send)
        .add_observer(on_sql_draft)
        .add_observer(on_sql_run)
        .add_observer(on_log_filter)
        .add_systems(
            Update,
            (
                super::explorer_query::init_http_from_url,
                super::explorer_query::init_sql_from_url,
                poll_http_tasks,
                poll_sql_tasks,
                project_http_ui,
                project_sql_ui,
                project_log_filter_ui,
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
pub(super) struct HttpExplorerState {
    pub(super) initialized: bool,
    pub(super) request_id: u64,
    pub(super) method: String,
    pub(super) url: String,
    pub(super) headers_text: String,
    pub(super) request_body: String,
    pub(super) loading: bool,
    pub(super) status_code: Option<u16>,
    pub(super) response_headers: String,
    pub(super) response_body: String,
    pub(super) elapsed_ms: u64,
    pub(super) error: String,
}

#[derive(Component, Clone, Default)]
pub(super) struct SqlExplorerState {
    pub(super) initialized: bool,
    pub(super) request_id: u64,
    pub(super) connection: String,
    pub(super) query: String,
    pub(super) loading: bool,
    pub(super) columns: Vec<String>,
    pub(super) rows: Vec<Vec<String>>,
    pub(super) row_count: u32,
    pub(super) elapsed_ms: u64,
    pub(super) error: String,
}

#[derive(Component, Clone, Default)]
struct ContainerLogFilterState {
    pattern: String,
}

#[derive(Component)]
pub(super) struct HttpExplorerTask {
    pub(super) page: Entity,
    pub(super) request_id: u64,
    pub(super) task: Task<Result<RawHttpOutput, String>>,
}

#[derive(Component)]
pub(super) struct SqlExplorerTask {
    pub(super) page: Entity,
    pub(super) request_id: u64,
    pub(super) task: Task<Result<SqlExplorerOutput, String>>,
}

fn on_http_draft(
    trigger: On<UiInput<HttpExplorerDraftRequest>>,
    mut states: Query<&mut HttpExplorerState>,
    mut commands: Commands,
) {
    let page = trigger.event().webview;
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

fn on_http_send(
    trigger: On<UiInput<HttpExplorerSendRequest>>,
    mut states: Query<&mut HttpExplorerState>,
    existing_tasks: Query<(Entity, &HttpExplorerTask)>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let page = trigger.event().webview;
    let payload = trigger.event().payload.clone();
    let request_id = states
        .get(page)
        .map(|state| state.request_id.wrapping_add(1))
        .unwrap_or(1);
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
    let waker = vmux_ecs::JobWakeOps::optional_waker(wake.as_deref());
    let task = bevy_tasks::IoTaskPool::get().spawn(async move {
        let result = ExplorerDriver::send_http(
            &payload.method,
            &payload.url,
            &payload.headers_text,
            &payload.body,
        );
        if let Some(waker) = waker {
            waker.wake();
        }
        result
    });
    commands.spawn(HttpExplorerTask {
        page,
        request_id,
        task,
    });
}

fn on_sql_draft(
    trigger: On<UiInput<SqlExplorerDraftRequest>>,
    mut states: Query<&mut SqlExplorerState>,
    mut commands: Commands,
) {
    let page = trigger.event().webview;
    let payload = trigger.event().payload.clone();
    if let Ok(mut state) = states.get_mut(page) {
        state.initialized = true;
        state.connection = payload.connection;
        state.query = payload.query;
    } else {
        commands.entity(page).insert(SqlExplorerState {
            initialized: true,
            connection: payload.connection,
            query: payload.query,
            ..Default::default()
        });
    }
}

fn on_sql_run(
    trigger: On<UiInput<SqlExplorerRunRequest>>,
    mut states: Query<&mut SqlExplorerState>,
    existing_tasks: Query<(Entity, &SqlExplorerTask)>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let page = trigger.event().webview;
    let payload = trigger.event().payload.clone();
    let request_id = states
        .get(page)
        .map(|state| state.request_id.wrapping_add(1))
        .unwrap_or(1);
    for (task_entity, task) in &existing_tasks {
        if task.page == page {
            commands.entity(task_entity).despawn();
        }
    }
    let next = SqlExplorerState {
        initialized: true,
        request_id,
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
    let waker = vmux_ecs::JobWakeOps::optional_waker(wake.as_deref());
    let task = bevy_tasks::IoTaskPool::get().spawn(async move {
        let result = ExplorerDriver::run_sql(&payload.connection, &payload.query);
        if let Some(waker) = waker {
            waker.wake();
        }
        result
    });
    commands.spawn(SqlExplorerTask {
        page,
        request_id,
        task,
    });
}

fn on_log_filter(
    trigger: On<UiInput<ContainerLogFilterRequest>>,
    mut filters: Query<&mut ContainerLogFilterState>,
    mut commands: Commands,
) {
    let page = trigger.event().webview;
    let pattern = trigger.event().payload.pattern.clone();
    if let Ok(mut filter) = filters.get_mut(page) {
        filter.pattern = pattern;
    } else {
        commands
            .entity(page)
            .insert(ContainerLogFilterState { pattern });
    }
}

fn poll_http_tasks(
    mut tasks: Query<(Entity, &mut HttpExplorerTask)>,
    mut states: Query<&mut HttpExplorerState>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let waker = wake.as_ref().map_or(Waker::noop(), |wake| &wake.0);
    let mut context = Context::from_waker(waker);
    for (entity, mut pending) in &mut tasks {
        let Poll::Ready(result) = Future::poll(Pin::new(&mut pending.task), &mut context) else {
            continue;
        };
        commands.entity(entity).despawn();
        if let Ok(mut state) = states.get_mut(pending.page) {
            if state.request_id != pending.request_id {
                continue;
            }
            state.loading = false;
            match result {
                Ok(output) => match RawHttpResponse(&output.raw).parse() {
                    Some((code, head, body)) => {
                        state.status_code = Some(code);
                        state.response_headers = head.to_string();
                        state.response_body = body.to_string();
                        state.elapsed_ms = output.elapsed_ms;
                        state.error.clear();
                    }
                    None => {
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

struct RawHttpResponse<'a>(&'a str);

impl<'a> RawHttpResponse<'a> {
    fn parse(&self) -> Option<(u16, &'a str, &'a str)> {
        let mut remaining = self.0;
        loop {
            let (head, body) = match (remaining.find("\r\n\r\n"), remaining.find("\n\n")) {
                (Some(crlf), Some(lf)) if lf < crlf => {
                    remaining.split_once("\n\n").unwrap_or((remaining, ""))
                }
                (Some(_), _) => remaining.split_once("\r\n\r\n").unwrap_or((remaining, "")),
                (None, Some(_)) => remaining.split_once("\n\n").unwrap_or((remaining, "")),
                (None, None) => (remaining, ""),
            };
            let first_line = head.lines().next()?;
            let status = first_line
                .split_whitespace()
                .nth(1)
                .and_then(|code| code.parse::<u16>().ok())?;
            let is_proxy_established = status == 200
                && first_line
                    .to_ascii_lowercase()
                    .contains("connection established");
            let has_next_response = body.starts_with("HTTP/");
            if (status < 200 || is_proxy_established) && has_next_response {
                remaining = body;
                continue;
            }
            return Some((status, head, body));
        }
    }
}

fn poll_sql_tasks(
    mut tasks: Query<(Entity, &mut SqlExplorerTask)>,
    mut states: Query<&mut SqlExplorerState>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let waker = wake.as_ref().map_or(Waker::noop(), |wake| &wake.0);
    let mut context = Context::from_waker(waker);
    for (entity, mut pending) in &mut tasks {
        let Poll::Ready(result) = Future::poll(Pin::new(&mut pending.task), &mut context) else {
            continue;
        };
        commands.entity(entity).despawn();
        if let Ok(mut state) = states.get_mut(pending.page) {
            if state.request_id != pending.request_id {
                continue;
            }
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
            initialized: state.initialized,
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
        if current
            .is_some_and(|existing| vmux_ecs::UiStateOps(existing).current() == Some(&snapshot))
        {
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
            initialized: state.initialized,
            connection: state.connection.clone(),
            query: state.query.clone(),
            loading: state.loading,
            columns: state.columns.clone(),
            rows: state.rows.clone(),
            row_count: state.row_count,
            elapsed_ms: state.elapsed_ms,
            error: state.error.clone(),
        };
        if current
            .is_some_and(|existing| vmux_ecs::UiStateOps(existing).current() == Some(&snapshot))
        {
            continue;
        }
        commands.trigger(UiStateWrite::<SqlExplorerUiState>::from_event(
            entity, &snapshot,
        ));
    }
}

#[allow(clippy::type_complexity)]
fn project_log_filter_ui(
    pages: Query<
        (
            Entity,
            &ContainerLogFilterState,
            Option<&UiState<ContainerLogFilterUiState>>,
        ),
        Changed<ContainerLogFilterState>,
    >,
    mut commands: Commands,
) {
    for (entity, state, current) in &pages {
        let snapshot = ContainerLogFilterUiState {
            pattern: state.pattern.clone(),
        };
        if current
            .is_some_and(|existing| vmux_ecs::UiStateOps(existing).current() == Some(&snapshot))
        {
            continue;
        }
        commands.trigger(UiStateWrite::<ContainerLogFilterUiState>::from_event(
            entity, &snapshot,
        ));
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};
    use std::task::Wake;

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
    fn http_explorer_parses_raw_http_response_into_page_state() {
        let mut app = App::new();
        app.add_systems(Update, poll_http_tasks);
        let page = app.world_mut().spawn(HttpExplorerState::default()).id();
        let task = bevy_tasks::IoTaskPool::get_or_init(bevy_tasks::TaskPool::new).spawn(async {
            Ok(RawHttpOutput {
                raw: "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n\r\n{\"healthy\":true}"
                    .to_string(),
                elapsed_ms: 18,
            })
        });
        app.world_mut().spawn(HttpExplorerTask {
            page,
            request_id: 0,
            task,
        });
        for _ in 0..20 {
            app.update();
            if app
                .world()
                .get::<HttpExplorerState>(page)
                .and_then(|state| state.status_code)
                .is_some()
            {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let state = app.world().get::<HttpExplorerState>(page).unwrap();
        assert_eq!(state.status_code, Some(200));
        assert!(
            state
                .response_headers
                .contains("Content-Type: application/json")
        );
        assert_eq!(state.response_body, "{\"healthy\":true}");
        assert_eq!(state.elapsed_ms, 18);
    }

    #[test]
    fn raw_http_response_prefers_earliest_lf_header_separator_over_body_crlf() {
        let raw = "HTTP/1.1 200 OK\nContent-Type: text/plain\n\nline1\r\n\r\nline2";
        let (status, head, body) = RawHttpResponse(raw).parse().unwrap();
        assert_eq!(status, 200);
        assert_eq!(head, "HTTP/1.1 200 OK\nContent-Type: text/plain");
        assert_eq!(body, "line1\r\n\r\nline2");
    }

    #[test]
    fn sql_driver_rejects_psql_backslash_meta_commands() {
        let err = ExplorerDriver::run_sql("postgres://localhost/test", "\\! id")
            .err()
            .expect("expected meta-command rejection");
        assert!(err.contains("meta-commands"));
        let err_multiline = ExplorerDriver::run_sql(
            "postgresql://localhost/test",
            "SELECT 1;\n  \\copy t TO PROGRAM 'id'",
        )
        .err()
        .expect("expected multiline meta-command rejection");
        assert!(err_multiline.contains("meta-commands"));
    }

    #[test]
    fn poll_http_tasks_registers_job_wake_on_pending_task() {
        struct CountWake(AtomicUsize);

        impl Wake for CountWake {
            fn wake(self: Arc<Self>) {
                self.0.fetch_add(1, Ordering::SeqCst);
            }
        }

        struct Gate(Arc<Mutex<(bool, Option<Waker>)>>);

        impl Future for Gate {
            type Output = ();

            fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
                let mut state = self.0.lock().unwrap();
                if state.0 {
                    Poll::Ready(())
                } else {
                    state.1 = Some(cx.waker().clone());
                    Poll::Pending
                }
            }
        }

        bevy::tasks::IoTaskPool::get_or_init(|| {
            bevy::tasks::TaskPoolBuilder::new().num_threads(2).build()
        });
        let wakes = Arc::new(CountWake(AtomicUsize::new(0)));
        let mut app = App::new();
        app.add_plugins(ExplorerPlugin)
            .insert_resource(JobWake(Waker::from(Arc::clone(&wakes))));
        let page = app
            .world_mut()
            .spawn(HttpExplorerState {
                request_id: 1,
                loading: true,
                ..Default::default()
            })
            .id();
        let gate = Arc::new(Mutex::new((false, None::<Waker>)));
        let gate_task = Arc::clone(&gate);
        let task = bevy::tasks::IoTaskPool::get().spawn(async move {
            Gate(gate_task).await;
            Ok(RawHttpOutput {
                raw: "HTTP/1.1 200 OK\r\n\r\nok".into(),
                elapsed_ms: 1,
            })
        });
        app.world_mut().spawn(HttpExplorerTask {
            page,
            request_id: 1,
            task,
        });
        app.update();
        wakes.0.store(0, Ordering::SeqCst);
        {
            let mut state = gate.lock().unwrap();
            state.0 = true;
            if let Some(waker) = state.1.take() {
                waker.wake();
            }
        }
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        while wakes.0.load(Ordering::SeqCst) == 0 && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(wakes.0.load(Ordering::SeqCst) > 0);
        app.update();
        assert!(!app.world().get::<HttpExplorerState>(page).unwrap().loading);
    }
}
