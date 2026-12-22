# `vmux_typegen`

Pure-Rust AST (`syn`) to TypeScript (`.d.ts`) contract generator for Vmux `UiState` snapshots, `#[vmux_api::ui_event]` payloads, and `#[derive(Serialize)]` contracts.

Part of the [Vmux Framework](https://vmux.ai/docs/framework) pure-Rust Bevy ECS + Dioxus application SDK.
Enables end-to-end compile-time TypeScript safety for `@vmux/sdk` React, Vue, Svelte, and Vite frontends with deterministic sorted output.

## Features

- Extracts `#[vmux_api::ui_event]`, `#[vmux_api::ui_state]`, `#[vmux_api::contract]`, and `#[derive(Serialize)]` structs and enums
- Supports `#[serde(...)]` attributes (`rename_all`, `rename`, `tag`, `content`, `untagged`, `transparent`, `skip`, `flatten`)
- Emits `export interface VmuxUiEventMap` and `export interface VmuxUiStateMap` for typed `@vmux/sdk` bindings

## License

Dual-licensed under `MIT OR Apache-2.0`.
