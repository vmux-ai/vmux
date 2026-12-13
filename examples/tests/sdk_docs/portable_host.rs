use bevy_ecs::prelude::*;
use dioxus::prelude::*;
use vmux_sdk::ecs::{CreatedAt, Order, UiIpcSet};
use vmux_sdk::prelude::*;

#[derive(Component)]
pub struct Todo;

#[derive(Component)]
pub struct Done;

#[ui_state(Default, Eq)]
pub struct TodoUiState {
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
            .add_observer(on_add_todo)
            .add_systems(Update, project_todo_state.after(UiIpcSet::Dispatch));
    }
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
    open: Query<(), (With<Todo>, Without<Done>)>,
    pages: Query<Entity, With<UiIpcReady>>,
    mut writer: UiStateWriter<TodoUiState>,
) {
    writer.sync_all(
        pages,
        &TodoUiState {
            remaining: open.iter().count(),
        },
    );
}

#[page(url = "app://todo/", title = "Todo", states = [TodoUiState], events = [AddTodo])]
pub fn TodoPageView() -> Element {
    let state = use_ui_state::<TodoUiState>().state;
    rsx! {
        p { "Remaining: {state.read().remaining}" }
    }
}

pub fn run_local_desktop() {
    let config = WindowHostConfig::new("Todo")
        .size(960, 640)
        .page_of::<TodoPageView>();
    App::new()
        .add_plugins((
            DefaultPlugins.set(WindowHostPlugin::new(config)),
            TodoPlugin,
        ))
        .run();
}

pub fn run_mobile() {
    let config = MobileHostConfig::new("Todo").page_of::<TodoPageView>();
    App::new()
        .add_plugins((MobilePlugins.set(MobileHostPlugin::new(config)), TodoPlugin))
        .run();
}

pub fn run_cloud_host() {
    App::new().add_plugins((ServerPlugins, TodoPlugin)).run();
}
