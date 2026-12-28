# `vmux_job`

Bounded blocking thread pools, cooperative cancellation groups, and typed Bevy ECS job lifecycles.

Part of [`vmux_sdk`](https://crates.io/crates/vmux_sdk) (`MIT OR Apache-2.0`). `vmux_job` isolates CPU-heavy and subprocess work across bounded `Short`, `Long`, and `Process` lanes, waking the ECS loop via `JobWake` and writing typed outcome components back onto each operation entity.

## Quickstart

```rust
use bevy_app::{App, Startup, Update};
use bevy_ecs::prelude::{Added, Commands, Component, Entity, IntoScheduleConfigs, Query};
use vmux_job::{
    BlockingSubmit, BlockingTaskFailed, BlockingTaskPlugin, JobSet, JobsPlugin, Lane,
};

#[derive(Component)]
struct WordCount(usize);

fn main() {
    let mut app = App::new();
    app.add_plugins((JobsPlugin, BlockingTaskPlugin::<WordCount>::default()))
        .add_systems(Startup, submit_job)
        .add_systems(Update, collect_results.in_set(JobSet::Apply));
    app.update();
}

fn submit_job(mut commands: Commands, mut submit: BlockingSubmit) {
    let entity = commands.spawn_empty().id();
    let _ = submit.try_spawn(entity, Lane::Short, || WordCount(42));
}

fn collect_results(
    done: Query<(Entity, &WordCount), Added<WordCount>>,
    failed: Query<(Entity, &BlockingTaskFailed<WordCount>), Added<BlockingTaskFailed<WordCount>>>,
) {
    for (entity, count) in &done {
        let _ = (entity, count.0);
    }
    for (entity, error) in &failed {
        let _ = (entity, &error.error);
    }
}
```

## Cargo Features

| Feature | Default | Description |
| --- | --- | --- |
| *(none)* | — | Ships with bounded thread pools, `BlockingTaskPlugin`, cancellation groups, and subprocess helpers enabled by default |

When consuming through [`vmux_sdk`](https://crates.io/crates/vmux_sdk), enable the `jobs` feature flag (`vmux_sdk::job`).

## Core ECS Surface

- **Plugins**: `JobsPlugin`, `BlockingTaskPlugin<Out>`.
- **System sets**: `JobSet`.
- **Resources & SystemParams**: `BlockingRuntime`, `JobWake`, `BlockingSubmit`.
- **Components**: `BlockingTaskRunning<Out>`, `BlockingTaskFailed<Out>`, `CancellationGroup`, `JobCapture`.
- **Messages**: `CancelBlockingGroup`.
- **Pool & cancellation primitives**: `Lane::{Short, Long, Process}`, `CancelToken`, `BlockingPool`, `BlockingPools`, `BlockingTask`, `BlockingTaskError`, `SpawnError`, `process`.

## Documentation

- [Framework overview](https://vmux.ai/docs/framework) ([source](https://github.com/vmux-ai/vmux/blob/main/docs/dx/framework.md))
- [Crates, features, and macros reference](https://vmux.ai/docs/framework-reference) ([source](https://github.com/vmux-ai/vmux/blob/main/docs/dx/framework/framework-reference.md))

## License

Dual-licensed under `MIT OR Apache-2.0`.
