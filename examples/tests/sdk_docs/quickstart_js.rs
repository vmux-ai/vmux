use std::net::SocketAddr;

use bevy_ecs::prelude::*;
use vmux_sdk::ecs::{CreatedAt, Order, UiIpcSet};
use vmux_sdk::prelude::*;

#[derive(Component)]
pub struct Todo;

#[derive(Component)]
pub struct Done;

#[contract(Default, Eq)]
pub struct TodoRow {
    pub title: String,
    pub done: bool,
}

#[ui_state(Default, Eq)]
pub struct TodoUiState {
    pub items: Vec<TodoRow>,
    pub remaining: usize,
}

#[ui_event(Eq)]
pub struct AddTodo {
    pub title: String,
}

pub struct TodoPlugin;

impl Plugin for TodoPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiPlugin::<TodoUiState, AddTodo>::default())
            .add_systems(Startup, setup_host)
            .add_observer(on_add_todo)
            .add_systems(Update, project_todo_state.after(UiIpcSet::Dispatch));
    }
}

fn setup_host(mut commands: Commands) {
    let addr: SocketAddr = "127.0.0.1:3030".parse().unwrap();
    let page = commands
        .spawn(
            UiSurface::new(
                "http://127.0.0.1/",
                "Vmux JS Todo",
                &[TodoUiState::PERMISSION, AddTodo::PERMISSION],
            )
            .json(),
        )
        .id();
    let bridge = UiHttpBridgeOps::new(page, "http://127.0.0.1/");
    commands.spawn((
        Name::new("Todo HTTP Bridge"),
        HttpServer::bind(addr),
        bridge,
        UiHttpOutbox::default(),
    ));
}

fn on_add_todo(trigger: On<UiEvent<AddTodo>>, all: Query<(), With<Todo>>, mut commands: Commands) {
    let title = trigger.event().title.trim();
    if title.is_empty() {
        return;
    }
    commands.spawn((
        Todo,
        Name::new(title.to_string()),
        Order(all.iter().count() as u32),
        CreatedAt::default(),
    ));
}

fn project_todo_state(
    todos: Query<(&Name, &Order, Has<Done>), With<Todo>>,
    pages: Query<Entity, With<UiIpcReady>>,
    mut writer: UiStateWriter<TodoUiState>,
) {
    let mut ordered: Vec<(u32, TodoRow)> = todos
        .iter()
        .map(|(name, order, done)| {
            (
                order.0,
                TodoRow {
                    title: name.as_str().to_string(),
                    done,
                },
            )
        })
        .collect();
    ordered.sort_by_key(|(order, _)| *order);
    let items: Vec<TodoRow> = ordered.into_iter().map(|(_, row)| row).collect();
    let remaining = items.iter().filter(|row| !row.done).count();
    writer.sync_all(pages, &TodoUiState { items, remaining });
}

pub fn main() {
    App::new()
        .add_plugins((ServerPlugins, UiHttpBridgePlugin, TodoPlugin))
        .run();
}
