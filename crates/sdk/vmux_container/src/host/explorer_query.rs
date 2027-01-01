use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::{OperationBundle, PageMetadata};

use super::explorer::{
    HttpExplorerState, HttpExplorerTask, PendingHttpExplorer, PendingSqlExplorer, SqlExplorerState,
    SqlExplorerTask,
};
use super::{HttpSession, SqlSession};

#[derive(Component, Clone, Debug, PartialEq, Eq)]
struct ExplorerQuerySource(String);

pub(super) struct ExplorerQueryPlugin;

impl Plugin for ExplorerQueryPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, (init_http_from_url, init_sql_from_url));
    }
}

fn init_http_from_url(
    pages: Populated<
        (
            Entity,
            &PageMetadata,
            Option<&HttpExplorerState>,
            Option<&ExplorerQuerySource>,
        ),
        With<HttpSession>,
    >,
    mut commands: Commands,
) {
    for (page, meta, existing, source) in &pages {
        if source.is_some_and(|seen| seen.0 == meta.url) {
            continue;
        }
        let Ok(parsed) = url::Url::parse(&meta.url) else {
            continue;
        };
        let mut target_url = None;
        let mut method = "GET".to_string();
        let mut headers = "Accept: application/json".to_string();
        let mut auto_send = false;
        for (key, value) in parsed.query_pairs() {
            match key.as_ref() {
                "url" if !value.trim().is_empty() => target_url = Some(value.into_owned()),
                "method" if !value.trim().is_empty() => method = value.to_ascii_uppercase(),
                "headers" => headers = value.into_owned(),
                "send" => auto_send = matches!(value.as_ref(), "1" | "true"),
                _ => {}
            }
        }
        let Some(url) = target_url else {
            continue;
        };
        let next_request_id = existing.map_or(1, |state| state.request_id.saturating_add(1));
        let is_safe_auto = auto_send
            && method == "GET"
            && url::Url::parse(&url).ok().is_some_and(|u| {
                u.scheme() == "http"
                    && matches!(u.host_str(), Some("127.0.0.1" | "localhost" | "[::1]"))
            });
        commands.entity(page).insert((
            ExplorerQuerySource(meta.url.clone()),
            HttpExplorerState {
                initialized: true,
                request_id: next_request_id,
                method: method.clone(),
                url: url.clone(),
                headers_text: headers.clone(),
                loading: is_safe_auto,
                ..Default::default()
            },
        ));
        if is_safe_auto {
            commands.spawn((
                OperationBundle::named("explorer.http"),
                HttpExplorerTask {
                    page,
                    request_id: next_request_id,
                },
                PendingHttpExplorer {
                    method,
                    url,
                    headers_text: headers,
                    body: String::new(),
                },
            ));
        }
    }
}

fn init_sql_from_url(
    pages: Populated<
        (
            Entity,
            &PageMetadata,
            Option<&SqlExplorerState>,
            Option<&ExplorerQuerySource>,
        ),
        With<SqlSession>,
    >,
    mut commands: Commands,
) {
    for (page, meta, existing, source) in &pages {
        if source.is_some_and(|seen| seen.0 == meta.url) {
            continue;
        }
        let Ok(parsed) = url::Url::parse(&meta.url) else {
            continue;
        };
        let mut connection = ":memory:".to_string();
        let mut query = None;
        let mut auto_run = false;
        for (key, value) in parsed.query_pairs() {
            match key.as_ref() {
                "connection" if !value.trim().is_empty() => connection = value.into_owned(),
                "query" if !value.trim().is_empty() => query = Some(value.into_owned()),
                "run" => auto_run = matches!(value.as_ref(), "1" | "true"),
                _ => {}
            }
        }
        let Some(query) = query else {
            continue;
        };
        let next_request_id = existing.map_or(1, |state| state.request_id.saturating_add(1));
        let query_upper = query.trim_start().to_ascii_uppercase();
        let readonly_query = query_upper.starts_with("SELECT") || query_upper.starts_with("WITH");
        let safe_sqlite_file = !connection.contains("..")
            && !connection.starts_with("postgres://")
            && !connection.starts_with("postgresql://")
            && (connection.ends_with(".sqlite") || connection.ends_with(".db"));
        let is_safe_auto =
            auto_run && (connection == ":memory:" || (readonly_query && safe_sqlite_file));
        commands.entity(page).insert((
            ExplorerQuerySource(meta.url.clone()),
            SqlExplorerState {
                initialized: true,
                request_id: next_request_id,
                connection: connection.clone(),
                query: query.clone(),
                loading: is_safe_auto,
                ..Default::default()
            },
        ));
        if is_safe_auto {
            commands.spawn((
                OperationBundle::named("explorer.sql"),
                SqlExplorerTask {
                    page,
                    request_id: next_request_id,
                },
                PendingSqlExplorer {
                    connection,
                    query,
                    readonly: true,
                },
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use vmux_test::{Driver, TempDir, TestCorePlugins};

    use super::*;
    use crate::host::explorer::ExplorerPlugin;
    use crate::{
        HttpDraftRequest, HttpSendRequest, HttpTabRequest, LogFilterRequest, SqlDraftRequest,
        SqlRunRequest,
    };

    fn explorer_app() -> App {
        let mut app = App::new();
        app.add_plugins((TestCorePlugins, vmux_job::JobsPlugin, ExplorerPlugin))
            .add_message::<LogFilterRequest>()
            .add_message::<HttpDraftRequest>()
            .add_message::<HttpSendRequest>()
            .add_message::<HttpTabRequest>()
            .add_message::<SqlDraftRequest>()
            .add_message::<SqlRunRequest>();
        app
    }

    #[test]
    fn sql_query_url_auto_executes_on_memory_database() {
        let mut app = explorer_app();
        let non_hosted = app
            .world_mut()
            .spawn(PageMetadata {
                url: "app://sql/?query=SELECT%201%20AS%20ok&run=1".to_string(),
                title: "History Record".to_string(),
                ..Default::default()
            })
            .id();
        let page = app
            .world_mut()
            .spawn((
                SqlSession,
                PageMetadata {
                    url: "app://sql/?query=SELECT%201%20AS%20ok&run=1".to_string(),
                    title: "SQL Explorer".to_string(),
                    ..Default::default()
                },
            ))
            .id();
        Driver(&mut app)
            .drive_until(Duration::from_secs(2), |world| {
                world
                    .get::<SqlExplorerState>(page)
                    .is_some_and(|s| !s.columns.is_empty())
            })
            .unwrap();
        assert!(app.world().get::<SqlExplorerState>(non_hosted).is_none());
        let state = app.world().get::<SqlExplorerState>(page).unwrap();
        assert_eq!(state.columns, vec!["ok"]);
        assert_eq!(state.rows, vec![vec!["1"]]);
    }

    #[test]
    fn sql_query_url_auto_executes_readonly_select_on_sqlite_file_and_blocks_writes() {
        let _ = bevy_tasks::IoTaskPool::get_or_init(bevy_tasks::TaskPool::new);
        let dir = TempDir::new("vmux-sql-ro").unwrap();
        let db = dir.join("metrics.sqlite");
        let conn = rusqlite::Connection::open(&db).unwrap();
        conn.execute("CREATE TABLE t (name TEXT, ms INTEGER)", [])
            .unwrap();
        conn.execute("INSERT INTO t VALUES ('pulse-api', 18)", [])
            .unwrap();
        drop(conn);

        let mut app = explorer_app();
        let encoded_db = db.display().to_string();
        let read_page = app
            .world_mut()
            .spawn((
                SqlSession,
                PageMetadata {
                    url: format!(
                        "app://sql/?connection={encoded_db}&query=SELECT%20name%2C%20ms%20FROM%20t&run=1"
                    ),
                    title: "SQL Explorer".to_string(),
                    ..Default::default()
                },
            ))
            .id();
        let write_page = app
            .world_mut()
            .spawn((
                SqlSession,
                PageMetadata {
                    url: format!(
                        "app://sql/?connection={encoded_db}&query=DELETE%20FROM%20t&run=1"
                    ),
                    title: "SQL Explorer".to_string(),
                    ..Default::default()
                },
            ))
            .id();
        Driver(&mut app)
            .drive_until(Duration::from_secs(2), |world| {
                world
                    .get::<SqlExplorerState>(read_page)
                    .is_some_and(|s| !s.columns.is_empty())
            })
            .unwrap();
        let read_state = app.world().get::<SqlExplorerState>(read_page).unwrap();
        assert_eq!(read_state.columns, vec!["name", "ms"]);
        assert_eq!(read_state.rows, vec![vec!["pulse-api", "18"]]);
        assert_eq!(read_state.tables.len(), 1);
        assert_eq!(read_state.tables[0].name, "t");
        assert_eq!(read_state.tables[0].columns, vec!["name", "ms"]);
        let write_state = app.world().get::<SqlExplorerState>(write_page).unwrap();
        assert!(!write_state.loading);
        assert!(write_state.columns.is_empty());
    }
}
