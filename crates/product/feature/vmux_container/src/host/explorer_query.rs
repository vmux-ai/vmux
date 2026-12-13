use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::page::HostsPage;
use vmux_ecs::{JobWake, PageMetadata};

use crate::driver::explorer::ExplorerDriver;

use super::explorer::{HttpExplorerState, HttpExplorerTask, SqlExplorerState, SqlExplorerTask};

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
            let waker = vmux_ecs::JobWakeOps::optional_waker(wake.as_deref());
            let task = bevy_tasks::IoTaskPool::get().spawn(async move {
                let result = ExplorerDriver::send_http(&method, &url, &headers, "");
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
        let is_safe_auto = auto_run && connection == ":memory:";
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
            let waker = vmux_ecs::JobWakeOps::optional_waker(wake.as_deref());
            let task = bevy_tasks::IoTaskPool::get().spawn(async move {
                let result = ExplorerDriver::run_sql(&connection, &query);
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
        app.add_plugins(ExplorerPlugin);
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
}
