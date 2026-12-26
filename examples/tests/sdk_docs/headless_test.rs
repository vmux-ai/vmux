use bevy_ecs::prelude::*;
use dioxus::prelude::*;
use vmux_sdk::ecs::{CreatedAt, Order, UiIpcPlugin, UiIpcSet, UiReceiveRaw};
use vmux_sdk::prelude::*;
use vmux_sdk::time::Clock;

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

#[test]
fn add_todo_event_spawns_item_and_emits_ui_state_headlessly() {
    let mut app = App::new();
    app.insert_resource(Clock::fake(1_760_000_000_000))
        .add_plugins((
            MinimalPlugins,
            UiIpcPlugin,
            FlexPlugin,
            DesktopPlugin::new(
                DesktopConfig::new("Todo")
                    .page(TodoPageView::PAGE)
                    .headless(),
            ),
            TodoPlugin,
        ));
    app.update();

    let page = app
        .world_mut()
        .query_filtered::<Entity, With<HostedPage>>()
        .single(app.world())
        .unwrap();

    app.world_mut().write_message(UiReceiveRaw::from_event(
        page,
        "app://todo/",
        (1, 1, 1),
        &AddTodo {
            title: "Ship v1".into(),
        },
    ));
    app.update();

    let open_todos: Vec<&str> = app
        .world_mut()
        .query_filtered::<&Name, (With<Todo>, Without<Done>)>()
        .iter(app.world())
        .map(Name::as_str)
        .collect();
    assert_eq!(open_todos, vec!["Ship v1"]);
}
