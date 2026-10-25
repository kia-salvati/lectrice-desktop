#!/usr/bin/env bash
# Builds the main repo's web UI in desktop mode into this repo's dist/ (Tauri's frontendDist).
set -euo pipefail
. "$(dirname "$0")/main-repo.sh"
cd "$MAIN/frontend"
npm run build -- --mode desktop --outDir "$ROOT/dist" --emptyOutDir
