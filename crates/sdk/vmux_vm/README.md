# `vmux_vm`

Native Linux virtual machine and container engine runtime for Bevy ECS and standalone host launchers.

Part of the [Vmux Framework](https://vmux.ai/docs/framework) (`MIT OR Apache-2.0`). `vmux_vm` drives a Linux VM lifecycle (`EnginePlugin`) with host-shared directories, network proxy setup, control sockets, and a Docker-compatible container client (`DockerClient`) over local Unix sockets.

## Quickstart

```rust
use bevy_app::{App, Startup, Update};
use bevy_ecs::prelude::{Commands, Query, With};
use vmux_vm::{Engine, EnginePlugin, Failure, Phase, Settings};

fn main() {
    let mut app = App::new();
    app.add_plugins(EnginePlugin)
        .add_systems(Startup, spawn_engine)
        .add_systems(Update, watch_phase);
    app.update();
}

fn spawn_engine(mut commands: Commands) {
    let settings = Settings::new("/var/tmp/vmux-vm", "/workspace");
    commands.spawn((Engine, settings));
}

fn watch_phase(engines: Query<(&Phase, Option<&Failure>), With<Engine>>) {
    for (phase, failure) in &engines {
        let _ = (phase, failure);
    }
}
```

## Cargo Features

| Feature | Default | Description |
| --- | --- | --- |
| *(none)* | — | Ships with `EnginePlugin`, `NativeVm`, `EngineClient`, and `DockerClient` enabled by default (`libloading` added automatically on `macos`/`aarch64`) |

## Core ECS Surface

- **Plugin & standalone runner**: `EnginePlugin`, `NativeVm` (`new`, `run`).
- **Components**: `Engine`, `Phase::{Created, NetworkStarting, DockerStarting, Ready, Stopping, Stopped, Failed}`, `Failure`, `Settings` (`new`, `load`).
- **Resources & environment**: `VmEnvConfig`, `SettingsPaths`, `SettingsIo`.
- **Clients & container types**: `EngineClient`, `Owner`, `Status`, `DockerClient`, `Container`, `DockerCondition`, `DockerDependency`, `DockerPort`, `Executable`, `NetworkProxy`, `ParentWatch`.

## Documentation

- [Framework overview](https://vmux.ai/docs/framework) ([source](https://github.com/vmux-ai/vmux/blob/main/docs/dx/framework.md))
- [Crates, features, and macros reference](https://vmux.ai/docs/framework-reference) ([source](https://github.com/vmux-ai/vmux/blob/main/docs/dx/framework/framework-reference.md))

## License

Dual-licensed under `MIT OR Apache-2.0`.
