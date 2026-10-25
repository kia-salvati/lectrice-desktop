# Sourced by the frontend scripts: sets MAIN to the main repo checkout whose frontend/ the desktop builds.
# LECTRICE_MAIN_DIR=<checkout> uses that checkout as it is (local side-by-side work, like .cargo/config.toml);
# otherwise the main repo is cloned into .main-repo/ at the commit Cargo.lock pins for lectrice-api.
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
REPO_URL="https://github.com/kia-salvati/lectrice"

pinned_commit() {
  grep -A2 '^name = "lectrice-api"$' "$ROOT/Cargo.lock" | sed -n 's/^source = "git+.*#\([0-9a-f]\{40\}\)"$/\1/p'
}

if [ -n "${LECTRICE_MAIN_DIR:-}" ]; then
  MAIN="$(cd "$LECTRICE_MAIN_DIR" && pwd)"
  pin="$(pinned_commit)"
  head="$(git -C "$MAIN" rev-parse HEAD)"
  if [ -n "$pin" ] && [ "$pin" != "$head" ]; then
    echo "warning: $MAIN is at $head but Cargo.lock pins $pin" >&2
  fi
else
  pin="$(pinned_commit)"
  if [ -z "$pin" ]; then
    echo "Cargo.lock pins no main-repo commit (is the .cargo/config.toml override on?): set LECTRICE_MAIN_DIR" >&2
    exit 1
  fi
  MAIN="$ROOT/.main-repo"
  [ -d "$MAIN/.git" ] || git clone --quiet "$REPO_URL" "$MAIN"
  git -C "$MAIN" fetch --quiet --tags origin
  git -C "$MAIN" checkout --quiet --detach "$pin"
  (cd "$MAIN/frontend" && npm ci)
fi
