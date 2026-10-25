#!/usr/bin/env bash
# Generates the third-party license list the app bundles (licenses/common/THIRD-PARTY-LICENSES.html), from Cargo.lock
# and the package-lock.json of the frontend the build uses. Extra argument: a target triple (default: the one
# `cargo tauri build` is building for, else the host's).
set -euo pipefail
. "$(dirname "$0")/main-repo.sh"
target="${1:-${TAURI_ENV_TARGET_TRIPLE:-}}"
node "$ROOT/scripts/licenses.mjs" "$MAIN/frontend" ${target:+"$target"}
