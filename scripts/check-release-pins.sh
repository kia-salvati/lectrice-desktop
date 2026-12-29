#!/usr/bin/env bash
# Fails unless a release is made of one state: the app's version (and the tag it is built for), the core's tag or commit in Cargo.toml,
# the commit in Cargo.lock, and the page, which comes from the core's repo. Leaves that checkout in .main-repo/ for the build.
# A core pinned by its commit (`rev`) needs no tag yet, so that the files can be tested before the tag is made for good. With a version tag
# of the app the core's tag must be there, on the same commit.
# Usage: scripts/check-release-pins.sh [version tag this build is for]
set -euo pipefail

wrong() { echo "Not a release state: $1" >&2; exit 1; }

[ -z "${LECTRICE_MAIN_DIR:-}" ] || wrong "LECTRICE_MAIN_DIR replaces the pinned main repo"
cd "$(dirname "$0")/.."
# Cargo reads the name without an ending, too.
for file in .cargo/config.toml .cargo/config; do [ ! -e "$file" ] || wrong "$file replaces the pinned core"; done

workspace_version() { sed -n '/^\[workspace\.package\]/,/^\[/s/^version = "\(.*\)"$/\1/p' "$1"; }
json_version() { node -p 'JSON.parse(require("node:fs").readFileSync(process.argv[1], "utf8")).version' "$1"; }

version="$(workspace_version Cargo.toml)"
bundle_version="$(json_version src-tauri/tauri.conf.json)"
[ "$version" = "$bundle_version" ] || wrong "Cargo.toml says $version, tauri.conf.json $bundle_version"
[ -z "${1:-}" ] || [ "$1" = "v$version" ] || wrong "the tag is $1, the app's version $version"

# Brings ROOT, REPO_URL, MAIN and `pin` (the commit in Cargo.lock), with the main repo checked out there.
. scripts/main-repo.sh

local_crates="$(grep -E '^lectrice-|^\[(patch|replace)' Cargo.toml | grep -v '^lectrice-desktop-' | grep -vF "git = \"$REPO_URL\"")" || true
[ -z "$local_crates" ] || wrong "Cargo.toml doesn't take everything of the core from its repo: $local_crates"
core_pin="$(grep -F "git = \"$REPO_URL\"" Cargo.toml | sed -E 's/.*(tag|rev) = "([^"]*)".*/\1=\2/' | sort -u)" || true
[[ "$core_pin" =~ ^(tag=v[0-9]+\.[0-9]+\.[0-9]+|rev=[0-9a-f]{40})$ ]] || wrong "Cargo.toml must pin every core crate to one version tag or one whole commit, it has: $core_pin"
core_version="$(grep -A1 '^name = "lectrice-api"$' Cargo.lock | sed -n 's/^version = "\(.*\)"$/\1/p')"
[ "$core_pin" = "tag=v$core_version" ] || [ "$core_pin" = "rev=$pin" ] || wrong "Cargo.toml has $core_pin, Cargo.lock $core_version at $pin"

locked_sources="$(grep '^source = "git+' Cargo.lock | sort -u)" || true
[ "$locked_sources" = "source = \"git+$REPO_URL?$core_pin#$pin\"" ] || wrong "Cargo.lock doesn't take the core from $core_pin: $locked_sources"
# In Cargo.lock's blocks of one package each.
others="$(awk -v RS= -v version="$core_version" '
  /name = "lectrice-/ && !/name = "lectrice-desktop/ && (!/\nsource = "git\+/ || index($0, "\nversion = \"" version "\"\n") == 0) { print $4 }' Cargo.lock)"
[ -z "$others" ] || wrong "Cargo.lock has core crates that aren't version $core_version from its repo: $others"

git -C "$MAIN" merge-base --is-ancestor "$pin" origin/main || wrong "$pin isn't on the main repo's main"
tagged="$(git -C "$MAIN" rev-parse --verify --quiet "refs/tags/v$core_version^{commit}")" || tagged=""
if [ -n "$tagged" ]; then
  [ "$tagged" = "$pin" ] || wrong "the main repo's v$core_version is commit $tagged, Cargo.lock has $pin"
elif [ "$core_pin" = "rev=$pin" ] && [ -z "${1:-}" ]; then
  echo "The core has no tag v$core_version yet: files to test, not to publish."
else
  wrong "the main repo has no tag v$core_version"
fi
[ "$(git -C "$MAIN" rev-parse HEAD)" = "$pin" ] || wrong "$MAIN isn't at $pin"
[ -z "$(git -C "$MAIN" status --porcelain)" ] || wrong "$MAIN has changed files"
page_version="$(json_version "$MAIN/frontend/package.json")"
[ "$page_version" = "$core_version" ] || wrong "the page says $page_version, Cargo.lock $core_version"
[ "$(workspace_version "$MAIN/backend/Cargo.toml")" = "$core_version" ] || wrong "the core at $pin has another version inside"

echo "Lectrice $version with core and page v$core_version ($pin)"
