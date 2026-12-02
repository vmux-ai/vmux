# Vmux Framework Examples

Runnable, Bevy-style examples for building **Desktop**, **Web**, **TUI**, **Mobile**, and **Service/Daemon** applications on Vmux Framework (`DefaultPlugins`, `MinimalPlugins`, `ServerPlugins`), plus standalone feature apps and low-level ECS primitive references.

Run any example with `vmux example <name>` (list all with `vmux example --list`, pass `--headless` for a single-shot smoke test in a terminal or CI, or forward binary arguments after `--`). Short names like `counter` or `project` resolve automatically and enable required Cargo features. You can also run directly with `cargo run -p vmux_examples ...` from the repository root or `cargo run ...` inside `examples/` (with `VMUX_EXAMPLE_HEADLESS=1` for headless smoke tests).

Examples are organized into three top-level Rust folders:

- [`apps/`](apps/) — full Desktop, Web, TUI, Mobile, and Service/Daemon client apps.
- [`features/`](features/) — 16 standalone CEF-free desktop apps isolating individual product feature crates.
- [`primitives/`](primitives/) — 18 focused ECS, concurrency, layout, menu, and manifest primitive references (all 18 launch interactive Tailwind desktop visualizers via `vmux example <name>` or `--features window`).

## Apps

### Desktop (`DefaultPlugins` — CEF-free `vmux_window` + `vmux_page` + Dioxus)

| Example | File | What it demonstrates | Command |
|---|---|---|---|
| Counter App | [`apps/desktop/counter.rs`](apps/desktop/counter.rs) | Minimal desktop app bootstrapping with `DefaultPlugins.set(WindowHostPlugin::new(...))`, `#[ui_state]`, `#[ui_event]`, and a Dioxus `Page`. | `cargo run -p vmux_examples --features window --example desktop_counter` |
| Notes App | [`apps/desktop/notes.rs`](apps/desktop/notes.rs) | Persistent multi-note desktop app combining `DefaultPlugins`, `IdentityIndexPlugin`, and `AutoSavePlugin`. | `cargo run -p vmux_examples --features window --example desktop_notes` |
| Split Workspace | [`apps/desktop/workspace.rs`](apps/desktop/workspace.rs) | Multi-pane desktop workspace combining `DefaultPlugins` (`LayoutPlugin` + `FlexPlugin` + `MenuPlugin`) and declarative `#[app_menu]`. | `cargo run -p vmux_examples --features window --example desktop_workspace` |
| Web Host App | [`apps/desktop/web_host.rs`](apps/desktop/web_host.rs) | `DefaultPlugins` + `WebHostPlugin` + linked Rust native plugin (`PingRequest`). | `cargo run -p vmux_examples --features window --example desktop_web_host` |

### Web (`ServerPlugins` + `HttpServerPlugin` + Dioxus SSR)

| Example | File | What it demonstrates | Command |
|---|---|---|---|
| Web Client | [`apps/web.rs`](apps/web.rs) | Interactive server-rendered Dioxus web app + JSON API backed by canonical ECS state via `ServerPlugins` (managed `TokioRuntime` + `HeadlessRunnerPlugin`, zero manual Tokio setup). | `cargo run -p vmux_examples --features web --example web` |

### TUI (`MinimalPlugins` + `TuiFrameworkPlugin` + `LayoutPlugin` + `FlexPlugin`)

| Example | File | What it demonstrates | Command |
|---|---|---|---|
| TUI Workspace | [`apps/tui.rs`](apps/tui.rs) | Interactive multi-pane terminal UI built on `TuiFrameworkPlugin` (`TuiScreen`, `TuiFrame`, `TuiKeyEvent`, `TuiMouseEvent`, 15 themes) with `FlexPlugin` geometry and `LayoutPlugin` pane selection. | `cargo run -p vmux_examples --example tui` |

### Mobile (`MinimalPlugins` + `UiStatePlugin` + Dioxus, zero desktop deps)

| Example | File | What it demonstrates | Command |
|---|---|---|---|
| Mobile Shell | [`apps/mobile.rs`](apps/mobile.rs) | Mobile-safe client architecture composing `MinimalPlugins`, `UiIpcPlugin`, `#[ui_state]`, `#[ui_event]`, and Dioxus screens without windowing or CEF crates. | `cargo run -p vmux_examples --features mobile --example mobile` |

### Service / Daemon (`ServerPlugins` + `HeadlessTokioRunner` + `ShutdownPlugin`)

| Example | File | What it demonstrates | Command |
|---|---|---|---|
| Service Daemon | [`apps/service.rs`](apps/service.rs) | Long-running HTTP service with `/healthz`, `ServerPlugins` (managed `TokioRuntime` + `HeadlessRunnerPlugin`), and graceful `ShutdownBarrier` draining. | `cargo run -p vmux_examples --features service --example service` |

---

## Features

| Example | File | What it demonstrates | Command |
|---|---|---|---|
| Project Manager | [`features/project.rs`](features/project.rs) | `DefaultPlugins` + `ProjectPlugin` + `FilesystemPlugin`: interactive registration, rename, and `.projects.ron` persistence. | `cargo run -p vmux_examples --features feature-project --example feature_project` |
| Accounts & Profiles | [`features/account.rs`](features/account.rs) | `DefaultPlugins` + `AccountPlugin` + `local::LocalPlugin`: interactive SQLite-backed local profile creation and rename. | `cargo run -p vmux_examples --features feature-account --example feature_account` |
| Extension Catalog | [`features/extension.rs`](features/extension.rs) | `DefaultPlugins` + `ExtensionPlugin`: interactive permission-approved enable/disable and pin toggles. | `cargo run -p vmux_examples --features feature-extension --example feature_extension` |
| Sessions & Queue | [`features/session.rs`](features/session.rs) | `DefaultPlugins` + `SessionDomainPlugin` + `QueuePlugin`: interactive session creation, stage transitions, and FIFO prompt queue. | `cargo run -p vmux_examples --features feature-session --example feature_session` |
| Knowledge Graph | [`features/knowledge.rs`](features/knowledge.rs) | `DefaultPlugins` + `KnowledgeGraphPlugin`: interactive Markdown vault search, wikilink resolution, backlinks, and broken links (zero CEF). | `cargo run -p vmux_examples --features feature-knowledge --example feature_knowledge` |
| History Browser | [`features/history.rs`](features/history.rs) | `DefaultPlugins` + `HistoryCorePlugin`: interactive visit recording, visit-count aggregation, and live filtering (zero CEF). | `cargo run -p vmux_examples --features feature-history --example feature_history` |
| Git Inspector | [`features/git.rs`](features/git.rs) | `DefaultPlugins` + `JobsPlugin` + `vmux_git`: interactive repository, branch, dirty-file, and worktree inspector (zero CEF). | `cargo run -p vmux_examples --features feature-git --example feature_git` |
| Vault Studio | [`features/vault.rs`](features/vault.rs) | `DefaultPlugins` + `vmux_vault::storage`: interactive encrypted vault status, managed-path inspection, and recovery-key generation (zero CEF). | `cargo run -p vmux_examples --features feature-vault --example feature_vault` |
| Command Registry | [`features/command.rs`](features/command.rs) | `DefaultPlugins` + `CommandRuntimePlugin` + `Keymap`: interactive command filtering, context-scoped shortcut resolution, and `CommandDispatch` log (zero CEF). | `cargo run -p vmux_examples --features feature-command --example feature_command` |
| Settings Studio | [`features/setting.rs`](features/setting.rs) | `DefaultPlugins` + `SettingsRuntimePlugin`: interactive `AppSettings::apply_update`, debounced `settings.ron` persistence, and live RON diff preview (zero CEF). | `cargo run -p vmux_examples --features feature-setting --example feature_setting` |
| Bookmarks Manager | [`features/bookmark.rs`](features/bookmark.rs) | `DefaultPlugins` + `BookmarkStorePlugin` + `UiPlugin`: interactive bookmarks, pin/unpin toggling, and auto-saved `bookmarks.ron` persistence (zero CEF). | `cargo run -p vmux_examples --features feature-bookmark --example feature_bookmark` |
| Remote Admission | [`features/remote.rs`](features/remote.rs) | `DefaultPlugins` + `RemoteDomainPlugin` + `UiPlugin`: interactive `remote.live` cloud snapshot evaluation, kill-switch retention, and dev overrides (zero CEF). | `cargo run -p vmux_examples --features feature-remote --example feature_remote` |
| Team Roster | [`features/team.rs`](features/team.rs) | `DefaultPlugins` + `RosterPlugin` + `UiPlugin`: interactive member updates and live `TeamUiState` agent subtitle projection (zero CEF). | `cargo run -p vmux_examples --features feature-team --example feature_team` |
| ACP Approvals | [`features/acp.rs`](features/acp.rs) | `DefaultPlugins` + `ApprovalPlugin` + `UiPlugin`: interactive workspace-scoped tool approval grants and `Grants::allows` evaluation (zero CEF). | `cargo run -p vmux_examples --features feature-acp --example feature_acp` |
| Service Auth & Pairing | [`features/service.rs`](features/service.rs) | `DefaultPlugins` + `vmux_service` + `UiPlugin`: interactive relay URL configuration, pairing token rotation, and deep-link generation (zero CEF). | `cargo run -p vmux_examples --features feature-service --example feature_service` |
| Component Gallery | [`features/gallery.rs`](features/gallery.rs) | `DefaultPlugins` + `vmux_gallery::Story` + `UiPlugin`: interactive story catalog filter and RON preset metadata browser (zero CEF). | `cargo run -p vmux_examples --features feature-gallery --example feature_gallery` |

---

## Primitives

Small focused examples isolating individual ECS, concurrency, layout, menu, and manifest plugins.

### ECS Vocabulary & State (`--features window` interactive visualizers)

| Example | File | What it demonstrates | Command |
|---|---|---|---|
| Selection | [`primitives/selection.rs`](primitives/selection.rs) | Scoped single-entity selection with `SelectionPlugin` and `SelectRequest`. | `cargo run -p vmux_examples --features window --example selection` |
| Leases | [`primitives/lease.rs`](primitives/lease.rs) | FIFO shared/exclusive resource leases with `LeasePlugin` and automatic release on despawn. | `cargo run -p vmux_examples --features window --example lease` |
| Generation & Dirty | [`primitives/generation_dirty.rs`](primitives/generation_dirty.rs) | Rejecting stale operations with `GenerationPlugin` and running dirty projections with `DirtyPlugin`. | `cargo run -p vmux_examples --features window --example generation_dirty` |
| Vocabulary | [`primitives/vocabulary.rs`](primitives/vocabulary.rs) | Shared `RenamePlugin`, `OrderPlugin`, `TogglesPlugin`, and `StatusPlugin` entity vocabulary. | `cargo run -p vmux_examples --features window --example vocabulary` |
| Operation Policies | [`primitives/operation_policy.rs`](primitives/operation_policy.rs) | Per-target FIFO serialization (`SerializePerTarget`) and superseding (`SupersedePrevious`) via `OperationPlugin`. | `cargo run -p vmux_examples --features window --example operation_policy` |
| AutoSave Store | [`primitives/autosave_store.rs`](primitives/autosave_store.rs) | Macro-tracked store dirty detection and debounced persistence with `AutoSavePlugin` and `#[vmux_ecs::store(track; ...)]`. | `cargo run -p vmux_examples --features window --example autosave_store` |

### Async, Concurrency & Time (`--features window` interactive visualizers)

| Example | File | What it demonstrates | Command |
|---|---|---|---|
| Async Channels | [`primitives/async_channel.rs`](primitives/async_channel.rs) | Streaming messages, spawned entities, and entity-bound channels from a background thread via `AsyncChannelPlugin`. | `cargo run -p vmux_examples --features window --example async_channel` |
| Async Task | [`primitives/async_task.rs`](primitives/async_task.rs) | Entity-owned `AsyncTask<T>` completion and `TaskToken` cancellation with `TaskPlugin<T>`. | `cargo run -p vmux_examples --features window --example async_task` |
| IO Task | [`primitives/io_task.rs`](primitives/io_task.rs) | Typed async IO outcomes (`Ok` component insertion and `TaskError<T>`) with `IoTaskPlugin`. | `cargo run -p vmux_examples --features window --example io_task` |
| Blocking Jobs | [`primitives/jobs.rs`](primitives/jobs.rs) | Blocking thread-pool `JobPlugin<J>` integrated with `Operation` completion. | `cargo run -p vmux_examples --features window --example jobs` |
| Deadlines & Clock | [`primitives/deadline.rs`](primitives/deadline.rs) | Deterministic `Clock::fake`, `DeadlinePlugin`, `Debounce`, and `ExpiresAt`. | `cargo run -p vmux_examples --features window --example deadline` |
| File Watch | [`primitives/watch.rs`](primitives/watch.rs) | Watching a directory and receiving `FileWatchEvent` messages through `FileWatchPlugin`. | `cargo run -p vmux_examples --features window --example watch` |

### Layout, Menus & Manifests (`--features window` interactive visualizers)

| Example | File | What it demonstrates | Command |
|---|---|---|---|
| Panes | [`primitives/panes.rs`](primitives/panes.rs) | Pane tree splits, scoped selection, and directional neighbor queries via `LayoutPlugin` and `PaneHierarchy`. | `cargo run -p vmux_examples --features window --example panes` |
| Flex Geometry | [`primitives/flex.rs`](primitives/flex.rs) | Renderer-independent flexbox layout calculation via `FlexPlugin` and `ComputedNode`. | `cargo run -p vmux_examples --features window --example flex` |
| Workspace Overlays | [`primitives/workspace_overlays.rs`](primitives/workspace_overlays.rs) | Renderer-free workspace tabs, docked/overlay resizable side panels, and arbitrarily positioned modals via `LayoutPlugin` (`OverlayPlugin` + `SidePanelPlugin` + `WorkspacePlugin`). | `cargo run -p vmux_examples --features window --example workspace_overlays` |
| Declarative Menu | [`primitives/declarative_menu.rs`](primitives/declarative_menu.rs) | Defining typed application menus with `#[vmux_app::menu::menu]` and dispatching actions via `MenuActionPlugin`. | `cargo run -p vmux_examples --features window --example declarative_menu` |
| External Feature | [`primitives/external_feature.rs`](primitives/external_feature.rs) | Registering RON feature manifests and validating dependencies/permissions via `FeaturePlugin` and `CompositionPlugin`. | `cargo run -p vmux_examples --features window --example external_feature` |
| Web Host Package | [`primitives/manifest_web_host.rs`](primitives/manifest_web_host.rs) | Validating a pinned web application envelope and observing `HostedApplicationReady` via `WebHostPlugin`. | `cargo run -p vmux_examples --features window --example manifest_web_host` |

### Containers

| Example | Directory | What it demonstrates |
|---|---|---|
| Nginx Compose Demo | [`containers/`](containers/) | Minimal Dockerfile and `compose.yaml` for testing VM port forwarding (see [`docs/ux/containers.md`](../docs/ux/containers.md)). |

## SDK Compatibility Suites

Independent Cargo workspace compatibility and dependency-isolation tests live separately under [`tests/sdk/core`](../tests/sdk/core) and [`tests/sdk/host`](../tests/sdk/host), run via `vmux dx test sdk`.
