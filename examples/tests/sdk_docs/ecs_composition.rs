use bevy_ecs::prelude::*;
use vmux_sdk::prelude::*;

#[derive(Component)]
pub struct Counter;

#[derive(Component)]
pub struct Count(pub i32);

#[derive(Component)]
pub struct Locked;

#[derive(Resource, Default)]
pub struct TotalCount(pub i32);

#[derive(Message, Clone)]
pub struct CreateCounter {
    pub name: String,
}

#[derive(Message, Clone, Copy)]
pub struct UpdateCount {
    pub entity: Entity,
    pub delta: i32,
}

#[derive(Message, Clone, Copy)]
pub struct DeleteCounter {
    pub entity: Entity,
}

#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
enum CounterPhase {
    Handle,
    Project,
}

pub struct CounterPlugin;

impl Plugin for CounterPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<TotalCount>()
            .add_message::<CreateCounter>()
            .add_message::<UpdateCount>()
            .add_message::<DeleteCounter>()
            .configure_sets(
                Update,
                (CounterPhase::Handle, CounterPhase::Project).chain(),
            )
            .add_systems(
                Update,
                (create_counter, update_count, delete_counter).in_set(CounterPhase::Handle),
            )
            .add_systems(Update, project_total.in_set(CounterPhase::Project));
    }
}

fn create_counter(mut requests: MessageReader<CreateCounter>, mut commands: Commands) {
    for req in requests.read() {
        commands.spawn((Counter, Name::new(req.name.clone()), Count(0)));
    }
}

type UnlockedCounter = (With<Counter>, Without<Locked>);

fn update_count(
    mut requests: MessageReader<UpdateCount>,
    mut counters: Query<&mut Count, UnlockedCounter>,
) {
    for req in requests.read() {
        if let Ok(mut count) = counters.get_mut(req.entity) {
            count.0 += req.delta;
        }
    }
}

fn delete_counter(
    mut requests: MessageReader<DeleteCounter>,
    counters: Query<(), With<Counter>>,
    mut commands: Commands,
) {
    for req in requests.read() {
        if counters.contains(req.entity) {
            commands.entity(req.entity).despawn();
        }
    }
}

fn project_total(counters: Query<&Count, With<Counter>>, mut total: ResMut<TotalCount>) {
    total.0 = counters.iter().map(|count| count.0).sum();
}
