# Vmux Overview

Vmux combines **Browser + Agent + Harness** in one native Rust desktop workspace: a Chromium browser, provider-agnostic ACP agents, and integrated tools for software engineering and everyday work.

![Vmux Desktop combining Browser, Workspace Notes, and Git status in one window](/screenshots/workspace-overview.png)

## Core Layers

- **Browser**: Real Chromium panes with independent navigation history, shared page context for agents, bookmarks, and an address-bar workflow menu.
- **Agent**: Persistent ACP Sessions supporting Claude, Codex, Gemini, local models, or custom ACP providers with explicit tool-call approvals.
- **Harness**: Native workspace tools—Code Editor, Git, Terminal, built-in Apple Silicon Linux VM & Docker, 3-tier Knowledge notes, and encrypted iOS Remote Access.

## Workspace Primitives

- **Space**: A named working context holding tabs, split panes, and project bindings.
- **Project**: A collection of related Sessions bound to a local folder or Git repository.
- **Session**: A persistent agent conversation scoped to a task and working directory.

## Capabilities

| Capability | Provides | Reference |
|---|---|---|
| Layout | tmux-like Spaces, Tabs/Stacks, vertical & horizontal split panes, per-pane history, keyboard focus | [Layout](layout.md) |
| Projects & Sessions | Project folder bindings, multi-Session isolation, archive/restore, Profile metadata sync | [Projects and Sessions](workspace.md) |
| Browser | Chromium panes, shared DOM context, address-bar Agent Toolbar workflows | [Browser](browser.md) |
| Bookmarks & Pins | Top-level quick-access Pins, nested Bookmark folders, agent bookmark tools | [Bookmarks](bookmarks.md) |
| Knowledge | 3-tier indexed Markdown notes with section-level reads and live patching | [Knowledge](knowledge.md) |
| Agents | Any ACP agent, explicit write/shell approvals, permissionless read-only memory | [Agents](agents.md) |
| Code & Git | Native LSP editor, inline Git diffs, branches, isolated worktrees | [Code and Git](code-and-git.md) |
| Terminal | Persistent local PTYs linked to Project directories and agent command runs | [Terminal](terminal.md) |
| VM & Docker | Built-in Apple Silicon Linux VM, Compose groups, streaming logs, localhost port forwarding | [VM and Docker](containers.md) |
| Remote Access | QR-paired iOS companion over an end-to-end encrypted QUIC relay | [Remote access](remote.md) |

Every capability is usable directly by the user or through connected agent tools, with all actions and results rendered side by side in the same window. See [Use cases](/use-cases) for end-to-end workflows.
