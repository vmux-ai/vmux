# `vmux_time`

Injectable monotonic/wall `Clock`, coalesced ECS deadline scheduler, debouncers, retry backoff, throttling, and rate limiting for pure Data-Oriented Bevy ECS.

Part of [`vmux_sdk`](https://crates.io/crates/vmux_sdk) (`MIT OR Apache-2.0`). `vmux_time` works in both reactive real-time hosts (waking the event loop via `TimeWake` only when the next deadline is due) and deterministic tests via `Clock::fake`.

## Quickstart

```rust
use std::time::Duration;
use bevy_app::{App, Startup};
use bevy_ecs::prelude::{Commands, On, Res};
use vmux_time::{Clock, ClockAdvanced, Deadline, DeadlinePlugin, DeadlineReached, TimePlugin};

struct RefreshTimer;

fn main() {
    let clock = Clock::from(1_700_000_000_000);
    let mut app = App::new();
    app.insert_resource(clock.clone())
        .add_plugins((TimePlugin, DeadlinePlugin::<RefreshTimer>::default()))
        .add_systems(Startup, schedule_refresh)
        .add_observer(on_refresh);

    app.update();
    let _ = ClockAdvanced::from((&clock, Duration::from_secs(2)));
    app.update();
}

fn schedule_refresh(mut commands: Commands, clock: Res<Clock>) {
    commands.spawn(Deadline::<RefreshTimer>::from((&*clock, Duration::from_secs(2))));
}

fn on_refresh(_trigger: On<DeadlineReached<RefreshTimer>>) {}
```

## Cargo Features

| Feature | Default | Description |
| --- | --- | --- |
| *(none)* | — | Ships with `Clock`, deadlines, debounce, retry backoff, throttle, rate limiting, and calendar utilities (including `wasm32` support via `web-time`) |

Included automatically in [`vmux_sdk`](https://crates.io/crates/vmux_sdk)'s default `ecs` feature (`vmux_sdk::time`).

## Core ECS Surface

- **Plugins**: `TimePlugin`, `DeadlinePlugin<T>`, `RateLimitPlugin<K>`.
- **System sets**: `DeadlineSet::{Wake, Fire, Sync}`.
- **Resources**: `Clock` (`real`, `fake`, `fake_at`), `TimeWake`.
- **Components & events**: `Deadline<T>`, `DeadlineReached<T>`, `Debounce<T>`, `RetryBackoff`, `DeadlineScheduler`, `Throttle`, `RateLimiter`, `RateLimiters`.
- **SystemParam**: `DeadlineSync<T>`.
- **Policies & calendar types**: `ClockHandle`, `Instant`, `BackoffPolicy`, `ThrottlePolicy`, `ThrottleDecision`, `Pacer`, `RateLimitPolicy`, `RateLimitDecision`, `calendar::{CivilDate, CivilDateTime, EpochMillis, EpochSecs, Utc, Local}`.

## Documentation

- [Framework overview](https://vmux.ai/docs/framework) ([source](https://github.com/vmux-ai/vmux/blob/main/docs/dx/framework.md))
- [Crates, features, and macros reference](https://vmux.ai/docs/framework-reference) ([source](https://github.com/vmux-ai/vmux/blob/main/docs/dx/framework/framework-reference.md))

## License

Dual-licensed under `MIT OR Apache-2.0`.
