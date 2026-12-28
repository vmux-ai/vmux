# vmux_os

Cross-platform OS runtime primitives for Bevy ECS applications, consolidated behind granular Cargo features:

- `power` — OS power state, sleep/wake lifecycle messages, and RAII idle-sleep blockers (`vmux_os::power`)
- `notify` — Native OS desktop notifications with dry-run testing (`vmux_os::notify`)
- `autostart` — Cross-platform OS login-item autostart and single-instance handoff (`vmux_os::autostart`)
- `shell` — Safe OS shell operations (open URL, reveal path, move to trash) and deep-link routing (`vmux_os::shell`)
- `crash` — Bounded breadcrumb ring, local crash report persistence, retention pruning, and opt-in upload gating (`vmux_os::crash`)
- `update` — Signed-manifest auto-updater with pure-Rust Minisign Ed25519 verification (`vmux_os::update`)
- `acl` — Declarative per-window and per-origin capability ACL evaluation (`vmux_os::acl`)
- `installer` / `installer-jobs` — Verified HTTPS artifact downloads, safe archive extraction, managed package store, and ECS activation jobs (`vmux_os::installer`)

## Usage

Compose individual modules or install enabled OS capabilities via `OsPlugin`:

```rust
use bevy_app::App;
use vmux_os::OsPlugin;

let mut app = App::new();
app.add_plugins(OsPlugin::all());
```

## License

Dual-licensed under `MIT OR Apache-2.0`.
