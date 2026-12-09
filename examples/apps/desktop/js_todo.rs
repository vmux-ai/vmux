use std::net::SocketAddr;

use bevy_ecs::prelude::*;
use vmux_api::{BinEvent, PageReady};
use vmux_sdk::ecs::{UiEvent, UiIpcReady, UiIpcSet, UiPlugin, UiStateWriter, UiSurface};
use vmux_sdk::http::{
    HeaderName, HeaderValue, HttpReply, HttpRequest, HttpResponder, HttpResponse, HttpServer,
    HttpServerBound, HttpServerPlugin, HttpServerSet, Method, StatusCode, UiHttpBridge,
    UiHttpBridgeOps, UiHttpBridgePlugin, UiHttpOutbox,
};
use vmux_sdk::prelude::*;

const INDEX_HTML: &str = include_str!("../../../packages/vmux-js/examples/todo/index.html");
const APP_JS: &str = include_str!("../../../packages/vmux-js/examples/todo/app.js");
const SDK_JS: &str = include_str!("../../../packages/vmux-js/src/index.js");

fn main() {
    let headless = std::env::var_os("VMUX_EXAMPLE_HEADLESS").is_some();
    let addr: SocketAddr = if headless {
        "127.0.0.1:0".parse().unwrap()
    } else {
        std::env::var("VMUX_TODO_ADDR")
            .unwrap_or_else(|_| "127.0.0.1:3030".to_string())
            .parse()
            .unwrap()
    };
    let runner = if headless {
        HeadlessRunnerPlugin::headless()
    } else {
        HeadlessRunnerPlugin::default()
    };

    App::new()
        .insert_resource(HeadlessMode(headless))
        .insert_resource(BindAddress(addr))
        .add_plugins((
            ServerPlugins.set(runner),
            HttpServerPlugin,
            UiHttpBridgePlugin,
            TodoHostPlugin,
        ))
        .add_systems(Update, log_or_exit_on_bind)
        .run();
}

struct TodoHostPlugin;

impl Plugin for TodoHostPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiPlugin::<
            TodoUiState,
            (
                AddTodoEvent,
                ToggleTodoEvent,
                DeleteTodoEvent,
                SetFilterEvent,
                ClearCompletedEvent,
            ),
        >::default())
            .init_resource::<TodoSequence>()
            .init_resource::<TodoFilter>()
            .add_systems(Startup, setup_host)
            .add_observer(on_add_todo)
            .add_observer(on_toggle_todo)
            .add_observer(on_delete_todo)
            .add_observer(on_set_filter)
            .add_observer(on_clear_completed)
            .add_systems(
                Update,
                (
                    serve_assets.in_set(HttpServerSet::Serve),
                    publish_state.after(UiIpcSet::Dispatch),
                ),
            );
    }
}

#[derive(Component, Clone, Debug)]
struct TodoItem {
    id: u64,
    title: String,
    done: bool,
}

#[derive(Resource, Default)]
struct TodoSequence(u64);

#[derive(Resource)]
struct TodoFilter(String);

impl Default for TodoFilter {
    fn default() -> Self {
        Self("all".to_string())
    }
}

#[derive(Resource, Clone, Copy)]
struct HeadlessMode(bool);

#[derive(Resource, Clone, Copy)]
struct BindAddress(SocketAddr);

#[vmux_api::contract(Default, Eq)]
struct TodoItemView {
    id: u64,
    title: String,
    done: bool,
}

#[vmux_api::ui_state(Default, Eq)]
struct TodoUiState {
    items: Vec<TodoItemView>,
    filter: String,
    remaining: usize,
    completed: usize,
}

#[vmux_api::ui_event(Eq)]
struct AddTodoEvent {
    title: String,
}

#[vmux_api::ui_event(Eq)]
struct ToggleTodoEvent {
    id: u64,
}

#[vmux_api::ui_event(Eq)]
struct DeleteTodoEvent {
    id: u64,
}

#[vmux_api::ui_event(Eq)]
struct SetFilterEvent {
    filter: String,
}

#[vmux_api::ui_event(Eq)]
struct ClearCompletedEvent;

fn setup_host(addr: Res<BindAddress>, mut sequence: ResMut<TodoSequence>, mut commands: Commands) {
    let page = commands
        .spawn(
            UiSurface::new(
                "http://127.0.0.1/",
                "Vmux JS Todo",
                &[
                    TodoUiState::PERMISSION,
                    AddTodoEvent::PERMISSION,
                    ToggleTodoEvent::PERMISSION,
                    DeleteTodoEvent::PERMISSION,
                    SetFilterEvent::PERMISSION,
                    ClearCompletedEvent::PERMISSION,
                    PageReady::PERMISSION,
                ],
            )
            .json(),
        )
        .id();
    let bridge = UiHttpBridgeOps::new(page, "http://127.0.0.1/");
    commands.spawn((
        Name::new("JS Todo HTTP Bridge"),
        HttpServer::bind(addr.0),
        bridge,
        UiHttpOutbox::default(),
    ));
    for (title, done) in [
        ("Explore Bevy ECS canonical state", true),
        ("Connect JS UI with @vmux/sdk", false),
        ("Add your own task from the browser", false),
    ] {
        sequence.0 += 1;
        commands.spawn(TodoItem {
            id: sequence.0,
            title: title.to_string(),
            done,
        });
    }
}

fn on_add_todo(
    trigger: On<UiEvent<AddTodoEvent>>,
    mut sequence: ResMut<TodoSequence>,
    mut commands: Commands,
) {
    let title = trigger.event().title.trim();
    if title.is_empty() {
        return;
    }
    sequence.0 += 1;
    commands.spawn(TodoItem {
        id: sequence.0,
        title: title.to_string(),
        done: false,
    });
}

fn on_toggle_todo(trigger: On<UiEvent<ToggleTodoEvent>>, mut items: Query<&mut TodoItem>) {
    let target = trigger.event().id;
    for mut item in &mut items {
        if item.id == target {
            item.done = !item.done;
        }
    }
}

fn on_delete_todo(
    trigger: On<UiEvent<DeleteTodoEvent>>,
    items: Query<(Entity, &TodoItem)>,
    mut commands: Commands,
) {
    let target = trigger.event().id;
    for (entity, item) in &items {
        if item.id == target {
            commands.entity(entity).despawn();
        }
    }
}

fn on_set_filter(trigger: On<UiEvent<SetFilterEvent>>, mut filter: ResMut<TodoFilter>) {
    let next = trigger.event().filter.as_str();
    if matches!(next, "all" | "active" | "done") {
        filter.0 = next.to_string();
    }
}

fn on_clear_completed(
    _: On<UiEvent<ClearCompletedEvent>>,
    items: Query<(Entity, &TodoItem)>,
    mut commands: Commands,
) {
    for (entity, item) in &items {
        if item.done {
            commands.entity(entity).despawn();
        }
    }
}

fn publish_state(
    items: Query<&TodoItem>,
    filter: Res<TodoFilter>,
    pages: Query<Entity, With<UiIpcReady>>,
    mut writer: UiStateWriter<TodoUiState>,
) {
    let mut all: Vec<TodoItemView> = items
        .iter()
        .map(|item| TodoItemView {
            id: item.id,
            title: item.title.clone(),
            done: item.done,
        })
        .collect();
    all.sort_by_key(|item| item.id);
    let remaining = all.iter().filter(|item| !item.done).count();
    let completed = all.len().saturating_sub(remaining);
    let visible: Vec<TodoItemView> = all
        .into_iter()
        .filter(|item| match filter.0.as_str() {
            "active" => !item.done,
            "done" => item.done,
            _ => true,
        })
        .collect();
    let snapshot = TodoUiState {
        items: visible,
        filter: filter.0.clone(),
        remaining,
        completed,
    };
    writer.sync_all(pages, &snapshot);
}

fn serve_assets(
    bridges: Query<&UiHttpBridge>,
    mut requests: Query<(&HttpRequest, &mut HttpResponder)>,
) {
    let bridge = bridges.iter().next();
    let token = bridge
        .map(|bridge| bridge.token.as_str())
        .unwrap_or_default();
    for (request, mut responder) in &mut requests {
        if request.uri.path().starts_with("/__vmux/ui/") {
            continue;
        }
        if bridge.is_some_and(|bridge| !UiHttpBridgeOps(bridge).is_allowed_host(request)) {
            HttpReply(&mut responder).respond(
                HttpResponse::text(StatusCode::FORBIDDEN, "forbidden host").with_header(
                    HeaderName::from_static("x-content-type-options"),
                    HeaderValue::from_static("nosniff"),
                ),
            );
            continue;
        }
        let response = match (request.method.clone(), request.uri.path()) {
            (Method::GET, "/") | (Method::GET, "/index.html") => {
                let html = INDEX_HTML.replace(
                    "<meta charset=\"utf-8\" />",
                    &format!(
                        "<meta charset=\"utf-8\" />\n    <meta name=\"vmux-token\" content=\"{token}\" />"
                    ),
                );
                HttpResponse::html(StatusCode::OK, html)
                    .with_header(
                        HeaderName::from_static("content-security-policy"),
                        HeaderValue::from_static(
                            "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; object-src 'none'; base-uri 'self'; frame-ancestors 'none'",
                        ),
                    )
                    .with_header(
                        HeaderName::from_static("x-frame-options"),
                        HeaderValue::from_static("DENY"),
                    )
                    .with_header(
                        HeaderName::from_static("cache-control"),
                        HeaderValue::from_static("no-store"),
                    )
            }
            (Method::GET, "/app.js") => HttpResponse::new(StatusCode::OK)
                .with_header(
                    HeaderName::from_static("content-type"),
                    HeaderValue::from_static("text/javascript; charset=utf-8"),
                )
                .with_body(APP_JS),
            (Method::GET, "/sdk/index.js") => HttpResponse::new(StatusCode::OK)
                .with_header(
                    HeaderName::from_static("content-type"),
                    HeaderValue::from_static("text/javascript; charset=utf-8"),
                )
                .with_body(SDK_JS),
            _ => HttpResponse::not_found(),
        }
        .with_header(
            HeaderName::from_static("x-content-type-options"),
            HeaderValue::from_static("nosniff"),
        );
        HttpReply(&mut responder).respond(response);
    }
}

fn log_or_exit_on_bind(
    servers: Query<&HttpServerBound, Added<HttpServerBound>>,
    headless: Res<HeadlessMode>,
    mut shutdown: MessageWriter<ShutdownRequest>,
) {
    for bound in &servers {
        println!("Vmux JS Todo App listening on http://{}", bound.0);
        if headless.0 {
            shutdown.write(ShutdownRequest::new(AppExit::Success));
        }
    }
}
