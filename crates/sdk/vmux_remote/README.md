# vmux_remote

Headless Bevy ECS remote-admission flag evaluation, host pairing lifecycle, and authorized-device management.

## Features

- Default (`host`): Includes `remote.live` feature-flag admission plus the host remote-access runtime, pairing visibility/polling, device revocation, and relay credential sync via `vmux_transport::service_contract`.
- `--no-default-features`: Domain-only `remote.live` feature-flag declaration and evaluation without host runtime dependencies.

## Usage

Register `RemotePlugin` with `host: true` (default) for full host access management, or `host: false` for domain-only flag admission:

```rust,ignore
app.add_plugins(vmux_remote::RemotePlugin::default());
app.add_plugins(vmux_remote::RemotePlugin { host: false });
```
