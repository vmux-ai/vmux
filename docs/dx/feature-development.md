# Make a change

Follow the fast loop from edit to verified build.

```mermaid
flowchart LR
    edit["1. Edit UI or System"] --> preview["2. Preview in vmux://ui/ or App"]
    preview --> test["3. Run targeted test"]
    test --> push["4. Push (fmt hook + CI)"]
```

## Standard crate layout

Every crate under `crates/sdk/` or `crates/product/` follows the same 4-slice physical layout so opening any crate feels identical:

```text
crates/<sdk|product>/vmux_<domain>/
├── Cargo.toml             # capability features: host, ui, cef, mobile (no OS-negative gates)
├── src/
│   ├── vmux.ron        # manifest (pages, permissions, commands, tools, demos)
│   ├── lib.rs             # thin entry: pub mod, re-exports, root <Domain>Plugin + SystemSets
│   ├── <domain>.rs        # OS-agnostic pure ECS Components, Resources, Messages, EntityEvents
│   ├── host.rs            # #[cfg(feature = "host")] thin host plugin + phase SystemSets
│   ├── host/              # vertical host phases/domains (>= 2 children; no src/driver/)
│   ├── ui.rs              # #[cfg(feature = "ui")] thin UI plugin (UiState projections + UiEvent)
│   ├── ui/                # Dioxus #[component] UI views (use_ui_state + send only)
│   ├── platform.rs        # genuine OS/FFI dispatch only (zero cross-platform domain logic)
│   ├── platform/          # macos.rs, linux.rs, windows.rs, unix.rs, ios.rs, android.rs, fallback.rs
│   └── ffi/               # raw C/ObjC/Swift/Kotlin ABI shims only (when needed)
├── assets/                # crate CSS / static assets (when needed)
└── tests/                 # plugin-boundary integration tests (<= 1,000L per file)
```

| Slice | Feature / Target Boundary | Responsibility |
| --- | --- | --- |
| `src/lib.rs`, `src/<domain>.rs` | `--no-default-features` (all OSes + mobile + wasm) | Pure Data-Oriented ECS contracts, types, and root `<Domain>Plugin` composition. |
| `src/host.rs`, `src/host/` | `feature = "host"` | Local I/O, storage, jobs (`IoTask`/`TokioTask`/`JobPlugin`), thin handle resources, and private Bevy systems. |
| `src/ui.rs`, `src/ui/` | `feature = "ui"` | Dioxus `#[component]` UI views rendering `UiState` and emitting typed `UiEvent`. |
| `src/platform.rs`, `src/platform/`, `src/ffi/` | OS `#[cfg]` / FFI only | Thin OS-specific shims and platform plugins (`Macos*Plugin`, `Linux*Plugin`, `Windows*Plugin`); no shadow global state or cross-platform domain services. |

Physical layout guardrails enforced in CI:
- **Entrypoint-first**: `lib.rs`, `host.rs`, `ui.rs`, and `platform.rs` stay thin composition and scheduling maps (`<= 1` `impl Plugin` per file); business systems live in vertical child modules.
- **Filename modules only**: never `mod.rs`; only create a `<name>/` directory when it has `>= 2` non-test children (a sibling `<name>/tests.rs` is allowed).
- **No catch-all buckets**: never `utils.rs`, `helpers.rs`, `common.rs`, `misc.rs`, `*_io.rs`, or `src/driver/`. Name modules by domain or phase.
- **Size budgets**: `<= 500` production token lines per file, `<= 100` per system/function/non-driver `impl`, and `<= 300` inline `#[cfg(test)]` token lines (split larger test suites to `<module>/tests.rs` or `tests/<topic>.rs`).

### Conditional scheduling and piped outcome sinks

Prefer Bevy 0.20 skip-on-empty system parameters (`PopulatedMessageReader<M>`, `Populated<D, F>`, `Single<D, F>`, `If<P>`) and Bevy run conditions (`.run_if(on_message::<M>)`, `.run_if(resource_changed::<R>)` / `.run_if(resource_exists_and_changed::<R>)`, `.run_if(any_with_component::<C>)`) on systems and phase `SystemSet`s over manual empty-reader, unchanged-resource, or empty-query early returns, while leaving systems unconditional when they must drain queues or advance state even on empty ticks. When request or completion systems repeat `Ok`/`Err` spawning, status recording, or notification emission, return typed outcomes and compose them with `IntoSystem::pipe` (`source.pipe(apply_outcomes)`) into a shared `In<...>` sink system so domain logic stays decoupled from side-effect emission and parameter counts stay small.

## Trace one interaction (Settings search)

```mermaid
flowchart LR
    input["Search input (src/ui.rs)"] -->|"send(SettingsFilterRequest)"| handler["Filter system (src/host/)"]
    handler -->|"updates state"| state["Filtered Settings UiState"]
    state -->|"re-renders"| input
```

In `crates/product/feature/vmux_setting/src/ui.rs`:

```rust
onsearch: move |query| {
    let _ = send(&SettingsFilterRequest { query });
},
```

Search the crate for `SettingsFilterRequest` to jump straight to its handler and the projected `UiState`.

## Try a 10-second visual edit

1. Add `font-weight: 700;` inside `body` in `crates/sdk/vmux_ui/assets/index.css`.
2. Rebuild and launch:

```sh
vmux build my-vmux
vmux desktop my-vmux
```

3. Open Terminal to verify bold text, then revert the line.

## Preview shared UI in `vmux://ui/`

Open `vmux://ui/` in the desktop address bar (or search `storybook` in the command bar) to preview `vmux_ui` components live through the real native page host:

- **Direct URLs**: `vmux://ui/composer`, `vmux://ui/icon`, etc.
- **Interactive Controls**: toggle props, switch named presets, inspect emitted events, and resize panes to check responsiveness.
- **Co-located stories**: keep stories next to components:

```text
crates/sdk/vmux_ui/src/components/button.rs
crates/sdk/vmux_ui/src/components/button.stories.ron
```

Register a story with one `#[story(metadata = "...", component = ...)]` entry in `crates/product/feature/vmux_gallery/src/catalog.rs`, and localize preset display labels under `gallery-preset-<kebab-name>` in every locale.

## Bevy 0.20 ECS idioms

Follow these patterns when adding systems, queries, relationships, and components (all re-exported in `vmux_sdk::prelude`):

- **Skip-on-empty / conditional parameters**: Use `PopulatedMessageReader<M>` instead of `MessageReader<M>` when the whole system skips on zero unread messages, `Populated<D, F>` instead of `Query<D, F>` + `if query.is_empty() { return; }`, `Single<D, F>` instead of `Query<D, F>` + `let Ok(..) = query.single() else { return; }`, and `If<P>` (e.g. `If<Res<T>>`, `If<NonSend<T>>`) instead of `Option<P>` + `let Some(..) = param else { return; }`.
- **Fallible systems**: Return `bevy_ecs::error::Result` (`EcsResult` in `vmux_sdk::prelude`) with `ContextExt` and `Severity` from systems and observers that perform fallible lookups or conversions instead of swallowing errors; apps install `vmux_ecs::ErrorHandlerPlugin` to route failures through Bevy's `FallbackErrorHandler`.
- **Entity disabling**: Insert `Disabled` for non-destructive inactive or archived entities so standard queries skip them automatically; opt back in explicitly with `Allow<Disabled>` or inspect status with `Has<Disabled>`.
- **Declarative spawning & templates**: Use `Spawn`, `SpawnIter`, `SpawnRelated`, `SpawnWith`, `children![...]`, `related![...]`, and `Template` / `FromTemplate` / `template!` instead of nested imperative `.with_children(...)` closures.
- **Labels, observers, and contiguous access**: Use `NameOrEntity` for human-readable entity labels, `EventPattern` and `ObserverSystemExt` for filtered/scoped observers, `Discard` for pre-removal/replacement lifecycle observers, and `ContiguousRef` / `ContiguousMut` for contiguous change-detected slice access.
- **High-churn markers**: Annotate transient tags and per-frame dirty/pending markers with `#[component(storage = "SparseSet")]` to avoid archetype table churn on frequent insert/remove cycles.
- **Immutable identity and derived-state sync**: Annotate identity keys, configuration values, and one-shot trigger components with `#[component(immutable)]` and react through `On<Insert<C>>`, `On<Discard<C>>`, and `On<Remove<C>>` observers instead of polling `Changed<C>` / `RemovedComponents<C>` every frame. Keep `ApplyDeferred` in ordering sets where deferred commands from earlier systems must flush before downstream readers.
- **Coarse lifecycle and mode states**: Model app-wide boot phases, modal/overlay lifecycles, and mutually exclusive operating modes with Bevy's `bevy_state` (`#[derive(States)]` / `#[derive(SubStates)]`, `init_state` / `insert_state`, `State<S>`, `NextState<S>`) and drive transitions with `OnEnter`/`OnExit`/`OnTransition`, `.run_if(in_state(...))`, and `DespawnOnExit(...)` for state-scoped transient entities instead of shadow diffing components or boolean flags. Compose `StatesPlugin` in top-level apps and headless test harnesses (`DefaultPlugins` includes it) and assert `app.is_plugin_added::<StatesPlugin>()` in `Plugin::finish`.
- **Host ECS vs UI projection & focus**: Keep canonical domain state, subscriptions, and transitions in Host ECS and project one-way `UiState` snapshots/patches to UI views (matching Bevy's `bevy_extract` main-world -> render-world separation), while aligning input focus ownership with `bevy_input_focus` conventions so UI views only render projected state and emit typed `UiEvent` intent.

## Test your change

Run targeted tests for the crate you edited:

```sh
vmux internal cargo -- test --locked -p vmux_layout --lib
```

- Test behavior, contracts, and state transitions — not CSS class literals.
- Update `docs/ux/` if user-facing behavior changed.
- Leave `docs/dx/architecture.md` unchanged for routine refactors or fixes.
