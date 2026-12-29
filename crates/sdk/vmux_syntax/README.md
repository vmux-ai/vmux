# `vmux_syntax`

GitHub Light/Dark syntax highlighting themes, ANSI palettes, and curated `syntect` language grammars for Vmux Framework.

Part of [`vmux_sdk`](https://crates.io/crates/vmux_sdk) (`MIT OR Apache-2.0`). Pure-Rust and `wasm32`-compatible, keeping theme palettes lightweight by default and opting in to syntax grammar packs only when tokenization is needed.

## Quickstart

```rust
use vmux_syntax::{CachedTheme, GITHUB_DARK, GITHUB_LIGHT};

fn main() {
    let dark_theme = CachedTheme::from(true).0;
    let light_fg = GITHUB_LIGHT.foreground.0;
    let dark_ansi = GITHUB_DARK.ansi;
    let _ = (dark_theme.scopes.len(), light_fg, dark_ansi[0].0);
}
```

With the `syntaxes` feature enabled, tokenize code into styled spans:

```rust
use vmux_syntax::{HighlightSpan, HighlightedLines};

fn highlight_rust(code: &str) -> Vec<Vec<HighlightSpan>> {
    HighlightedLines::from((code, "rs", true)).0
}
```

## Cargo Features

| Feature | Default | Description |
| --- | --- | --- |
| `syntaxes` | No | Enables `GrammarPack`, `ResolvedGrammar`, and `HighlightedLines` using a curated language pack without `two-face` |
| `full-syntaxes` | No | Enables `syntaxes` plus the full `two-face` grammar pack |

When consuming through [`vmux_sdk`](https://crates.io/crates/vmux_sdk), enable the `syntax` feature flag (`vmux_sdk::syntax`).

## Core API Surface

- **Palettes & themes**: `Palette` (`From<bool>`, `From<&Palette> for Theme`), `CachedTheme` (`From<bool>`), `GITHUB_DARK`, `GITHUB_LIGHT`, `PaletteColour`.
- **Syntax resolution (`syntaxes`)**: `GrammarPack` (`Default`), `ResolvedGrammar` (`From<&Path>`, `From<&str>`).
- **Highlighted spans**: `HighlightSpan` (`text`, `fg`, `bold`, `italic`, `From<(Style, &str)>`), `HighlightedLines` (`From<(&SyntaxReference, &str, bool)>`, `From<(&str, &str, bool)>` under `syntaxes`).

## Documentation

- [Framework overview](https://vmux.ai/docs/framework) ([source](https://github.com/vmux-ai/vmux/blob/main/docs/dx/framework.md))
- [Crates, features, and macros reference](https://vmux.ai/docs/framework-reference) ([source](https://github.com/vmux-ai/vmux/blob/main/docs/dx/framework/framework-reference.md))

## License

Dual-licensed under `MIT OR Apache-2.0`.
