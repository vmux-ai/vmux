# Knowledge

**Knowledge** is Vmux's local Markdown note store with 3-tier progressive indexing designed for both human editing and context-efficient agent recall.

## 3-Tier Agent Indexing

- **Tier 0 — Compact Index (`list_knowledge`)**: Returns note paths, titles, tags, and short summaries without flooding agent context windows.
- **Tier 1 — Heading Outline (`outline_knowledge`)**: Exposes frontmatter and section heading ranges before loading body text.
- **Tier 2 — Section-Only Reads (`read_knowledge`)**: Fetches only the requested heading or section needed for the current step.
- **Incremental Live Patching (`patch_knowledge`)**: Updates a single section in place and displays the note beside the active browser or Session pane.

## Cross-Session Memory

- Notes persist locally as Markdown files and can be searched, outlined, and read permissionlessly by any ACP agent across future Sessions.
- Notes support manual browsing, editing, and cross-linking directly inside the Knowledge page.
- Fenced `map`, `route`, and `itinerary` blocks render Mercator tile route maps with numbered pins and OpenStreetMap links in both Knowledge notes and Agent Sessions, falling back cleanly to a coordinate grid when offline.

## Knowledge vs. Bookmarks

- **[Bookmarks](bookmarks.md)** keep links back to external sources.
- **Knowledge** stores reusable summaries, structured comparison tables, preferences, and project decisions.

See [Browser](browser.md) and [Use cases](/use-cases).
