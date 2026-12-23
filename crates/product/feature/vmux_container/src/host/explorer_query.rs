use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::page::HostsPage;
use vmux_ecs::{JobWake, PageMetadata};
use vmux_job::Job;

use super::explorer::{
    HttpExplorerJob, HttpExplorerState, HttpExplorerTask, SqlExplorerJob, SqlExplorerState,
    SqlExplorerTask,
};

#[derive(Component, Clone, Debug, PartialEq, Eq)]
struct ExplorerQuerySource(String);

type HttpExplorerPages<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static PageMetadata,
        Option<&'static HttpExplorerState>,
        Option<&'static ExplorerQuerySource>,
    ),
    With<HostsPage>,
>;

type SqlExplorerPages<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static PageMetadata,
        Option<&'static SqlExplorerState>,
        Option<&'static ExplorerQuerySource>,
    ),
    With<HostsPage>,
>;

pub(super) struct ExplorerQueryPlugin;

impl Plugin for ExplorerQueryPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, (init_http_from_url, init_sql_from_url));
    }
}

fn init_http_from_url(
    pages: HttpExplorerPages,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (page, meta, existing, source) in &pages {
        if source.is_some_and(|seen| seen.0 == meta.url) {
            continue;
        }
        let Ok(parsed) = url::Url::parse(&meta.url) else {
            continue;
        };
        if parsed.scheme() != "vmux" || parsed.host_str() != Some("http") {
            continue;
        }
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
            let waker = wake.as_deref().map(|wake: &JobWake| wake.0.clone());
            let task = bevy_tasks::IoTaskPool::get().spawn(async move {
                let result = HttpExplorerJob {
                    method,
                    url,
                    headers_text: headers,
                    body: String::new(),
                }
                .run();
                if let Some(waker) = waker {
                    waker.wake();
                }
                result
            });
            commands.spawn(HttpExplorerTask {
                page,
                request_id: next_request_id,
                task,
            });
        }
    }
}

fn init_sql_from_url(pages: SqlExplorerPages, wake: Option<Res<JobWake>>, mut commands: Commands) {
    for (page, meta, existing, source) in &pages {
        if source.is_some_and(|seen| seen.0 == meta.url) {
            continue;
        }
        let Ok(parsed) = url::Url::parse(&meta.url) else {
            continue;
        };
        if parsed.scheme() != "vmux" || parsed.host_str() != Some("sql") {
            continue;
        }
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
            let waker = wake.as_deref().map(|wake: &JobWake| wake.0.clone());
            let task = bevy_tasks::IoTaskPool::get().spawn(async move {
                let result = SqlExplorerJob {
                    connection,
                    query,
                    readonly: true,
                }
                .run();
                if let Some(waker) = waker {
                    waker.wake();
                }
                result
            });
            commands.spawn(SqlExplorerTask {
                page,
                request_id: next_request_id,
                task,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::explorer::ExplorerPlugin;

    #[test]
    fn sql_query_url_auto_executes_on_memory_database() {
        let _ = bevy_tasks::IoTaskPool::get_or_init(bevy_tasks::TaskPool::new);
        let mut app = App::new();
        app.add_plugins((vmux_ecs::UiIpcPlugin, ExplorerPlugin));
        let non_hosted = app
            .world_mut()
            .spawn(PageMetadata {
                url: "vmux://sql/?query=SELECT%201%20AS%20ok&run=1".to_string(),
                title: "History Record".to_string(),
                ..Default::default()
            })
            .id();
        let page = app
            .world_mut()
            .spawn((
                HostsPage,
                PageMetadata {
                    url: "vmux://sql/?query=SELECT%201%20AS%20ok&run=1".to_string(),
                    title: "SQL Explorer".to_string(),
                    ..Default::default()
                },
            ))
            .id();
        for _ in 0..40 {
            app.update();
            if app
                .world()
                .get::<SqlExplorerState>(page)
                .is_some_and(|s| !s.columns.is_empty())
            {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(app.world().get::<SqlExplorerState>(non_hosted).is_none());
        let state = app.world().get::<SqlExplorerState>(page).unwrap();
        assert_eq!(state.columns, vec!["ok"]);
        assert_eq!(state.rows, vec![vec!["1"]]);
    }

    #[test]
    fn sql_query_url_auto_executes_readonly_select_on_sqlite_file_and_blocks_writes() {
        let _ = bevy_tasks::IoTaskPool::get_or_init(bevy_tasks::TaskPool::new);
        let dir = std::env::temp_dir().join(format!("vmux-sql-ro-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let db = dir.join("metrics.sqlite");
        let _ = std::fs::remove_file(&db);
        let conn = rusqlite::Connection::open(&db).unwrap();
        conn.execute("CREATE TABLE t (name TEXT, ms INTEGER)", [])
            .unwrap();
        conn.execute("INSERT INTO t VALUES ('pulse-api', 18)", [])
            .unwrap();
        drop(conn);

        let mut app = App::new();
        app.add_plugins((vmux_ecs::UiIpcPlugin, ExplorerPlugin));
        let encoded_db = db.display().to_string();
        let read_page = app
            .world_mut()
            .spawn((
                HostsPage,
                PageMetadata {
                    url: format!(
                        "vmux://sql/?connection={encoded_db}&query=SELECT%20name%2C%20ms%20FROM%20t&run=1"
                    ),
                    title: "SQL Explorer".to_string(),
                    ..Default::default()
                },
            ))
            .id();
        let write_page = app
            .world_mut()
            .spawn((
                HostsPage,
                PageMetadata {
                    url: format!(
                        "vmux://sql/?connection={encoded_db}&query=DELETE%20FROM%20t&run=1"
                    ),
                    title: "SQL Explorer".to_string(),
                    ..Default::default()
                },
            ))
            .id();
        for _ in 0..40 {
            app.update();
            if app
                .world()
                .get::<SqlExplorerState>(read_page)
                .is_some_and(|s| !s.columns.is_empty())
            {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let read_state = app.world().get::<SqlExplorerState>(read_page).unwrap();
        assert_eq!(read_state.columns, vec!["name", "ms"]);
        assert_eq!(read_state.rows, vec![vec!["pulse-api", "18"]]);
        assert_eq!(read_state.tables.len(), 1);
        assert_eq!(read_state.tables[0].name, "t");
        assert_eq!(read_state.tables[0].columns, vec!["name", "ms"]);
        let write_state = app.world().get::<SqlExplorerState>(write_page).unwrap();
        assert!(!write_state.loading);
        assert!(write_state.columns.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
