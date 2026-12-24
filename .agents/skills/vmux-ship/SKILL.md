---
name: vmux-ship
description: End-to-end Pure ECS feature delivery workflow (idea -> visual ECS-native spec -> contract-first impl -> deterministic tests -> vmux-demo + demo-critic -> auto-merge). Use when turning a product idea, Linear issue, or SDK capability into a scannable, compilable Pure ECS specification and shipping it all the way to merged main.
---

# Vmux Spec-to-Merge Skill (`idea -> spec -> impl -> test -> demo -> merge`)

Treat architecture as source code—and make it **scannable in 30 seconds**. Because Vmux enforces Pure Data-Oriented ECS, strict Cargo DAG layering, typed UI contracts, and automated DX lints, a visual, table-driven **ECS-Native Spec** compiles almost mechanically into Rust crates, plugins, tests, demos, and merged PRs.

Every stage below is mandatory unless explicitly marked conditional. Never skip Section 0 (Unlocked Capabilities) or jump straight into code before the Spec is written to the Linear issue.

---

## Stage 1: Idea -> Scope

1. **Read authoritative guidance**: Start at `docs/README.md`, the relevant `docs/ux/` topic, `docs/dx/architecture.md`, and `docs/dx/feature-development.md`.
2. **Audit existing crates first**: Search `crates/sdk/` and `crates/product/` so you extend canonical owners instead of duplicating state, helpers, or plugins.
3. **Create or claim the Linear issue**: Move it to **In Progress** before any implementation work.

---

## Stage 2: Visual ECS-Native Spec (Spec-as-Source)

Write the complete specification directly into the Linear issue description before creating code.

### Visual-First Formatting Rule (Mandatory)

**Prefer Mermaid diagrams, compact Markdown tables, and short bullets over prose paragraphs.** A human reviewer should grasp the entire feature—what it unlocks, crate boundaries, plugins, schema, contracts, and failure transitions—in under 30 seconds without reading walls of text.

* **Never** write multi-sentence prose paragraphs when a table, diagram, or 1-line bullet works.
* Use **only** supported Mermaid types (`flowchart LR`, `flowchart TD`, `stateDiagram-v2`, `sequenceDiagram`) and quote node labels containing parentheses or special characters.
* Always use **concrete proposed crate, module, plugin, entity, component, message, and UI type names**.

### Required Spec Blocks

| Block | Required Format | Must Specify |
| :--- | :--- | :--- |
| **`## 0. Unlocked Capabilities (Before -> After)`** *(Mandatory Gate)* | **Markdown Table**: `What You Can Do \| Before \| After \| Where You Use It \| Proof` + optional **Plain-English Glossary** (`Term \| Plain Meaning`) | Plain everyday language an ordinary user understands—**zero protocol or internal jargon** (no `QUIC`, `UDP`, `127.0.0.1`, `ECS`, OS APIs, or crate names in the first 4 columns; save technical names for Sections 1–7). Whenever Sections 1–7 introduce domain, protocol, or OS terms outside standard Vmux/ECS vocabulary, add a compact `### Plain-English Glossary` table directly under Section 0 defining each term in one plain sentence. Pure SDK/DX work must trace to the downstream user or developer outcome unblocked (no orphan abstractions). |
| **`## 1. Crate DAG & Footprint`** | **`mermaid` `flowchart LR`** + compact bullet/table | 2-word crate names (`vmux_<noun>`), `sdk/` vs `product/feature/` vs `product/app/`, `Cargo.toml` edges (0 cycles, 0 `sdk -> product`, 0 sibling feature edges), filename modules (no `mod.rs`), `src/vmux.ron`, and any mobile/memory budget. |
| **`## 2. Plugin Tree & Pipeline`** | **2 `mermaid` diagrams**: `flowchart TD` (Plugin Tree) + `flowchart LR` (`SystemSet` phases) | Root/Child `Plugin` hierarchy, OS-gated `platform/{macos,linux,windows,ios,android}.rs` plugins, 1 `impl Plugin` per file, chained `#[vmux_ecs::system_set]` phases connected to `vmux_ecs`. |
| **`## 3. Pure Data ECS Schema`** | **Markdown Table**: `Archetype / Resource \| Components / Fields \| Storage / Ownership` | Canonical entities reusing `Name`, IDs, `Active`, `Order`, timestamps; `#[relationship]` edges; `SparseSet` on high-churn components; global `Resource`s; ultra-thin external handles (`#[component(on_remove)]`). Zero inherent methods on ECS types; zero `src/driver/`. |
| **`## 4. Typed Contracts (Sender -> Receiver)`** | **2 Markdown Tables**: ECS Messages/EntityEvents (`Message \| Sender \| Receiver \| Action`) + Dumb UI (`Kind \| Type \| Fields`) | Concrete structs (no mega `Action`/`Operation` enum); `UiState` projected in `PostUpdate`; raw `#[vmux_api::ui_event]` intent; zero client fetch hooks or `document::eval`; 15-locale Fluent i18n namespace. |
| **`## 5. Lifecycle & Failure / Cancel / Rollback`** | **`mermaid` `stateDiagram-v2`** + 3–4 short bullets | Success, failure, cancellation, retry/backoff, rollback, offline/reconnect, OS `platform/` FFI -> `AsyncChannel` + `ChannelWake`, persistence boundary, `ShutdownBarrier`. |
| **`## 6. Phased PR Plan`** | **Markdown Table**: `Phase \| Crates \| Scope` | Small, coherent, independently mergeable PR slices (1–2 issues per PR). |
| **`## 7. Deterministic Tests & Demo Gate`** | **Numbered list** + 1-line demo spec | Named `vmux_test` `BevyApp` behavioral tests (contracts, transitions, failures—no CSS/constant tests) + `src/vmux.ron` `demos` & `website/demo-scenarios.ron` target. |
| **`## 8. Settled Decisions, Open Questions & Non-Goals`** | **Short bullet lists** | Separate settled architecture from open questions needing user alignment, plus explicit non-goals. |

**Alignment Pause**: Present Section 0 + Open Questions to the user and lock unresolved decisions before starting Stage 3 (unless the user already pre-approved autonomous execution).

---

## Stage 3: Contract-First Implementation

1. **Create an isolated worktree** (never edit the primary checkout):
   ```bash
   git worktree add ~/.vmux/worktrees/vmux-ai/vmux/<name> -b jun/<branch> origin/main
   ```
   Use `vmx-<issue>` as `<name>` for Linear work.
2. **Compile contracts first**: Write pure-data schema (`Component`/`Resource`/`Message`/`EntityEvent`), `Plugin` composition, `SystemSet` ordering, `Cargo.toml`, and `src/vmux.ron` first so Cargo DAG, `policy`, and `conventions` pass before business logic grows.
3. **Implement private systems & dumb UI**:
   - Private systems named by local operation (`load`, `sync`, `apply`), `<= 100` prod token lines/system, `<= 8` params, `<= 2` `MessageReader`s.
   - No Rust comments (`//`, `///`, `//!`), no `macro_rules!`, no `.unwrap()` in `crates/sdk/`, structured `thiserror` errors instead of `Result<_, String>` in `crates/sdk/`.
   - Localize every user-facing string across all 15 Fluent locales; use skeletons/matrix rain instead of literal loading text; PascalCase `#[component]` with owned props for every `Element`.
   - File budgets: `<= 500` prod token lines/file, `<= 300` inline `#[cfg(test)]` token lines/file, `<= 1,000` standalone test file lines.
4. **Update docs**: Update `docs/ux/` when observable user behavior changes; update `docs/dx/architecture.md` only for substantial boundary/ownership changes.

---

## Stage 4: Test & DX Gate

1. **Write deterministic `BevyApp` tests** covering every scenario in Spec Section 7 (add the production plugin rather than exporting private systems).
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
