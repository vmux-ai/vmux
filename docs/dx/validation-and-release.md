# Test and share a build

Keep local iteration fast and let CI run the heavy workspace gates.

```mermaid
flowchart LR
    local["Targeted cargo test"] --> hook["Pre-push hook (cargo fmt)"]
    hook --> ci["GitHub CI (Lint + Policy + Tests + Web)"]
    ci --> gate["Check Results gate"]
```

## Quick command reference

| Goal | Command |
| --- | --- |
| Targeted unit test | `vmux internal cargo -- test --locked -p vmux_layout --lib` |
| Targeted Clippy | `vmux internal cargo -- clippy --locked -p vmux_layout --all-targets` |
| Format check | `cargo fmt --all -- --check` |
| Full local DX & policy check | `vmux dx test` |
| Release-like local app bundle | `vmux build my-vmux -p local && vmux run my-vmux -p local` |
| Inspect / clean build cache | `vmux cache status` / `vmux cache clean --apply` |
| Preview website & docs | `vmux serve my-vmux` |

> Run one Cargo build or test at a time per worktree — concurrent invocations queue on the target lock.

## What CI validates

| Job | Validates |
| --- | --- |
| **Plan & Prepare** | Selects only the checks affected by the PR diff and reuses verified inputs. |
| **Lint ECS** | `vmux_lints` (`vmux_ecs_ownership`, `vmux_ecs_driver_io`) on Ubuntu & macOS. |
| **Lint Rust** | Formatting, Clippy, and DX CLI lints. |
| **Test ECS Composition** | `conventions` (module layout, driver purity, DX isolation) and `policy` (ownership & 100-line body budgets). |
| **Test Rust / Desktop / Framework** | Affected unit, integration, public SDK compatibility, and feature-availability tests. |
| **Build Web** | Compiles the website, Tailwind styles, and pre-rendered Mermaid SVGs. |
| **Check Results** | Required GitHub merge gate combining all selected jobs. |

Ordinary PRs skip macOS/iOS app packaging; `main`, release PRs, and manual runs build native bundles.

## Safe persistence QA

Never run tests against live user data. Copy data into an isolated directory and pass `VMUX_DATA_DIR`:

```sh
VMUX_DATA_DIR=/tmp/vmux-qa-copy vmux desktop my-vmux
```

- Configuration lives under `<VMUX_DATA_DIR>/config/`; Tools dotfile targets live under `<VMUX_DATA_DIR>/home/`.
- Never combine `VMUX_TEST=1` with real shared data.

## Capture studio screenshots (macOS)

Capture real Vmux windows over the current macOS desktop wallpaper (preserving native glass, zero focus stealing):

```sh
vmux dx screenshot --list-presets
vmux dx screenshot --all
vmux dx screenshot --preset browser-shared
vmux dx screenshot --out /tmp/shot.png --no-stage
```

- Presets are declared in `website/screenshots.ron` (override with `--presets <PATH>`).
- Default `--wallpaper os --padding 0` matches the exact window frame (pass `--padding 72` or `--wallpaper gradient|<path>` to customize).
- `--pid <PID>` targets a specific window for capture; layout staging uses `vmux mcp` in the caller's `VMUX_DATA_DIR` / `VMUX_PROFILE`.
- For automated background captures without keychain prompts or focus stealing, launch with `VMUX_TEST=1 VMUX_BACKGROUND=1 VMUX_DATA_DIR=/tmp/...`.

## Custom branding (`.env`)

Give a personal distributed build its own display name and isolated data namespace by adding `.env` at the worktree root:

```dotenv
VMUX_HOST_NAME=My Vmux
VMUX_HOST_NAMESPACE=com.yourname.myvmux
```

See [Keep your own version](customization.md) for fork and release details.
