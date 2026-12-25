# `vmux_diff`

Pure-Rust line, word, side-by-side, and unified diff engine for Vmux Framework.

Part of the [Vmux Framework](https://vmux.ai/docs/framework) pure-Rust Bevy ECS + Dioxus application SDK.
For most external applications, depend on the [`vmux_sdk`](https://crates.io/crates/vmux_sdk) facade crate and enable the `diff` feature flag.

## Capabilities

- Line-level diffs and changed-line extraction (`LineDiff`, `LineChange`, `DiffStats`)
- Grouped diff hunks and `@@` hunk header parsing/formatting (`DiffHunk`, `HunkRange`)
- Intra-line word and emphasized inline diff spans (`WordDiff`, `InlineDiff`)
- Side-by-side diff row alignment (`SideBySideDiff`, `SideBySideRow`)
- Unified diff formatting, parsing, patch hunk splitting, and git C-quoted header paths (`UnifiedDiff`, `PatchSplit`, `GitDiffPath`)

## Documentation

- [Framework overview](https://vmux.ai/docs/framework) ([source](https://github.com/vmux-ai/vmux/blob/main/docs/dx/framework.md))
- [Crates, features, and macros reference](https://vmux.ai/docs/framework-reference) ([source](https://github.com/vmux-ai/vmux/blob/main/docs/dx/framework/framework-reference.md))

## License

Dual-licensed under `MIT OR Apache-2.0`.
