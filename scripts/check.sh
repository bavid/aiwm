#!/usr/bin/env bash
# The quality gate on Linux, for everything that runs there: the core, the
# interface and the Python helper. The desktop shell is checked on Windows
# (scripts/check.ps1).
set -uo pipefail
cd "$(dirname "$0")/.."
failed=()

step() {
  local name=$1
  shift
  echo "=== $name ==="
  "$@" || failed+=("$name")
}

step "cargo fmt" cargo fmt --all -- --check
step "cargo clippy" cargo clippy -p aiwm-core --all-targets -- -D warnings
step "cargo test" cargo test -p aiwm-core
step "cargo test (Business)" cargo test -p aiwm-core --features business --lib -- edition registry config
step "ui typecheck" pnpm -C ui run typecheck
step "ui lint" pnpm -C ui run lint
step "ui test" pnpm -C ui run test
step "sidecar ruff" uv run --directory sidecar ruff check .
step "sidecar pytest" uv run --directory sidecar pytest

if ((${#failed[@]})); then
  printf 'FAILED: %s\n' "${failed[@]}"
  exit 1
fi
echo "All checks passed."
