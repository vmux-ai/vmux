# `vmux_syntax`

GitHub Light/Dark syntax highlighting themes, ANSI palettes, and curated `syntect` language grammars for Vmux Framework.

Part of [`vmux_sdk`](https://crates.io/crates/vmux_sdk) (`MIT OR Apache-2.0`). Pure-Rust and `wasm32`-compatible, keeping theme palettes lightweight by default and opting in to syntax grammar packs only when tokenization is needed.

## Quickstart

```rust
use vmux_syntax::{GITHUB_DARK, GITHUB_LIGHT, Palette};

fn main() {
    let dark_theme = Palette::cached_theme(true);
    let light_fg = GITHUB_LIGHT.foreground_rgb();
    let dark_ansi = GITHUB_DARK.ansi();
    let _ = (dark_theme.scopes.len(), light_fg, dark_ansi[0].rgb());
}
```

With the `syntaxes` feature enabled, tokenize code into styled spans:

```rust
use vmux_syntax::HighlightSpan;

fn highlight_rust(code: &str) -> Vec<Vec<HighlightSpan>> {
    HighlightSpan::highlight_code(code, "rs", true)
}
```

## Cargo Features

| Feature | Default | Description |
| --- | --- | --- |
| `syntaxes` | No | Enables `Palette::syntax_set`, `syntax_for_path`, `syntax_for_token`, and `HighlightSpan::{highlight_lines, highlight_code}` using a curated language pack without `two-face` |
| `full-syntaxes` | No | Enables `syntaxes` plus the full `two-face` grammar pack |

When consuming through [`vmux_sdk`](https://crates.io/crates/vmux_sdk), enable the `syntax` feature flag (`vmux_sdk::syntax`).

## Core API Surface

- **Palettes & themes**: `Palette` (`for_scheme`, `cached_theme`, `theme`, `foreground_rgb`, `ansi`), `GITHUB_DARK`, `GITHUB_LIGHT`, `PaletteColour` (`rgb`).
- **Syntax resolution (`syntaxes`)**: `Palette::syntax_set`, `Palette::syntax_for_path`, `Palette::syntax_for_token`.
- **Highlighted spans**: `HighlightSpan` (`text`, `fg`, `bold`, `italic`, plus `highlight_lines` and `highlight_code` under `syntaxes`).

## Documentation

- [Framework overview](https://vmux.ai/docs/framework) ([source](https://github.com/vmux-ai/vmux/blob/main/docs/dx/framework.md))
- [Crates, features, and macros reference](https://vmux.ai/docs/framework-reference) ([source](https://github.com/vmux-ai/vmux/blob/main/docs/dx/framework/framework-reference.md))

## License

Dual-licensed under `MIT OR Apache-2.0`.
