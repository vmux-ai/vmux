# Framework examples

Runnable Bevy-style examples for building Desktop, Web, TUI, Mobile, and Service/Daemon applications on Vmux Framework (`DefaultPlugins`, `MinimalPlugins`, `ServerPlugins`), plus standalone feature apps and low-level ECS primitive references.

## Running examples

List or launch any example with the Vmux CLI:

```sh
vmux example --list
vmux example counter
vmux example counter --headless
```

Short names like `counter` or `project` resolve automatically and enable required Cargo features. Pass `--headless` (or `VMUX_EXAMPLE_HEADLESS=1`) for a one-shot smoke check in a terminal or CI, or forward binary arguments after `--`. You can also invoke `cargo run -p vmux_examples ...` directly from the repository root.

Examples are organized under [`examples/`](https://github.com/vmux-ai/vmux/tree/main/examples) in three top-level directories:

- `apps/` — full Desktop, Web, TUI, Mobile, and Service/Daemon client apps.
- `features/` — 17 standalone CEF-free desktop apps isolating individual product feature crates.
- `primitives/` — 18 focused ECS, concurrency, layout, menu, and manifest primitive visualizers.

## Apps

### Desktop (`DefaultPlugins` — CEF-free `vmux_window` + `vmux_page` + Dioxus)

| Example | File | What it demonstrates | Command |
|---|---|---|---|
| Counter App | [`examples/apps/desktop/counter.rs`](https://github.com/vmux-ai/vmux/blob/main/examples/apps/desktop/counter.rs) | Minimal desktop app with `DefaultPlugins.set(DesktopPlugin::new(...))`, `#[ui_state]`, `#[ui_event]`, and a Dioxus `Page`. | `vmux example desktop_counter` |
| Notes App | [`examples/apps/desktop/notes.rs`](https://github.com/vmux-ai/vmux/blob/main/examples/apps/desktop/notes.rs) | Persistent multi-note desktop app combining `DefaultPlugins`, `IdentityIndexPlugin`, and `AutoSavePlugin`. | `vmux example desktop_notes` |
| Split Workspace | [`examples/apps/desktop/workspace.rs`](https://github.com/vmux-ai/vmux/blob/main/examples/apps/desktop/workspace.rs) | Multi-pane desktop workspace combining `LayoutPlugin`, `FlexPlugin`, `MenuPlugin`, and declarative `#[app_menu]`. | `vmux example desktop_workspace` |
| Web Host App | [`examples/apps/desktop/web_host.rs`](https://github.com/vmux-ai/vmux/blob/main/examples/apps/desktop/web_host.rs) | `DefaultPlugins` + `FeatureHostPlugin` + linked Rust native plugin (`PingRequest`). | `vmux example desktop_web_host` |
| JS Todo App | [`examples/apps/desktop/js_todo.rs`](https://github.com/vmux-ai/vmux/blob/main/examples/apps/desktop/js_todo.rs) | Tauri-style JS frontend (`@vmux/sdk`) paired with a Bevy ECS Host via `UiPlugin` + `WebPlugin`. | `vmux example js_todo` |

### Web, TUI, Mobile, and Service

| Target | Example | File | What it demonstrates | Command |
|---|---|---|---|---|
| Web | Web Client | [`examples/apps/web.rs`](https://github.com/vmux-ai/vmux/blob/main/examples/apps/web.rs) | Server-rendered Dioxus web app + JSON API backed by canonical ECS state via `ServerPlugins` + `HttpServerPlugin`. | `vmux example web` |
| TUI | TUI Workspace | [`examples/apps/tui.rs`](https://github.com/vmux-ai/vmux/blob/main/examples/apps/tui.rs) | Interactive multi-pane terminal UI built on `TuiHostPlugin` (15 themes) with `FlexPlugin` and `LayoutPlugin`. | `vmux example tui` |
| TUI | TUI DOM Workspace | [`examples/apps/tui/workspace.rs`](https://github.com/vmux-ai/vmux/blob/main/examples/apps/tui/workspace.rs) | Declarative `vmux_ui::tui` multi-pane workspace with sidebar tabs, split panes, status bar, and headless SVG capture. | `vmux example tui_workspace` |
| TUI | TUI Approval Modal | [`examples/apps/tui/approval_modal.rs`](https://github.com/vmux-ai/vmux/blob/main/examples/apps/tui/approval_modal.rs) | Interactive `Modal` + `Popover` agent tool-approval confirmation dialog with keyboard selection and SVG output. | `vmux example tui_approval_modal` |
| TUI | TUI Diff Table | [`examples/apps/tui/diff_table.rs`](https://github.com/vmux-ai/vmux/blob/main/examples/apps/tui/diff_table.rs) | Scrollable file diff viewer and structured review table with syntax-tinted rows and headless SVG capture. | `vmux example tui_diff_table` |
| Mobile | Mobile Shell | [`examples/apps/mobile.rs`](https://github.com/vmux-ai/vmux/blob/main/examples/apps/mobile.rs) | Mobile-safe client composing `MinimalPlugins`, `UiIpcPlugin`, `#[ui_state]`, `#[ui_event]`, and Dioxus screens with zero desktop deps. | `vmux example mobile` |
| Service | Service Daemon | [`examples/apps/service.rs`](https://github.com/vmux-ai/vmux/blob/main/examples/apps/service.rs) | Long-running HTTP service with `/healthz`, `ServerPlugins`, and graceful `ShutdownBarrier` draining. | `vmux example service` |

## Standalone features

All 17 feature examples launch CEF-free desktop windows via `vmux example feature_<name>`:

| Example | File | What it demonstrates |
|---|---|---|
| Project Manager | [`examples/features/project.rs`](https://github.com/vmux-ai/vmux/blob/main/examples/features/project.rs) | `ProjectPlugin` + `FilesystemPlugin`: registration, rename, and `.projects.ron` persistence. |
| Accounts & Profiles | [`examples/features/account.rs`](https://github.com/vmux-ai/vmux/blob/main/examples/features/account.rs) | `AccountPlugin` + `local::LocalPlugin`: SQLite-backed local profile creation and rename. |
| Extension Catalog | [`examples/features/extension.rs`](https://github.com/vmux-ai/vmux/blob/main/examples/features/extension.rs) | `ExtensionPlugin`: permission-approved enable/disable and pin toggles. |
| Sessions & Queue | [`examples/features/session.rs`](https://github.com/vmux-ai/vmux/blob/main/examples/features/session.rs) | `SessionDomainPlugin` + `QueuePlugin`: session creation, stage transitions, and FIFO prompt queue. |
| Knowledge Graph | [`examples/features/knowledge.rs`](https://github.com/vmux-ai/vmux/blob/main/examples/features/knowledge.rs) | `KnowledgeGraphPlugin`: Markdown vault search, wikilink resolution, backlinks, and broken links. |
| History Browser | [`examples/features/history.rs`](https://github.com/vmux-ai/vmux/blob/main/examples/features/history.rs) | `HistoryCorePlugin`: visit recording, visit-count aggregation, and live filtering. |
| Git Inspector | [`examples/features/git.rs`](https://github.com/vmux-ai/vmux/blob/main/examples/features/git.rs) | `JobsPlugin` + `vmux_git`: repository, branch, dirty-file, and worktree inspector. |
| Vault Studio | [`examples/features/vault.rs`](https://github.com/vmux-ai/vmux/blob/main/examples/features/vault.rs) | `vmux_vault::storage`: encrypted vault status, managed-path inspection, and recovery-key generation. |
| Command Registry | [`examples/features/command.rs`](https://github.com/vmux-ai/vmux/blob/main/examples/features/command.rs) | `CommandRuntimePlugin` + `Keymap`: command filtering, shortcut resolution, and `CommandDispatch` log. |
| Settings Studio | [`examples/features/setting.rs`](https://github.com/vmux-ai/vmux/blob/main/examples/features/setting.rs) | `SettingsRuntimePlugin`: `AppSettings::apply_update`, debounced `settings.ron` persistence, and live RON diff. |
| Bookmarks Manager | [`examples/features/bookmark.rs`](https://github.com/vmux-ai/vmux/blob/main/examples/features/bookmark.rs) | `BookmarkStorePlugin` + `UiPlugin`: bookmarks, pin/unpin toggling, and auto-saved `bookmarks.ron`. |
| Remote Admission | [`examples/features/remote.rs`](https://github.com/vmux-ai/vmux/blob/main/examples/features/remote.rs) | `RemoteDomainPlugin`: `remote.live` cloud snapshot evaluation, kill-switch retention, and dev overrides. |
| Team Roster | [`examples/features/team.rs`](https://github.com/vmux-ai/vmux/blob/main/examples/features/team.rs) | `RosterPlugin`: member updates and live `TeamUiState` agent subtitle projection. |
| ACP Approvals | [`examples/features/acp.rs`](https://github.com/vmux-ai/vmux/blob/main/examples/features/acp.rs) | `ApprovalPlugin`: workspace-scoped tool approval grants and `Grants::allows` evaluation. |
| Service Auth & Pairing | [`examples/features/service.rs`](https://github.com/vmux-ai/vmux/blob/main/examples/features/service.rs) | `vmux_service`: relay URL configuration, pairing token rotation, and deep-link generation. |
| Component Gallery | [`examples/features/gallery.rs`](https://github.com/vmux-ai/vmux/blob/main/examples/features/gallery.rs) | `vmux_gallery::Story`: story catalog filter and RON preset metadata browser. |
| Annotations | [`examples/features/annotation.rs`](https://github.com/vmux-ai/vmux/blob/main/examples/features/annotation.rs) | `vmux_api::annotation`: universal Pin/Box, DOM, Image, and Git diff annotations with batch Session prompt preview. |

## Primitives

Run any primitive visualizer with `vmux example <name>`.

### ECS vocabulary and state

| Example | File | What it demonstrates |
|---|---|---|
| `selection` | [`examples/primitives/selection.rs`](https://github.com/vmux-ai/vmux/blob/main/examples/primitives/selection.rs) | Scoped single-entity selection with `SelectionPlugin` and `SelectRequest`. |
| `lease` | [`examples/primitives/lease.rs`](https://github.com/vmux-ai/vmux/blob/main/examples/primitives/lease.rs) | FIFO shared/exclusive resource leases with `LeasePlugin` and release on despawn. |
| `generation_dirty` | [`examples/primitives/generation_dirty.rs`](https://github.com/vmux-ai/vmux/blob/main/examples/primitives/generation_dirty.rs) | Stale-operation rejection with `GenerationPlugin` and dirty projections with `DirtyPlugin`. |
| `vocabulary` | [`examples/primitives/vocabulary.rs`](https://github.com/vmux-ai/vmux/blob/main/examples/primitives/vocabulary.rs) | Shared `RenamePlugin`, `OrderPlugin`, `TogglesPlugin`, and `StatusPlugin` entity vocabulary. |
| `operation_policy` | [`examples/primitives/operation_policy.rs`](https://github.com/vmux-ai/vmux/blob/main/examples/primitives/operation_policy.rs) | Per-target `SerializePerTarget` and `SupersedePrevious` policies via `OperationPlugin`. |
| `autosave_store` | [`examples/primitives/autosave_store.rs`](https://github.com/vmux-ai/vmux/blob/main/examples/primitives/autosave_store.rs) | Macro-tracked dirty detection and debounced persistence with `AutoSavePlugin` and `#[vmux_ecs::store(track; ...)]`. |
| `db` | [`examples/primitives/db.rs`](https://github.com/vmux-ai/vmux/blob/main/examples/primitives/db.rs) | Async WAL SQLite, versioned transactional migrations, FTS5 BM25 search, and `ShutdownBarrier` WAL checkpoint via `DbPlugin`. |

### Async, concurrency & time

| Example | File | What it demonstrates |
|---|---|---|
| `async_channel` | [`examples/primitives/async_channel.rs`](https://github.com/vmux-ai/vmux/blob/main/examples/primitives/async_channel.rs) | Background-thread streaming messages and entity-bound channels via `AsyncChannelPlugin`. |
| `async_task` | [`examples/primitives/async_task.rs`](https://github.com/vmux-ai/vmux/blob/main/examples/primitives/async_task.rs) | Entity-owned `AsyncTask<T>` completion and `TaskToken` cancellation with `TaskPlugin<T>`. |
| `io_task` | [`examples/primitives/io_task.rs`](https://github.com/vmux-ai/vmux/blob/main/examples/primitives/io_task.rs) | Typed async IO outcomes (`Ok` component insertion and `TaskError<T>`) with `IoTaskPlugin`. |
| `jobs` | [`examples/primitives/jobs.rs`](https://github.com/vmux-ai/vmux/blob/main/examples/primitives/jobs.rs) | Blocking thread-pool `JobPlugin<J>` integrated with `Operation` completion. |
| `deadline` | [`examples/primitives/deadline.rs`](https://github.com/vmux-ai/vmux/blob/main/examples/primitives/deadline.rs) | Deterministic `Clock::fake`, `DeadlinePlugin`, `Debounce`, and `ExpiresAt`. |
| `watch` | [`examples/primitives/watch.rs`](https://github.com/vmux-ai/vmux/blob/main/examples/primitives/watch.rs) | Directory watching and `FileWatchEvent` messages through `FileWatchPlugin`. |

### Layout, menus & manifests

| Example | File | What it demonstrates |
|---|---|---|
| `panes` | [`examples/primitives/panes.rs`](https://github.com/vmux-ai/vmux/blob/main/examples/primitives/panes.rs) | Pane tree splits, scoped selection, and neighbor queries via `LayoutPlugin` and `PaneHierarchy`. |
| `flex` | [`examples/primitives/flex.rs`](https://github.com/vmux-ai/vmux/blob/main/examples/primitives/flex.rs) | Renderer-independent flexbox layout calculation via `FlexPlugin` and `ComputedNode`. |
| `workspace_overlays` | [`examples/primitives/workspace_overlays.rs`](https://github.com/vmux-ai/vmux/blob/main/examples/primitives/workspace_overlays.rs) | Renderer-free workspace tabs, resizable side panels, and modals via `LayoutPlugin`. |
| `declarative_menu` | [`examples/primitives/declarative_menu.rs`](https://github.com/vmux-ai/vmux/blob/main/examples/primitives/declarative_menu.rs) | Typed application menus with `#[vmux_app::menu::menu]` and `MenuActionPlugin`. |
| `external_feature` | [`examples/primitives/external_feature.rs`](https://github.com/vmux-ai/vmux/blob/main/examples/primitives/external_feature.rs) | RON feature manifests and dependency/permission validation via `FeaturePlugin` and `CompositionPlugin`. |
| `manifest_web_host` | [`examples/primitives/manifest_web_host.rs`](https://github.com/vmux-ai/vmux/blob/main/examples/primitives/manifest_web_host.rs) | Pinned web application envelope validation and `HostedApplicationReady` via `FeatureHostPlugin`. |
| `tray` | [`examples/primitives/tray.rs`](https://github.com/vmux-ai/vmux/blob/main/examples/primitives/tray.rs) | System tray items and live updates via `vmux_window::tray::WindowTrayPlugin`, `TrayItem`, `TrayItemUpdate`, and `TrayItemSelected`. |
| `updater` | [`examples/primitives/updater.rs`](https://github.com/vmux-ai/vmux/blob/main/examples/primitives/updater.rs) | Release-channel switching and manual update checks via `vmux_os::update::UpdatePlugin`, `UpdatePolicy`, and `UpdateStatus`. |
| `capture` | [`examples/primitives/capture.rs`](https://github.com/vmux-ai/vmux/blob/main/examples/primitives/capture.rs) | Window screenshot and recording plugins plus `CaptureSize`/`CropRect` geometry via `vmux_capture`. |
| `query` | [`examples/primitives/query.rs`](https://github.com/vmux-ai/vmux/blob/main/examples/primitives/query.rs) | Headless SWR cache and entity-bound `QuerySubscription<Q>` lifecycle via `vmux_query`. |
| `ui_state_plugins` | [`examples/primitives/ui_state_plugins.rs`](https://github.com/vmux-ai/vmux/blob/main/examples/primitives/ui_state_plugins.rs) | Canonical ECS `ToastPlugin` and `TabsPlugin` projected to Dioxus UI via `UiState`. |
| `deeplink` | [`examples/primitives/deeplink.rs`](https://github.com/vmux-ai/vmux/blob/main/examples/primitives/deeplink.rs) | Declarative `UrlScheme` & `FileAssociation` routing, single-instance handoff, and OS manifest generation via `DeepLinkPlugin`. |
| `secret` | [`examples/primitives/secret.rs`](https://github.com/vmux-ai/vmux/blob/main/examples/primitives/secret.rs) | Cross-platform OS keychain and deterministic `SecretPlugin::memory()` CRUD lifecycle via `vmux_secret`. |

## Containers

`examples/containers/` contains a minimal Nginx `Dockerfile` and `compose.yaml` for testing VM port forwarding (see [VM and Docker](../../ux/containers.md)).
