# Vmux

**Browser + Agent + Harness** — an open-source Rust workspace uniting a Chromium browser, any ACP agent, and an expandable harness built around real human work: starting with programming (editor, terminal, Git, Linux VMs) and growing across travel, cooking, creative, and office tasks.

[![Vmux workspace demo](website/public/vmux-demo.jpg)](https://vmux.ai)

## Install

```sh
curl -fsSL https://vmux.ai/install | sh
```

macOS 13+ (Apple Silicon). iOS is the encrypted remote companion; Linux builds in CI.

## Documentation

All product guides, use cases, architecture diagrams, and framework documentation live at [vmux.ai](https://vmux.ai) (source in [`docs/`](docs/README.md)):

- [Use cases](https://vmux.ai/use-cases) — categorized everyday, research, and developer workflows
- [Start with Vmux](https://vmux.ai/docs/getting-things-done) — everyday browsing, workflows, and workspace features
- [Developers & SDK](https://vmux.ai/dx) — native IDE workflow and Vmux Framework overview
- [Getting started (DX)](https://vmux.ai/docs/getting-started) — install the CLI, build from source, and run local checks
- [Architecture](https://vmux.ai/docs/architecture) — Bevy ECS, Dioxus pages, and Chromium/CEF boundaries
- [Vmux Framework](https://vmux.ai/docs/framework) — build standalone Rust apps with `vmux_sdk` (`vmux new`, `vmux serve`, `vmux bundle`)
- [Contributing](AGENTS.md) — repository rules and engineering conventions

## License

Copyright (c) 2024-2026 Junichi Sugiura

- **SDK crates** (`crates/sdk/*`, `vmux_cef*`): dual-licensed under `MIT OR Apache-2.0`.
- **Vmux applications and product features** (`crates/product/app/*`, `crates/product/feature/*`, `crates/product/*`): licensed under the [GNU General Public License v3.0 or later](LICENSE). See [Licensing](https://vmux.ai/docs/framework-reference#publishable-crates-licensing-and-publish-order) and [TRADEMARK.md](TRADEMARK.md).
