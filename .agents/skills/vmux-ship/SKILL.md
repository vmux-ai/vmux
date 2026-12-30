---
name: vmux-ship
description: End-to-end feature delivery workflow for Vmux (idea -> visual ECS spec -> contract-first impl -> tests -> demo + critic -> merge). Use when turning a product idea, Linear issue, or SDK capability into a scannable ECS specification and shipping it to main.
---

# Vmux Ship Workflow (`idea -> spec -> impl -> test -> demo -> merge`)

Write the architecture as a short, visual spec before writing code. Keep headings and prose plain and concrete—no marketing language, no filler, no walls of text.

---

## Stage 1: Idea -> Scope

1. Read `docs/README.md`, the relevant `docs/ux/` topic, `docs/dx/architecture.md`, and `docs/dx/feature-development.md`.
2. Search `crates/sdk/` and `crates/product/` so you extend existing owners instead of duplicating state or plugins.
3. Create or claim the Linear issue and move it to **In Progress** before editing code.

---

## Stage 2: Spec

Write the spec directly in the Linear issue using the template below.

### Spec Rules

* **Visual-first**: Use Mermaid diagrams (`flowchart LR`, `flowchart TD`, `stateDiagram-v2`, `sequenceDiagram`), compact tables, and 1-line bullets. Quote Mermaid labels containing parentheses or special characters.
* **Plain titles & naming**: Use the exact short headings in the template below—no hype adjectives or redundant parentheticals. Prefer plain, self-explanatory domain nouns for new crates, plugins, types, and modules over third-party nicknames or clever jargon (e.g., `MultiPathSocket`, `PathProbe`, `PeerDirectory`, `NetworkWatcher` instead of `MagicSock`, `Disco`, `NetMap`, `NetMon`).
* **Plain language in Section 0**: Write `Capability`, `Before`, `After`, and `Entry Point` for ordinary users—zero protocol, OS, or crate jargon. Put technical terms in Sections 1–7, and add `### Glossary` whenever new domain or protocol terms appear.
* **Concrete names**: Name real/proposed crates, modules, plugins, entities, components, messages, `UiState`, and `UiEvent` types.
* **Automated spec gate**: Validate the draft spec with `vmux check spec <file> [--json]` (verifies all 9 sections + `Acceptance Criteria`, strict 2-word `vmux_<noun>` crate naming, Mermaid `flowchart` DAG acyclicity, plain-language Section 0 with zero Rust/Bevy jargon, and Section 3 Resource discipline with zero `*Registry`/`*Manager`/`*Pool`/`*Store`/`*Config` `Resource`s).
* **Alignment pause**: Present `## 0. User Impact` and any `Open` items in `## 8. Decisions & Non-Goals` to the user before coding (unless autonomous execution was already approved).

### Spec Template

```markdown
## 0. User Impact

| Capability | Before | After | Entry Point | Proof |
| :--- | :--- | :--- | :--- | :--- |
| Plain user outcome | Current friction | New behavior | Where user sees/uses it | Demo / test name |

### Glossary
*(Include only when Sections 1–7 introduce unfamiliar domain, protocol, or OS terms.)*

| Term | Meaning |
| :--- | :--- |
| `Term` | One-sentence plain explanation |

## 1. Crates & Dependencies

```mermaid
flowchart LR
  A["vmux_foo"] --> B["vmux_bar"]
  C["vmux_baz"] --> A
```

* Placement (`crates/sdk/`, `crates/product/feature/`, `crates/product/app/`), 2-word crate names (do not repeat `(sdk)`/`(product)` on Mermaid node labels), 0 cycles, 0 `sdk -> product` edges, 0 sibling feature edges, filename modules only (`src/vmux.ron` if feature), memory/platform budgets if any.

## 2. Plugins & Schedule

```mermaid
flowchart TD
  Root["NetPlugin — owns sockets and routes"] --> Child["ProbePlugin — checks path health"]
  Child --> Plat["MacNetPlugin — OS link watcher (#[cfg(target_os = ...)])"]
```

```mermaid
flowchart LR
  Ingest["FooSet::Ingest"] --> Reconcile["FooSet::Reconcile"] --> Apply["FooSet::Apply"] --> Project["PostUpdate::Project"]
```

* Use plain, everyday 1–2 word plugin names (`NetPlugin`, `PreviewPlugin`, `SharePlugin`); avoid academic/jargon compounds and micro-plugin sprawl (group cohesive systems under one owner plugin; only split platform or independent lifecycle boundaries), and include a 1-line plain role label on every Mermaid plugin node.

## 3. ECS Schema

| Entity / Resource | Components / Fields | Ownership / Storage |
| :--- | :--- | :--- |
| Entity archetype | Reuse `Name`, `Active`, `Order` + feature components (`SparseSet` if high-churn); all app state, UI state, and per-entity/profile settings/configs (`Single<&T>` / `Query<&T>`) | Owning plugin / `#[relationship]` / `on_remove` cleanup |
| Global `Resource` | Strictly 3-category allowlist only: (1) process-singleton OS/runtime/channel/wake/test handle, (2) derived O(1) index/cache/permissions/dispatcher or monotonic sequence counter, (3) immutable startup `*EnvConfig`/`*Environment` snapshot or zero-sized (`PhantomData`/unit-struct) plugin registration guard | Owning plugin |

* **Strict Entity/Component-first Resource allowlist**: All app state, UI state, and per-entity/profile settings/configs MUST be Entities + Components (`Single<&T>` / `Query<&T>` with `Changed<T>` and automatic `despawn` cleanup)—never `Resource` (enforced shrink-only by `resource_discipline` and checked by `vmux check spec`). `#[derive(Resource)]` is strictly permitted ONLY for:
  1. **OS / runtime / channel / wake / test-adapter handles** (`*Runtime`, `*Wake`, `*Channel`, `*Sender`, `*Receiver`, `*Proxy`, `*Backend`, `*Mock`, `*DryRun`, `*Recorder`, `*Clock`, `Time*`, `Shutdown*`, `PowerState`, `EventLoop*`, `Bridge*`, `*Bridge`, `Signal*`).
  2. **O(1) derived lookup indexes, caches, permissions, dispatchers & monotonic sequence counters** (`*Index`, `*Cache`, `*Sequence`, `*Seq`, `*Counter`, `*Permissions`, `*Dispatchers`, `*Generation`, `*Epoch`, `*Revision`, `Next*`).
  3. **Immutable startup env snapshots & zero-sized plugin registration guards** (`*EnvConfig`, `*Environment`, `DiagnosticsConfig`, `*EnvAnchor`, unit structs, or `PhantomData`-only structs).

## 4. Contracts

### Messages

| Type | Sender | Receiver | Effect |
| :--- | :--- | :--- | :--- |
| `ConcreteEvent` | `SenderPlugin` | `ReceiverPlugin` | State transition (no mega `Action` enum) |

### UI
*(Omit if no UI change. Dumb UI only: no client fetch hooks, no `document::eval`, 15-locale Fluent keys.)*

| Kind | Type | Fields |
| :--- | :--- | :--- |
| `UiState` (`PostUpdate`) | `FooUiState` | Projected snapshot fields |
| `#[vmux_api::ui_event]` | `FooRequested` | Intent payload fields |

## 5. Lifecycle & Failures

```mermaid
stateDiagram-v2
  [*] --> Active
  Active --> Failed: error
  Failed --> Active: retry
  Active --> [*]: cancel / shutdown
```

* Off-thread I/O (`AsyncTaskHandle`/`AsyncIoTask`/`BlockingSubmit`), OS shims (`platform/` -> `AsyncChannel` + `ChannelWake`), persistence scope, retry/rollback, `ShutdownBarrier`.

## 6. Phases

| Phase | Crates | Scope |
| :--- | :--- | :--- |
| Phase 1 | `vmux_foo` | Small, independently mergeable PR slice |

## 7. Tests & Demo

* **Tests (`vmux_test`)**: Named `BevyApp` behavioral tests (contracts, transitions, failures, persistence—no CSS/constant tests).
* **Demo (`vmux-demo` + `demo-critic`)**: `src/vmux.ron` `demos` + `website/demo-scenarios.ron` target (or reason not applicable).

## 8. Decisions & Non-Goals

* **Decided**: Settled technical choices.
* **Open**: Questions for user alignment before implementation.
* **Non-goals**: Explicitly out of scope.
```

---

## Stage 3: Implementation

1. Create an isolated worktree (never edit the primary checkout):
   ```bash
   vmux wt new <name> -b jun/<branch>
   vmux wt list
   ```
   Use `vmx-<issue>` as `<name>` for Linear work.
2. **Scaffold cleanly**: Use the verb-first generators when adding new targets instead of hand-writing boilerplate:
   ```bash
   vmux new app <name>
   vmux new crate <vmux_noun> --sdk|--feature
   vmux new plugin <name> --dir <crate-dir>
   ```
3. **Contracts first**: Land schema (`Component`/`Resource`/`Message`/`EntityEvent`), `Plugin` composition, `SystemSet` ordering, `Cargo.toml`, and `src/vmux.ron` first so Cargo DAG, `policy`, and `conventions` pass before business logic grows.
4. **Follow repo invariants**:
   * ECS data types carry data only (zero inherent methods); zero `src/driver/`; 1 `impl Plugin` per file.
   * Private systems named by local operation (`load`, `sync`, `apply`), `<= 100` prod token lines/system, `<= 8` params, `<= 2` `MessageReader`s.
   * Zero Rust comments (`//`, `///`, `//!`), zero `macro_rules!`, zero `.unwrap()` in `crates/sdk/`, structured `thiserror` errors in `crates/sdk/`.
   * File budgets: `<= 500` prod token lines/file, `<= 300` inline test token lines/file, `<= 1,000` standalone test lines/file.
   * UI: PascalCase `#[component]` with owned props, skeletons/matrix rain instead of loading text, all 15 Fluent locales.
5. Update `docs/ux/` for observable user changes; update `docs/dx/architecture.md` only for major boundary changes.

---

## Stage 4: Tests & Checks

1. Add `BevyApp` tests from Section 7 (register the production plugin rather than exporting private systems).
2. Run scoped verification gates (and i18n/spec checks when relevant):
   ```bash
   vmux check
   vmux check i18n
   vmux check spec <spec-file>
   ```
   Use `vmux check --all` for full-workspace runs or `--json` for machine-readable gate output (`scripts/check-changed.sh` remains available as a lightweight shell fallback).
3. Confirm clean `git status` (no temporary target dirs or unintended `Cargo.lock` edits).

---

## Stage 5: Demo & Critic *(User-Facing Changes)*

Skip only for internal/SDK/DX changes with no user-visible surface; note the reason in the PR body.

1. Run `.agents/skills/vmux-demo/SKILL.md`:
   * Update `src/vmux.ron` `demos`, `website/demos.ron`, and `website/demo-scenarios.ron`.
   * Pass **QA Gate 1** (`vmux demo check` + `cd website && cargo test --lib --tests`).
   * Capture in isolation (`vmux demo record [slug]`; isolated `VMUX_DATA_DIR` / demo profile; never touch user's `personal` profile or OS cursor; terminate spawned processes on exit).
   * Build the deterministic review pack (`vmux demo review [slug] [--out <dir>] [--json]`) and pass **QA Gate 2** visual audit.
2. Run `.agents/skills/demo-critic/SKILL.md` in a fresh read-only subagent:
   * Require `>= 4/5` on all 5 axes, verifying every row in `## 0. User Impact` and the generated `review-pack.json`.
   * Fix product or framing issues until `PASS`, then publish with `vmux demo publish [slug]`.

---

## Stage 6: Merge & Cleanup

1. Self-review the full diff against `origin/main` (ownership, persistence, platform/security boundaries, failure/cancellation paths).
2. Commit and push (no `.claude/*`, `Co-Authored-By`, or `Generated by` trailers):
   ```bash
   git push -u origin HEAD --force-with-lease
   ```
3. Open PR and enable auto-merge (`Closes VMX-<id>` on the final PR only):
   ```bash
   gh pr create --title "..." --body "..."
   gh pr merge --auto --squash
   ```
4. Address CodeRabbit/review findings and monitor CI until squash-merged.
5. Verify the head landed on `origin/main`, inspect and clean merged worktrees (`vmux wt list`, `vmux wt clean --apply`), delete the merged local branch, and confirm the Linear issue is **Done**.
