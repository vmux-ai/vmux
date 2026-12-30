# `vmux_deeplink`

Declarative custom URL schemes, file associations, single-instance deep-link routing, and OS packaging manifest builders for pure Data-Oriented Bevy ECS.

Part of [`vmux_sdk`](https://crates.io/crates/vmux_sdk) (`MIT OR Apache-2.0`). Any plugin can declare `UrlScheme` or `FileAssociation` entities independently; `DeepLinkPlugin` ingests startup `argv`, OS launch callbacks, and single-instance IPC deliveries via `vmux_ecs::channel` and routes validated matches to `DeepLinkOpened` or `DeepLinkRejected`.

## Quickstart

```rust
use bevy_app::{App, Startup, Update};
use bevy_ecs::prelude::{Commands, IntoScheduleConfigs, MessageReader, MessageWriter};
use vmux_deeplink::{
    DeepLinkOpened, DeepLinkPlugin, DeepLinkReceived, DeepLinkSet, DeepLinkSource,
    SchemeRole, UrlScheme,
};

fn main() {
    let mut app = App::new();
    app.add_plugins(DeepLinkPlugin::default())
        .add_systems(Startup, register_scheme)
        .add_systems(Update, on_opened.after(DeepLinkSet::Route));
    app.update();
}

fn register_scheme(mut commands: Commands, mut incoming: MessageWriter<DeepLinkReceived>) {
    let scheme = UrlScheme::try_from(("myapp", SchemeRole::Editor)).expect("valid scheme");
    commands.spawn(scheme);
    incoming.write(DeepLinkReceived {
        raw: "myapp://open/doc?id=42".into(),
        source: DeepLinkSource::SingleInstanceIpc,
    });
}

fn on_opened(mut opened: MessageReader<DeepLinkOpened>) {
    for event in opened.read() {
        let _ = (&event.target, event.matched_entity, event.source);
    }
}
```

## Cargo Features

| Feature | Default | Description |
| --- | --- | --- |
| *(none)* | — | Ships with URL scheme/file association routing, platform argv ingestion, `vmux_ecs::channel` handoff, and OS manifest builders enabled by default |

When consuming through [`vmux_sdk`](https://crates.io/crates/vmux_sdk), enable the `deeplink` feature flag (`vmux_sdk::deeplink`).

## Core ECS Surface

- **Plugin**: `DeepLinkPlugin` (`DeepLinkPlugin { read_startup_argv }`).
- **System sets**: `DeepLinkSet::{Ingest, Route}`.
- **Components**: `UrlScheme`, `FileAssociation`.
- **Messages**: `ArgvReceived`, `DeepLinkReceived`, `DeepLinkOpened`, `DeepLinkRejected`.
- **Channel handoff**: `AsyncChannel`, `ChannelSender`, `MessageSender`.
- **Domain & manifest types**: `SchemeRole`, `FileAssociationSpec`, `DeepLinkSource`, `DeepLinkTarget`, `DeepLinkError`, `MacosPlistEntry`, `LinuxDesktopMimeTypes`, `WindowsRegistryEntry`, `WindowsRegistryManifest`.

## Documentation

- [Framework overview](https://vmux.ai/docs/framework) ([source](https://github.com/vmux-ai/vmux/blob/main/docs/dx/framework.md))
- [Crates, features, and macros reference](https://vmux.ai/docs/framework-reference) ([source](https://github.com/vmux-ai/vmux/blob/main/docs/dx/framework/framework-reference.md))

## License

Dual-licensed under `MIT OR Apache-2.0`.
