---
name: vmux-ship
description: End-to-end Pure ECS feature delivery workflow (idea -> ECS-native spec -> contract-first impl -> deterministic tests -> vmux-demo + demo-critic -> auto-merge). Use when turning a product idea, Linear issue, or SDK capability into a concrete, compilable Pure ECS specification and shipping it all the way to merged main.
---

# Vmux Spec-to-Merge Skill (`idea -> spec -> impl -> test -> demo -> merge`)

Treat architecture as source code. Because Vmux enforces Pure Data-Oriented ECS, strict Cargo DAG layering, typed UI contracts, and automated DX lints, a concrete **ECS-Native Spec** compiles almost mechanically into Rust crates, plugins, tests, demos, and merged PRs.

Every stage below is mandatory unless explicitly marked conditional. Never skip Section 0 (User Capabilities) or jump straight into code before the Spec is written to the Linear issue.

---

## Stage 1: Idea -> Scope

1. **Read authoritative guidance**: Start at `docs/README.md`, the relevant `docs/ux/` topic, `docs/dx/architecture.md`, and `docs/dx/feature-development.md`.
2. **Audit existing crates first**: Search `crates/sdk/` and `crates/product/` so you extend canonical owners instead of duplicating state, helpers, or plugins.
3. **Create or claim the Linear issue**: Move it to **In Progress** before any implementation work.

---

## Stage 2: ECS-Native Spec (10-Block Spec-as-Source)

Write the complete specification directly into the Linear issue description before creating code. Use **concrete proposed crate, module, plugin, entity, component, message, and UI type names**—never vague prose.

### Required 10-Block Spec Template

#### `## 0. Unlocked Capabilities (Before -> After)` *(Mandatory Gate)*
- **Before**: Concrete friction, manual plumbing, or broken workflow users hit today.
- **After**: Exact user superpowers unlocked (numbered, observable, zero-config). For pure SDK/DX work, trace explicitly to the downstream user or developer capability it unblocks—never design an orphan abstraction.
- **Zero-Config Entry Points**: Exact surface in desktop/mobile/TUI/CLI where the user triggers or observes it.
- **Literal Proof**: Exact `vmux-demo` scenario and deterministic `BevyApp` assertions that prove every claimed capability.

#### `## 1. Crates & Dependency Direction (Strict DAG)`
- Placement: `crates/sdk/` (`MIT OR Apache-2.0`, reusable), `crates/product/feature/` (GPL capability), `crates/product/` (GPL infra), or `crates/product/app/` (user-started app).
- Strictly **2-word crate names** (`vmux_<noun>`).
- Explicit `Cargo.toml` dependency edges: verify **zero** cycles, **zero** `sdk -> product` edges, and **zero** new sibling feature edges.
- Filename modules only (never `mod.rs`); include `src/vmux.ron` manifest updates when adding or changing a feature.

#### `## 2. Plugin Tree & Composition`
- ASCII tree showing Root `Plugin` -> Child `Plugin`s -> OS-gated `platform/{macos,linux,windows,ios,android}.rs` plugins.
- Respect 1 `impl Plugin` per file; keep parent plugin files as thin composition and scheduling maps.

#### `## 3. Pure Data ECS Schema`
- **Canonical Entities & Relationships**: List entity archetypes reusing shared `Name`, IDs, `Active`, `Order`, and timestamps; specify `#[relationship]` edges and `#[component(storage = "SparseSet")]` for high-churn components.
- **Global Resources**: Strictly global facts or derived indexes only.
- **External Handles**: Ultra-thin `Component`/`Resource`/`NonSend` handles (e.g., `struct SocketHandle(Arc<...>)`) with `#[component(on_remove)]` cleanup.
- **Purity Check**: Zero inherent methods on ECS data types (`Component`, `Resource`, `Message`, `Event`, `EntityEvent`); zero `src/driver/` layers.

#### `## 4. Typed Contracts (Sender -> Receiver)`
- **Domain Messages & EntityEvents**: Markdown table (`Type | Sender | Receiver | Purpose`) using concrete structs—never multiplex unrelated commands through a mega `Action`/`Operation` enum.
- **UI Contracts (Strictly Dumb UI, when UI exists)**:
  - `UiState` snapshot/patch fields, source entity, and `PostUpdate` projection.
  - `#[vmux_api::ui_event]` intent payloads, fields, sender, and receiver.
  - Zero client-side data-fetching hooks (`use_query`, `useEffect` mount-fetch) and zero `dioxus::document::eval`.
  - Fluent i18n key namespace across all 15 bundled locales.

#### `## 5. Systems & Pipeline Ordering`
- Chained `#[vmux_ecs::system_set]` phase enum (e.g., `Ingest -> Reconcile -> Dispatch -> Apply -> Project`) and its connection to shared `vmux_ecs` phases.
- Private systems named by local operation (`load`, `sync`, `apply`), `<= 100` production code token lines per system, `<= 8` parameters, `<= 2` `MessageReader`s.

#### `## 6. Side-Effects, Persistence & Failure / Cancel / Rollback Matrix`
- Off-thread I/O via `TokioTask` / `IoTask` / `BlockingSubmit`; OS callbacks via `platform/` FFI shims pushing into `AsyncChannel<T>` + `ChannelWake`.
- Persistence boundaries (what persists vs ephemeral runtime state).
- Explicit end-to-end flows: **Success**, **Failure**, **Cancellation**, **Retry/Backoff**, **Rollback**, **Offline/Reconnect**, and **Shutdown** (`ShutdownPlugin` / `ShutdownBarrier`).

#### `## 7. Phased Implementation Plan`
- Slice into small, coherent, independently mergeable PRs (1–2 issues per PR). Never split by horizontal layer when a thin vertical slice is cleaner.

#### `## 8. Deterministic Verification & Demo Plan`
- Named `BevyApp` behavioral tests (`vmux_test`) asserting contracts, state transitions, persistence, failure, and cancellation (never test CSS literals, constants, or derived defaults).
- `src/vmux.ron` `demos` + `website/demo-scenarios.ron` plan for user-facing changes.

#### `## 9. Settled Decisions, Open Questions & Non-Goals`
- Separate settled architecture decisions from open product/protocol questions requiring user alignment, and list explicit non-goals.

**Alignment Pause**: Present Section 0 + Open Questions to the user and lock any unresolved decisions before starting Stage 3 (unless the user already pre-approved autonomous execution).

---

## Stage 3: Contract-First Implementation

1. **Create an isolated worktree** (never edit the primary checkout):
   ```bash
   git worktree add ~/.vmux/worktrees/vmux-ai/vmux/<name> -b jun/<branch> origin/main
   ```
   Use `vmx-<issue>` as `<name>` for Linear work.
2. **Compile contracts first**: Write pure-data schema (`Component`/`Resource`/`Message`/`EntityEvent`), `Plugin` composition, `SystemSet` ordering, `Cargo.toml`, and `src/vmux.ron` first so Cargo DAG, `policy`, and `conventions` pass before business logic grows.
3. **Implement private systems & dumb UI**:
   - No Rust comments (`//`, `///`, `//!`), no `macro_rules!`, no `.unwrap()` in `crates/sdk/`, structured `thiserror` errors instead of `Result<_, String>` in `crates/sdk/`.
   - Localize every user-facing string across all 15 Fluent locales; use skeletons/matrix rain instead of literal loading text; PascalCase `#[component]` with owned props for every `Element`.
   - File budgets: `<= 500` prod token lines/file, `<= 300` inline `#[cfg(test)]` token lines/file, `<= 1,000` standalone test file lines.
4. **Update docs**: Update `docs/ux/` when observable user behavior changes; update `docs/dx/architecture.md` only for substantial boundary/ownership changes.

---

## Stage 4: Test & DX Gate

1. **Write deterministic `BevyApp` tests** covering every scenario in Spec Section 8 (add the production plugin rather than exporting private systems).
2. **Run local validation** on changed crates:
   ```bash
   scripts/check-changed.sh
   ```
   When declarations, crates, or boundaries change, also run `vmux_dx` `conventions` and `policy` tests.
3. **Verify zero regressions**: Ensure `git status` has no temporary target directories, untracked artifacts, or `Cargo.lock` churn unless dependencies actually changed.

---

## Stage 5: Demo & Adversarial QA *(Mandatory for User-Facing Changes)*

Skip only for pure internal/SDK/DX changes with no user-visible surface; state the concrete reason in the PR body.

1. Follow `.agents/skills/vmux-demo/SKILL.md`:
   - Update owning crate's `src/vmux.ron` `demos`, `website/demos.ron`, and `website/demo-scenarios.ron`.
   - Pass **QA Gate 1** (`vmux dx demo --validate-only` + `cd website && cargo test --lib --tests`).
   - Record captures in strict isolation (isolated `VMUX_DATA_DIR` / demo profile; never touch user's `personal` profile or hijack OS cursor; kill spawned processes on exit).
   - Pass **QA Gate 2** visual & semantic audit.
2. Invoke `.agents/skills/demo-critic/SKILL.md` in a **fresh read-only subagent**:
   - Every asset must score `>= 4/5` on all 5 axes, explicitly proving every capability listed in **Spec Section 0**.
   - Fix any product UX friction or framing defect exposed by the critic and re-audit until `PASS`.

---

## Stage 6: Ship, Review & Auto-Merge

1. **Self-review the full diff** against `origin/main` (new files, callers, ownership, persistence, platform/security boundaries, failure/cancellation paths).
2. **Commit & push** (no `.claude/*`, `Co-Authored-By`, or `Generated by` trailers):
   ```bash
   git push -u origin HEAD --force-with-lease
   ```
3. **Open PR & enable auto-merge**:
   ```bash
   gh pr create --title "..." --body "..."
   gh pr merge --auto --squash
   ```
   Include `Closes VMX-<id>` only on the final PR that completes the issue's acceptance criteria.
4. **Drive CI & review to merge**:
   - Inspect CodeRabbit and human review comments; fix valid findings and re-push.
   - Monitor CI until all required checks pass and GitHub squash-merges the PR.
5. **Harvest & close**:
   - Confirm the approved head landed on `origin/main`.
   - Remove the worktree (`git worktree remove <path>`), delete the merged local branch, prune worktrees, and confirm the Linear issue is **Done**.
