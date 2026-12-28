# `vmux_markdown`

CommonMark, GitHub Flavored Markdown, YAML frontmatter, wikilinks, and optional HTML renderer for Vmux Framework.

Part of [`vmux_sdk`](https://crates.io/crates/vmux_sdk) (`MIT OR Apache-2.0`). Pure-Rust and `wasm32`-compatible, built on `pulldown-cmark` and `yaml-rust2` to parse structured note ASTs, extract/edit frontmatter, and safely filter URLs.

## Quickstart

```rust
use std::path::Path;
use vmux_markdown::{FrontmatterMetadata, MarkdownParser};

fn main() {
    let source = "---\ntitle: Vmux Notes\n---\n\n# Overview\n\n- [x] Pure Rust parser\n";
    assert!(MarkdownParser::supports_path(Path::new("overview.md")));

    let doc = MarkdownParser::parse_document(source);
    let frontmatter = FrontmatterMetadata::parse(source);
    let _ = (doc.blocks.len(), doc.headings.len(), frontmatter);
}
```

With the `html` feature enabled, render sanitized HTML or streaming prose diffs via `HtmlRenderer::render(source)` and `HtmlRenderer::render_streaming(source, previous)`.

## Cargo Features

| Feature | Default | Description |
| --- | --- | --- |
| `html` | No | Enables `pulldown-cmark/html`, `HtmlRenderer`, and `RichHtml` |

When consuming through [`vmux_sdk`](https://crates.io/crates/vmux_sdk), enable the `markdown` feature flag (`vmux_sdk::markdown`).

## Core API Surface

- **Parsing & AST**: `MarkdownParser` (`parse_document`, `parse_prose`, `supports_path`), `MarkdownDocument`, `Block`, `PositionedBlock`, `BlockAnchor`, `Heading`, `CodeBlock`, `ListItem`, `TableAlign`, `Inline`, `DocumentLink`, `LinkSyntax`.
- **Inline spans**: `InlineSource`, `InlineSpanKind`, `InlineSpanNode`.
- **Frontmatter**: `FrontmatterMetadata`, `FrontmatterProperty`, `FrontmatterSlot`, `FrontmatterEditor`, `FrontmatterEdit`, `FrontmatterEditError`, `PropertyKind`.
- **URLs & map blocks**: `MarkdownUrl`, `RichLinkLabel`, `TextUrlParts`, `MapStop`, `MapTile`, `MapViewport`, `ProjectedPin`.
- **HTML rendering (`html`)**: `HtmlRenderer` (`render`, `render_streaming`, `plain_text`), `RichHtml`.

## Documentation

- [Framework overview](https://vmux.ai/docs/framework) ([source](https://github.com/vmux-ai/vmux/blob/main/docs/dx/framework.md))
- [Crates, features, and macros reference](https://vmux.ai/docs/framework-reference) ([source](https://github.com/vmux-ai/vmux/blob/main/docs/dx/framework/framework-reference.md))

## License

Dual-licensed under `MIT OR Apache-2.0`.
