use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_sdk::prelude::*;

#[derive(Component)]
pub struct Counter;

#[derive(Component)]
pub struct Locked;

#[derive(Message, Clone, Copy)]
pub struct ToggleLock {
    pub entity: Entity,
}

#[derive(SystemParam)]
struct CounterLocks<'w, 's> {
    counters: Query<'w, 's, Has<Locked>, With<Counter>>,
    commands: Commands<'w, 's>,
}

impl CounterLocks<'_, '_> {
    fn toggle(&mut self, target: Entity) -> bool {
        let Ok(is_locked) = self.counters.get(target) else {
            return false;
        };
        if is_locked {
            self.commands.entity(target).remove::<Locked>();
        } else {
            self.commands.entity(target).insert(Locked);
        }
        true
    }
}

pub struct CounterLockPlugin;

impl Plugin for CounterLockPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<ToggleLock>()
            .add_systems(Update, toggle_locks);
    }
}

fn toggle_locks(mut events: MessageReader<ToggleLock>, mut locks: CounterLocks) {
    for ev in events.read() {
        locks.toggle(ev.entity);
    }
}
