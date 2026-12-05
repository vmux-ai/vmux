# Vmux

**Browser + Agent + Harness** — an open-source Rust workspace uniting a Chromium browser, any ACP agent, and an expandable harness built around real human work: starting with programming (editor, terminal, Git, Linux VMs) and growing across travel, cooking, creative, and office tasks.

![Vmux workspace demo](website/public/vmux-demo.jpg)

## Install

```sh
curl -fsSL https://vmux.ai/install | sh
```

macOS 13+ (Apple Silicon). iOS is the encrypted remote companion; Linux builds in CI.

## Documentation

All product guides, architecture notes, and framework documentation live in [`docs/`](docs/README.md) and at [vmux.ai/docs](https://vmux.ai/docs):

- [Start with Vmux](docs/ux/getting-things-done.md) — everyday browsing, workflows, and workspace features
- [Getting started (DX)](docs/dx/getting-started.md) — build from source and run local checks
- [Architecture](docs/dx/architecture.md) — Bevy ECS, Dioxus pages, and Chromium/CEF boundaries
- [Vmux Framework](docs/dx/framework.md) — build standalone Rust apps with `vmux_sdk` (`vmux new`, `vmux serve`, `vmux bundle`)
- [Contributing](AGENTS.md) — repository rules and engineering conventions

## License

Copyright (c) 2024-2026 Junichi Sugiura

- **SDK crates** (`crates/sdk/*`, `vmux_cef*`): dual-licensed under `MIT OR Apache-2.0`.
- **Vmux applications and product features** (`crates/app/*`, `crates/feature/*`, `crates/product/*`): licensed under the [GNU General Public License v3.0 or later](LICENSE). See [Licensing](docs/dx/framework/framework-reference.md#publishable-crates-licensing-and-publish-order) and [TRADEMARK.md](TRADEMARK.md).
