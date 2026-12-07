---
name: vmux-demo
description: Use when adding, recording, auditing, or updating Vmux /features, /use-cases, or /framework demos, feature.ron demos manifests, or website screenshots/videos. Enforces the native Rust declarative RON pipeline (website/demo-scenarios.ron + vmux dx demo), zero idle panes, multi-agent balance across Mistral Vibe/Claude/Codex/Gemini, frosted-glass Light theme, 15-locale parity, and mandatory 2x2 per-chapter visual audit before publishing.
---

# Vmux Demo & Showcase Production Skill

All website demos and feature captures are **declarative RON** driven natively in Rust by **`vmux dx demo`** (`crates/sdk/vmux_dx/src/demo.rs`, consistent with `feature.ron`, `website/demos.ron`, and `website/screenshots.ron`). Never write ad-hoc Python or TOML scripts when updating `/`, `/features`, `/use-cases`, or `/framework`.

## 1. Declarative Rust + RON Pipeline (Single Source of Truth)

1. **Declare scenarios** in `website/demo-scenarios.ron`:
   - Video demos (`demos: [...]`) declare `slug`, `agent`, `boot_vm`, `seed_note`, and ordered `steps`.
   - Feature screenshots (`screenshots: [...]`) declare `slug`, `url`, `kind`, `output`, and `wait_sec`.
2. **Validate before recording** (enforced both locally and in `website` `cargo test`—catches idle terminals, cookie-walled URLs, agent imbalance, and manifest drift automatically):
   ```bash
   vmux dx demo --validate-only
   cd website && cargo test --lib --tests
   ```
3. **Record selected or all demos** against a built feature worktree (never touch the user's running app or default profile):
   ```bash
   vmux dx demo --out-dir /tmp/vmux-demos-out --only containers,shopping
   ```
4. **Visually inspect every generated `audit_<slug>.png` 2×2 per-chapter contact sheet** with `read_file` BEFORE uploading or committing.
5. **Publish immutable content-hashed MP4 + JPG objects** to Cloudflare R2 (`vmux-media`) and verify `HTTP/1.1 206 Partial Content`.
6. **Sync `website/demos.ron`** directly from the generated manifest (`website/src/features.rs` reads chapter timestamps directly from `website/demos.ron`—zero duplicated `*_VIDEO_STARTS` constants):
   ```bash
   vmux dx demo --sync-manifest /tmp/vmux-demos-out/manifest.json
   ```

## 2. Hard Quality Gates (Zero Idle Panes, Zero Mockups)

- **Zero Idle Panes**: Every visible pane in every chapter MUST show active, relevant content matching the story:
  - **Terminal**: NEVER show an empty idle shell prompt (`$`). Every step that opens a `"terminal"` pane MUST specify a non-empty `terminal_command` (enforced by `--validate-only`) whose output visibly proves the step (e.g. `cargo test --lib`, `docker ps`, `curl http://127.0.0.1:8080`, `git status --short`).
  - **Containers / Linux VM (`containers`)**: MUST set `boot_vm = true`, boot an isolated APFS-cloned Linux VM with `examples/containers/compose.yaml`, display the running `vmux-demo-web-1` container in `vmux://vm/docker/containers`, run `docker ps` + `curl` in Terminal, and open the live forwarded `http://127.0.0.1:8080/` page in Browser—NEVER an idle `"Start VM"` button.
  - **Shopping (`shopping`)**: MUST show a real buy/configure checkout screen (e.g. `/shop/buy-mac/macbook-pro/14-inch`) alongside the Knowledge shortlist in the final chapter.
  - **Everyday browsing (`browser`, `shopping`, `book-a-flight`, `cooking`)**: Start from `vmux://start/` → consent-free search (`duckduckgo.com` / `search.brave.com`) → real familiar website → split Knowledge note. NEVER use EU consent-walled URLs (`google.com/search`, `google.com/travel`, `youtube.com/results`, `youtube.com/watch`) that render `"Before you continue"` overlays.
  - **Layout (`Space → Tab → Pane → Stack`)**: Non-agentic. Must exercise `create_space`, `add_tab`, 3-pane tmux split (with active terminal output), and `open_in_new_stack`.
  - **Framework (`/framework`)**: Must include a live chaptered `framework` demo showcasing Pure-Data ECS (`vmux://debug/`), Declarative Dioxus UI (`vmux://ui/`), real Host ↔ UI `UiState` / `UiEvent` code (`examples/apps/desktop/counter.rs`), and declarative `feature.ron` workflows (`vmux://workflows/`).
  - **Feature pages (`/features`)**: Capture the exact live `vmux://` view (`vmux://start/`, `vmux://shortcuts/`, `vmux://history/`, `vmux://settings/`, `vmux://workflows/`, `vmux://simulator/` with a **booted live iPhone screen**, `vmux://vault/`, `vmux://debug/`, `vmux://ui/`).
- **Fix real product bugs first**: When a desktop bug breaks a clean capture (e.g. spurious error toasts, blocked MCP tools), file a Linear issue (`VMX-*`) and fix the product instead of hiding it.

## 3. Multi-Agent Balance Rule

- Distribute agentic demos evenly across **Claude Code (`claude`)**, **Codex (`codex`)**, **Gemini CLI (`gemini`)**, and **Mistral Vibe (`mistral-vibe`)**.
- `--validate-only` enforces that all 4 providers are represented and no single provider exceeds 45% of agentic demos.
- Never silently fall back to another agent mid-recording and leave a failed session card on screen; fail fast and fix provider configuration before recording.
- `website/demos.ron` records `agent: Some("<Label>")` so `/use-cases` renders the provider badge beside the Session-style prompt header.

## 4. Isolated Frosted-Glass Light-Theme Capture Environment

- **Never touch the user's `personal`/default profile, running GUI, or OS cursor/focus.**
- `vmux dx demo` automatically:
  - APFS-clones `target/debug/Vmux Dev.app` to `/tmp/Vmux (demo-rec).app`
  - Syncs `crates/sdk/vmux_ui/dist/.` into `_shared/` and asserts `index.css > 100 KB` and `vmux-side-sheet-left`
  - Launches with `VMUX_DATA_DIR=/tmp/vmux-demo-run-<slug>`, `VMUX_PROFILE=gregor`, `VMUX_TEST=1`, `VMUX_BACKGROUND=1`, and `VMUX_BACKGROUND_WALLPAPER` (frosted Light pastel backdrop)
  - Terminates all spawned app/service/VM processes and cleans up `/tmp` in `finally:`.

## 5. Mandatory Per-Chapter 2×2 Visual Audit

`vmux dx demo` emits `audit_<slug>.png` (2×2 grid sampling every chapter's midpoint). Inspect **EVERY** `audit_<slug>.png` with `read_file` and reject + re-record if ANY chapter frame shows:
- Empty/idle terminal prompt (`$`) with no command output
- Idle `"Start VM"` button instead of running containers
- Cookie consent walls (`"Before you continue to YouTube/Google"`) or error modals
- Failed/red agent session cards or spurious LSP error toasts
- Missing checkout page when claiming `"Verify & check out yourself"`
- Unstyled Side Sheet, dark-mode fallback, or black transparent voids

## 6. Copy, Icons, Manifest & Website Verification

- **Crate manifest**: Declare `demos: [...]` in each owning feature crate's `src/feature.ron`.
- **Icons**: Layout icon uses the tmux 3-pane split silhouette (one vertical split + one horizontal split on the right panel).
- **Concise, Apple-like copy**: Plain user-focused wording (zero internal jargon), flexible 2–4 TL;DR steps, real `<kbd>` shortcut badges, `Try in Vmux →` deep links on every action, and 15-locale Fluent parity verified with:
  ```bash
  vmux dx demo --validate-only
  cd website && cargo fmt --check && cargo test --lib --tests && cargo check --target wasm32-unknown-unknown --lib
  ```

## 7. New Feature & Pre-Release Gate

- **Every new feature PR** (e.g. Onboarding, Tasks, new tools) MUST ship with a valid runnable example and a declarative RON demo attached (`src/feature.ron` `demos:`, `website/demo-scenarios.ron`, and a `/features` / `/use-cases` entry with `Try in Vmux →`) created using this skill.
- **Before every release** (enforced alongside `vmux-release`): run and visually audit all demos across `/`, `/features`, `/use-cases`, and `/framework` so zero shipped features are broken before publishing.
