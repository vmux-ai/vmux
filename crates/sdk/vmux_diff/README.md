# `vmux_diff`

Pure-Rust line, word, inline, side-by-side, and unified diff engine for Vmux Framework.

Part of [`vmux_sdk`](https://crates.io/crates/vmux_sdk) (`MIT OR Apache-2.0`). Zero Bevy or UI dependencies (fully `wasm32`-compatible), built on `similar` to power editor diff viewers, git patch parsers, and terminal diff renderers.

## Quickstart

```rust
use vmux_diff::{LineDiff, SideBySideDiff, UnifiedDiff, WordDiff};

fn main() {
    let old = "let count = 1;\nlet ready = false;\n";
    let new = "let count = 2;\nlet ready = true;\n";

    let line_diff = LineDiff::compute(old, new);
    let side_by_side = SideBySideDiff::compute(old, new);
    let word_diff = WordDiff::compute("let count = 1;", "let count = 2;");
    let parsed = UnifiedDiff::parse("@@ -1,1 +1,1 @@\n-old\n+new\n", false);

    let _ = (
        line_diff.stats.added,
        line_diff.stats.removed,
        side_by_side.rows.len(),
        word_diff.spans.len(),
        parsed.lines.len(),
    );
}
```

## Cargo Features

| Feature | Default | Description |
| --- | --- | --- |
| *(none)* | — | Ships with line, hunk, word/inline, side-by-side, and unified diff APIs enabled by default |

When consuming through [`vmux_sdk`](https://crates.io/crates/vmux_sdk), enable the `diff` feature flag (`vmux_sdk::diff`).

## Core API Surface

- **Line diffs & stats**: `LineDiff`, `LineChange`, `ChangeKind::{Equal, Delete, Insert}`, `DiffStats`.
- **Hunks**: `DiffHunk`, `HunkRange` (`@@` header parsing and formatting).
- **Intra-line spans**: `WordDiff`, `WordSpan`, `InlineDiff`, `InlineSpan`.
- **Side-by-side alignment**: `SideBySideDiff`, `SideBySideRow`, `SideBySideKind`.
- **Unified patches & git paths**: `UnifiedDiff`, `UnifiedDiffLine`, `UnifiedLineKind`, `PatchSplit`, `GitDiffPath`.

## Documentation

- [Framework overview](https://vmux.ai/docs/framework) ([source](https://github.com/vmux-ai/vmux/blob/main/docs/dx/framework.md))
- [Crates, features, and macros reference](https://vmux.ai/docs/framework-reference) ([source](https://github.com/vmux-ai/vmux/blob/main/docs/dx/framework/framework-reference.md))

## License

Dual-licensed under `MIT OR Apache-2.0`.
