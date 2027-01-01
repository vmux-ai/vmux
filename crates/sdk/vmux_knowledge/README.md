# vmux_knowledge

Headless Markdown knowledge graph, frontmatter metadata & editing, section outlining/patching, wikilink/Markdown link resolution, link-rewriting rename pipeline, and vault watching built on Bevy ECS.

## Features

- `host` (default): Full headless Bevy ECS engine (`KnowledgePlugin`, `KnowledgeGraphPlugin`, `KnowledgeRenamePlugin`), vault storage, file watching, and Git/agent-config sync. Zero UI, browser, or product dependencies.
- `--no-default-features`: Pure Markdown frontmatter metadata (`MarkdownMetadata`) and heading outline / section patcher (`outline`).

## Usage

Register `KnowledgePlugin` (or `KnowledgeGraphPlugin` for pure in-memory graph indexing) in a Bevy `App`:

```rust,ignore
app.add_plugins(vmux_knowledge::KnowledgePlugin);
```
