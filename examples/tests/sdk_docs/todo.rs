use dioxus::prelude::*;
use vmux_sdk::ecs::{CreatedAt, Order};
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
}

#[ui_event(Eq)]
pub struct AddTodo {
    pub title: String,
}

pub struct TodoPlugin;

impl Plugin for TodoPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiPlugin::<TodoUiState, AddTodo>::default())
            .add_observer(on_add)
            .add_systems(
                PostUpdate,
                project_state
                    .in_set(FrameSet::Project)
                    .before(UiStateFlushSet),
            );
    }
}

fn on_add(trigger: On<UiEvent<AddTodo>>, all: Query<(), With<Todo>>, mut commands: Commands) {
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

fn project_state(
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
    writer.sync_all(pages, &TodoUiState { items });
}

#[page(url = "app://todo/", title = "Todo", states = [TodoUiState], events = [AddTodo])]
pub fn TodoPageView() -> Element {
    let binding = use_ui_state::<TodoUiState>();
    let state = binding.state.read();
    rsx! {
        ul {
            for row in &state.items {
                li { "{row.title}" }
            }
        }
        button {
            onclick: move |_| {
                let _ = send_ui_event(&AddTodo { title: "Ship v1".into() });
            },
            "Add task"
        }
    }
}
