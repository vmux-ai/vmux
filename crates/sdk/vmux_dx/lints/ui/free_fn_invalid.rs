use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;

#[derive(Component)]
struct Counter(u32);

fn helper_add(value: u32) -> u32 {
    value + 1
}

pub fn exported_helper(value: u32) -> u32 {
    helper_add(value)
}

fn tick(mut counters: Query<&mut Counter>) {
    for mut counter in &mut counters {
        counter.0 = exported_helper(counter.0);
    }
}

struct DemoPlugin;

impl Plugin for DemoPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, tick);
    }
}

fn main() {
    let mut app = App::new();
    app.add_plugins(DemoPlugin);
}
