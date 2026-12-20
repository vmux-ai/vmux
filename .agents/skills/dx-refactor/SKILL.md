---
name: dx-refactor
description: "Use when starting any refactoring, crate-decoupling, ECS-remediation, or architectural-hygiene DX issue. Enforces prevention-first guardrails (dylint lints or conventions/policy ratchet tests) before migrating code so the anti-pattern can never recur."
---

# Prevention-First DX Refactoring

Never start a refactoring or decoupling migration by editing call sites alone. Lock the target invariant with an automated guardrail first so concurrent PRs and future agents cannot reintroduce the anti-pattern while migration waves run.

## 1. Name the protected invariant

State the exact structural rule in one sentence in the Linear issue before writing code (for example: *"no new `src/driver/` files"*, *"no new cross-feature `SystemSet` imports"*, *"no non-optional `dioxus`/`vmux_ui` deps in feature crates"*, *"no inherent `impl` methods on ECS data types"*).

If the invariant genuinely cannot be verified mechanically (purely subjective ergonomics or external API naming), record the concrete reason in the Linear issue and PR description before changing code.

## 2. Choose the narrowest guardrail mechanism

| Invariant kind | Where it belongs | Reference examples |
| --- | --- | --- |
| Rust type/trait/impl/ECS semantics (requires `rustc` type resolution) | `crates/sdk/vmux_dx/lints/src/` (`vmux_lints` dylint crate) | `pure_data.rs`, `ownership.rs`, `free_fn.rs`, `plugins.rs`, `runtime.rs` |
| Cargo dependency graph, `Cargo.toml` features, `build.rs`, module/file layout, banned syntax/imports | `crates/sdk/vmux_dx/tests/conventions/` | `driver_purity.rs`, `dx_isolation.rs`, `unused_deps.rs`, `safety_guards.rs`, `file_size.rs` |
| ECS ownership contracts, `ecs-policy.ron`, shape/function budgets, manifest contracts | `crates/sdk/vmux_dx/tests/policy/` | `policy.rs`, `policy/inventory_contracts.rs` |
| Behavioral contract / state transition / schedule acyclicity | Crate unit or integration test | `desktop_feature_update_schedule_is_acyclic` in `crates/product/app/vmux_desktop/src/lib.rs` |

Prefer behavioral/type-checked checks over brittle text scans. When a structural source or `Cargo.toml` scan is required, parse with `syn` or `toml` rather than regexes and name the protected invariant in the assertion message.

## 3. Land the guardrail and ratchet baseline FIRST

In the first PR (or first commit of a single-PR fix), before migrating existing violations:

1. **Implement the check** so every *new* violation fails immediately in CI.
2. **Freeze existing debt (only when legacy violations exist)** using either:
   - a merge-base ratchet (comparing current state against git merge-base so files/items cannot grow, as in `driver_purity.rs`), or
   - a frozen debt baseline listing exact legacy entries (never wildcards, never blanket crate ignores).
3. **Add unit tests for the guardrail itself** proving:
   - a simulated new violation is rejected,
   - removing a legacy violation is accepted,
   - valid exceptions (if any) pass.
4. **Verify the guardrail runs** (`cargo test -p vmux_dx --test conventions <filter>` or `scripts/check-changed.sh`).

## 4. Migrate in small waves and retire permanently

- Every migration PR deletes the corresponding legacy entries from the frozen baseline (strictly monotonic decrease).
- **Never** enlarge, regenerate, or refresh a frozen baseline to approve new code.
- Once the last legacy violation is removed, delete the debt file/directory and replace it with a permanent retirement assertion (following `crates/sdk/vmux_dx/tests/conventions/pure_data_debt.rs`: `pure_data_debt_is_permanently_retired`) so neither the debt file nor the anti-pattern can be restored.
