use std::fmt;
use std::sync::Arc;
use std::task::Wake;

use bevy_app::{App, Plugin, PluginGroup, PluginGroupBuilder, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;

#[derive(Component, Default)]
struct Counter(u32);

impl Counter {
    const INITIAL: u32 = 0;

    fn new(value: u32) -> Self {
        Self(value)
    }

    fn with_offset(mut self, delta: u32) -> Self {
        self.0 += delta;
        self
    }

    fn checked(value: i32) -> Option<Self> {
        u32::try_from(value).ok().map(Self)
    }

    fn bundle(label: impl Into<String>, value: u32) -> impl Bundle {
        (Name::new(label.into()), Self(value))
    }
}

impl From<u32> for Counter {
    fn from(value: u32) -> Self {
        Self(value)
    }
}

impl TryFrom<i32> for Counter {
    type Error = &'static str;

    fn try_from(value: i32) -> Result<Self, Self::Error> {
        u32::try_from(value)
            .map(Self)
            .map_err(|_| "negative counter")
    }
}

impl fmt::Display for Counter {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}", self.0)
    }
}

#[derive(Resource, Default)]
struct Guard(u32);

impl Drop for Guard {
    fn drop(&mut self) {}
}

struct SignalWake;

impl Wake for SignalWake {
    fn wake(self: Arc<Self>) {}
}

#[derive(SystemParam)]
struct CounterAccess<'w, 's> {
    counters: Query<'w, 's, &'static mut Counter>,
}

impl CounterAccess<'_, '_> {
    fn bump_all(&mut self) {
        for mut counter in &mut self.counters {
            counter.0 += 1;
        }
    }
}

struct CounterDisplay<'a>(&'a Counter);

impl<'a> CounterDisplay<'a> {
    fn new(counter: &'a Counter) -> Self {
        Self(counter)
    }
}

impl fmt::Display for CounterDisplay<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}", self.0.0)
    }
}

struct CounterConversion<'a>(&'a Counter);

impl From<CounterConversion<'_>> for u32 {
    fn from(value: CounterConversion<'_>) -> Self {
        value.0.0
    }
}

struct CounterCursor<'a> {
    counter: &'a Counter,
    step: u32,
}

impl CounterCursor<'_> {
    fn next_value(&self) -> u32 {
        self.counter.0 + self.step
    }
}

struct PlainData(u32);

struct PlainView<'a>(&'a PlainData);

impl PlainView<'_> {
    fn doubled(&self) -> u32 {
        self.0.0 * 2
    }
}

fn step(mut access: CounterAccess, _guard: Res<Guard>, mut commands: Commands) {
    let _ = Counter::INITIAL;
    let counter = Counter::new(1).with_offset(2);
    let _ = format!("{}", CounterDisplay::new(&counter));
    let _ = u32::from(CounterConversion(&counter));
    let _ = CounterCursor {
        counter: &counter,
        step: 1,
    }
    .next_value();
    let plain = PlainData(3);
    let _ = PlainView(&plain).doubled();
    let _ = Counter::checked(3);
    commands.spawn(Counter::bundle("counter", 4));
    let _ = Counter::from(1);
    let _ = Counter::try_from(2);
    access.bump_all();
}

pub struct DemoPlugin;

impl Plugin for DemoPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Guard>().add_systems(Update, step);
    }
}

pub struct DemoGroup;

impl PluginGroup for DemoGroup {
    fn build(self) -> PluginGroupBuilder {
        PluginGroupBuilder::start::<Self>().add(DemoPlugin)
    }
}

fn main() {
    let _ = Arc::new(SignalWake);
    let mut app = App::new();
    app.add_plugins(DemoGroup);
}
