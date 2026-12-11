# Terminal

Vmux provides **persistent native local PTYs** linked directly to each Project's working directory and visible to both the user and connected agents.

## Native Local PTYs

- Full local shell sessions (Zsh shell integration, wide characters, selection, copy-mode) scoped to the active Project or Git worktree.
- Side-by-side layout beside Code Editor, Git diffs, Browser previews, and Sessions.

## Shared Agent and User Control

- Connected ACP agents can execute commands inside visible Terminal panes (subject to explicit approval).
- Users can watch live stdout/stderr, inspect failures, or take direct interactive keyboard control of the same PTY at any time.

## Background Persistence

- Switching Tabs, Spaces, or views preserves running shell processes without restarting them.
- Closing a Terminal pane does not automatically kill background processes; explicit stop controls terminate running processes cleanly.

## Scriptable CLI vs Desktop-like TUI (`vmux tui`)

Architecturally, the TUI ships inside the same `vmux` CLI binary, with a clear UX split between automation and interactive terminal work:

- **Scriptable CLI (`vmux ...`)**: Pipe-friendly, non-interactive commands for shell automation, CI, and MCP (`vmux build`, `vmux cache`, `vmux start` in non-TTY shells). Pass `--interactive` (`-i`) to hand off `vmux start` into the full-screen TUI.
- **Desktop-like TUI (`vmux tui`)**: Dedicated full-screen terminal workspace (`vmux tui`, `vmux tui git`, `vmux tui start`, `vmux tui open`) with sidebar, multi-pane splits, Space switcher, inline Git diffs, and interactive approval modals sharing canonical ECS state with Desktop and Service.

See [Code and Git](code-and-git.md), [VM and Docker](containers.md), and [DX validation and release](../dx/validation-and-release.md).
