# Vmux

**Browser + Agent + Tools** — an open-source Rust workspace uniting a real Chromium browser, tmux-style `Space → Tab → Pane → Stack` layout, local Markdown Knowledge notes, any ACP agent (Claude Code, Codex, Gemini CLI, Mistral Vibe, Ollama, and more), and native developer tools (Code Editor, Git diffs, local Terminal, built-in Apple Silicon Linux VM, and embedded iOS Simulator).

[![End-to-end PR workflow from Start page to Session, Code Editor, Terminal cargo test, and GitHub PR](https://pub-0da304c6d0ce4c7eab8b222e091dfa09.r2.dev/demos/make-a-pr-c7fc3e25.jpg)](https://vmux.ai/use-cases#make-a-pr)

*Watch the [Ship a PR from issue to merge](https://vmux.ai/use-cases#make-a-pr) demo ([direct MP4](https://pub-0da304c6d0ce4c7eab8b222e091dfa09.r2.dev/demos/make-a-pr-a590fe95.mp4)) — or explore all [Use Cases](https://vmux.ai/use-cases).*

## Install

```sh
curl -fsSL https://vmux.ai/install | sh
```

macOS 13+ (Apple Silicon). iOS is the encrypted remote companion; Linux builds in CI.

## Explore

- **[Use Cases](https://vmux.ai/use-cases)** — everyday browsing, shopping, travel, cooking, PR shipping, local containers, and extending Vmux
- **[Features](https://vmux.ai/features)** — Chromium Browser, `Space → Tab → Pane → Stack` layout, Knowledge notes, any ACP agent, Code & Git, built-in Linux VM, iOS Simulator, Vault, and Remote Access
- **[Vmux SDK](https://vmux.ai/sdk)** — build standalone Rust apps on Bevy ECS + Dioxus (`vmux new my_app` / `vmux serve --root my_app`)
- **[Architecture & DX Docs](docs/README.md)** — pure-data ECS boundaries, feature manifests (`vmux.ron`), and developer workflow
- **[Contributing](AGENTS.md)** — repository rules, declarative RON demos, and engineering conventions

## License

Copyright (c) 2024-2026 Junichi Sugiura

- **SDK crates** (`crates/sdk/*`, `vmux_cef*`): dual-licensed under `MIT OR Apache-2.0`.
- **Vmux applications and product features** (`crates/product/app/*`, `crates/product/feature/*`, `crates/product/*`): licensed under the [GNU General Public License v3.0 or later](LICENSE). See [TRADEMARK.md](TRADEMARK.md) and [vmux.ai/sdk#licensing](https://vmux.ai/sdk#licensing).
