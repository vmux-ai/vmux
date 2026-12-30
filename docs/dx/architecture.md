# How Vmux works

Vmux pairs **Dioxus** (UI) with **Bevy ECS** (canonical application state). Pages render one-way state projections and emit typed intent; registered systems own every state transition so desktop windows, remote clients, and agents stay in sync.

## One-way data flow

```mermaid
flowchart LR
    ui["Dioxus UI"] -->|"typed UiEvent"| sys["Bevy System"]
    sys -->|"mutates"| ecs["Canonical ECS Entities & Thin Handle Resources"]
    ecs -->|"projects UiState"| ui
    sys -->|"AsyncIoTask / AsyncTaskHandle / Job"| io["Off-Thread I/O & Platform FFI"]
    io -->|"ChannelSender + Waker"| sys
```

## React to Vmux cheat sheet

| React | Vmux |
| --- | --- |
| JSX component | Dioxus `#[component]` rendering `rsx!` |
| Props & view state | Typed `UiState` snapshots projected from ECS |
| Store / reducer | Bevy `Entity` + `Component` + registered `System` |
| Dispatch action | Typed `Message` / `EntityEvent` / `#[vmux_api::ui_event]` |
| Side effects (`useEffect`) | Private system mutating a thin handle `Resource`/`Component` or spawning `AsyncIoTask`/`AsyncTaskHandle`/`JobPlugin` |
| Feature module | Bevy `Plugin` + `vmux.ron` manifest |

## Crate layers

```mermaid
flowchart TD
    app["crates/product/app/ — vmux_desktop, vmux_cli, vmux_mobile (GPL)"]
    prod["crates/product/ — browser, mcp, process, tui, vm, app (GPL)"]
    feat["crates/product/ — pages, domain state, UI, host systems (GPL)"]
    sdk["crates/sdk/ — vmux_sdk reusable crates (MIT OR Apache-2.0)"]

    app --> prod
    prod --> feat
    feat --> sdk
```

| Layer | Owns |
| --- | --- |
| `crates/product/app/` | End-user binaries (`vmux_desktop`, `vmux_cli`, `vmux_mobile`). |
| `crates/product/` | GPL runtime hosts (`vmux_browser`, `vmux_mcp`, `vmux_vm`, `vmux_tui`, `vmux_process`, `vmux_app`). |
| `crates/product/` | User-facing capabilities and pages, split cleanly into domain state, host systems, and UI. |
| `crates/sdk/` | 36 reusable MIT / Apache-2.0 crates (`vmux_ecs`, `vmux_ui`, `vmux_page`, `vmux_window`, `vmux_git`, `vmux_lsp`, etc.). |

## Runtime topology

```mermaid
flowchart LR
    win["Desktop / Mobile / TUI"] -->|"typed requests"| host["Host ECS World"]
    agent["ACP Agents & MCP"] -->|"typed tool calls"| host
    host -->|"IPC"| svc["Background vmux_service"]
    host -->|"snapshots"| store["Local Store & Outbox"]
    host -->|"VM control"| vm["Apple Silicon Linux VM"]
```

- **Headless-first**: domain state and host systems compile without a GUI renderer, so CLI, CI, and daemon share the exact same logic.
- **Reactive wake**: async tasks, watchers, and sockets wake the event loop via a runner-agnostic `Waker` (never busy polling).
- **Persistent work**: closing a page does not kill its Session or Terminal process; reopening reattaches to the same canonical entity.

## Command isolation

ACP-executed commands (`terminal/create`) run inside a two-tier isolation boundary that differs by deployment target:

| Deployment | Boundary | Granularity |
| --- | --- | --- |
| macOS desktop | Seatbelt (`/usr/bin/sandbox-exec`, default-deny, read allowed, write restricted to session `cwd` + `TMPDIR` via `-D` params, no network) | Per command |
| Cloud host | Isolated session VM / pod sandbox (`vmux-cloud`) | Per session |

- **Provenance**: only ACP `terminal/create` launches are wrapped. Human-driven terminals are unwrapped, and agent CLIs (`claude`, `codex`) apply their own sandboxes (macOS Seatbelt profiles do not nest).
- **Desktop/cloud asymmetry**: a command running on macOS desktop is confined per command with no network egress and writes limited to `cwd` + `TMPDIR`, while a cloud session shares its isolated guest boundary across commands in that session.
- **Interactive takeover**: typing into a visible ACP terminal pane inherits that command's sandbox.
- **Failure reporting**: sandbox application failures (`sandbox-exec:` errors such as nested `sandbox_apply: Operation not permitted`) are classified and surfaced distinctly from in-sandbox policy denials.

## Ownership

### ECS ownership boundaries

Every piece of state and behavior has one clear owner (Pure Data-Oriented ECS):

| Role | What belongs here | What does not |
| --- | --- | --- |
| **Entities & Components** | Pure canonical domain data, accepted operations, ultra-thin OS/library handles, identity, order, timestamps (`From`/`TryFrom` & required traits only) | Inherent behavior methods, embedded registries, or hidden workflow engines |
| **Registered Systems** | Selection, reconciliation, polling, queues, retries, cancellation, state transitions, mutating thin handle resources, and spawning `AsyncIoTask`/`AsyncTaskHandle`/`JobPlugin` work | Blocking the main thread or spawning unmanaged threads/channels |
| **Resources** | Truly global facts and ultra-thin external handles (`Clock`, `AsyncRuntime`, native handles) as pure data | Per-item state or inherent behavior methods |
| **Platform / FFI Shims** | Minimal foreign C/ObjC/C++ ABI callbacks (`platform/` or `ffi/`) pushing into `ChannelSender<T>` + `Waker` (legacy `src/driver/` files are frozen migration debt—do not add new ones) | Mutable domain state, parallel business models, or unmanaged `std::thread::spawn`/`mpsc`/runtime loops |
| **UI (`UiState` / `UiEvent`)** | Pure rendering and typed user intent | Direct domain mutation |

### Trait policy

Production `trait` declarations follow a strict two-category Pure ECS policy:

1. **Open-world type metadata & wire/storage codecs**: established compile-time framework contracts (`BinEvent`/`HostEvent`/`UiEvent`/`AgentRequestContract`, `UiState*`, `Schema`, `FileStoreCodec`, `SettingsSection`, `ExtensionMethod`, `ToolInput`).
2. **Standard Rust/Bevy traits**: implemented on ECS types (`Plugin`, `From`/`TryFrom`, `Default`, `Display`, `Drop`, etc.) without declaring new vmux-owned behavior traits.

Cross-crate and OS decoupling uses canonical ECS components, messages, and platform-gated plugins—matching Bevy's `bevy_window` <-> `bevy_winit` boundary—rather than backend, port, callback, platform, or `*Ext` traits.

### Storage boundaries

All Vmux-owned persistent files are registered in `vmux_profile::storage` (`STORAGE_CATALOG` / `ProfileStorage`) and follow a three-tier format split:

| Tier | Format | Scope & Examples |
| --- | --- | --- |
| **Declarative config & in-memory ECS state** | **RON** | `~/.vmux/{settings,tools,mcp,cli/tui}.ron`, `<repo>/.vmux/mcp.ron`, profile stores (`session-preferences.ron`, `agent-approvals.ron`, `bookmarks.ron`, `folds.ron`, `media_permissions.ron`, `mcp-trust.ron`), `store.ron`, `containers/settings.ron`, `*.remote-authorizations.ron`, `pairing.ron`. |
| **Transactional / append-heavy multi-process DB** | **SQLite** | `accounts.sqlite` (and future unbounded history/outbox/search stores). |
| **Ephemeral caches & external-compat indexes** | **JSON** | Regenerable artifacts/registries outside Vault sync (`extensions/index.json`, `agents/registry.json`, `lsp/registries/registry.json`, `containers/{inventory,engine-state}.json`, `flags/*.json`). |

`vmux_vault::storage::sync::ManagedPath` consumes `vmux_profile::VAULT_IGNORED_ROOTS` and `VAULT_IGNORED_SUFFIXES` (`*.local.ron`, `*.migrated`, `*.lock`, `*.tmp`) so only authored config RON/Markdown/Brewfiles sync across devices.

### Invariants enforced automatically

| Gate | Enforces |
| --- | --- |
| `vmux_lints` (`vmux_ecs_ownership`, `vmux_ecs_driver_io`, `vmux_ecs_pure_data`) | Every declaration has a real ECS owner; ECS data types carry no inherent behavior methods; no unmanaged threads/channels or stateful wrappers. |
| `conventions` (`driver_purity`, `non_driver_impl`, `trait_policy`, `pure_data_debt`, `dx_isolation`, `file_size`, `storage_layout`) | Zero new `src/driver/` files (monotonic ratchet toward zero), monotonic pure-data and trait-policy debt ratchets, small focused impls, canonical module layout, DX isolation, canonical RON storage layout & Vault ignore sync. |
| `policy` tests | Production function body size (<= 100 token lines), operation/attempt cancellation hygiene, no `ecs-policy.ron` escapes. |

## Next

- [Make a change](feature-development.md) — trace a real UI event into its ECS handler.
- [Test and share a build](validation-and-release.md) — inner-loop tests, CI gates, and local packaging.
- [Vmux Framework](framework.md) — build standalone Rust apps on `vmux_sdk`.
