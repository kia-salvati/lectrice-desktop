#!/usr/bin/env bash
# The main repo's Vite dev server in desktop mode, for `cargo tauri dev` (devUrl http://localhost:5173).
set -euo pipefail
. "$(dirname "$0")/main-repo.sh"
cd "$MAIN/frontend"
exec npm run dev -- --mode desktop --port 5173 --strictPort
