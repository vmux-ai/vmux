use vmux_sdk::prelude::*;

#[derive(Component)]
pub struct Todo;

#[derive(Component)]
pub struct Done;

#[derive(Resource, Default)]
pub struct TodoStats {
    pub open: usize,
    pub done: usize,
}

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TodoPhase {
    Intake,
    Sync,
    Project,
}

pub struct TodoPlugin;

impl Plugin for TodoPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (
                TodoPhase::Intake.in_set(FrameSet::Input),
                TodoPhase::Sync.in_set(FrameSet::Sync),
                TodoPhase::Project.in_set(FrameSet::Reconcile),
            ),
        )
        .add_plugins((sync::TodoSyncPlugin, metrics::TodoMetricsPlugin));
    }
}

mod sync {
    use vmux_sdk::prelude::*;

    use super::{Todo, TodoPhase};

    #[derive(Message, Clone)]
    pub struct ImportTodo {
        pub title: String,
    }

    pub struct TodoSyncPlugin;

    impl Plugin for TodoSyncPlugin {
        fn build(&self, app: &mut App) {
            app.add_message::<ImportTodo>()
                .add_systems(Update, intake_todos.in_set(TodoPhase::Intake));
        }
    }

    fn intake_todos(mut incoming: MessageReader<ImportTodo>, mut commands: Commands) {
        for req in incoming.read() {
            commands.spawn((Todo, Name::new(req.title.clone())));
        }
    }
}

mod metrics {
    use vmux_sdk::prelude::*;

    use super::{Done, Todo, TodoPhase, TodoStats};

    pub struct TodoMetricsPlugin;

    impl Plugin for TodoMetricsPlugin {
        fn build(&self, app: &mut App) {
            app.init_resource::<TodoStats>()
                .add_systems(Update, project_stats.in_set(TodoPhase::Project));
        }
    }

    fn project_stats(todos: Query<Has<Done>, With<Todo>>, mut stats: ResMut<TodoStats>) {
        let mut open = 0;
        let mut done = 0;
        for is_done in &todos {
            if is_done {
                done += 1;
            } else {
                open += 1;
            }
        }
        stats.open = open;
        stats.done = done;
    }
}
