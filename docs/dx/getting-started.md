# Getting started

Install the CLI, run one interactive setup command, and launch Vmux.

```mermaid
flowchart LR
    install["1. Install CLI"] --> setup["2. vmux setup"]
    setup --> run["3. vmux desktop my-vmux"]
    run --> edit["Edit & rebuild"]
    edit --> run
```

## 1. Install the Vmux CLI

Requires Apple Silicon macOS, [Rust](https://rustup.rs/), and Xcode Command Line Tools.

```sh
curl -fsSL https://vmux.ai/install | sh
```

## 2. Clone and run `vmux setup`

```sh
git clone https://github.com/vmux-ai/vmux.git && cd vmux && vmux setup
```

`vmux setup` handles everything interactively in one pass:

| Step | What `vmux setup` does |
| --- | --- |
| Worktree | Creates `~/.vmux/worktrees/vmux-ai/vmux/my-vmux` so `main` stays clean. |
| Tooling | Prepares CEF, Tailwind CSS, signing identity, and packaging helpers. |
| Git hook | Installs the fast `cargo fmt` pre-push hook. |
| Doctor | Verifies your environment and prints the exact launch command. |

For CI or scripts, pass `--non-interactive` (or `-y`) to skip prompts.

## 3. Build and open

```sh
cd ~/.vmux/worktrees/vmux-ai/vmux/my-vmux
vmux desktop my-vmux
```

`vmux desktop <branch>` opens the finished build without recompiling when up to date, or builds it automatically first.

## Common commands

| Command | Purpose |
| --- | --- |
| `vmux desktop <branch>` | Launch desktop app (builds automatically if missing or stale). |
| `vmux build <branch>` | Compile and sign without launching. |
| `vmux tui` | Open the interactive terminal cockpit (`--list-themes`, `--theme <id>`). |
| `vmux dx test` | Run local CLI, formatting, ownership, and convention checks. |
| `vmux update` | Update the standalone CLI (`--channel stable\|preview`, `--check`). |

## Optional: Linux VM & Docker

For container development on Apple Silicon (macOS 14+), add to your Brewfile and run `brew bundle`:

```ruby
tap "slp/krun"
brew "slp/krun/libkrun"
brew "slp/krun/gvproxy"
```

## Next

- [How Vmux works](architecture.md) — visual architecture and ECS data flow.
- [Make a change](feature-development.md) — edit UI, preview components, and run tests.
- [Test and share a build](validation-and-release.md) — CI gates, local bundles, and screenshots.
