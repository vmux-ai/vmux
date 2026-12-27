# `vmux_test`

Deterministic headless Bevy ECS and UI surface testing harness for Vmux Framework.

Part of [`vmux_sdk`](https://crates.io/crates/vmux_sdk) (`MIT OR Apache-2.0`). `vmux_test` pairs a controllable fake `Clock`, schedule ambiguity checks, entity leak assertions, message/event/UI-state recorders, temporary directories, and an in-memory `TestPage` IPC transport so plugins can be tested end to end without launching a GUI window.

## Quickstart

```rust
use std::time::Duration;
use bevy_app::{App, Plugin};
use vmux_test::{FakeClockPlugin, TestApp};

struct DemoPlugin;

impl Plugin for DemoPlugin {
    fn build(&self, _app: &mut App) {}
}

fn run_test() {
    let mut app = TestApp::new(FakeClockPlugin::DEFAULT_UNIX_MILLIS)
        .with_plugin(DemoPlugin);
    app.update_n(2);
    app.advance(Duration::from_secs(5));
    app.assert_no_leaks(3, |world_app| {
        world_app.update();
    });
}
```

## Cargo Features

| Feature | Default | Description |
| --- | --- | --- |
| `http-bridge` | No | Enables `TestHttpApp` and `TestHttpBridge` for testing `vmux_http` UI bridge sessions |

When consuming through [`vmux_sdk`](https://crates.io/crates/vmux_sdk), enable the `test-harness` feature flag (`vmux_sdk::test`).

## Core ECS Surface

- **Harness & drivers**: `TestApp`, `TestDriver`, `TestPageHandle`, `TestHarnessError`, `TestHttpApp` (`http-bridge`), `TestHttpBridge` (`http-bridge`).
- **Plugins & plugin groups**: `TestCorePlugins`, `TestPagePlugin`, `FakeClockPlugin`, `ScheduleAmbiguityPlugin`, `EventRecorderPlugin`, `MessageRecorderPlugin`, `UiStateRecorderPlugin`, `TempDirPlugin`.
- **Components & assertions**: `TestPage`, `TestPageReject`, `RecordedEmit`, `RecordedUiState`, `EntityLeakAssertion`, `EntityLeakCheck`, `ScheduleAmbiguityReport`.
- **Fixtures & mocks**: `MockHttpServer`, `MockHttpRequests`, `TempDirEnvironment`, `TestTempDir`, `TestJobWake`.

## Documentation

- [Framework overview](https://vmux.ai/docs/framework) ([source](https://github.com/vmux-ai/vmux/blob/main/docs/dx/framework.md))
- [Crates, features, and macros reference](https://vmux.ai/docs/framework-reference) ([source](https://github.com/vmux-ai/vmux/blob/main/docs/dx/framework/framework-reference.md))

## License

Dual-licensed under `MIT OR Apache-2.0`.
