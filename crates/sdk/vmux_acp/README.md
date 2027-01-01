# vmux_acp

Headless Bevy ECS Agent Client Protocol (ACP) session runtime, stdio JSON-RPC transport, transcript projection, workspace/terminal sandboxing, and provider session catalog discovery.

## Features

- Pure headless runtime with zero UI, windowing, browser, or product dependencies.
- Spawns isolated ACP agent processes with platform process-group cleanup, macOS Seatbelt terminal sandboxing, and Windows batch-wrapper resolution.
- Projects ACP streaming updates, tool calls, diffs, plans, approvals, and config options into canonical Bevy ECS entities and `vmux_api` stream messages.

## Usage

Register `AcpPlugin` on your headless Bevy `App` and open a `Sessions` channel handle paired with `SessionRuntime` and `SessionWake`:

```rust,ignore
app.add_plugins(vmux_acp::AcpPlugin);
let (sessions, receivers) = vmux_acp::Sessions::open_with_waker(waker.clone());
app.world_mut().spawn((
    vmux_acp::SessionRuntime(handle),
    vmux_acp::SessionWake(waker),
    receivers,
));
```
