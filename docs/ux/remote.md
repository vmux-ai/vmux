# Remote Access and Profile Sync

Vmux provides an **end-to-end encrypted iOS companion** over a zero-storage QUIC relay and **opt-in Profile identity synchronization** across devices.

![Vmux Desktop settings and Remote Access configuration](/screenshots/remote-iphone.png)

## Encrypted QUIC Relay and QR Pairing

- Remote access routes traffic through `relay.vmux.ai` over an end-to-end encrypted inner QUIC session directly between the Mac host and paired iOS device; the relay holds no inner keys and persists zero workspace or message content.
- **Live** controls in the header generate a pairing QR code (**Connect device**); pairing details expire visually after two minutes and can be revealed again with **Show QR**.
- Individual paired devices can be revoked or Remote Access disabled at any time from host settings.

## Availability Gating and Limits

- Rollout or operational flags can disable Live availability; the header control hides while availability is off, preserving the user's stored preference without allowing stale views to override an unavailable state.
- Reaching the concurrent Live device limit halts automatic reconnection and surfaces the notice in the Live panel while preserving existing pairings.

## Remote Session and Terminal Continuation

- The iOS companion connects to existing Projects, Sessions, and supported Terminal processes on the Mac without spawning duplicates.
- All execution, file access, and tool-call approvals remain enforced on the Mac host.

## Opt-In Profile Metadata Synchronization

- Signing in to a Vmux account uploads nothing automatically; synchronization is enabled explicitly per Profile.
- Profile sync transfers only Profile names and identities—browser data, local files, credentials, and running Sessions stay strictly local to each device.
- Remote Profiles can be imported locally via **Import and synchronize** into a new local directory.
- Offline edits persist locally and resume on reconnect; conflicts offer explicit **Keep local** or **Use remote** resolution, and remotely deleted Profiles preserve local files while stopping sync.

See [Agents](agents.md) and [Projects and Sessions](workspace.md).
