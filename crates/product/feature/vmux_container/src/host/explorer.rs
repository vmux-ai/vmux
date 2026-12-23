use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::{UiEvent, UiIpcEventPlugin, UiState, UiStatePlugin, UiStateWrite};

use crate::explorer::{ContainerLogFilterRequest, ContainerLogFilterUiState};
use crate::platform::{ContainerPlatform, Host};
pub(super) use http::{HttpExplorerState, HttpExplorerTask};
pub(super) use job::{PendingHttpExplorer, PendingSqlExplorer};
pub(super) use sql::{SqlExplorerState, SqlExplorerTask};

mod http;
mod job;
mod sql;

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum ExplorerSet {
    Poll,
    Project,
}

pub(super) struct ExplorerPlugin;

impl Plugin for ExplorerPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (ExplorerSet::Poll, ExplorerSet::Project)
                .chain()
                .after(vmux_job::JobSet::Collect),
        )
        .add_plugins((
            http::HttpExplorerPlugin,
            sql::SqlExplorerPlugin,
            super::explorer_query::ExplorerQueryPlugin,
        ))
        .add_plugins(UiStatePlugin::<ContainerLogFilterUiState>::default())
        .add_plugins(UiIpcEventPlugin::<(ContainerLogFilterRequest,)>::default())
        .add_observer(on_log_filter)
        .add_systems(Update, project_log_filter_ui.in_set(ExplorerSet::Project));
        Host::register_explorer_ui(app);
    }
}

#[derive(Component, Clone, Default)]
struct ContainerLogFilterState {
    pattern: String,
}

fn on_log_filter(
    trigger: On<UiEvent<ContainerLogFilterRequest>>,
    mut filters: Query<&mut ContainerLogFilterState>,
    mut commands: Commands,
) {
    let page = trigger.event_target();
    let pattern = trigger.event().payload.pattern.clone();
    if let Ok(mut filter) = filters.get_mut(page) {
        filter.pattern = pattern;
    } else {
        commands
            .entity(page)
            .insert(ContainerLogFilterState { pattern });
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
        if current.is_some_and(|existing| existing.retained.as_ref() == Some(&snapshot)) {
            continue;
        }
        commands.trigger(UiStateWrite::<ContainerLogFilterUiState>::from_event(
            entity, &snapshot,
        ));
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::task::{Wake, Waker};

    use vmux_ecs::{JobWake, OperationBundle};

    use super::*;
    use http::RawHttpResponse;
    use job::{HttpExplorerOutcome, RawHttpOutput, SqlExplorerOutcome};

    #[test]
    fn sql_driver_executes_sqlite_queries_and_returns_columns_and_rows() {
        let output = SqlExplorerOutcome::from(PendingSqlExplorer {
            connection: ":memory:".to_string(),
            query: "SELECT 42 AS answer, 'ok' AS status".to_string(),
            readonly: false,
        })
        .0
        .unwrap();
        assert_eq!(output.columns, vec!["answer", "status"]);
        assert_eq!(output.rows, vec![vec!["42", "ok"]]);
        assert!(
            SqlExplorerOutcome::from(PendingSqlExplorer {
                connection: ":memory:".to_string(),
                query: String::new(),
                readonly: false,
            })
            .0
            .is_err()
        );
    }

    #[test]
    fn http_explorer_parses_raw_http_response_into_page_state() {
        let mut app = App::new();
        app.add_plugins((
            vmux_ecs::time::TimePlugin,
            vmux_ecs::OperationPlugin,
            vmux_job::JobsPlugin,
            vmux_ecs::UiIpcPlugin,
            ExplorerPlugin,
        ));
        let page = app.world_mut().spawn(HttpExplorerState::default()).id();
        app.world_mut().spawn((
            HttpExplorerTask {
                page,
                request_id: 0,
            },
            HttpExplorerOutcome(Ok(RawHttpOutput {
                raw: "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n\r\n{\"healthy\":true}"
                    .to_string(),
                elapsed_ms: 18,
            })),
        ));
        app.update();
        let state = app.world().get::<HttpExplorerState>(page).unwrap();
        assert_eq!(state.status_code, Some(200));
        assert!(
            state
                .response_headers
                .contains("Content-Type: application/json")
        );
        assert_eq!(state.response_body, "{\n  \"healthy\": true\n}");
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
        let err = SqlExplorerOutcome::from(PendingSqlExplorer {
            connection: "postgres://localhost/test".to_string(),
            query: "\\! id".to_string(),
            readonly: false,
        })
        .0
        .err()
        .expect("expected meta-command rejection");
        assert!(err.contains("meta-commands"));
        let err_multiline = SqlExplorerOutcome::from(PendingSqlExplorer {
            connection: "postgresql://localhost/test".to_string(),
            query: "SELECT 1;\n  \\copy t TO PROGRAM 'id'".to_string(),
            readonly: false,
        })
        .0
        .err()
        .expect("expected multiline meta-command rejection");
        assert!(err_multiline.contains("meta-commands"));
    }

    #[test]
    fn poll_http_tasks_registers_job_wake_on_pending_task() {
        use bevy_ecs::system::RunSystemOnce;

        struct CountWake(AtomicUsize);

        impl Wake for CountWake {
            fn wake(self: Arc<Self>) {
                self.0.fetch_add(1, Ordering::SeqCst);
            }
        }

        let wakes = Arc::new(CountWake(AtomicUsize::new(0)));
        let mut app = App::new();
        app.add_plugins((
            vmux_ecs::time::TimePlugin,
            vmux_ecs::OperationPlugin,
            vmux_job::JobsPlugin,
            vmux_ecs::UiIpcPlugin,
            ExplorerPlugin,
        ))
        .insert_resource(JobWake(Waker::from(Arc::clone(&wakes))));
        let page = app
            .world_mut()
            .spawn(HttpExplorerState {
                request_id: 1,
                loading: true,
                ..Default::default()
            })
            .id();
        let gate = Arc::new(std::sync::Barrier::new(2));
        let gate_for_system = Arc::clone(&gate);
        let task_entity = app
            .world_mut()
            .spawn((
                OperationBundle::named("explorer.http"),
                HttpExplorerTask {
                    page,
                    request_id: 1,
                },
            ))
            .id();
        app.world_mut()
            .run_system_once(move |mut submit: vmux_job::BlockingSubmit| {
                let gate_worker = Arc::clone(&gate_for_system);
                assert!(submit.spawn(task_entity, vmux_job::Lane::Process, move || {
                    gate_worker.wait();
                    HttpExplorerOutcome(Ok(RawHttpOutput {
                        raw: "HTTP/1.1 200 OK\r\n\r\nok".into(),
                        elapsed_ms: 1,
                    }))
                },));
            })
            .unwrap();
        app.update();
        assert!(app.world().get::<HttpExplorerState>(page).unwrap().loading);
        wakes.0.store(0, Ordering::SeqCst);
        gate.wait();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        while wakes.0.load(Ordering::SeqCst) == 0 && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(wakes.0.load(Ordering::SeqCst) > 0);
        app.update();
        let state = app.world().get::<HttpExplorerState>(page).unwrap();
        assert!(!state.loading);
        assert_eq!(state.status_code, Some(200));
        assert_eq!(state.response_body, "ok");
    }
}
