use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;

#[derive(Component)]
struct Counter(u32);

impl Counter {
    fn increment(&mut self) {
        self.0 += 1;
    }
}

#[derive(Resource)]
struct Settings {
    limit: u32,
}

impl Settings {
    fn is_over(&self, value: u32) -> bool {
        value > self.limit
    }
}

#[derive(Message)]
struct ResetRequest {
    reason: String,
}

impl ResetRequest {
    fn label(&self) -> &str {
        &self.reason
    }
}

#[derive(EntityEvent)]
struct Clicked {
    #[event_target]
    entity: Entity,
}

impl Clicked {
    fn target(&self) -> Entity {
        self.entity
    }
}

struct CounterOps<'a>(&'a Counter);

impl CounterOps<'_> {
    fn is_zero(&self) -> bool {
        self.0.0 == 0
    }
}

struct SettingsView<'a> {
    settings: &'a Settings,
    counter: &'a Counter,
}

impl SettingsView<'_> {
    fn ok(&self) -> bool {
        self.counter.0 < self.settings.limit
    }
}

fn tick(
    mut counters: Query<(Entity, &mut Counter)>,
    settings: Res<Settings>,
    mut resets: MessageReader<ResetRequest>,
    mut commands: Commands,
) {
    for reset in resets.read() {
        let _ = reset.label();
    }
    for (entity, mut counter) in &mut counters {
        counter.increment();
        let _ = CounterOps(&counter).is_zero();
        let _ = SettingsView {
            settings: &settings,
            counter: &counter,
        }
        .ok();
        if settings.is_over(counter.0) {
            commands.trigger(Clicked { entity });
        }
    }
}

fn on_click(trigger: On<Clicked>) {
    let _ = trigger.event().target();
}

struct DemoPlugin;

impl Plugin for DemoPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(Settings { limit: 10 })
            .add_message::<ResetRequest>()
            .add_observer(on_click)
            .add_systems(Update, tick);
    }
}

fn main() {
    let mut app = App::new();
    app.add_plugins(DemoPlugin);
}
