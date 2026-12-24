#!/usr/bin/env bash
set -euo pipefail

base="${1:-origin/main}"
root="$(git rev-parse --show-toplevel)"
cd "$root"

lint_args=""
if command -v vmux >/dev/null 2>&1; then
  scope_out="$(VMUX_CI_BASE="$base" vmux ci-scope --base "$base" 2>/dev/null || true)"
  lint_args="$(printf '%s\n' "$scope_out" | sed -n 's/^lint_args=//p' | head -1)"
fi

if [ -z "$lint_args" ]; then
  changed_files="$(git diff --name-only "$base"...HEAD; git diff --name-only)"
  pkgs=""
  while IFS= read -r file; do
    [ -n "$file" ] || continue
    dir="$file"
    while [ "$dir" != "." ] && [ "$dir" != "/" ]; do
      dir="$(dirname "$dir")"
      if [ -f "$dir/Cargo.toml" ] && [ "$dir" != "." ]; then
        pkg="$(sed -n 's/^name = "\([^"]*\)"/\1/p' "$dir/Cargo.toml" | head -1)"
        if [ -n "$pkg" ]; then
          pkgs="$pkgs $pkg"
        fi
        break
      fi
    done
  done <<< "$changed_files"
  for pkg in $(printf '%s\n' $pkgs | sort -u); do
    lint_args="$lint_args -p $pkg"
  done
fi

if [ -z "$lint_args" ]; then
  echo "No changed Rust crates detected against $base."
  exit 0
fi

echo "Checking changed crates:$lint_args"
cargo fmt $lint_args -- --check
VMUX_SKIP_DX_BUILD=1 cargo clippy $lint_args --all-targets -- -D warnings
if command -v vmux >/dev/null 2>&1; then
  VMUX_SKIP_DX_BUILD=1 vmux internal ecs-lint -- --locked $lint_args --all-targets
fi
if [ "${VMUX_SKIP_CONVENTIONS:-0}" != "1" ]; then
  VMUX_SKIP_DX_BUILD=1 cargo test --locked -p vmux_dx --no-default-features --test conventions -- file_size imports_are_declared_at_module_top non_driver_impl storage_layout
fi
