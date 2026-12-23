#!/usr/bin/env bash
# Starts AIWM on Linux and shows it in the browser at http://localhost:48160.
#
#   scripts/start.sh             build what is missing, then start
#   scripts/start.sh --install   install interface and Python packages first
#
# Needs cargo, pnpm and uv (docs/DEV_SETUP.md), or use Docker (docs/DOCKER.md).
set -euo pipefail
cd "$(dirname "$0")/.."

need() {
  command -v "$1" >/dev/null || { echo "$1 is missing, see docs/DEV_SETUP.md" >&2; exit 1; }
}
need cargo
need pnpm

if [[ "${1:-}" == "--install" || ! -d ui/node_modules ]]; then
  pnpm -C ui install --frozen-lockfile
  if command -v uv >/dev/null; then
    uv sync --directory sidecar --frozen
  else
    echo "uv is missing: voices and picture descriptions will not work" >&2
  fi
fi

pnpm -C ui build
if [[ -z "${AIWM_WEB_PASSWORD:-}" ]]; then
  AIWM_WEB_PASSWORD=$(od -An -N9 -tx1 /dev/urandom | tr -d ' \n')
  echo "Password for this start: $AIWM_WEB_PASSWORD (set AIWM_WEB_PASSWORD to choose one)"
fi
export AIWM_WEB_PASSWORD
echo "AIWM: http://localhost:${AIWM_CORE_API_PORT:-48160} (Ctrl-C stops it)"
AIWM_WEB_DIR="$PWD/ui/dist" exec cargo run --release -p aiwm-core --bin aiwm-cored
