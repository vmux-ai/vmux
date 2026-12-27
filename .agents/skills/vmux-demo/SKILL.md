---
name: vmux-demo
description: Use when adding, recording, auditing, or updating Vmux /features, /use-cases, or /framework demos, vmux.ron demos manifests, or website screenshots/videos. Enforces the native Rust declarative RON pipeline (website/demo-scenarios.ron + vmux dx demo), mandatory Post-Metadata QA Gate 1 (relevance & alignment before recording), mandatory Post-Shooting Video QA Gate 2 (visual & semantic fidelity before publishing), zero idle panes, multi-agent balance across Mistral Vibe/Claude/Codex/Gemini, frosted-glass Light theme, and 15-locale parity.
---

# Vmux Demo & Showcase Production Skill

All website demos and feature captures are **declarative RON** driven natively in Rust by **`vmux demo`** (`check | record | review | publish`, with backwards-compatible `vmux dx demo` flags in `crates/sdk/vmux_dx/src/demo_cli.rs` and `crates/sdk/vmux_dx/src/demo/run/review.rs`, consistent with `vmux.ron`, `website/demos.ron`, and `website/screenshots.ron`). Never write ad-hoc Python or TOML scripts when updating `/`, `/features`, `/use-cases`, or `/framework`.

## 1. End-to-End Pipeline (With Two Mandatory QA Gates)

1. **Author workflow, use-case, and demo metadata**:
   - Owning crate manifest: `crates/**/src/vmux.ron` (`demos: [...]`)
   - Website catalog metadata: `website/demos.ron` (`title`, `lead`, `prompt`, `chapters`, `links`)
   - Declarative capture scenario: `website/demo-scenarios.ron` (`demos: [...]` and `screenshots: [...]`)
2. **MANDATORY — QA Gate 1 (Post-Metadata QA — BEFORE shooting any video)**:
   - Run the complete **Section 2 Post-Metadata QA Checklist** below on every new or edited workflow, use-case, or demo metadata entry.
   - Run automated Gate 1 validation (and check stale captures with `--stale`):
     ```bash
     vmux demo check [--stale] [--json]
     vmux check i18n
     cd website && cargo test --lib --tests
     ```
   - **STOP and fix or prune** any irrelevant, redundant, off-topic, or mismatched demo BEFORE recording a single frame.
3. **Record selected or all demos** against a built feature worktree (never touch the user's running app or default profile):
   ```bash
   vmux demo record containers,shopping --out-dir /tmp/vmux-demos-out
   ```
4. **MANDATORY — QA Gate 2 (Independent Adversarial Critic — AFTER recording, BEFORE upload or manifest sync)**:
   - Generate the deterministic review pack (`review-pack.json`, extracted chapter keyframes, poster/screenshot inventory, and User Impact checklist):
     ```bash
     vmux demo review [slug] --out /tmp/vmux-demos-review --json
     ```
   - The producing agent **MUST NOT self-approve** Gate 2. Launch a fresh read-only `research` subagent instructed to follow `.agents/skills/demo-critic/SKILL.md` on the generated `review-pack.json`, extracted chapter keyframes, `audit_<slug>.png` + poster, screenshots, and metadata entries.
   - Any axis scored `< 4/5` by the independent critic is an automatic **`REJECT`** (must reshoot or prune; never argue past a failing axis).
   - File Linear UX tickets for any real Vmux product friction surfaced by the critic's Axis 5 report instead of hiding product rough edges in demo scripts.
   - Never upload to R2 or sync `website/demos.ron` for any demo without a recorded critic **`PASS`**.
5. **Publish immutable content-hashed MP4 + JPG objects**, sync `website/demos.ron`, and verify live CDN delivery (`HTTP/1.1 206 Partial Content`):
   ```bash
   vmux demo publish [slug] --manifest /tmp/vmux-demos-out/manifest.json
   ```
   (Use `vmux demo publish --verify-cdn` to re-verify live R2 assets, or legacy `vmux dx demo --sync-manifest <path>` when syncing locally.)

## 2. QA Gate 1 — Post-Metadata QA (After Authoring Workflow / Use-Case / Demo Metadata)

Run this gate immediately after creating or modifying any workflow, use-case, `vmux.ron` `demos:` entry, `website/demos.ron`, or `website/demo-scenarios.ron` — **before shooting video**.

1. **Relevance & User Value Audit**:
   - Does this demo showcase a **real, shipped Vmux capability or concrete end-to-end user workflow**?
   - Does it belong to a real feature crate or distinct user journey rather than generic filler, tangential browsing, or a copy-paste duplicate of another demo?
   - If the answer is no, **PRUNE** it immediately instead of recording it.
2. **1:1 Metadata-to-Scenario Alignment**:
   - Compare `website/demos.ron` (`title`, `lead`, `prompt`, `chapters`) and `src/vmux.ron` (`demos:`) line-by-line against `website/demo-scenarios.ron` (`steps`, `prompt`, `url`, `terminal_command`, `seed_note`):
     - **Zero contradicting subjects/services**: e.g., never claim `"Postgres and Redis"` in metadata while running `nginx` in the scenario, and never claim `"Git worktree fix for VMX-391"` while sending an unrelated generic summary prompt.
     - **Exact chapter-to-step parity**: `1 + count(steps with mark: true)` MUST equal the number of declared `chapters` in `website/demos.ron`, and each chapter's visible panes/commands MUST directly demonstrate that chapter's title and detail.
     - **Coherent story across panes**: Do not mix unrelated notes, sites, or shell commands inside one scenario (e.g., travel notes alongside unrelated product pages and `examples/containers`).
     - **Screenshot relevance**: Every entry in `screenshots` MUST point to the actual live `vmux://` surface or feature it represents—never a placeholder external page.
3. **Portability & Hygiene**:
   - Never hardcode personal filesystem paths (`/Users/<name>/...` or `/home/<name>/...`) in `agents` or `steps`.
   - Zero duplicate slugs, zero orphaned scenarios (every slug in `demo-scenarios.ron` exists in `demos.ron` and vice versa), zero empty prompts on agentic demos, and every step has `hold_sec > 0.0`.
4. **Automated Gate 1 Verification (Must Exit 0)**:
   ```bash
   vmux demo check
   vmux check i18n
   cd website && cargo test --lib --tests
   ```

## 3. QA Gate 2 — Post-Shooting Video QA (After Shooting Video, Before Publishing)

Run this gate immediately after `vmux dx demo` finishes recording — **before uploading to R2 or syncing `website/demos.ron`**.

1. **Semantic Relevance & Story Clarity (Inspect Every Frame)**:
   - Open **EVERY** `audit_<slug>.png` (2×2 per-chapter contact sheet), poster `.jpg`, and captured screenshot with `read_file`.
   - Ask the **"first-time visitor test"**: if someone who has never heard of Vmux watches this clip muted, do they immediately understand *what feature is shown, what action happened, and what useful output resulted*? If it feels cryptic, random, or meaningless (e.g. jumping between unrelated internal pages, printing fake `printf` slogans in a terminal, or leaving the left pane on `Setup Agent`), **REJECT** and redesign the scenario before recording again.
   - For each chapter frame, verify side-by-side against `website/demos.ron`:
     - Does the recorded footage **actually prove** the declared `title`, `lead`, `prompt`, and chapter `detail`?
     - Is every visible pane relevant to the workflow/use-case, with zero unrelated tabs, leftover state, or off-topic prompts?
     - Does the narrative flow naturally from chapter 1 through the final chapter without abrupt dead frames or misleading cuts?
2. **Visual & Technical Quality Rejections**:
   Reject and fix if **ANY** frame shows:
   - Placeholder/reused video from another slug (every manifest demo MUST own a unique `demos/<slug>-<hash>.mp4`, enforced by `website` tests)
   - Random planet Space names (`Mercury`, `Venus`, `Earth`, `Mars`, `Jupiter`, `Saturn`, `Uranus`, `Neptune`, `Pluto`, `Ceres`, `Makemake`, `Eris`, `Haumea`) — every demo & screenshot MUST set a meaningful domain `space_name` (enforced by `--validate-only`)
   - `Setup Agent` wizard / `Installing...` spinner or corrupted `<vmux_handoff_context>` session titles
   - Personal leaks: `/Users/<name>/...` paths, personal agent skills (`caveman`, `Nushell skill`), personal MCP OAuth warnings (`linear`, `figma`, `buildkite`), Nushell startup banners, or `rustup` downloading components
   - Fake `printf` slogan commands in a terminal (enforced by `--validate-only`) or empty/idle terminal prompt (`$`) with no real command output
   - Idle `"Start VM"` button instead of running containers
   - Cookie consent walls (`"Before you continue to YouTube/Google"`) or error modals
   - Failed/red agent session cards or spurious LSP/runtime error toasts
   - Blank/unpainted pane or missing checkout/action screen when the chapter claims `"Verify & check out yourself"`
   - Leftover accumulated tabs in screenshot Stack 1 or a scrolled Side Sheet that clips/hides the top Space header card (every `feature-*.png` capture MUST run in its own clean isolated `VMUX_DATA_DIR`, keep Stack 1 to 1–2 tabs, preserve the default `vmux://` icon pins, and never leak bookmarks from another capture) or mismatched screenshot content (e.g. a blurry VM screen for `remote-iphone.png`)
   - Stray OS mouse cursor floating or drifting across captured screenshots or recorded demo videos (ScreenCaptureKit screenshots force `showsCursor = false` and `DemoRecorder` passes `show_cursor: false` to `record_start`)
   - Unstyled Side Sheet, dark-mode fallback, black transparent voids, clipped controls, or unreadable text
   - **Aspect-ratio / framing mismatch**: Every `.media-window` screenshot MUST match `1568:964` within `±2%` (enforced mechanically by `every_website_screenshot_matches_media_window_aspect_ratio`) so `object-cover` NEVER clips top tab bars, bottom status bars, or side edges. Always verify top and bottom bars are 100% unclipped.
   - **Unrelated surface substitution**: NEVER illustrate a layout/navigation concept with an unrelated page (e.g., showing Workflows to explain Side Sheet, or generic code diff / release checklist / terminal noise to explain Space/Tab/Pane/Stack). Each layout layer MUST literally display that layer's own chrome/manager (`vmux://spaces/` for Space, multi-tab strip for Tab, multi-pane splits for Pane, multi-page Stack in Side Sheet for Stack).
   - **Authentic User-Flow First (No Artificial Pre-Staged Snapshots)**: Before scripting ANY demo or screenshot, trace how a real Vmux user actually performs the workflow from second 0. Never start artificially inside a pre-opened `router.rs` + `git diff` side-by-side when real users start an ACP Session first, split a pane to inspect the Git diff, and open the Code Editor as a Stack on the right pane to inspect the written file.
   - **Demo Video Over Static Photo for Interactive Flows**: Whenever a showcase explains an interactive multi-step workflow (Desktop/TUI product showcase, Layout layer transitions, agentic workflows), record a real chaptered demo video rather than a single static screenshot. Reserve static screenshots strictly for single-state UI surfaces (Settings, Shortcuts, Vault, Inspector).
   - **Desktop ↔ TUI 1:1 parity**: TUI product showcases MUST mirror the Desktop showcase's real workflow 1:1 (Session → split Git diff → Code Editor Stack in the same project Space) rather than empty/generic shells, so visitors immediately recognize Desktop ↔ TUI parity.
3. **Explicit Disposition Per Demo**:
   - **`PASS`**: Relevant, crystal-clear to a first-time visitor, faithful to metadata, visually clean across all chapters -> eligible for R2 upload and `--sync-manifest`.
   - **`RESHOOT`**: Relevant demo with a scenario glitch or real desktop bug -> file/fix the underlying bug or scenario step, re-run Gate 1, re-record, and re-audit Gate 2.
   - **`PRUNE`**: Irrelevant, redundant, or low-value demo -> remove from `vmux.ron`, `website/demos.ron`, and `website/demo-scenarios.ron` instead of publishing noise.

## 4. Hard Capture & Content Rules (Zero Idle Panes, Zero Mockups)

- **Zero Idle Panes**: Every visible pane in every chapter MUST show active, relevant content matching the story:
  - **Terminal**: NEVER show an empty idle shell prompt (`$`). Every step that opens a `"terminal"` pane MUST specify a non-empty `terminal_command` (enforced by `--validate-only`) whose output visibly proves the step (e.g. `cargo test --lib`, `docker ps`, `curl http://127.0.0.1:8080`, `git status --short`).
  - **Containers / Linux VM (`containers`)**: MUST set `boot_vm = true`, boot an isolated APFS-cloned Linux VM with `examples/containers/compose.yaml`, display the running container in `vmux://vm/docker/containers`, run `docker ps` + `curl` in Terminal, and open the live forwarded `http://127.0.0.1:8080/` page in Browser—NEVER an idle `"Start VM"` button.
  - **Shopping (`shopping`)**: MUST show a real buy/configure checkout screen (e.g. `/shop/buy-mac/macbook-pro/14-inch`) alongside the Knowledge shortlist in the final chapter.
  - **Everyday browsing (`browser`, `shopping`, `book-a-flight`, `cooking`)**: Start from `vmux://start/` → consent-free search (`duckduckgo.com` / `search.brave.com`) → real familiar website → split Knowledge note. NEVER use EU consent-walled URLs (`google.com/search`, `google.com/travel`, `youtube.com/results`, `youtube.com/watch`) that render `"Before you continue"` overlays.
  - **Layout (`Window → Space → Tab → Pane → Stack`)**: Non-agentic. Must exercise 5 chapters covering Window overview, `create_space`, `add_tab`, 3-pane tmux split (with active terminal output), and `open_in_new_stack`.
  - **Bookmarks & Host Uniqueness**: Declare domain-relevant `bookmarks: [...]` per demo in `website/demo-scenarios.ron` (never reuse one hardcoded bookmark across unrelated demos). Each demo must target unique external web hosts (no repeating the same showcase site across multiple demos) and never use synthetic meta-prompts (`concise English`, `no tools`, `3 bullets`).
  - **Piecewise Pacing & Visual Blank-Pane Gate**: `vmux dx demo` compresses agent `Thinking` segments (up to 6x / 3.5s cap) while keeping `Action` and `Hold` chapters readable, isolates `LANG`/`LC_ALL`/`XDG_CONFIG_HOME`/`XDG_CACHE_HOME`, and automatically fails Gate 2 if any chapter contact-sheet frame has a blank/unpainted pane.
  - **Framework (`/framework`) — Code-Oriented, Real CLI Output & IDE-Only Visuals**:
    - Never attach unrelated screenshots or a noisy multi-pane browser video (`player-shell-framework`) to `/framework` — if a visual does not look like a real IDE / code workflow, **remove it** rather than hurting credibility.
    - Every visual on `/framework` MUST show either syntax-highlighted Rust/CLI code & real terminal output, or dedicated developer surfaces (`vmux://debug/`, `vmux://ui/`) — NEVER consumer browser screenshots (`browser-shared.png`, `layout-panes.png`, `feature-simulator.png`, `containers-vm.png`, `usecase-*.png`). Enforced by SSR tests in `website/src/app.rs`.
    - Target examples (`ExamplesGrid`) and workflow steps (`ExtendWorkflowSteps`) render real runnable Rust snippets and `vmux` CLI output (`vmux new`, `vmux serve`, `vmux test`, `vmux lint`, `vmux release` / `vmux dx release`) — never raw `cargo` or `dx` commands when a `vmux` subcommand exists.
    - Docs must stay concise and code-first with **one single progressive domain example** (`TodoPlugin` / `TodoItem` / `TodoUiState` / `AddTodo` evolving cleanly in conceptual order: Quickstart → Architecture → Pure-Data ECS → `UiState` & `UiEvent` → Plugins → Portable Host → Five Targets → Dev/Test/Release → Testing & Review) so a developer skimming `/framework` can immediately review real Vmux Framework PRs with zero surprises.
  - **Feature pages (`/features`)**: Capture the exact live surface for EVERY feature and step — NEVER recycle generic screenshots (`workspace-overview`, `agents-approval`, `projects-sessions`, `feature-themes-profiles`) across unrelated `/features` pages:
    - Use `website/demo-scenarios.ron` `screenshots:` staging hooks (`seed_notes`, `bookmark_folders` + `bookmarks`, `pre_urls`, `command_bar_mode`, `settings`, `split_url`) so every surface is captured in a rich, realistic, populated state:
      - Command Bar → capture real overlays with `command_bar_mode: Some("commands" | "default" | "path")` alongside `vmux://shortcuts/`
      - Knowledge → capture `vmux://knowledge/` with `seed_notes` (frontmatter, tags, tables)
      - Bookmarks → seed real `bookmark_folders` + pinned/nested `bookmarks` (never an empty Bookmarks panel)
      - History → visit real external + `vmux://` `pre_urls` before capturing `vmux://history/` (never internal-only 4-row history)
      - Extensions → capture `vmux://tools/extensions` (never `Settings / General`)
      - Onboarding → capture `vmux://start/onboarding/agent`
      - Connectors → capture `vmux://tools/connectors` and `vmux://tools/mcp`
      - Projects → capture `vmux://projects/`
      - Themes & 15 Languages / UI Gallery → use `settings` overrides to actually capture Dark presets (`studio-dusk` / `ocean`) and non-English locales (`ja` + `sakura`)
      - Simulator → capture both booted standalone `vmux://simulator/` and `split_url` beside code
    - Match every `<Step>` 1:1 to what is visible on frame 0 (never attach a 22s chat-first video to a step claiming "Inline Git diffs" or "Shared live page context", and never repeat an identical ordered screenshot list across different `/features` sections).
    - **Optional Multi-Client Switcher (`Desktop | TUI | CLI | Mobile`)**: When a feature or use-case genuinely runs across multiple clients, attach opt-in `<ClientVariant client="tui|cli|mobile" command="..." ... />` tags (in `/features/*.mdx`) or `variants: [...]` entries (in `website/demos.ron`) showing the real launch command and output/capture for that client. Leave `variants` empty on single-client features so no unnecessary switcher chrome is rendered.
- **Fix real product bugs first**: When a desktop bug breaks a clean capture (e.g. spurious error toasts, blocked MCP tools), file a Linear issue (`VMX-*`) and fix the product instead of hiding it.

## 5. Multi-Agent Balance Rule

- Distribute agentic demos evenly across **Claude Code (`claude`)**, **Codex (`codex`)**, **Gemini CLI (`gemini`)**, and **Mistral Vibe (`mistral-vibe`)**.
- `--validate-only` enforces that all 4 providers are represented and no single provider exceeds 45% of agentic demos.
- Never silently fall back to another agent mid-recording and leave a failed session card on screen; fail fast and fix provider configuration before recording.
- `website/demos.ron` records `agent: Some("<Label>")` so `/use-cases` renders the provider badge beside the Session-style prompt header.

## 6. Isolated Frosted-Glass Light-Theme Capture Environment

- **Never touch the user's `personal`/default profile, running GUI, or OS cursor/focus.**
- `vmux dx demo` automatically:
  - APFS-clones `target/debug/Vmux Dev.app` to `/tmp/Vmux (demo-rec).app`
  - Syncs `crates/sdk/vmux_ui/dist/.` into `_shared/` and asserts `index.css > 100 KB` and `vmux-side-sheet-left`
  - Launches with `VMUX_DATA_DIR=/tmp/vmux-demo-run-<slug>`, `VMUX_PROFILE=gregor`, `VMUX_TEST=1`, `VMUX_BACKGROUND=1`, and `VMUX_BACKGROUND_WALLPAPER` (frosted Light pastel backdrop)
  - Terminates all spawned app/service/VM processes and cleans up `/tmp` in `finally:`.

## 7. Copy, Inline Code, Card Density & 15-Locale Verification

- **Crate manifest**: Declare `demos: [...]` in each owning feature crate's `src/vmux.ron`.
- **Icons**: Layout icon uses the tmux 3-pane split silhouette (one vertical split + one horizontal split on the right panel).
- **Code Identifiers Stay in Inline Code & Untranslated**:
  - Wrap every Rust type, macro, function, CLI command, flag, file path, crate name, and `vmux://` URL in backticks (e.g. `` `UiState` ``, `` `#[ui_event]` ``, `` `DefaultPlugins` ``, `` `app.update()` ``, `` `vmux.ron` ``, `` `vmux://debug/` ``, `` `vmux new` ``).
  - Never translate code inside backticks; render all copy slots through `InlineText`. Enforced mechanically across all 15 locales by `every_locale_preserves_backticked_code_spans_from_english` in `website/src/i18n.rs`.
  - Keep plain platform/product nouns (`Desktop`, `Mobile`, `Web`, `Bevy ECS`, `QUIC`) as normal prose — reserve inline code for actual code identifiers, commands, paths, and URLs.
- **No Padded 4-Card Filler Grids**:
  - Never pad a `<Cards>` grid to 4 items by repeating topics already covered in another section (e.g. repeating `vmux://debug/` or licensing across multiple sections) or rephrasing an adjacent card.
  - Keep only distinct, non-overlapping points (2 cards in `cols="2"` or 3 cards in `cols="3"` when there are 2–3 real points).
- **Consistent Japanese Terminology (`ja.ftl`)**:
  - Use **`ターミナル`** (never `端末`) for terminal / PTY / shell.
  - Use **`デバイス`** (or concrete `Mac` / `iPhone`) — never `端末` — for physical devices. Enforced by `japanese_locale_uses_consistent_terminal_and_device_terms`.
- **Concise, Apple-like copy**: Plain user-focused wording (zero internal jargon), flexible 2–4 TL;DR steps, real `<kbd>` shortcut badges, `Try in Vmux →` deep links on every action, and 15-locale Fluent parity verified with:
  ```bash
  vmux demo check
  vmux check i18n
  cd website && cargo fmt --check && cargo test --lib --tests && cargo check --target wasm32-unknown-unknown --lib
  ```

## 8. New Feature & Pre-Release Gate

- **Every new feature PR** (e.g. Onboarding, Tasks, new tools) MUST ship with a valid runnable example and a declarative RON demo attached (`src/vmux.ron` `demos:`, `website/demo-scenarios.ron`, and a `/features` / `/use-cases` entry with `Try in Vmux →`) passing both **QA Gate 1** and **QA Gate 2**.
- **Before every release** (enforced alongside `vmux-release`): run Gate 1 and Gate 2 across `/`, `/features`, `/use-cases`, and `/framework` so zero irrelevant or broken demos ship.
