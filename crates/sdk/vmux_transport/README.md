# `vmux_transport`

Authenticated QUIC transport contracts, pairing links, length-prefixed framing, local IPC endpoints, and an ECS-native QUIC server plugin for Vmux clients and hosts.

Part of [`vmux_sdk`](https://crates.io/crates/vmux_sdk) (`MIT OR Apache-2.0`). Built on `quinn`, `rustls`, `rkyv`, and `vmux_task`, `vmux_transport` isolates network I/O onto Tokio worker tasks while projecting peer lifecycle and framed messages into pure Data-Oriented Bevy ECS entities and messages.

## Quickstart

With the `quic-server` feature enabled:

```rust
use bevy_app::{App, Update};
use bevy_ecs::prelude::{IntoScheduleConfigs, MessageReader};
use vmux_transport::quic::server::{
    QuicFrameReceived, QuicPeerConnected, QuicServerPlugin, QuicServerSet,
    TokioRuntimePlugin,
};

fn main() {
    let mut app = App::new();
    app.add_plugins((TokioRuntimePlugin, QuicServerPlugin))
        .add_systems(Update, handle_peers.after(QuicServerSet::Receive));
    app.update();
}

fn handle_peers(
    mut connected: MessageReader<QuicPeerConnected>,
    mut frames: MessageReader<QuicFrameReceived>,
) {
    for peer in connected.read() {
        let _ = peer.peer;
    }
    for frame in frames.read() {
        let _ = (frame.peer, frame.payload.len());
    }
}
```

## Cargo Features

| Feature | Default | Description |
| --- | --- | --- |
| `service` | Yes | Local service IPC, peer credentials, and RPC codecs (`service`, `service_peer`, `service_rpc`) |
| `ecs` | No | Enables `service` plus Bevy ECS service messaging (`ServiceMessagePlugin`, `ServiceRequest`, `ServiceInbound`) |
| `quic-server` | No | Enables the Bevy ECS `quic::server::QuicServerPlugin`, peer entities, framing, and per-IP rate limiting |

When consuming through [`vmux_sdk`](https://crates.io/crates/vmux_sdk), enable `transport` (`vmux_sdk::transport`) and/or `quic-server` (`vmux_sdk::quic`).

## Core ECS & Transport Surface

- **QUIC server (`quic-server`)**: `QuicServerPlugin`, `QuicServerSet::{Accept, Receive, Reap}`, `QuicServer`, `QuicServerBound`, `QuicRuntime`, `QuicPeer`, `QuicPeerConnected`, `QuicPeerDisconnected`, `QuicFrameReceived`, `QuicSendFrame`, `QuicSendRejected`, `QuicFinishStream`, `QuicClosePeer`, `SelfSignedIdentity`, `Trust`.
- **Service ECS bridge (`ecs`, non-iOS)**: `ServiceMessagePlugin<M>`, `ServiceMessageIngressSet`, `ServiceMessageSet`, `ShutdownSet`, `Register`, `ServiceRequest`, `ServiceInbound`, `ServiceConnected`, `ServicePersistent`, `ServiceDetaching`, `Executor`, `Wake`, `Restarting`.
- **Protocol, framing & pairing**: `DeviceId`, `ClientSetup`, `ClientCredential`, `SessionAccepted`, `Accepted`, `CloseCode`, `MessageType`, `Protocol`, `PeerRole`, `RelaySetup`, `QuicEndpointError`, `PairingLink`, `PairingDeepLink`, `PairingWebUrl`, `framing`, `local_endpoint`, `SingleWorkerRuntime`.

## Documentation

- [Framework overview](https://vmux.ai/docs/framework) ([source](https://github.com/vmux-ai/vmux/blob/main/docs/dx/framework.md))
- [Crates, features, and macros reference](https://vmux.ai/docs/framework-reference) ([source](https://github.com/vmux-ai/vmux/blob/main/docs/dx/framework/framework-reference.md))

## License

Dual-licensed under `MIT OR Apache-2.0`.
