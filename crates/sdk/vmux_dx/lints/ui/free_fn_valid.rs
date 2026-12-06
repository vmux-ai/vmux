use bevy_app::{App, Plugin, Update};
use bevy_ecs::lifecycle::HookContext;
use bevy_ecs::prelude::*;
use bevy_ecs::world::DeferredWorld;

#[derive(Component)]
#[component(on_remove = on_counter_remove)]
struct Counter(u32);

#[derive(EntityEvent)]
struct Clicked {
    #[event_target]
    entity: Entity,
}

fn on_counter_remove(_world: DeferredWorld, _context: HookContext) {}

fn tick(mut counters: Query<(Entity, &mut Counter)>, mut commands: Commands) {
    for (entity, mut counter) in &mut counters {
        counter.0 += 1;
        commands.trigger(Clicked { entity });
    }
}

fn on_click(_trigger: On<Clicked>) {}

struct DemoPlugin;

impl Plugin for DemoPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(on_click).add_systems(Update, tick);
    }
}

fn main() {
    let mut app = App::new();
    app.add_plugins(DemoPlugin);
}
