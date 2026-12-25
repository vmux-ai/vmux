# Dependencies and Vendored Patches

Vmux enforces a single-stack dependency policy via `deny.toml` and keeps vendored crates under `patches/` to the minimum required for product behavior and packaging.

## Dependency policy (`deny.toml`)

- **TLS**: Standardized on `rustls` + `ring`. `openssl`, `openssl-sys`, and `native-tls` are banned (`[bans].deny`).
- **Apple FFI**: Standardized on `objc2` (`0.6`) / `objc2-*` (`0.3`) / `block2` (`0.6`). Legacy `objc` (`0.2`) is banned (`[bans].deny`).
- **Duplicates**: `multiple-versions = "deny"` with an explicit, audited `[bans].skip` / `skip-tree` allowlist for unavoidable transitive splits (such as `winit` 0.30 holding `objc2` 0.5, or Linux GTK3 / Windows WebView2 subtrees). Remove stale skip entries whenever upstream bumps eliminate a duplicate.
- **Sources**: Crates.io registry only (`unknown-registry = "deny"`, `unknown-git = "deny"`).
- **Standalone lockfiles**: Any manifest or patch change must keep all six lockfiles synced and verifiable via `cargo metadata --format-version 1 --locked --offline`:
  - `Cargo.toml`
  - `crates/sdk/vmux_dx/lints/Cargo.toml`
  - `tests/sdk/core/Cargo.toml`
  - `tests/sdk/host/Cargo.toml`
  - `tests/sdk/pure/Cargo.toml`
  - `website/Cargo.toml`

## Vendored `patches/` inventory

Every remaining crate under `patches/` has an explicit ownership boundary and removal trigger:

| Directory | Role | Exact divergence from upstream | Verification | Removal trigger |
| --- | --- | --- | --- | --- |
| `patches/bevy_window-0.20.1` | `[patch.crates-io]` override for `bevy_window 0.20.1` | One functional line in `src/monitor.rs`: removes `linked_spawn` from `#[relationship_target(relationship = crate::window::OnMonitor)]` on `HasWindows` so hot-unplugging a monitor does not cascade-despawn live `Window` entities. (`Cargo.toml` also strips upstream `[lints]` so workspace `clippy -D warnings` passes.) | `vmux_desktop` test `despawning_monitor_keeps_linked_window` | Upgrade to a Bevy release where `Monitor` despawn does not cascade-despawn `Window` entities. |
| `patches/bevy_cef-0.5.2` | Workspace runtime crate published as `vmux_cef` (`MIT OR Apache-2.0`) | Long-lived fork of `bevy_cef` + `bevy_cef_core` on CEF 158: native windowed NSView/Win32/X11 embedding, macOS Liquid Glass / `NSPanel` floating surfaces, `vmux://` custom schemes, `rkyv` binary IPC, DevTools / DOM snapshot hooks, media permissions, history swipe, clean macOS quit. | `vmux_browser` & `vmux_desktop` build/tests | None short-term; Vmux's primary Chromium runtime. |
| `patches/bevy_cef_debug_render_process-0.5.2` | Companion CEF render subprocess binary (`vmux.toml` `helper_package`) | 36-line render-process entry point linked directly against `vmux_cef` so custom scheme registration (`vmux://`) and V8 IPC stay in lockstep with the host browser process. | Desktop build & bundle verification | Tied to `vmux_cef`; removable only if render helper is folded into the host binary or upstreamed. |
| `patches/cargo-packager` | Excluded standalone packaging tool (`0.11.9`), installed by `vmux internal setup` | Two macOS DMG fixes in `src/package/dmg/mod.rs` and `src/package/mod.rs`: (1) replaces `create-dmg` with direct `hdiutil` sparse-image staging to avoid macOS 26 Tahoe `hdiutil convert` mandatory file-locking failures, with `1.5x + 200 MB` headroom for >700 MB CEF bundles and `Drop` unmount cleanup; (2) reuses a pre-built signed/notarized `.app` when building `.dmg` without deleting it. | Local/release macOS DMG packaging (`vmux build -p local`) | Upstream `cargo-packager` release supporting macOS 26 Tahoe DMG staging, large bundle headroom, and pre-signed `.app` reuse. |

## Mechanical upgrade checklist (Bevy / CEF / tooling)

1. Re-diff each remaining `[patch.crates-io]` directory against `~/.cargo/registry/src/*/<crate>-<ver>`.
2. Drop any patch whose removal trigger is satisfied (for example, `bevy_world_serialization-0.20.1` was removed once Bevy 0.20's `bevy_winit` pulled `bevy_camera` anyway).
3. Update `Cargo.toml` workspace versions and regenerate lockfiles with `cargo update --workspace` across all six manifests.
4. Run `cargo tree --locked --offline --workspace --target all --duplicates --depth 0` and `cargo deny check` to prune obsolete `[bans].skip` / `skip-tree` entries and verify banned crates stay absent.
