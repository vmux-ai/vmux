---
name: vmux-crate-review
description: "Use when explaining, auditing, or reviewing a Vmux crate, plugin, or SDK public API surface (Mermaid architecture/dependency diagram, components, resources, messages, events, UiState/UiEvent contracts, Cargo features, and ECS/SDK design smells)."
---

# Vmux Crate & Plugin API Review

Inspect the live code in the target crate (`Cargo.toml`, `src/lib.rs`, and all non-test `src/**/*.rs`) before answering. Never guess from memory or docs.

## 1. Gather Facts First

Run a quick read-only inventory on the target crate:

- **Manifest & topology**: Read `Cargo.toml` (layer: `crates/sdk/` vs `crates/product/` vs `crates/product/app/`, license, Cargo features, direct workspace deps) and grep workspace `Cargo.toml` files for direct dependents.
- **Public ECS surface**: List every `pub` (and re-exported from `src/lib.rs`) `Plugin`, `Component` (noting `SparseSet` storage), `Resource`, `Message`, `EntityEvent`, `SystemSet`, `#[ui_state]`, `#[ui_event]`, and non-ECS helper/wrapper type with `file://` line links.
- **DAG & boundary status**: Check `crates/sdk/vmux_dx/tests/conventions/dag_boundaries.baseline` and `vmux.toml` for the crate's SDK depth and publish status.

## 2. Output Format

Present the review in five concise sections:

### Layer & Cargo Features
- Layer (`SDK MIT/Apache-2.0` vs `Product GPL`), SDK depth (budget `<= 4`), publish status.
- Feature matrix (`default` headless vs `host` / `ui` / `desktop` / `tui`; explicitly check `ui != desktop`).
- Direct workspace dependencies and direct dependents (SDK vs product count).

### Architecture & Dependency Diagram
Include one concise, valid Mermaid `flowchart LR` or `flowchart TB` diagram showing:
- **Layer & key dependencies**: upstream workspace dependencies and downstream dependents grouped by layer (`SDK` vs `Product`).
- **Entry plugin & builder modes**: the crate's `<Domain>Plugin` entry point and its builder/feature modes (headless, `host`, `ui`, `desktop`, `tui`).
- **Host ECS ↔ UI / IPC boundaries**: canonical Host ECS entities, systems, messages, async I/O or IPC channels, and projected `UiState` / `UiEvent` boundaries into UI clients.

Mermaid rules:
- Use `flowchart LR` or `flowchart TB` only.
- Quote every node label containing parentheses, brackets, or special characters (e.g. `plugin["MyPlugin (headless / ui)"]`).
- Never use HTML tags (`<br/>`, `<b>`, etc.) in labels.

### Public ECS API Surface
Group every public item with clickable `file://` links:
- **Plugins**: entry `<Domain>Plugin` builder(s), modes, and feature gates.
- **Components**: grouped by role (identity, canonical state, transient `SparseSet` markers).
- **Resources**: list every public `Resource` (flag any that is not a process-singleton OS/channel handle).
- **Messages & EntityEvents**: headless ECS command/outcome contracts.
- **UI Contracts**: `#[ui_state]` snapshots/patches and `#[ui_event]` intents (keep Host ECS vs UI separation explicit).
- **Other Public Exports**: free functions, URL/route constants, `*Ops`/`*Mut` wrappers.

### Minimal Quickstart
Show a <=12-line `App::new().add_plugins(...)` snippet illustrating how an external SDK caller (or host app) actually wires and uses the crate today.

### SDK & ECS Design Audit
Flag concrete findings only (skip checks that pass cleanly):
1. **Plugin & feature boundaries**: enforce a single `<Domain>Plugin` builder with composable modes (not fragmented entry plugins) and strict `ui != desktop` separation (`ui` must stay UI-only without desktop/windowing/CEF deps).
2. **Duplicate crate-name prefixes**: e.g. `vmux_git::GitRepository`, `GitStageRequest` where `vmux_git::Repository`, `StageRequest` is cleaner.
3. **Missing headless `Message` API**: core domain operations trapped behind `#[ui_event]` so headless SDK callers cannot invoke them programmatically.
4. **App-specific leaks in SDK root**: `vmux://` routes, app-only file pickers, or product nouns exposed in `crates/sdk/`.
5. **Leaked internal helpers**: `*Ops`, `*Mut`, or private-facing builders re-exported as `pub`.
6. **Pure ECS composition & storage**: compose relationships via `Entity` / `Uuid` / `ChildOf` and entity-scoped `Component`s instead of global `Resource` maps/registries; enforce zero dual `Component` + `Message` derives on the same type.
7. **Naming & layering**: 3+ word crate names, `sdk_depth > 4`, or unnecessary heavy dependencies (`bevy` umbrella, UI deps in headless core).
8. **Pure Data-Oriented ECS, Default-Deny Lock & async I/O**: zero new production `trait` declarations (including `src/platform*`), zero new inherent `impl` method blocks on non-`SystemParam` structs/enums, no `use_signal` in product UI, and zero `std::thread::spawn` or blocking I/O on the Bevy tick thread (use `AsyncIoTask` / `AsyncTaskHandle` / `JobPlugin`).

### Forbidden vs Required Pure-ECS Conversion Table
Reject these patterns at design/audit time before writing code:

| Forbidden OOP Pattern | Required Pure-ECS Replacement | Enforcing Guard |
| --- | --- | --- |
| `trait *Platform` + `struct Platform;` / `struct Host;` in `src/platform*` | OS-gated `Platform*Plugin` (`#[cfg(target_os = "...")]`) + private Bevy systems operating on canonical Components/Messages | `trait_policy` (`platform_trait_bags.baseline`), `trait_unit_bag` (`platform_unit_bags.baseline`) |
| `struct *Manager` / `struct *Service` + `impl *Manager { fn ... }` | Pure data `Component`s / thin handle `Resource` + private Bevy systems/observers | `inherent_impl` (`inherent_impl.baseline`), `VMUX_ECS_PURE_DATA` |
| Config builders (`Foo::new().with_x(...)`) & helper/codec method bags (`impl Foo { fn encode/helper(...) }`) | Struct literals + `..default()`, `From`/`TryFrom`/`Default`/`Plugin`, or private Bevy systems (only reviewed algorithmic data structures like Rope/SumTree/VT parser or raw FFI handles may request an exception) | `inherent_impl`, `conversion`, `unit_struct_bag` |
| Copy-pasted `struct LocalFs(PathBuf)` wrappers | Shared storage / `AsyncIoTask` helpers; never clone per-crate FS wrapper structs | `inherent_impl`, `duplicate_ecs_markers` |
| Feature-prefixed marker clones (`Active*`, `Selected*`, `Archived*`, `Pinned*`, `Collapsed*`, `*Dirty`) | Compose `Entity` + `ChildOf` + `vmux_ecs::{Active, Selected, Archived, Pinned, Collapsed, Order, Dirty<Tag>}` | `component_naming` (`duplicate_ecs_markers.baseline`) |

### Reuse Shared ECS Primitives First (No Re-Invention)
- Never copy-paste `struct LocalFs(PathBuf)` wrappers.
- Never declare feature-prefixed unit-struct duplicates of canonical `vmux_ecs` markers (`Active*`, `Selected*`, `Archived*`, `Pinned*`, `Collapsed*`, `*Dirty`); compose `Entity` + `ChildOf` + `vmux_ecs::{Active, Selected, Archived, Pinned, Collapsed, Order, Dirty<Tag>}` instead.
- Reuse `vmux_time::Deadline`, `vmux_job` / `QuerySubscription` (async task/poll/cancel), `vmux_ecs::Selection`/`Rename`/`FilterQuery`/`IdentityIndex`, and `vmux_test::TestApp` instead of rolling bespoke per-feature `*Task`/`*Pending`/`*Deadline`/`*Projection` boilerplate.
