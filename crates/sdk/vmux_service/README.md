# vmux_service

Headless Bevy ECS background service daemon, local IPC client runtime, remote QUIC relay/pairing authorization store, and CLI command handlers.

## Features

- `host` (default): Full service client, daemon server, CLI command handlers, OS service registration (launchd / SMAppService, systemd user unit, Windows Run key), and remote QUIC authorization/pairing runtime. Zero UI, windowing, or browser dependencies.

## Usage

Register `ServicePlugin` to select client, daemon, or CLI roles:

```rust,ignore
app.add_plugins(vmux_service::ServicePlugin::default());
app.add_plugins(vmux_service::ServicePlugin { client: false, daemon: true, ..Default::default() });
app.add_plugins(vmux_service::ServicePlugin { client: false, cli: true, ..Default::default() });
```
