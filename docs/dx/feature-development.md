# Make a change

Follow the fast loop from edit to verified build.

```mermaid
flowchart LR
    edit["1. Edit UI or System"] --> preview["2. Preview in vmux://ui/ or App"]
    preview --> test["3. Run targeted test"]
    test --> push["4. Push (fmt hook + CI)"]
```

## Feature crate anatomy

Start under `crates/product/feature/` (e.g. `vmux_setting`, `vmux_terminal`, `vmux_layout`):

| Path | Responsibility |
| --- | --- |
| `src/feature.ron` | Declares pages, permissions, commands, and MCP tools. |
| `src/ui.rs` / `src/ui/` | Dioxus `#[component]` views rendering `UiState` and emitting `UiEvent`. |
| `src/host/` | Bevy plugins, thin handle resources/components, and systems owning state transitions and `IoTask`/`TokioTask`/`JobPlugin` I/O. |
| `src/platform/` | Optional OS-specific C/ObjC/C++ FFI shims (`macos.rs`, `linux.rs`, `windows.rs`) when Rust cannot express the ABI in a system. |
| `assets/` | Feature CSS / static assets. |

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

## Test your change

Run targeted tests for the crate you edited:

```sh
vmux internal cargo -- test --locked -p vmux_layout --lib
```

- Test behavior, contracts, and state transitions — not CSS class literals.
- Update `docs/ux/` if user-facing behavior changed.
- Leave `docs/dx/architecture.md` unchanged for routine refactors or fixes.
