# Layout

Vmux implements a **tmux-like layout model** for web pages, agent Sessions, and native workspace tools.

![Vmux Space split into Browser, Code Editor, and Terminal panes](/screenshots/layout-panes.png)

## Hierarchy: Spaces, Tabs, and Split Panes

- **Space**: A top-level working context with its own Project/Profile association. Multiple windows can display the same Space name while keeping independent tabs, panes, and focus per window.
- **Tab / Stack**: A named arrangement of one or more panes inside a Space. Switching Tabs swaps arrangements without replacing or resetting pages in other Tabs.
- **Pane**: A resizable leaf container hosting any web URL or `vmux://` tool page (Browser, Session, Code, Git, Terminal, Knowledge, VM). Panes split horizontally or vertically to form nested grids.

## Per-Pane Navigation and Buffers

- Each Pane maintains independent Back/Forward history; navigating inside one Pane never alters neighboring Panes.
- Closing a file Pane preserves unsaved editor buffers so they can be reopened without data loss.
- Hiding or moving a Pane does not stop running background Sessions or Terminal processes; explicit stop controls terminate active work.

## Focus and Keyboard Navigation

- Keyboard shortcuts and navigation commands target the currently focused Pane.
- Pending multi-key leader shortcuts cancel automatically when window focus changes or keybindings update.
- Text inputs preserve leader keys that are not claimed by a direct shortcut.
- Focusing another Pane does not redirect an agent's active Session or working directory.

## Agent Layout Control

- Connected agents can inspect and rearrange the current Space while preserving open pages and edited files.
- Layout updates are rejected if the workspace state changed concurrently or if a targeted page cannot close safely.

## Toolbar and Chrome Stability

- Interactive toolbar controls preserve fixed box dimensions across idle, hover, active, open, and badged states. Toggling a control or showing a count badge must never shift neighboring icons (use inset rings and positioned overlay badges rather than conditional widths, borders, or inline counters).
- Right-anchored toolbar modals (Chrome extension popups, browser authentication modals, and the Agent Workflow panel) share the same right-aligned floating panel placement (`ToolbarAnchor`) and rounded elevated surface.
- Header action panels keep primary actions scannable as single-line click-to-run rows without auto-expanding configuration panels or repeating verbose multi-line descriptions inline.

## Pins and Bookmark Folders

- **Pins** stay anchored at the top of the sidebar for single-click access across Spaces.
- **Bookmark folders** provide collapsible hierarchical collections alongside [Bookmarks](bookmarks.md).

See [Projects and Sessions](workspace.md) for Project/Session scoping and [Use cases](/use-cases) for end-to-end workflows.
