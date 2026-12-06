# Code and Git

Vmux provides a **native Rust file editor** and **integrated Git & worktree tooling** built directly into the workspace without Electron overhead.

![Vmux Code Editor showing syntax-highlighted Rust source beside Git status](/screenshots/code-and-git.png)

## Native Code Editor

- Project file tree, filename search, and full-text repository search.
- Syntax highlighting, native LSP diagnostics, go-to-definition, symbol rename, multi-caret editing, and Vim keybindings.
- Agent Editor tools can open and edit files directly beside the conversation.
- Previewing an inactive folder remains read-only until explicitly activated for editing.

## Git Status, Diffs, and Worktrees

- Live changed-file list with inline hunk diffs, staging/unstaging, and commit history.
- Branch management and isolated per-task Git worktrees so parallel Sessions never collide on the same working tree.
- Seamless Browser pairing for inspecting GitHub PRs, CI status, and localhost previews in neighboring panes.

See [Terminal](terminal.md), [Use cases](/use-cases#make-a-pr), and [Getting started](../dx/getting-started.md).
